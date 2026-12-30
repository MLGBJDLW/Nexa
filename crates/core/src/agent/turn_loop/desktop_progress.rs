//! A typed bar's working state lasts for one user turn. Only bounded host
//! facts go into controller text. Never elevate page text or echo a draft.
use super::{prompt_ir, tool_dispatch::ToolDispatchSummary, Message, ToolCallRequest};
use crate::agent::loop_guard::{LoopGuardAction, LoopGuardIntervention};
use crate::live_analysis::control_session::{operation, signature, Sequence, NOT_FOUND};
use crate::llm::{ContentPart, Role};
use serde_json::{json, Value};
use std::collections::VecDeque;
mod readback;
use readback::InputClock;

fn follow_clock(clock: Option<InputClock>, n: u64, data: &Value) -> Option<InputClock> {
    if data["frame"] != n
        || data["sameReceiver"] != true
        || data["sameView"] != true
        || data["foregroundChanged"] != false
        || data["inputEpochMatched"] == false
    {
        return None;
    }
    clock?.follow(
        data["baselineFrame"].as_u64()?,
        n,
        data["observationGapMs"].as_u64()?,
    )
}

// Compare the evidence an input was based on, not the frame returned by
// the input. A cycle can change pixels on every step and still revisit the
// exact same decision. These hashes never leave the current turn.
type Decision = (blake3::Hash, blake3::Hash);

/// A tool can return valid host metadata even if the JPEG was rejected or
/// dropped during projection. Bind only a real image *inside* the range
/// owned by this call and after its current result, never a prior upload.
pub(super) fn projected_image(messages: &[Message], call: &str) -> Option<u64> {
    let last_tool = messages.iter().rposition(|m| m.role == Role::Tool)?;
    if messages[last_tool].name.as_deref() != Some(call) {
        return None;
    }
    let image = messages[last_tool + 1..]
        .iter()
        .rev()
        .find(|m| m.has_images())?;
    (image.role == Role::User
        && image.screen_tool_parts().iter().any(|(range, origin)| {
            origin == call
                && image
                    .parts
                    .get(range.clone())
                    .is_some_and(|parts| parts.iter().any(valid_image))
        }))
    .then(|| image.revision())
}

fn valid_image(part: &ContentPart) -> bool {
    matches!(part,ContentPart::Image{media_type,data} if media_type.starts_with("image/") && !data.is_empty())
}

fn expire_screen_images(messages: &mut [Message]) {
    for message in messages {
        if message.role == Role::User && message.has_images() {
            if let Some(receipt) = message.historical_screen().cloned() {
                *message = receipt;
            }
        }
    }
}

struct ExpectedImage {
    frame: u64,
    // A live view is an independent, host-published image. It can only
    // replace the previous binding with its own exact message revision.
    call: Option<String>,
    revision: Option<u64>,
}

#[cfg(all(windows, feature = "desktop-control"))]
struct SearchRead {
    frame: u64,
    receiver: (u64, u32, u64),
    epoch: crate::tools::computer_input::InputEpoch,
    pending: bool,
}

impl ExpectedImage {
    fn matches(&self, messages: &[Message]) -> bool {
        let Some(revision) = self.revision else {
            return false;
        };
        match &self.call {
            Some(id) => projected_image(messages, id) == Some(revision),
            None => messages
                .iter()
                .rev()
                .find(|m| m.has_images())
                .is_some_and(|m| {
                    m.revision() == revision
                        && m.role == Role::User
                        && m.screen_tool_parts().is_empty()
                        && m.historical_screen().is_some()
                        && m.parts.iter().any(valid_image)
                }),
        }
    }
}

// A tooltip, move or arrow can help locate a target but cannot satisfy
// a request for an actual press. Never silently upgrade a harmless guide
// to a click, or turn a single click into two separately delivered calls.
fn pointer_mismatch(words: &str, args: &Value) -> Option<&'static str> {
    let text = words.trim().to_lowercase();
    let words = ["请帮我", "帮我", "请", "please "]
        .iter()
        .find_map(|p| text.strip_prefix(p))
        .unwrap_or(&text)
        .trim();
    let starts = |items: &[&str]| items.iter().any(|item| words.starts_with(item));
    if words.chars().count() > 56
        || words.contains(['\n', '?', '？', '，', ',', '“', '”'])
        || [
            "不要", "然后", "如果", "怎么", "悬停", "先移", "before ", "hover", " then ", " and ",
        ]
        .iter()
        .any(|p| words.contains(p))
    {
        return None;
    }
    let action = args["action"].as_str()?;
    if starts(&["滚动", "滚轮", "向下滚", "向上滚", "scroll "])
        && matches!(action, "highlight" | "move" | "click")
    {
        return Some("The user requested scrolling. Use scroll over the visible pane, not a click or a guide. Verify content movement.");
    }
    let (button, count) = if starts(&[
        "双击",
        "点两下",
        "左键双击",
        "double click ",
        "double-click ",
    ]) {
        ("left", 2)
    } else if starts(&["右键", "右击", "right click ", "right-click "]) {
        ("right", 1)
    } else if starts(&[
        "单击",
        "点击",
        "点一下",
        "左键",
        "click ",
        "left click ",
        "single click ",
    ]) {
        ("left", 1)
    } else {
        return None;
    };
    if !matches!(action, "move" | "click" | "highlight") {
        return None;
    }
    if action == "click"
        && args["button"].as_str().unwrap_or("left") == button
        && args["click_count"].as_u64().unwrap_or(1) == count
    {
        return None;
    }
    Some(match (button,count){
        ("right",_)=>"A context click was requested. Use one click with button=right, then inspect the menu.",
        (_,2)=>"A double click was requested. Use one left click action with click_count=2. Never split it over two frames.",
        _=>"One click was requested. Use click, button=left, click_count=1. A move or highlight will not click.",
    })
}

/// The host already did the bounded compositor retry. Do not spend the
/// remaining turn asking the model to rotate through observe/look/list.
/// Only the matching desktop tool receipt can produce a local explanation.
pub(super) fn view_failure_reply(
    words: &str,
    calls: &[ToolCallRequest],
    results: &[ToolDispatchSummary],
) -> Option<String> {
    let ([call], [receipt]) = (calls, results) else {
        return None;
    };
    let call = crate::tools::unified_control::effective_request(call);
    if call.name != "nexa_desktop" || call.id != receipt.call_id {
        return None;
    }
    let meta = receipt.artifacts.as_ref()?;
    let data = &meta["data"];
    let kind = data["captureFailure"].as_str();
    let inspect = matches!(
        gesture(&call.arguments)?["action"].as_str(),
        Some("observe" | "look")
    );
    let withheld = crate::live_analysis::control_session::withheld_input_code(meta);
    let (zh, en) = if let Some(reason) = withheld.filter(|_| receipt.is_error && !inspect) {
        match reason {
            "desktop_target_elevated" => (
                "目标窗口以更高权限运行，未发送输入。请手动操作或用普通权限重新打开它。",
                "The target has higher privileges. No input was sent. Take over or reopen the target with ordinary permissions.",
            ),
            "desktop_integrity_unavailable" => (
                "Windows 无法核验目标窗口的权限，未发送输入。请手动接管。",
                "Windows could not verify the target's permissions. No input was sent. Please take over.",
            ),
            "desktop_target_protected" => (
                "目标窗口受保护，未发送输入。请手动接管。",
                "The target is protected. No input was sent. Please take over.",
            ),
            "computer_user_takeover" => ("检测到键鼠操作，已交还控制。", "Input detected. Control returned to you."),
            _ => return None,
        }
    } else if receipt.is_error
        && meta["sideEffect"] == "not_started"
        && data["status"] == "shortcut_withheld"
        && data["evidence"]["delivery"] == "not_sent"
        && meta["code"] == data["shortcutFailure"]
        && gesture(&call.arguments)?["action"] == "press"
    {
        match meta["code"].as_str()? {
            "desktop_shortcut_restricted" => (
                "当前窗口不允许使用快捷键。",
                "Shortcuts are unavailable in this window.",
            ),
            "desktop_shortcut_takeover" => ("检测到键鼠操作，已暂停。", "Input detected. Paused."),
            "desktop_shortcut_focus_changed" => {
                ("前台窗口已切换，未按键。", "Focus moved. No key was sent.")
            }
            "desktop_shortcut_busy" => (
                "键鼠正在使用中，未按键。",
                "Desktop input is busy. No key was sent.",
            ),
            "desktop_shortcut_cancelled" => ("已停止。", "Stopped."),
            "desktop_shortcut_stale" => {
                ("画面已过期，未按键。", "The view expired. No key was sent.")
            }
            _ => return None,
        }
    } else if inspect
        && receipt.is_error
        && meta["sideEffect"] == "not_started"
        && data["status"] == "view_unavailable"
        && data["evidence"]["delivery"] == "not_sent"
        && data["evidence"]["uncertain"] == false
        && kind.is_some()
        && meta["code"] == data["captureFailure"]
    {
        match kind? {
            "desktop_foreground_protected" => (
                "当前窗口受保护，无法查看。",
                "The foreground window is protected.",
            ),
            "desktop_privacy_unavailable" => (
                "暂时无法确认窗口是否含有敏感信息，已停止取景。",
                "Screen privacy could not be verified. Capture stopped.",
            ),
            "desktop_foreground_unavailable" => (
                "看不到目标窗口。请将它切到前台。",
                "I can’t see the target window. Bring it to the foreground.",
            ),
            "desktop_capture_unavailable" => (
                "Windows 没有返回可用画面。",
                "Windows could not provide a usable image.",
            ),
            "desktop_capture_busy"
            | "desktop_foreground_changed"
            | "desktop_observation_superseded" => (
                "画面已变化，未能取得稳定视图。",
                "The view changed before I could read it.",
            ),
            _ => return None,
        }
    } else if !inspect && data["effect"] == "unverifiable" && data["evidence"]["uncertain"] == true
    {
        if data["status"] == crate::live_analysis::control_session::OPENED
            && data["foregroundVerified"] == false
        {
            (
                "已请求打开，但没有看到目标窗口。",
                "The app was requested but its window hasn’t appeared.",
            )
        } else if kind.is_some() {
            (
                "操作可能已生效，但无法查看新画面。请先核对。",
                "The action may have taken effect. Check the window before trying again.",
            )
        } else {
            return None;
        }
    } else {
        return None;
    };
    Some(
        if words.chars().any(|c| matches!(c, '\u{3400}'..='\u{9fff}')) {
            zh
        } else {
            en
        }
        .to_owned(),
    )
}

fn gesture(arguments: &str) -> Option<Value> {
    let mut args: Value = serde_json::from_str(arguments).ok()?;
    if args["wait_for_previous"].is_boolean() {
        args.as_object_mut()?.remove("wait_for_previous");
    }
    crate::live_analysis::fast_control::normalize_key(&mut args);
    Some(args)
}

// A failed input can still carry an already-verified replacement image.
// Bind both ends of that exchange before advancing the controller's view.
fn replacement_view(args: &Value, receipt: &ToolDispatchSummary) -> bool {
    let Some(artifacts) = receipt.artifacts.as_ref() else {
        return false;
    };
    let data = &artifacts["data"];
    receipt.is_error
        && artifacts["code"] == "computer_observation_stale"
        && artifacts["sideEffect"] == "not_started"
        && data["status"] == "stale_no_input"
        && data["evidence"]["delivery"] == "not_sent"
        && data["evidence"]["uncertain"] == false
        && data["sourceFrame"] == args["frame"]
        && data["baselineFrame"] == args["frame"]
        && data["sameReceiver"] == true
        && data["sameView"] == true
        && data["inputEpochMatched"] == true
        && data["frame"]
            .as_u64()
            .zip(args["frame"].as_u64())
            .is_some_and(|(new, old)| old > 0 && new > old)
}

const CLICK_FAILURE_LIMIT: u8 = 3;

#[derive(Clone, Copy, PartialEq, Eq)]
enum InputOutcome {
    NoDecision,
    ClickWithheld,
    DeliveredOrUncertain,
}

// Count host-confirmed failures before a button press. A movement-only
// receipt is not a click, and an interrupted or partially delivered double
// click must never be described to the caller as "no input".
fn input_outcome(args: &Value, receipt: &ToolDispatchSummary) -> InputOutcome {
    use InputOutcome::*;
    if !matches!(
        args["action"].as_str(),
        Some("click" | "move" | "scroll" | "press" | "type" | "drag" | "verified_sequence")
    ) {
        return NoDecision;
    }
    let Some(meta) = receipt.artifacts.as_ref() else {
        return NoDecision;
    };
    let data = meta
        .get("data")
        .or_else(|| meta.pointer("/toolOutput/data"))
        .unwrap_or(&Value::Null);
    if super::tool_dispatch::tool_result_requires_action_reconciliation(
        "nexa_desktop",
        receipt.is_error,
        Some(meta),
    ) || data["evidence"]["uncertain"] == true
        || matches!(
            data["evidence"]["delivery"].as_str(),
            Some("delivered" | "requested" | "unknown")
        )
        || (data["evidence"]["delivery"] == "partial" && data["status"] != "hover_withheld")
    {
        return DeliveredOrUncertain;
    }
    let mut no_press = false;
    for p in [
        meta.get("pointerDispatch"),
        meta.pointer("/data/pointerDispatch"),
        meta.pointer("/toolOutput/data/pointerDispatch"),
    ]
    .into_iter()
    .flatten()
    .filter(|p| p.is_object())
    {
        if p["requestedDelivered"] != false
            || p["buttonDown"] != 0
            || p["buttonUp"] != 0
            || !p["firstButtonDownUs"].is_null()
            || !p["firstWheelUs"].is_null()
            || p["incompleteBatch"] == true
        {
            return DeliveredOrUncertain;
        }
        no_press = true;
    }
    if args["action"] != "click" {
        return NoDecision;
    }
    if no_press && (receipt.is_error || data["status"] == "hover_withheld") {
        return ClickWithheld;
    }
    if !receipt.is_error {
        return NoDecision;
    }
    let withheld = match meta["code"].as_str() {
        Some("computer_observation_stale" | "computer_approval_target_stale" | "computer_target_occluded") =>
            meta["sideEffect"] == "not_started",
        // Older adapters exposed this exact native preflight failure through
        // the generic invalid-input wrapper, without a sideEffect field.
        Some("invalid_tool_request") if meta["sideEffect"].is_null() || meta["sideEffect"] == "not_started" =>
            meta["message"].as_str().is_some_and(|message| {
                message.strip_prefix("nexa_desktop failed: ").unwrap_or(message)
                    .trim_start_matches("Invalid input: ") ==
                    "Another window or overlay owns the approved input point; no pointer input was sent."
            }),
        _ => false,
    };
    if withheld {
        ClickWithheld
    } else {
        NoDecision
    }
}

/// A rejected stale request can be replanned from a fresh observation.
/// Ambiguous dispatches and partial OS input must stay fenced.
pub(super) fn rejected_stale_click(args: &Value, receipt: &ToolDispatchSummary) -> bool {
    receipt.is_error
        && receipt.artifacts.as_ref().is_some_and(|meta| {
            meta["code"] == "computer_observation_stale"
                && meta["sideEffect"] == "not_started"
                && !meta["pointerDispatch"].is_object()
                && !meta["data"]["pointerDispatch"].is_object()
                && !meta["toolOutput"]["data"]["pointerDispatch"].is_object()
        })
        && matches!(input_outcome(args, receipt), InputOutcome::ClickWithheld)
}

#[derive(Clone, Copy)]
enum ObservationBarrier {
    Reconcile(u64),
    Retarget(u64),
}

impl ObservationBarrier {
    fn instruction(self) -> &'static str {
        match self {
            Self::Reconcile(_) => "Previous delivery uncertain. Only observe until that result is reconciled. Never repeat it.",
            Self::Retarget(_) => "A different target was requested. Observe the full desktop again and locate the new target in the same application. Never reuse old coordinates or repeat an earlier action.",
        }
    }
}

#[derive(Default)]
pub(in crate::agent) struct DesktopProgress {
    pub(super) task: crate::control_history::task::Checklist,
    // Original words + trusted user steering, independent of the compacted
    // model transcript. Never inherit instructions from images or tool text.
    request: Option<String>,
    sequence: Option<Box<Sequence>>,
    reservation: Option<(String, crate::live_analysis::control_session::Step)>,
    stopped: bool,
    directive: Option<u64>,
    model_latency: Option<u64>,
    started_at: Option<std::time::Instant>,
    frame_sample: Option<(u64, std::time::Instant, u64)>,
    input_clock: Option<InputClock>,
    recheck_budget: Option<std::time::Duration>,
    display: Option<[Option<u64>; 3]>,
    failure: Option<&'static str>,
    recent: VecDeque<(&'static str, &'static str)>,
    verified: VecDeque<(&'static str, u64)>,
    latest_frame: Option<u64>,
    pub(super) require_pixels: bool,
    expected_image: Option<ExpectedImage>,
    refreshed_missing_image: bool,
    image_after: Option<u64>,
    #[cfg(all(windows, feature = "desktop-control"))]
    search_read: Option<SearchRead>,
    observe_after: Option<ObservationBarrier>,
    pending_check: bool,
    stale_clicks: u8,
    checks_used: u8,
    // A detail crop has a different origin than the active view. A
    // combined focus + write must not reuse the overview's coordinates.
    detail_frame: Option<u64>,
    pending: Option<(String, Decision)>,
    delivered: VecDeque<Decision>,
    blocked: Option<Decision>,
    // A malformed proposal never reached the OS. Do not confuse that case
    // with a repeated input, where the model must inspect the effect first.
    invalid: Option<(String, String)>,
    invalid_count: u8,
    guide_only: bool,
    pub(super) lookup_scope: crate::nexa_mode::LookupScope,
    lookup_on_site: bool,
    pub(super) lookup_ambiguous: bool,
    pub(super) chosen_tab: Option<(u64, u64, u64)>,
    lookup_directive: Option<u64>,
    #[cfg(all(windows, feature = "desktop-control"))]
    pub(super) lookup_camera:
        Option<std::sync::Arc<crate::tools::computer_use_tool::fast_live::Desktop>>,
    #[cfg(all(windows, feature = "desktop-control"))]
    lookup_receiver: Option<(u64, u32, u64)>,
    pointer_delivered: bool,
}

impl DesktopProgress {
    pub(in crate::agent) fn for_request(enabled: bool, request: &str) -> Self {
        Self {
            request: enabled.then(|| request.to_owned()),
            started_at: enabled.then(std::time::Instant::now),
            guide_only: enabled && crate::nexa_mode::guidance_only(request),
            sequence: enabled.then(|| Box::new(Sequence::for_request(request))),
            ..Self::default()
        }
    }

    pub(in crate::agent) fn correction_frame(&self) -> Option<u64> {
        if self.guide_only
            || self.input_stopped()
            || self.needs_observation()
            || self.detail_frame.is_some()
            || !self.sequence.as_ref()?.can_refine()
        {
            return None;
        }
        self.latest_frame
    }

    #[cfg(all(windows, feature = "desktop-control"))]
    pub(super) fn follow_frame(&self) -> Option<u64> {
        self.latest_frame.filter(|_| {
            self.sequence.is_some()
                && !self.guide_only
                && !self.input_stopped()
                && !self.needs_observation()
                && self.detail_frame.is_none()
                && self.reservation.is_none()
                && self.invalid.is_none()
        })
    }

    #[cfg(all(windows, feature = "desktop-control"))]
    pub(super) fn take_recheck_budget(&mut self, frame: u64) -> Option<std::time::Duration> {
        self.recheck_budget
            .take()
            .filter(|_| self.pending_check && self.input_clock.is_some_and(|c| c.frame == frame))
    }

    #[cfg(all(windows, feature = "desktop-control"))]
    pub(super) fn follow(
        &mut self,
        number: u64,
        pixels_changed: bool,
        meta: &Value,
        messages: &mut Vec<Message>,
    ) {
        if let Some(seq) = &mut self.sequence {
            seq.advance_observation(number);
        }
        // Search results may settle during the new model sample. A newer
        // image of that very same surface can supersede the readback, but
        // no intervening gesture or new receiver may renew this check.
        if let Some(check) = self.search_read.as_mut().filter(|r| !r.pending) {
            if Some(check.frame) == self.latest_frame
                && number > check.frame
                && check.epoch == crate::tools::computer_input::physical_epoch()
                && self
                    .lookup_camera
                    .as_ref()
                    .and_then(|c| c.inventory_foreground(number))
                    == Some(check.receiver)
            {
                check.frame = number;
            }
        }
        self.latest_frame = Some(number);
        if self.require_pixels {
            self.expected_image = Some(ExpectedImage {
                frame: number,
                call: None,
                revision: messages
                    .last()
                    .filter(|m| m.has_images())
                    .map(Message::revision),
            });
        }
        self.input_clock = follow_clock(self.input_clock, number, meta);
        self.frame_sample = meta["ageMs"]
            .as_u64()
            .map(|age| (number, std::time::Instant::now(), age));
        self.publish(messages, Some(pixels_changed), None,
            "The desktop changed. Check the whole new image, including windows, menus and notifications. Reconfirm the intended destination before input. Earlier coordinates and control IDs expired. No action was sent.");
    }

    #[cfg(all(windows, feature = "desktop-control"))]
    pub(super) fn request(&self) -> Option<&str> {
        self.request.as_deref()
    }

    #[cfg(test)]
    pub(in crate::agent) fn user_steered(&mut self, messages: &mut Vec<Message>) {
        self.apply_corrections(messages, &[]);
    }

    // A correction retires stale proposals, never a delivered input.
    pub(super) fn apply_corrections(&mut self, messages: &mut Vec<Message>, words: &[String]) {
        #[cfg(all(windows, feature = "desktop-control"))]
        {
            self.search_read = None;
        }
        self.task = Default::default();
        self.remove_directive(messages);
        self.pending_check = false;
        self.input_clock = None;
        self.recheck_budget = None;
        self.stale_clicks = 0;
        if let Some(sequence) = &mut self.sequence {
            if words.is_empty() {
                sequence.refine();
            }
            for text in words {
                if let Some(request) = &mut self.request {
                    if crate::live_analysis::control_session::explicit_send(text) {
                        request.clear();
                    }
                    if !request.is_empty() {
                        request.push('\n');
                    }
                    request.push_str(text);
                }
                sequence.refine_request(text);
            }
            self.stopped |= self.reservation.is_some();
        }
        self.reservation = None;
        self.pending = None;
        self.delivered.clear();
        self.blocked = None;
        self.invalid = None;
        self.invalid_count = 0;
        if self.sequence.is_some() {
            if !self.input_stopped()
                && !self.needs_observation()
                && words
                    .iter()
                    .any(|text| crate::nexa_mode::named_target_correction(text))
            {
                self.observe_after = Some(ObservationBarrier::Retarget(
                    self.latest_frame.unwrap_or_default(),
                ));
                self.pending_check = true;
            }
            self.publish(messages, None, None, self.observe_after.map_or(
                "Apply the correction to the existing object or unsent draft. Keep earlier constraints and completed work. Discard earlier coordinates. Recheck the target and selection before acting.",
                ObservationBarrier::instruction,
            ));
        }
    }

    fn remove_directive(&mut self, messages: &mut Vec<Message>) {
        if let Some(previous) = self.directive.take() {
            messages.retain(|m| m.revision() != previous);
        }
    }

    #[cfg(all(windows, feature = "desktop-control"))]
    pub(in crate::agent) fn focus(&mut self, field: Option<blake3::Hash>) {
        if let Some(seq) = &mut self.sequence {
            seq.focus(field);
        }
    }

    pub(in crate::agent) fn set_model_latency(&mut self, ms: u64) {
        self.model_latency = Some(ms);
    }

    pub(in crate::agent) fn needs_observation(&self) -> bool {
        self.observe_after.is_some()
    }

    /// Check the actual model request, after compaction. A projection
    /// failure can request one new view, never replay its source action.
    pub(super) fn missing_image(&self, request: &[Message]) -> bool {
        self.require_pixels
            && (self.image_after.is_some()
                || self.expected_image.as_ref().is_some_and(|expected| {
                    Some(expected.frame) == self.latest_frame && !expected.matches(request)
                }))
    }

    pub(super) fn recover_image(&mut self, messages: &mut Vec<Message>, allowed: bool) -> bool {
        expire_screen_images(messages);
        let refresh = allowed
            && !self.refreshed_missing_image
            && !self.input_stopped()
            && !self.needs_observation()
            && !self.task.paused()
            && self.sequence.as_ref().is_some_and(|s| s.remaining() > 0);
        self.refreshed_missing_image = true;
        self.image_after = if refresh { self.latest_frame } else { None };
        self.pending_check = false;
        self.stopped |= !refresh;
        self.latest_frame = None;
        self.expected_image = None;
        self.failure = Some("missing_screen_image");
        self.publish(messages,None,None,"The latest screen image was not available. Earlier images and coordinates have expired. Do not replay any input.");
        refresh
    }

    pub(super) fn missing_image_report(&self) -> String {
        if self
            .request
            .as_ref()
            .is_some_and(|q| q.chars().any(|c| ('一'..='鿿').contains(&c)))
        {
            "当前桌面截图未能传给视觉模型，已停止操作。请检查屏幕上的实际结果。".to_owned()
        } else {
            "The latest desktop image did not reach the vision model. I stopped. Please check the result on screen.".to_owned()
        }
    }

    #[cfg(all(windows, feature = "desktop-control"))]
    pub(super) fn can_check_search(&self, frame: u64) -> bool {
        self.require_pixels
            && !self.refreshed_missing_image
            && self.search_read.is_none()
            && self.latest_frame == Some(frame)
            && self.detail_frame.is_none()
            && !self.input_stopped()
            && !self.needs_observation()
            && !self.guide_only
            && !self.task.paused()
            && self.sequence.as_ref().is_some_and(|s| s.remaining() > 1)
            && self
                .expected_image
                .as_ref()
                .is_some_and(|e| e.frame == frame && e.call.is_some() && e.revision.is_some())
            && self
                .lookup_camera
                .as_ref()
                .and_then(|camera| camera.inventory_foreground(frame))
                .is_some()
    }

    #[cfg(all(windows, feature = "desktop-control"))]
    pub(super) fn check_search(&mut self, frame: u64) -> bool {
        if !self.can_check_search(frame) {
            return false;
        }
        let epoch = crate::tools::computer_input::physical_epoch();
        let Some(receiver) = self
            .lookup_camera
            .as_ref()
            .and_then(|camera| camera.inventory_foreground(frame))
        else {
            return false;
        };
        self.search_read = Some(SearchRead {
            frame,
            receiver,
            epoch,
            pending: true,
        });
        true
    }

    #[cfg(all(windows, feature = "desktop-control"))]
    fn search_permits(&self, request: &Value, read: &SearchRead) -> bool {
        let Some(camera) = self.lookup_camera.as_ref() else {
            return false;
        };
        if self.latest_frame != Some(read.frame)
            || read.epoch != crate::tools::computer_input::physical_epoch()
            || camera.inventory_foreground(read.frame) != Some(read.receiver)
        {
            return false;
        }
        if read.pending {
            return request == &super::start_menu::delayed_search_view();
        }
        // After one read the model can still choose the exact visible app.
        // Never offer Win, Enter, a fresh query or a second click as a retry.
        request["action"] == "click"
            && request["frame"] == read.frame
            && crate::nexa_mode::ScreenGoal::permits_followup(request, Some(read.frame))
            && camera.receiver(request) == Some(read.receiver)
    }

    fn input_stopped(&self) -> bool {
        self.stopped || self.stale_clicks >= CLICK_FAILURE_LIMIT
    }

    pub(super) fn stale_click_reply(&self, words: &str) -> Option<String> {
        (self.stale_clicks >= CLICK_FAILURE_LIMIT && !self.needs_observation()).then(|| {
            if words.chars().any(|c| ('一'..='鿿').contains(&c)) {
                "没点到，目标已变化或不可用。".to_owned()
            } else {
                "No click was sent. The target moved or is unavailable.".to_owned()
            }
        })
    }

    // One fresh observation after a proven pre-dispatch race. Give the
    // visual actor the new state, not another copy of the withheld chord.
    pub(super) fn recover_shortcut(
        &mut self,
        calls: &[ToolCallRequest],
        results: &[ToolDispatchSummary],
    ) -> bool {
        let ([call], [receipt]) = (calls, results) else {
            return false;
        };
        let request = crate::tools::unified_control::effective_request(call);
        let Some(meta) = receipt.artifacts.as_ref() else {
            return false;
        };
        let data = &meta["data"];
        if self.sequence.is_none()
            || self.input_stopped()
            || self.needs_observation()
            || self.checks_used != 0
            || self.guide_only
            || !receipt.is_error
            || call.id != receipt.call_id
            || request.name != "nexa_desktop"
            || !gesture(&request.arguments).is_some_and(|a| a["action"] == "press")
            || meta["sideEffect"] != "not_started"
            || data["status"] != "shortcut_withheld"
            || meta["code"] != data["shortcutFailure"]
            || data["evidence"]["delivery"] != "not_sent"
            || data["evidence"]["uncertain"] != false
            || !matches!(
                meta["code"].as_str(),
                Some("desktop_shortcut_stale" | "desktop_shortcut_focus_changed")
            )
        {
            return false;
        }
        self.pending_check = true;
        self.checks_used += 1;
        true
    }

    pub(super) fn take_check(&mut self) -> bool {
        self.recheck_budget = None;
        std::mem::take(&mut self.pending_check)
    }

    pub(super) fn answer_only(&self) -> bool {
        self.input_stopped() && !self.needs_observation()
    }

    /// Keep one replaceable, step-scoped instruction. A correction or a
    /// changed screen must retire obsolete lookup and annotation advice.
    pub(super) fn sync_lookup(
        &mut self,
        messages: &mut Vec<Message>,
        goal: Option<&crate::nexa_mode::ScreenGoal>,
    ) {
        self.lookup_on_site = goal.is_some_and(crate::nexa_mode::ScreenGoal::site_reached);
        self.lookup_ambiguous = goal.is_some_and(crate::nexa_mode::ScreenGoal::needs_clarification);
        self.chosen_tab = goal.and_then(crate::nexa_mode::ScreenGoal::chosen_tab);
        if let Some(sequence) = self.sequence.as_mut() {
            sequence.set_site_reached(self.lookup_on_site);
        }
        let next = goal.map(crate::nexa_mode::ScreenGoal::prompt);
        if let Some(stamp) = self.lookup_directive {
            if let Some(index) = messages
                .iter()
                .position(|message| message.revision() == stamp)
            {
                if next.as_deref().map(str::trim) == Some(messages[index].text_content().trim()) {
                    return;
                }
                messages.remove(index);
            }
        }
        self.lookup_directive = None;
        if let Some(message) = next.and_then(prompt_ir::controller_state_message) {
            self.lookup_directive = Some(message.revision());
            messages.push(message);
        }
    }

    /// A nudge can move through the foreground page, never through a
    /// different visible window. Bind the receiver to this run's first
    /// observation and recheck the specific point on every input.
    fn permits_lookup(&self, args: &Value) -> bool {
        if let Some((frame, x, y)) = self.chosen_tab {
            if !matches!(args["action"].as_str(), Some("observe" | "look"))
                && !(args["action"] == "click"
                    && args["frame"] == frame
                    && args["x"].as_u64().is_some_and(|a| a.abs_diff(x) <= 25)
                    && args["y"].as_u64().is_some_and(|a| a.abs_diff(y) <= 15))
            {
                return false;
            }
        }
        if self.lookup_ambiguous && !matches!(args["action"].as_str(), Some("observe" | "look")) {
            return false;
        }
        if !self.lookup_scope.permits_at(
            args,
            self.latest_frame,
            self.request.as_deref().unwrap_or_default(),
            self.lookup_on_site,
        ) {
            return false;
        }
        if !matches!(
            args["action"].as_str(),
            Some("click" | "scroll" | "type" | "press")
        ) {
            return true;
        }
        #[cfg(all(windows, feature = "desktop-control"))]
        if let (Some(camera), Some(frame), Some(receiver)) =
            (&self.lookup_camera, self.latest_frame, self.lookup_receiver)
        {
            return camera.inventory_foreground(frame) == Some(receiver)
                && camera.receiver(args) == Some(receiver);
        }
        false
    }

    pub(in crate::agent) fn before_dispatch(
        &mut self,
        calls: &[ToolCallRequest],
        evidence: impl FnOnce(Option<u64>) -> Option<blake3::Hash>,
    ) -> Option<LoopGuardIntervention> {
        self.pending = None;
        self.invalid = None;
        if self.input_stopped() && !self.needs_observation() && !calls.is_empty() {
            return Some(LoopGuardIntervention {
                action: LoopGuardAction::StopLoop,
                reason: if self.stale_clicks >= CLICK_FAILURE_LIMIT {
                    "Three clicks were withheld before dispatch. Do not request another input or inspection."
                } else {
                    "Control stopped. Wait for a new user request."
                }.into(),
                prompt: String::new(),
            });
        }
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
        // Routing intentionally refuses a targetless gesture with no frame.
        // The isolated bar can explain that refusal before the generic
        // "target.kind required" error sends the model to the wrong adapter.
        let args = gesture(&call.arguments)?;
        #[cfg(all(windows, feature = "desktop-control"))]
        if self
            .search_read
            .as_ref()
            .is_some_and(|read| call.name != "nexa_desktop" || !self.search_permits(&args, read))
        {
            return Some(LoopGuardIntervention{
                action:LoopGuardAction::StopLoop,
                reason:"The search view changed or the proposal would replay input. Stop without another gesture.".into(),
                prompt:String::new(),
            });
        }
        if self.lookup_scope.restricted()
            && (call.name != "nexa_desktop" || !self.permits_lookup(&args))
        {
            self.invalid_count = self.invalid_count.saturating_add(1);
            let reason=if self.lookup_ambiguous {
                "No input sent. Multiple targets have equal evidence. Ask one clarifying question about their position or title."
            } else if self.lookup_scope==crate::nexa_mode::LookupScope::Search {
                "No input sent. Use only this stage's exact user-supplied query in a verified web search field. Include submit=true with text for search, not a bare Enter. Inspect the current page for a matching result or search control. Do not change apps."
            } else {
                "No action was sent. Continue the lookup only in the current window using a fresh observation and ordinary navigation. Do not type, submit or switch applications."
            }.to_owned();
            self.invalid = Some((call.id.clone(), reason.clone()));
            return Some(LoopGuardIntervention {
                action: if self.invalid_count <= 2 {
                    LoopGuardAction::BlockToolCalls
                } else {
                    LoopGuardAction::StopLoop
                },
                reason,
                prompt: String::new(),
            });
        }
        let missing_binding = self.sequence.is_some()
            && call.name == crate::tools::unified_control::TOOL_NAME
            && args.get("target").is_none()
            && args.get("control").is_none()
            && args.get("frame").is_none()
            && matches!(
                args["action"].as_str(),
                Some(
                    "click"
                        | "move"
                        | "drag"
                        | "highlight"
                        | "annotate"
                        | "scroll"
                        | "type"
                        | "press"
                        | "switch_app"
                )
            );
        if call.name != "nexa_desktop" && !missing_binding {
            return None;
        }
        if let Some(sequence) = &mut self.sequence {
            // Typed and microphone handoffs have one owner per turn. Allow
            // read-only reconciliation after an uncertain effect, never a replay.
            let inspect = matches!(
                args["action"].as_str(),
                Some("look" | "observe" | "list_windows")
            );
            if self.guide_only
                && !inspect
                && !matches!(args["action"].as_str(), Some("highlight" | "annotate"))
            {
                return Some(LoopGuardIntervention {
                    action: LoopGuardAction::StopLoop,
                    reason: "Guidance only. No input was sent. Use a new instruction for actions."
                        .into(),
                    prompt: String::new(),
                });
            }
            if !self.guide_only
                && !self.stopped
                && self.observe_after.is_none()
                && !inspect
                && !self.pointer_delivered
            {
                if let Some(hint) = self
                    .request
                    .as_deref()
                    .and_then(|text| pointer_mismatch(text, &args))
                {
                    self.invalid_count = self.invalid_count.saturating_add(1);
                    let reason = format!("No input sent. {hint}");
                    self.invalid = Some((call.id.clone(), reason.clone()));
                    return Some(LoopGuardIntervention {
                        action: if self.invalid_count <= 2 {
                            LoopGuardAction::BlockToolCalls
                        } else {
                            LoopGuardAction::StopLoop
                        },
                        reason,
                        prompt: String::new(),
                    });
                }
            }
            if !self.stopped
                && self.observe_after.is_none()
                && sequence.remaining() > 0
                && !crate::live_analysis::fast_control::valid_proposal(&args)
            {
                self.invalid_count = self.invalid_count.saturating_add(1);
                let repair = self.invalid_count <= 2;
                let mut correction =
                    crate::live_analysis::fast_control::proposal_error(&args, false, false, repair);
                // A malformed proposal did not consume a frame. Preserve the
                // reference in the repair message only, never fill in a
                // missing input binding on the model's behalf.
                if repair && correction["reason"] == "missing_frame" {
                    self.latest_frame = self.latest_frame.filter(|n| evidence(Some(*n)).is_some());
                    if let Some(n) = self.latest_frame {
                        correction["latestFrame"] = json!(n);
                        correction["expectedFields"] = json!(format!(
                            "Check the supplied FRAME {n}. If it still shows your target include \"frame\":{n} in the corrected action. Do not request another image just to recover its number."
                        ));
                    }
                }
                let reason = correction.to_string();
                self.invalid = Some((call.id.clone(), reason.clone()));
                return Some(LoopGuardIntervention {
                    action: if repair {
                        LoopGuardAction::BlockToolCalls
                    } else {
                        LoopGuardAction::StopLoop
                    },
                    reason,
                    prompt: String::new(),
                });
            }
            if !self.stopped
                && self.observe_after.is_none()
                && args["action"] == "click"
                && args["text"].is_string()
                && self.detail_frame.is_some()
            {
                let reason="No click or text was sent. The detail view is a crop. Call observe to see the full destination and locate the editor again before writing.".to_string();
                self.invalid = Some((call.id.clone(), reason.clone()));
                self.invalid_count = self.invalid_count.saturating_add(1);
                return Some(LoopGuardIntervention {
                    action: if self.invalid_count <= 2 {
                        LoopGuardAction::BlockToolCalls
                    } else {
                        LoopGuardAction::StopLoop
                    },
                    reason,
                    prompt: String::new(),
                });
            }
            if (!inspect && (self.stopped || self.observe_after.is_some()))
                || !sequence.accepts("computer_use", &args)
            {
                return Some(LoopGuardIntervention {
                    action: if self.stopped || sequence.remaining() == 0 {
                        LoopGuardAction::StopLoop
                    } else {
                        LoopGuardAction::BlockToolCalls
                    },
                    reason: if self.stopped || sequence.remaining() == 0 {
                        "Input stopped. Wait for a new user request. Do not repeat any earlier input.".into()
                    } else if let Some(barrier) = self.observe_after {
                        barrier.instruction().into()
                    } else if let Some(frame) = sequence.stale_frame(&args) {
                        format!("No input sent. Use the latest numbered image (FRAME {frame} or newer) to replan, never the earlier point.")
                    } else {
                        "No input sent. The request has a pending or protected action. Check the latest evidence without repeating a submission, close, toggle or edit.".into()
                    },
                    prompt: String::new(),
                });
            }
            let step = sequence.begin("computer_use", &mut args.clone(), &mut None);
            if !inspect {
                self.invalid_count = 0;
            }
            self.reservation = Some((call.id.clone(), step));
        }
        if self.needs_observation() {
            return None;
        }
        // Repeated shortcuts and typing identical characters can be deliberate.
        // Count wheel inputs only when readback explicitly found no change.
        if !matches!(
            args["action"].as_str(),
            Some("click" | "drag" | "look" | "observe" | "scroll" | "verified_sequence")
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

    pub(in crate::agent) fn update(
        &mut self,
        calls: &[ToolCallRequest],
        summaries: &[ToolDispatchSummary],
        messages: &mut Vec<Message>,
    ) {
        let mut latest = None;
        for call in calls {
            let call = crate::tools::unified_control::effective_request(call);
            if call.name != "nexa_desktop"
                && !self.invalid.as_ref().is_some_and(|(id, _)| *id == call.id)
            {
                continue;
            }
            let Some(receipt) = summaries.iter().find(|s| s.call_id == call.id) else {
                continue;
            };
            let Some(args) = gesture(&call.arguments) else {
                continue;
            };
            let kind = if args["action"] == "list_windows" {
                "list_windows"
            } else {
                operation(&args)
            };
            let artifacts = receipt.artifacts.as_ref();
            let previous_position = self.task.position();
            self.task
                .observe(&args, artifacts.unwrap_or(&Value::Null), receipt.is_error);
            let data = artifacts.and_then(|a| a.get("data"));
            let outcome = input_outcome(&args, receipt);
            self.failure = if receipt.is_error {
                Some(match artifacts.and_then(|a| a["code"].as_str()) {
                    Some("computer_observation_stale") => "stale_before_input",
                    Some(
                        "computer_user_takeover"
                        | "desktop_pace_interrupted"
                        | "control_review_declined",
                    ) => "user_takeover",
                    Some("computer_action_uncertain") => "reconcile_before_input",
                    _ => "inspect_receipt",
                })
            } else {
                None
            };
            if let Some(d) = data {
                if let Some((frame, age)) = d["frame"].as_u64().zip(d["ageMs"].as_u64()) {
                    self.frame_sample = Some((frame, std::time::Instant::now(), age));
                }
                if let Some(total) = d["displayCount"].as_u64() {
                    self.display = Some([
                        Some(total),
                        d["pointerDisplay"].as_u64(),
                        d["peekDisplay"].as_u64(),
                    ]);
                }
            }
            if receipt.is_error
                && artifacts.is_some_and(|a| {
                    a["sideEffect"] == "not_started"
                        && matches!(
                            a["code"].as_str(),
                            Some(
                                "desktop_target_elevated"
                                    | "desktop_integrity_unavailable"
                                    | "desktop_target_protected"
                                    | "computer_user_takeover"
                                    | "computer_control_cancelled"
                                    | "desktop_shortcut_takeover"
                                    | "desktop_shortcut_cancelled"
                            )
                        )
                })
            {
                self.stopped = true;
                self.pending_check = false;
            }
            let replacement =
                outcome != InputOutcome::DeliveredOrUncertain && replacement_view(&args, receipt);
            let frame = data.and_then(|d| d["frame"].as_u64()).filter(|&n| {
                (!receipt.is_error || replacement)
                    && n > 0
                    && args["frame"].as_u64().is_none_or(|f| n > f)
            });
            #[cfg(all(windows, feature = "desktop-control"))]
            if let Some(check) = self.search_read.as_mut().filter(|r| r.pending) {
                check.pending = false;
                let next = frame.filter(|&n| {
                    n > check.frame
                        && !receipt.is_error
                        && args == super::start_menu::delayed_search_view()
                        && check.epoch == crate::tools::computer_input::physical_epoch()
                        && self
                            .lookup_camera
                            .as_ref()
                            .and_then(|c| c.inventory_foreground(n))
                            == Some(check.receiver)
                        && data.is_some_and(|d| {
                            d["status"] == "inspection"
                                && d["evidence"]["delivery"] == "not_sent"
                                && d["evidence"]["uncertain"] == false
                                && d["captureMs"].is_u64()
                                && d["fullDesktop"] == true
                                && d["cropped"] == false
                                && d["sameView"] == true
                                && d["startSurface"] == "search"
                                && d["sameReceiver"] == true
                                && d["baselineFrame"] == check.frame
                                && d["inputEpochMatched"] != false
                                && d["foregroundChanged"] != true
                                && d["desktopContext"] != "outside_masked"
                        })
                        && projected_image(messages, &call.id).is_some()
                });
                if let Some(next) = next {
                    check.frame = next;
                } else {
                    self.stopped = true;
                }
            }
            if let Some(n) = frame {
                if self.require_pixels
                    && data.is_some_and(|d| {
                        (d["captureMs"].is_u64() || d["fullDesktop"].is_boolean())
                            && d["evidence"]["uncertain"] == false
                    })
                {
                    if kind == "observe"
                        && !receipt.is_error
                        && self.image_after.is_some_and(|old| n > old)
                        && data.is_some_and(|d| {
                            d["status"] == "inspection"
                                && d["evidence"]["delivery"] == "not_sent"
                                && d["captureMs"].is_u64()
                        })
                    {
                        self.image_after = None;
                    }
                    let revision = projected_image(messages, &call.id);
                    if revision.is_none() {
                        // Even a paused or answer-only turn must not see an
                        // obsolete screenshot paired with the new receipt.
                        expire_screen_images(messages);
                    }
                    self.expected_image = Some(ExpectedImage {
                        frame: n,
                        call: Some(call.id.clone()),
                        revision,
                    });
                }
                #[cfg(all(windows, feature = "desktop-control"))]
                if self.lookup_scope.restricted()
                    && self.lookup_receiver.is_none()
                    && kind == "observe"
                    && !receipt.is_error
                {
                    self.lookup_receiver = self
                        .lookup_camera
                        .as_ref()
                        .and_then(|camera| camera.inventory_foreground(n));
                }
                // A successful gesture normally returns the full active
                // display, even if it was executed from a magnified crop.
                // Preserve the older receipt format for explicit look/observe.
                let cropped = data
                    .and_then(|d| d["cropped"].as_bool())
                    .or_else(|| match kind {
                        "observe" => Some(false),
                        "look" => {
                            Some(!matches!(args["view"].as_str(), Some("active" | "desktop")))
                        }
                        _ => None,
                    });
                if let Some(cropped) = cropped {
                    self.detail_frame = cropped.then_some(n);
                }
            }
            let changed = data.and_then(|d| {
                if kind == "scroll" {
                    d["targetRegionChanged"]
                        .as_bool()
                        .or_else(|| d["screenChanged"].as_bool())
                } else {
                    d["screenChanged"].as_bool()
                }
            });
            // A rejected proposal did not deliver input. A new receiver on
            // the other hand can only be inspected, never blindly clicked.
            let stale = outcome != InputOutcome::DeliveredOrUncertain
                && receipt.is_error
                && !replacement
                && artifacts.is_some_and(|v| {
                    (v["code"] == "computer_observation_stale" && v["sideEffect"] == "not_started")
                        || (outcome == InputOutcome::ClickWithheld
                            && matches!(
                                v["code"].as_str(),
                                Some("computer_target_occluded" | "invalid_tool_request")
                            ))
                });
            match outcome {
                InputOutcome::ClickWithheld => {
                    self.stale_clicks = self.stale_clicks.saturating_add(1)
                }
                InputOutcome::DeliveredOrUncertain => self.stale_clicks = 0,
                InputOutcome::NoDecision => {}
            }
            let view_check = data.and_then(|d| d["evidence"]["viewCheck"].as_str());
            self.recheck_budget = None;
            self.input_clock = frame.zip(data).and_then(|(n, d)| {
                if receipt.is_error || d["evidence"]["uncertain"] != false {
                    return None;
                }
                if matches!(kind, "observe" | "look")
                    && d["status"] == "inspection"
                    && d["evidence"]["delivery"] == "not_sent"
                {
                    return follow_clock(self.input_clock, n, d);
                }
                if d["evidence"]["delivery"] != "delivered"
                    || d["inputEpochMatched"] != true
                    || d["evidence"]["effectObserved"] != true
                    || d["sourceFrame"] != args["frame"]
                    || !args["frame"]
                        .as_u64()
                        .zip(d["baselineFrame"].as_u64())
                        .is_some_and(|(source, baseline)| {
                            source > 0 && source <= baseline && baseline < n
                        })
                {
                    return None;
                }
                Some(InputClock {
                    frame: n,
                    ms: d["inputToFrameMs"].as_u64()?,
                })
            });
            let search = matches!(kind, "type + enter" | "click + type + enter")
                && data.is_some_and(|d| {
                    d["browserSearchVerified"] == true && d["status"] == "submitted"
                });
            let early = self
                .input_clock
                .filter(|_| {
                    (search
                        || kind == "click"
                            && data.is_some_and(|d| {
                                d["status"] == "input_delivered"
                                    && d["sourceFrame"] == d["baselineFrame"]
                            }))
                        && args["wait_ms"].is_null()
                        && args["wait_for"].is_null()
                        && view_check == Some("no_visible_change")
                        && changed == Some(false)
                        && data.is_some_and(|d| {
                            d["sameView"] == true
                                && d["sameReceiver"] == true
                                && d["foregroundChanged"] == false
                                && d["cropped"] == false
                        })
                })
                .map(|clock| clock.recheck_budget(search))
                .filter(|budget| {
                    data.and_then(|d| d["ageMs"].as_u64())
                        .is_some_and(|age| std::time::Duration::from_millis(age) < *budget)
                });
            // A request starting with "right-click" describes the first
            // gesture. Its menu item usually needs an ordinary left click.
            self.pointer_delivered |= !receipt.is_error
                && frame.is_some()
                && matches!(kind, "click" | "scroll")
                && data.is_some_and(|d| {
                    d["evidence"]["delivery"] == "delivered" && d["evidence"]["uncertain"] == false
                });
            let changed_receiver = kind == "click"
                && frame.is_some()
                && !receipt.is_error
                && data.is_some_and(|d| {
                    d["inputEpochMatched"] == true
                        && d["clickForegroundObserved"] == true
                        && d["evidence"]["uncertain"] == true
                });
            if self.input_stopped() {
                self.pending_check = false;
            } else if self.checks_used < 2
                && !matches!(kind, "look" | "observe" | "list_windows")
                && (stale
                    || changed_receiver
                    || (search && early.is_some())
                    || (kind == "click"
                        && view_check == Some("no_visible_change")
                        && !data.is_some_and(|d| d["searchReuseVerified"] == true)))
            {
                self.pending_check = true;
                self.recheck_budget = early;
                self.checks_used += 1;
            }
            if let Some((_, decision)) = self.pending.take().filter(|(id, _)| {
                !receipt.is_error
                    && outcome != InputOutcome::ClickWithheld
                    && id == &call.id
                    && frame.is_some()
                    && (kind != "scroll" || changed == Some(false))
            }) {
                if self.delivered.len() == 12 {
                    self.delivered.pop_front();
                }
                self.delivered.push_back(decision);
            }
            let status = if self.invalid.as_ref().is_some_and(|(id, _)| *id == call.id) {
                "invalid proposal"
            } else if artifacts.is_some_and(|a| a["code"] == "loop_guard_blocked") {
                "repeat withheld"
            } else if matches!(kind, "observe" | "look") {
                match self.observe_after {
                    Some(ObservationBarrier::Reconcile(floor))
                        if frame.is_some_and(|n| n > floor) =>
                    {
                        self.observe_after = None;
                    }
                    Some(ObservationBarrier::Retarget(floor)) => {
                        // One fresh read bound to the exact suspended view.
                        // A second read could mistake a popup for the owner.
                        self.observe_after = None;
                        self.stopped |= !(kind == "observe"
                            && !receipt.is_error
                            && self.detail_frame.is_none()
                            && floor > 0
                            && frame.is_some_and(|n| n > floor)
                            && data.is_some_and(|d| {
                                d["status"] == "inspection"
                                    && d["fullDesktop"] == true
                                    && d["baselineFrame"] == floor
                                    && d["sameReceiver"] == true
                                    && d["sameView"] == true
                                    && d["inputEpochMatched"] != false
                                    && d["evidence"]["uncertain"] == false
                                    && d["evidence"]["delivery"] == "not_sent"
                            }));
                    }
                    _ => {}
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
                self.observe_after = Some(ObservationBarrier::Reconcile(
                    args["frame"].as_u64().unwrap_or_default(),
                ));
                "effect uncertain"
            } else if stale
                || receipt.is_error && data.is_some_and(|d| d["status"] == "shortcut_withheld")
            {
                "stale before input"
            } else if replacement {
                "reobserved"
            } else if receipt.is_error {
                "blocked"
            } else if kind == "list_windows" {
                "inventory"
            } else if data.is_some_and(|d| d["status"] == "hover_withheld") {
                "click withheld"
            } else if receipt.content.starts_with(NOT_FOUND) {
                "not found"
            } else if let Some(number) = frame.filter(|&n| {
                data.is_some_and(|d| {
                    let evidence = &d["evidence"];
                    matches!(
                        (kind, d["status"].as_str()),
                        (
                            "open_app" | "switch_app" | "activate_installed",
                            Some("window_activated")
                        ) | ("alt+tab", Some("window_switched"))
                    ) && evidence["delivery"] == "delivered"
                        && evidence["effectObserved"] == true
                        && evidence["effectVerified"] == true
                        && evidence["uncertain"] == false
                        && d["inputEpochMatched"] == true
                        && d["foregroundVerified"] == true
                        && crate::live_analysis::control_session::matched_view(
                            d["status"].as_str().unwrap_or_default(),
                            n,
                            d,
                        )
                })
            }) {
                if self.verified.len() == 4 {
                    self.verified.pop_front();
                }
                self.verified.push_back((kind, number));
                "foreground verified"
            } else if matches!(
                view_check,
                Some(
                    "menu"
                        | "menu_closed"
                        | "popup"
                        | "popup_closed"
                        | "foreground"
                        | "shell_transition"
                        | "taskbar_focused"
                        | "start_visible"
                        | "visible_app_foreground"
                )
            ) {
                "visible transition"
            } else if view_check == Some("no_visible_change") {
                "unchanged"
            } else if matches!(kind, "open_app" | "open_url") {
                "requested"
            } else {
                "delivered"
            };
            if matches!(status, "visible transition" | "foreground verified") {
                // A confirmed handoff starts a different interaction. Do
                // not spend its recovery reads on an earlier window.
                self.checks_used = 0;
            }
            if let Some(sequence) = &mut self.sequence {
                if let Some((id, mut step)) = self.reservation.take() {
                    let data = data.unwrap_or(&Value::Null);
                    // A premature model stop is advisory only after real
                    // progress. All epoch, target and receipt gates still run.
                    if self.task.position() > previous_position
                        && self.task.can_continue()
                        && !receipt.is_error
                        && data["evidence"]["uncertain"] == false
                    {
                        step.more = true;
                        if id == call.id
                            && frame.is_some()
                            && !self.stopped
                            && data["sameReceiver"] == true
                            && data["inputEpochMatched"] == true
                            && data["evidence"]["delivery"] == "delivered"
                            && data["evidence"]["effectObserved"] == true
                        {
                            sequence.verified_progress();
                            self.checks_used = 0;
                        }
                    }
                    let admitted =
                        if receipt.is_error && !replacement && data["status"] == "stale_no_input" {
                            self.observe_after = Some(ObservationBarrier::Reconcile(
                                args["frame"].as_u64().unwrap_or_default(),
                            ));
                            &Value::Null
                        } else {
                            data
                        };
                    self.stopped |= id != call.id
                        || !sequence.finish_desktop(&step, admitted, receipt.is_error);
                    if status == "effect uncertain" || data["evidence"]["uncertain"] == true {
                        self.observe_after = Some(ObservationBarrier::Reconcile(
                            args["frame"].as_u64().unwrap_or_default(),
                        ));
                        self.stopped |= data["evidence"]["delivery"] != "requested";
                    }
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
        let invalid = self.invalid.take();
        let next = if self
            .expected_image
            .as_ref()
            .is_some_and(|image| Some(image.frame) == frame && image.revision.is_none())
        {
            "The newest receipt has no matching image. Old images and coordinates cannot be used."
        } else if self.answer_only() {
            "No more input. Report only verified progress. If the result is unclear name the last action and what could not be confirmed."
        } else if let Some(barrier) = self.observe_after {
            barrier.instruction()
        } else if status == "observed"
            && frame != self.detail_frame
            && self
                .recent
                .iter()
                .rev()
                .skip(1)
                .take(2)
                .find(|(_, s)| *s != "observed")
                .is_some_and(|(_, s)| *s == "unchanged")
        {
            if changed == Some(false) {
                "The last input was delivered. A quiet frame cannot prove failure. If still loading, use one read-only check or report the result as unconfirmed. Never retry or change route solely because the view is unchanged."
            } else {
                "This is a later view after delivery. Check for a delayed result or loading state before changing route. Do not repeat the click, text or submission."
            }
        } else if status == "observed"
            && self
                .recent
                .iter()
                .rev()
                .skip(1)
                .take(2)
                .find(|(_, s)| *s != "observed")
                .is_some_and(|(_, s)| matches!(*s, "stale before input" | "click withheld"))
        {
            "A previous route missed. Use the fresh desktop and any visible target hints to choose a different route: focus the right app or pane, use its Find command or inspect a visible menu. Never retry old coordinates or repeat an edit, submission or toggle."
        } else if status == "visible transition" {
            "A verified menu, panel or window transition followed the input. Use the new frame for the next visible target. Do not repeat the gesture. Verify focus before typing."
        } else if status == "unchanged" {
            "Input was delivered. This frame may precede the repaint. Check focus, open menus or loading before changing route. Never repeat a click, text or send."
        } else if status == "stale before input" {
            "No input was sent. Use a new observation and re-locate the target. Do not reuse old coordinates."
        } else if status == "invalid proposal" {
            invalid.as_ref().map_or(
                "No input. Correct the rejected arguments.",
                |(_, reason)| reason.as_str(),
            )
        } else if status == "click withheld" {
            "Only the pointer moved. The click was withheld. Inspect the latest image without replaying the click."
        } else if status == "observed" && frame.is_some() && frame == self.detail_frame {
            "This is a magnified crop, with a new origin. Use it to read the source. Never reuse coordinates from the wider screen. Call observe to see the destination again before a click with text."
        } else if status == "observed" && frame.is_some() {
            "The requested view is attached. Use its frame for the next decision. Look again only for a changed region, unreadable detail or a loading transition."
        } else if status == "reobserved" {
            "No input sent. Use the attached newer view to replan, without a redundant look."
        } else if status == "foreground verified" && frame.is_some() {
            "The requested app is in front. Inspect this attached image now. Preserve the user's next instruction. Do not reopen, list windows or request the same view unless the target is still loading."
        } else if status == "not found" && frame.is_some() {
            "No app was launched. Inspect the taskbar and visible shortcuts, or use Start search and check the exact application result. Do not repeat open_app."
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
        if status != "invalid proposal" {
            self.latest_frame = frame;
        }
        self.publish(messages, changed, timing, next);
    }

    fn publish(
        &mut self,
        messages: &mut Vec<Message>,
        changed: Option<bool>,
        timing: Option<u64>,
        next: &str,
    ) {
        let progress = json!({"recent":self.recent,"latestFrame":self.latest_frame,"pixelsChanged":changed,"lastToolMs":timing,
            "inputToFrameMs":self.input_clock.filter(|c|Some(c.frame)==self.latest_frame).map(|c|c.ms),
            "verifiedForeground": self.verified, "deliveryLimits":self.sequence.as_deref().map(Sequence::delivery_limits),
            "stepsRemaining":self.sequence.as_deref().map(|s| if self.input_stopped() {0} else {s.remaining()}),
            "inputStopped":self.input_stopped(),"lastModelMs":self.model_latency,"heldModifiers":held_modifiers(),
            "utcMs":chrono::Utc::now().timestamp_millis(),
            "turnElapsedMs":self.started_at.map(|s|s.elapsed().as_millis() as u64),
            "frameAgeMs":self.frame_sample.filter(|(n,_,_)|Some(*n)==self.latest_frame).map(|(_,at,age)|age.saturating_add(at.elapsed().as_millis() as u64)),
            "displayCountPointerPeek":self.display,"failure":self.failure});
        let binding = self
            .latest_frame
            .filter(|_| !self.input_stopped() && !self.needs_observation())
            .filter(|&n| {
                !self
                    .expected_image
                    .as_ref()
                    .is_some_and(|e| e.frame == n && e.revision.is_none())
            })
            .map(|n| format!(" Use \"frame\":{n} for a gesture on this image."))
            .unwrap_or_default();
        let text = format!(
            "Desktop progress {progress}\n{next}{binding} Check the requested end state before any more input. If already satisfied, stop. Preserve completed steps, including after a view change. Report only verified effects."
        );
        self.remove_directive(messages);
        if let Some(message) = prompt_ir::controller_state_message(text) {
            self.directive = Some(message.revision());
            messages.push(message);
        }
    }
}

fn held_modifiers() -> Option<Vec<&'static str>> {
    #[cfg(all(windows, feature = "desktop-control"))]
    {
        use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
        if !crate::tools::computer_input::physical_epoch().is_monitored() {
            return None;
        }
        Some(
            [
                (0x10, "shift"),
                (0x11, "ctrl"),
                (0x12, "alt"),
                (0x5b, "win"),
                (0x5c, "win"),
            ]
            .into_iter()
            .filter_map(|(key, name)| (unsafe { GetAsyncKeyState(key) } < 0).then_some(name))
            .collect(),
        )
    }
    #[cfg(not(all(windows, feature = "desktop-control")))]
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::live_analysis::control_session::LIMIT;
    use crate::llm::{PromptLifetime, Role};

    fn visual(id: &str) -> Message {
        let mut image = Message::text(Role::User, "synthetic screen");
        image.parts.push(ContentPart::Image {
            media_type: "image/jpeg".into(),
            data: "demo".into(),
        });
        image
            .with_screen_tool_parts(vec![(0..2, id.into())])
            .with_historical_screen(Message::text(Role::User, "old screenshot removed"))
    }

    #[test]
    fn fast_desktop_projection_requires_current_pixels_inside_the_matching_tool_range() {
        let latest = Message::text_with_name(Role::Tool, "FRAME 6", "call")
            .with_historical_screen(Message::text_with_name(Role::Tool, "old", "call"));
        let image = visual("call");
        let mut messages = vec![latest.clone(), image.clone()];
        assert_eq!(projected_image(&messages, "call"), Some(image.revision()));
        let expected = ExpectedImage {
            frame: 6,
            call: Some("call".into()),
            revision: Some(image.revision()),
        };
        assert!(expected.matches(&messages));
        messages.push(latest.clone());
        // Even reusing a provider call ID cannot let the older image pass.
        assert_eq!(projected_image(&messages, "call"), None);
        messages.push(visual("another"));
        assert_eq!(projected_image(&messages, "call"), None);
        messages.push(
            image
                .clone()
                .with_screen_tool_parts(vec![(0..1, "call".into()), (1..2, "another".into())]),
        );
        assert_eq!(projected_image(&messages, "call"), None);
        messages.push(visual("call"));
        assert!(
            !expected.matches(&messages),
            "replacement has a new revision"
        );
        let mut empty = visual("call");
        empty.parts[1] = ContentPart::Image {
            media_type: "image/jpeg".into(),
            data: String::new(),
        };
        assert_eq!(projected_image(&[latest, empty], "call"), None);
    }

    #[test]
    fn fast_desktop_projection_recovers_once_and_rejects_recycled_frames() {
        let receipt = |frame| {
            json!({"data":{"frame":frame,"status":"inspection","captureMs":4,
            "fullDesktop":true,"cropped":false,"evidence":{"delivery":"not_sent","uncertain":false}}})
        };
        for next in [6, 7] {
            let mut state = DesktopProgress::for_request(true, "打开微信");
            state.require_pixels = true;
            let mut messages = vec![
                Message::text_with_name(Role::Tool, "FRAME 6", "call"),
                visual("call"),
            ];
            result(
                &mut state,
                &mut messages,
                json!({"action":"observe"}),
                false,
                receipt(6),
            );
            assert!(!state.missing_image(&messages));
            // Projection lost the image while retaining the tool receipt.
            let mut compacted = messages.clone();
            compacted.remove(1);
            assert!(state.missing_image(&compacted));
            assert!(state.recover_image(&mut messages, true));
            assert!(!messages.iter().any(Message::has_images));
            messages.push(Message::text_with_name(Role::Tool, "retry", "call"));
            messages.push(visual("call"));
            result(
                &mut state,
                &mut messages,
                json!({"action":"observe","wait_ms":80}),
                false,
                receipt(next),
            );
            assert_eq!(state.missing_image(&messages), next == 6);
            assert!(!state.recover_image(&mut messages, true));
            assert!(state.answer_only());
        }
    }

    #[cfg(all(windows, feature = "desktop-control"))]
    #[test]
    fn fast_desktop_projection_tracks_only_the_independent_live_image() {
        let mut state = DesktopProgress::for_request(true, "打开微信");
        state.require_pixels = true;
        let mut messages = vec![visual("source").with_screen_tool_parts(Vec::new())];
        state.follow(20, true, &Value::Null, &mut messages);
        assert!(!state.missing_image(&messages));
        messages[0] = visual("source");
        assert!(state.missing_image(&messages));
    }

    #[test]
    fn fast_desktop_pointer_intent_is_not_satisfied_by_hover_or_the_wrong_button() {
        let left = json!({"action":"click","x":3,"y":10,"frame":32});
        for words in [
            "请双击微信",
            "右键菜单",
            "点两下那个图标",
            "向下滚动聊天",
            "right click it",
        ] {
            assert!(pointer_mismatch(words, &left).is_some(), "{words}");
        }
        let guide = json!({"action":"highlight","frame":32,"x":3,"y":10});
        assert!(pointer_mismatch("点击微信", &guide).is_some());
        assert!(pointer_mismatch("点一下", &left).is_none());
        assert!(pointer_mismatch("双击微信", &json!({"action":"click","click_count":2})).is_none());
        assert!(
            pointer_mismatch("右击图标", &json!({"action":"click","button":"right"})).is_none()
        );
        assert!(pointer_mismatch("帮我指出怎么点击", &guide).is_none());
    }

    #[test]
    fn fast_desktop_replay_correlated_menu_continues_but_unrelated_window_stays_fenced() {
        let click = json!({"action":"click","button":"right","x":155,"y":420,"frame":303});
        for (trusted, expected) in [(true, false), (false, true)] {
            let mut state = DesktopProgress::for_request(true, "右键打开菜单再选择粘贴");
            let mut messages = vec![];
            assert!(state
                .before_dispatch(&[request(&click)], |_| None)
                .is_none());
            let frame = crate::live_analysis::control_session::View {
                number: 306,
                changed: true,
                jpeg: String::new(),
            };
            let mut meta = json!({"backend":"desktop_gdi","frame":306,"sourceFrame":303,"baselineFrame":303,
                "sameReceiver":false,"sameView":true,"screenChanged":true,"inputEpochMatched":true,
                "clickForegroundObserved":!trusted,"status":"input_delivered","clickTransitionVerified":trusted,"clickTransition":"menu"});
            meta["evidence"] = crate::live_analysis::control_session::readback_evidence(
                "input_delivered",
                Some(303),
                &frame,
                &meta,
                true,
            );
            result(
                &mut state,
                &mut messages,
                click.clone(),
                false,
                json!({"data":meta}),
            );
            assert_eq!(state.needs_observation(), expected);
            assert_eq!(state.take_check(), expected);
            assert!(!state.take_check());
            if trusted {
                assert!(!state.stopped);
                let select = json!({"action":"click","x":191,"y":453,"frame":306});
                assert!(state
                    .before_dispatch(&[request(&select)], |_| None)
                    .is_none());
            } else {
                let see = json!({"action":"observe"});
                assert!(state.before_dispatch(&[request(&see)], |_| None).is_none());
                result(
                    &mut state,
                    &mut messages,
                    see,
                    false,
                    json!({"data":{"frame":307,"status":"inspection"}}),
                );
                assert!(state.answer_only());
            }
        }
    }

    #[test]
    fn a_stale_click_can_only_replan_when_the_host_confirms_no_dispatch() {
        let args = json!({"action":"click","frame":7,"x":350,"y":580});
        let check = |meta| {
            rejected_stale_click(
                &args,
                &ToolDispatchSummary {
                    call_id: "c".into(),
                    is_error: true,
                    content: String::new(),
                    artifacts: Some(meta),
                },
            )
        };
        let meta = json!({"code":"computer_observation_stale","sideEffect":"not_started"});
        assert!(check(meta.clone()));
        for (k, v) in [
            ("sideEffect", json!("unknown")),
            ("code", json!("other")),
            ("data", json!({"evidence":{"uncertain":true}})),
            ("data", json!({"evidence":{"delivery":"delivered"}})),
            ("pointerDispatch", json!({"buttonDown":1})),
        ] {
            let mut m = meta.clone();
            m[k] = v;
            assert!(!check(m));
        }
    }

    #[test]
    fn fast_desktop_failed_before_dispatch_schedules_a_single_read_never_an_input() {
        let mut p = DesktopProgress::for_request(true, "点击");
        let a = json!({"action":"click","x":10,"y":20,"frame":297});
        assert!(p.before_dispatch(&[request(&a)], |_| None).is_none());
        result(
            &mut p,
            &mut vec![],
            a,
            true,
            json!({"code":"computer_observation_stale","sideEffect":"not_started"}),
        );
        assert!(p.take_check());
        assert!(!p.take_check());
        assert!(!p.stopped);
    }

    #[test]
    fn fast_desktop_stale_clicks_do_not_spin_or_claim_delivery() {
        let mut p = DesktopProgress::for_request(true, "打开通知");
        for n in 1..=3 {
            result(
                &mut p,
                &mut vec![],
                json!({"action":"observe"}),
                false,
                json!({"data":{"frame":n,"status":"inspection"}}),
            );
            result(
                &mut p,
                &mut vec![],
                json!({"action":"click","x":90,"y":80,"frame":n}),
                true,
                json!({"code":"computer_observation_stale","sideEffect":"not_started"}),
            );
            assert_eq!(p.stale_click_reply("点开").is_some(), n == 3);
        }
        p.user_steered(&mut vec![]);
        assert!(p.stale_click_reply("点开").is_none());
    }

    #[test]
    fn fast_desktop_three_withheld_clicks_stop_before_more_inventory_or_input() {
        let mut p = DesktopProgress::for_request(true, "打开浏览器");
        let mut messages = vec![];
        for (index, rejection) in [
            json!({"code":"computer_observation_stale","sideEffect":"not_started"}),
            json!({"code":"invalid_tool_request","message":"nexa_desktop failed: Invalid input: Invalid input: Another window or overlay owns the approved input point; no pointer input was sent."}),
            json!({"code":"computer_approval_target_stale","sideEffect":"not_started"}),
        ].into_iter().enumerate() {
            let n = 555 + index;
            let observe = json!({"action":"observe"});
            assert!(p.before_dispatch(&[request(&observe)], |_| None).is_none());
            result(&mut p, &mut messages, observe, false, json!({"data":{"frame":n,"status":"inspection"}}));
            let click = json!({"action":"click","frame":n,"x":125,"y":960});
            assert!(p.before_dispatch(&[request(&click)], |_| None).is_none());
            result(&mut p, &mut messages, click, true, rejection);
            assert_eq!(p.take_check(),index<2);
            assert_eq!(p.answer_only(),index==2);
            if index==1 {
                result(&mut p,&mut messages,json!({"action":"list_windows"}),false,json!({"data":{"status":"inventory"}}));
                assert_eq!(p.stale_clicks,2);
            }
        }
        assert!(p.stale_click_reply("打开浏览器").is_some());
        for extra in [
            json!({"action":"list_windows"}),
            json!({"action":"click","x":125,"y":960,"frame":557}),
        ] {
            let refusal = p.before_dispatch(&[request(&extra)], |_| None).unwrap();
            assert!(refusal.action == LoopGuardAction::StopLoop);
        }
        p.user_steered(&mut messages);
        assert!(!p.answer_only());
    }

    #[test]
    fn fast_desktop_click_counts_use_host_receipts_even_on_a_compound_or_failed_step() {
        let mut p = DesktopProgress::for_request(true, "打开窗口，写入草稿");
        let mut messages = vec![];
        let compound =
            json!({"action":"click","frame":8,"x":300,"y":400,"text":"private","intent":"draft"});
        let stale = json!({"code":"computer_observation_stale","sideEffect":"not_started"});
        result(&mut p, &mut messages, compound.clone(), true, stale.clone());
        result(
            &mut p,
            &mut messages,
            compound.clone(),
            true,
            json!({"code":"computer_target_occluded","sideEffect":"not_started",
            "pointerDispatch":{"requestedDelivered":false,"moveEvents":5,"buttonDown":0,"buttonUp":0}}),
        );
        assert_eq!(p.stale_clicks, 2);
        for error in [
            json!({"code":"invalid_tool_request","message":"Unrelated argument error"}),
            json!({"code":"loop_guard_blocked","sideEffect":"not_started"}),
        ] {
            result(&mut p, &mut messages, compound.clone(), true, error);
            assert_eq!(p.stale_clicks, 2);
        }
        for meta in [
            json!({"code":"computer_observation_stale","sideEffect":"not_started",
                "data":{"pointerDispatch":{"requestedDelivered":true,"buttonDown":1,"buttonUp":1}}}),
            json!({"code":"computer_observation_stale","sideEffect":"not_started",
                "pointerDispatch":{"requestedDelivered":null,"buttonDown":1,"buttonUp":0}}),
            json!({"code":"computer_target_occluded","sideEffect":"may_have_occurred"}),
            json!({"data":{"evidence":{"delivery":"delivered","uncertain":true}}}),
            json!({"code":"computer_target_occluded","sideEffect":"not_started",
                "toolOutput":{"data":{"pointerDispatch":{"requestedDelivered":true,"buttonDown":2,"buttonUp":2}}}}),
            json!({"code":"computer_target_occluded","sideEffect":"not_started",
                "data":{"evidence":{"delivery":"partial","uncertain":false}}}),
        ] {
            p.stale_clicks = 2;
            result(&mut p, &mut messages, compound.clone(), true, meta);
            assert_eq!(p.stale_clicks, 0);
            assert!(p.stale_click_reply("打开窗口").is_none());
        }
    }

    #[test]
    fn fast_desktop_corrections_preserve_the_task_and_draft_boundary() {
        let mut p = DesktopProgress::for_request(true, "查价后起草邮件，不要发送");
        p.apply_corrections(&mut vec![], &["换成折线图".into(), "改成周五".into()]);
        let request = p.request.as_ref().unwrap();
        assert!(request.contains("查价") && request.contains("折线图"));
        assert!(crate::live_analysis::control_session::draft_only(request));
        assert!(!p.sequence.as_ref().unwrap().accepts(
            "computer_use",
            &json!({"action":"press","key_sequence":"enter","frame":42})
        ));
    }

    #[test]
    fn fast_desktop_missed_shortcut_can_refresh_once_without_resending() {
        let calls = [request(
            &json!({"action":"press","frame":42,"key_sequence":"win"}),
        )];
        for (code, may_observe) in [
            ("desktop_shortcut_stale", true),
            ("desktop_shortcut_focus_changed", true),
            ("desktop_shortcut_takeover", false),
            ("desktop_shortcut_restricted", false),
            ("desktop_shortcut_busy", false),
        ] {
            let mut state = DesktopProgress::for_request(true, "打开任务栏");
            let results = [ToolDispatchSummary {
                call_id: calls[0].id.clone(),
                content: String::new(),
                is_error: true,
                artifacts: Some(
                    json!({"code":code,"sideEffect":"not_started","data":{"status":"shortcut_withheld",
                "shortcutFailure":code,"evidence":{"delivery":"not_sent","uncertain":false}}}),
                ),
            }];
            assert_eq!(state.recover_shortcut(&calls, &results), may_observe);
            assert_eq!(state.take_check(), may_observe);
            assert!(!state.recover_shortcut(&calls, &results));
        }
    }

    #[test]
    fn fast_desktop_repeated_win_rejection_is_terminal_and_not_an_image_failure() {
        let call = request(&json!({"action":"press","frame":514,"key_sequence":"win"}));
        let mut receipt = ToolDispatchSummary {
            call_id: call.id.clone(),
            content: "irrelevant".into(),
            is_error: true,
            artifacts: Some(
                json!({"code":"desktop_shortcut_restricted","sideEffect":"not_started",
                "data":{"status":"shortcut_withheld","shortcutFailure":"desktop_shortcut_restricted","evidence":{"delivery":"not_sent"}}}),
            ),
        };
        let reply = |r: &ToolDispatchSummary| {
            view_failure_reply(
                "打开我们的Chrome。",
                std::slice::from_ref(&call),
                std::slice::from_ref(r),
            )
        };
        assert_eq!(
            reply(&receipt).as_deref(),
            Some("当前窗口不允许使用快捷键。")
        );
        receipt.artifacts.as_mut().unwrap()["sideEffect"] = json!("may_have_occurred");
        assert!(reply(&receipt).is_none());
    }

    #[test]
    fn fast_desktop_integrity_refusal_reports_the_blocker_and_stops() {
        let click = json!({"action":"click","frame":48,"x":41,"y":171});
        let calls = [request(&click)];
        let mut progress = DesktopProgress::for_request(true, "点击图标");
        assert!(progress.before_dispatch(&calls, |_| None).is_none());
        let mut results = [ToolDispatchSummary {
            call_id: calls[0].id.clone(),
            is_error: true,
            content: String::new(),
            artifacts: Some(
                json!({"code":"desktop_target_elevated","sideEffect":"not_started",
                "data":{"status":"input_withheld","inputFailure":"desktop_target_elevated",
                "evidence":{"delivery":"not_sent","uncertain":false}}}),
            ),
        }];
        assert!(view_failure_reply("点击图标", &calls, &results)
            .unwrap()
            .contains("更高权限"));
        progress.update(&calls, &results, &mut vec![]);
        assert!(progress.answer_only());
        assert!(!progress.take_check());
        assert!(progress.before_dispatch(&calls, |_| None).is_some());
        results[0].artifacts.as_mut().unwrap()["sideEffect"] = json!("may_have_occurred");
        assert!(view_failure_reply("点击图标", &calls, &results).is_none());
    }

    #[test]
    fn fast_desktop_capture_failure_is_scoped_and_never_claims_success() {
        let view = request(&json!({"action":"observe"}));
        let mut receipt = ToolDispatchSummary {
            call_id: view.id.clone(),
            is_error: true,
            content: "untrusted text".into(),
            artifacts: Some(
                json!({"code":"desktop_foreground_unavailable","sideEffect":"not_started",
                "data":{"status":"view_unavailable","captureFailure":"desktop_foreground_unavailable",
                "evidence":{"uncertain":false,"delivery":"not_sent"}}}),
            ),
        };
        let reply = |r: &ToolDispatchSummary| {
            view_failure_reply(
                "看看微信",
                std::slice::from_ref(&view),
                std::slice::from_ref(r),
            )
        };
        assert!(reply(&receipt).unwrap().contains("看不到目标窗口"));
        receipt.call_id = "older".into();
        assert!(reply(&receipt).is_none());
        receipt.call_id = view.id.clone();
        receipt.artifacts.as_mut().unwrap()["data"]["evidence"]["uncertain"] = json!(true);
        assert!(reply(&receipt).is_none());
    }

    #[test]
    fn fast_guide_turn_never_converts_a_pointer_request_to_input() {
        for denied in [
            json!({"action":"click","frame":4,"x":60,"y":50}),
            json!({"action":"press","frame":4,"key_sequence":"enter"}),
            json!({"action":"open_app","app":"Calculator"}),
            json!({"action":"move","frame":4,"x":60,"y":50}),
        ] {
            let mut state = DesktopProgress::for_request(true, "用箭头指向这个按钮");
            let reason = state
                .before_dispatch(&[request(&denied)], |_| None)
                .unwrap();
            assert_eq!(reason.action, LoopGuardAction::StopLoop);
            state.user_steered(&mut vec![]);
            assert!(state
                .before_dispatch(&[request(&denied)], |_| None)
                .is_some());
            let guide =
                json!({"action":"highlight","frame":4,"x":60,"y":50,"highlight_style":"arrow"});
            assert!(state
                .before_dispatch(&[request(&guide)], |_| None)
                .is_none());
        }
    }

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

    fn early_receipt(search: bool) -> Value {
        json!({"data":{
            "frame":9,"sourceFrame":7,"baselineFrame":if search {8} else {7},
            "status":if search {"submitted"} else {"input_delivered"},
            "browserSearchVerified":search,"sameView":true,"sameReceiver":true,
            "foregroundChanged":false,"inputEpochMatched":true,"cropped":false,
            "inputToFrameMs":if search {240} else {40},"ageMs":52,"elapsedMs":930,
            "screenChanged":false,"evidence":{"delivery":"delivered","effectObserved":true,
            "uncertain":false,"viewCheck":"no_visible_change"}
        }})
    }

    #[test]
    fn fast_desktop_input_clock_is_anchored_to_delivery_not_tool_duration() {
        for search in [false, true] {
            let mut state = DesktopProgress::for_request(true, "inspect the results");
            let mut messages = Vec::new();
            let action = if search {
                json!({"action":"type","text":"example","submit":true,"frame":7})
            } else {
                json!({"action":"click","frame":7,"x":10,"y":90})
            };
            result(
                &mut state,
                &mut messages,
                action,
                false,
                early_receipt(search),
            );
            let measured = if search { 240 } else { 40 };
            assert_eq!(state.input_clock.unwrap().ms, measured);
            assert_eq!(
                state.recheck_budget.unwrap().as_millis(),
                if search { 400 } else { 280 }
            );
            assert!(state.take_check());
            assert!(!state.take_check());
            result(
                &mut state,
                &mut messages,
                json!({"action":"observe"}),
                false,
                json!({"data":{"frame":10,"baselineFrame":9,"status":"inspection",
                    "observationGapMs":148,"elapsedMs":71,"sameView":true,"sameReceiver":true,
                    "foregroundChanged":false,"screenChanged":true,
                    "evidence":{"uncertain":false,"delivery":"not_sent"}}}),
            );
            let text = messages.last().unwrap().text_content();
            assert!(text.contains(&format!(r#""inputToFrameMs":{}"#, measured + 148)));
            assert!(text.contains(r#""lastToolMs":71"#));
            assert!(text.contains("delayed result") && !text.contains("route missed"));
            assert!(!state.take_check());
            state.user_steered(&mut messages);
            assert!(state.input_clock.is_none());
        }
    }

    #[test]
    fn fast_desktop_input_clock_only_waits_for_a_verified_early_unchanged_read() {
        for (field, changed) in [
            ("inputToFrameMs", json!(null)),
            ("inputToFrameMs", json!(640)),
            ("screenChanged", json!(true)),
            ("inputEpochMatched", json!(false)),
            ("sameReceiver", json!(false)),
            ("sameView", json!(false)),
            ("foregroundChanged", json!(true)),
            ("cropped", json!(true)),
            ("sourceFrame", json!(3)),
            ("baselineFrame", json!(10)),
            ("baselineFrame", json!(4)),
            ("ageMs", json!(401)),
            ("browserSearchVerified", json!(false)),
            ("evidence", json!({"delivery":"delivered","uncertain":true})),
        ] {
            let mut state = DesktopProgress::for_request(true, "find the results");
            let mut receipt = early_receipt(true);
            receipt["data"][field] = changed;
            result(
                &mut state,
                &mut vec![],
                json!({"action":"type","text":"hello","submit":true,"frame":7}),
                false,
                receipt,
            );
            assert!(state.recheck_budget.is_none(), "{field}");
        }
    }

    #[test]
    fn fast_desktop_input_clock_late_paint_is_not_a_failed_click_or_a_retry() {
        let mut state = DesktopProgress::for_request(true, "click once");
        let mut messages = Vec::new();
        result(
            &mut state,
            &mut messages,
            json!({"action":"click","frame":7,"x":40,"y":100,"wait_ms":40}),
            false,
            early_receipt(false),
        );
        assert!(
            state.recheck_budget.is_none(),
            "explicit wait must not stack"
        );
        assert!(state.take_check());
        for n in 10..=11 {
            result(
                &mut state,
                &mut messages,
                json!({"action":"observe"}),
                false,
                json!({"data":{"status":"inspection","frame":n,"screenChanged":false,
                    "evidence":{"delivery":"not_sent","uncertain":false}}}),
            );
            assert!(!state.take_check());
            assert!(
                state.input_clock.is_none(),
                "unbound view must lose its clock"
            );
            let prompt = messages.last().unwrap().text_content();
            assert!(prompt.contains("cannot prove failure") && !prompt.contains("route missed"));
        }
    }

    #[test]
    fn fast_repair_tells_the_actor_the_wheel_units_without_echoing_operands() {
        let mut state = DesktopProgress::for_request(true, "scroll down");
        let invalid =
            json!({"action":"scroll","x":300,"y":450,"frame":7,"scroll_y":640,"text":"private"});
        let mut messages = Vec::new();
        for n in 0..3 {
            let refusal = state
                .before_dispatch(&[request(&invalid)], |_| None)
                .unwrap();
            assert!(refusal.reason.contains("invalid_scroll"));
            assert!(refusal.reason.contains("wheel steps"));
            assert!(!refusal.reason.contains("private"));
            assert_eq!(refusal.action == LoopGuardAction::StopLoop, n == 2);
            result(
                &mut state,
                &mut messages,
                invalid.clone(),
                true,
                json!({"code":"loop_guard_blocked","sideEffect":"not_started"}),
            );
        }
        assert!(messages
            .last()
            .unwrap()
            .text_content()
            .contains("invalid_scroll"));
        state.user_steered(&mut messages);
        let corrected = json!({"action":"scroll","x":300,"y":450,"frame":7,"scroll_y":4});
        assert!(state
            .before_dispatch(&[request(&corrected)], |_| None)
            .is_none());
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
        assert!(state.before_dispatch(&[request(&edit)], |_| None).is_some());
        assert!(messages
            .last()
            .unwrap()
            .text_content()
            .contains(r#""submitted":true"#));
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
    fn fast_reading_a_detail_cannot_send_the_editor_click_until_the_wide_view_returns() {
        let mut state =
            DesktopProgress::for_request(true, "Copy a value into the visible notes box.");
        let mut messages = Vec::new();
        result(
            &mut state,
            &mut messages,
            json!({"action":"look","view":"detail","frame":9,"x":112,"y":316}),
            false,
            json!({"data":{"frame":10,"screenChanged":true}}),
        );
        let write = |frame| {
            request(
                &json!({"action":"click","frame":frame,"x":718,"y":409,"text":"private","intent":"draft"}),
            )
        };
        let denied = state
            .before_dispatch(&[write(10)], |_| {
                panic!("No interaction with a cropped target")
            })
            .unwrap();
        assert_eq!(denied.action, LoopGuardAction::BlockToolCalls);
        assert!(denied.reason.contains("crop") && !denied.reason.contains("private"));
        result(
            &mut state,
            &mut messages,
            json!({"action":"observe"}),
            true,
            Value::Null,
        );
        assert_eq!(state.detail_frame, Some(10));
        result(
            &mut state,
            &mut messages,
            json!({"action":"observe"}),
            false,
            json!({"data":{"frame":11,"screenChanged":true}}),
        );
        assert_eq!(state.detail_frame, None);
        assert!(state.before_dispatch(&[write(11)], |_| None).is_none());
    }

    #[test]
    fn fast_desktop_crop_guard_follows_aim_pointer_and_full_post_action_readback() {
        for view in ["aim", "pointer", "detail"] {
            let mut state = DesktopProgress::for_request(true, "Read a label and type it in Notes");
            let mut messages = Vec::new();
            result(
                &mut state,
                &mut messages,
                json!({"action":"look","view":view,"frame":9,"x":510,"y":450}),
                false,
                json!({"data":{"frame":10,"cropped":true,"status":"inspection"}}),
            );
            assert_eq!(state.detail_frame, Some(10));
            let write = |n| {
                request(
                    &json!({"action":"click","frame":n,"text":"private","x":500,"y":510,"intent":"draft"}),
                )
            };
            assert!(state
                .before_dispatch(&[write(10)], |_| None)
                .unwrap()
                .reason
                .contains("crop"));
            let click = json!({"action":"click","frame":10,"x":500,"y":510});
            assert!(state
                .before_dispatch(&[request(&click)], |_| None)
                .is_none());
            result(
                &mut state,
                &mut messages,
                click,
                false,
                json!({"data":{"frame":11,"status":"delivered","cropped":false,"screenChanged":true}}),
            );
            assert_eq!(state.detail_frame, None);
            assert!(state.before_dispatch(&[write(11)], |_| None).is_none());
        }
    }

    #[test]
    fn fast_desktop_replacement_binds_the_new_image_without_counting_a_failed_click() {
        let click = json!({"action":"click","frame":70,"x":500,"y":510});
        let verified = json!({"code":"computer_observation_stale","sideEffect":"not_started","data":{
            "status":"stale_no_input","frame":71,"sourceFrame":70,"baselineFrame":70,
            "inputEpochMatched":true,"sameReceiver":true,"sameView":true,"cropped":false,
            "evidence":{"delivery":"not_sent","uncertain":false}}});
        let check = |metadata: Value| {
            let mut state = DesktopProgress::for_request(true, "Click the icon");
            let mut messages = Vec::new();
            assert!(state
                .before_dispatch(&[request(&click)], |_| Some(blake3::hash(b"screen")))
                .is_none());
            result(&mut state, &mut messages, click.clone(), true, metadata);
            assert!(state.delivered.is_empty());
            state
        };
        let mut state = check(verified.clone());
        assert_eq!(state.correction_frame(), Some(71));
        assert!(state
            .before_dispatch(&[request(&click)], |_| None)
            .is_some());
        assert_eq!(state.sequence.as_ref().unwrap().remaining(), LIMIT - 1);
        for field in [
            "sourceFrame",
            "baselineFrame",
            "inputEpochMatched",
            "sameReceiver",
            "sameView",
            "evidence",
        ] {
            let mut unverified = verified.clone();
            unverified["data"][field] = Value::Null;
            let state = check(unverified);
            assert!(state.correction_frame().is_none());
            assert!(state.needs_observation());
        }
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
    fn control_task_replaces_lookup_directives_after_correction_and_stop() {
        let mut progress = DesktopProgress::for_request(true, "查看我的套餐余额");
        let goal = crate::nexa_mode::ScreenGoal::parse("查看我的套餐余额").unwrap();
        let mut messages = vec![Message::text(Role::User, "lookup")];
        progress.sync_lookup(&mut messages, Some(&goal));
        let first = messages.last().unwrap().revision();
        progress.sync_lookup(&mut messages, Some(&goal));
        assert_eq!(messages.last().unwrap().revision(), first);
        let next = goal.corrected("查一下当前页的订单状态").unwrap();
        progress.sync_lookup(&mut messages, Some(&next));
        assert_eq!(messages.len(), 2);
        assert!(!messages
            .last()
            .unwrap()
            .text_content()
            .contains("remaining amount"));
        progress.sync_lookup(&mut messages, None);
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].text_content(), "lookup");
    }

    #[cfg(all(windows, feature = "desktop-control"))]
    #[tokio::test]
    async fn fast_desktop_search_review_never_reissues_input_or_crosses_windows() {
        // The windowless fixture must not race system input or a separate
        // test of the physical monitor. Check takeover explicitly below.
        crate::tools::computer_input::with_handoff_epoch(71, check_search_review()).await;
    }

    #[cfg(all(windows, feature = "desktop-control"))]
    async fn check_search_review() {
        use crate::tools::computer_use_tool::fast_live::Desktop;
        let camera = std::sync::Arc::new(Desktop::default());
        let mut state = DesktopProgress::for_request(true, "打开微信");
        state.require_pixels = true;
        state.lookup_camera = Some(camera.clone());
        camera.publish_test_frame(12);
        let mut messages = vec![
            Message::text_with_name(Role::Tool, "FRAME 12", "call"),
            visual("call"),
        ];
        result(
            &mut state,
            &mut messages,
            json!({"action":"type","text":"微信","frame":11}),
            false,
            json!({"data":{"frame":12,"status":"field_filled","captureMs":3,
                "evidence":{"delivery":"delivered","effectObserved":true,"uncertain":false}}}),
        );
        assert!(!state.check_search(11));
        assert!(state.check_search(12));
        assert!(!state.check_search(12));
        let look = crate::agent::turn_loop::start_menu::delayed_search_view();
        let check = state.search_read.as_ref().unwrap();
        assert!(state.search_permits(&look, check));
        assert!(!state.search_permits(&json!({"action":"click","frame":12,"x":470,"y":250}), check));
        assert!(state.before_dispatch(&[request(&look)], |_| None).is_none());
        camera.publish_test_frame(13);
        messages.push(Message::text_with_name(Role::Tool, "FRAME 13", "call"));
        messages.push(visual("call"));
        result(
            &mut state,
            &mut messages,
            look.clone(),
            false,
            json!({"data":{"frame":13,"baselineFrame":12,"captureMs":1,"status":"inspection","startSurface":"search",
                "sameReceiver":true,"sameView":true,"fullDesktop":true,"cropped":false,
                "evidence":{"delivery":"not_sent","uncertain":false}}}),
        );
        let check = state.search_read.as_ref().unwrap();
        let result = json!({"action":"click","frame":13,"x":470,"y":250});
        assert!(state.search_permits(&result, check));
        crate::tools::computer_input::with_handoff_epoch(72, async {
            assert!(!state.search_permits(&result, check));
        })
        .await;
        for denied in [
            look,
            json!({"action":"click","frame":13,"x":800,"y":250}),
            json!({"action":"click","frame":12,"x":470,"y":250}),
            json!({"action":"click","frame":13,"x":470,"y":250,"text":"微信"}),
            json!({"action":"type","frame":13,"text":"微信"}),
            json!({"action":"press","frame":13,"key_sequence":"win"}),
            json!({"action":"press","frame":13,"key_sequence":"enter"}),
        ] {
            assert!(!state.search_permits(&denied, check), "{denied}");
        }
        camera.publish_test_frame(14);
        assert!(!state.search_permits(&result, check));
    }

    #[test]
    #[cfg(all(windows, feature = "desktop-control"))]
    fn control_task_ambiguous_followup_stays_inside_the_fresh_foreground_window() {
        use crate::tools::computer_use_tool::fast_live::Desktop;
        let camera = std::sync::Arc::new(Desktop::default());
        let mut state = DesktopProgress::for_request(true, "那你查一下");
        state.lookup_scope = crate::nexa_mode::LookupScope::Current;
        state.lookup_camera = Some(camera.clone());
        let click = json!({"action":"click","frame":12,"x":470,"y":250});
        assert!(
            !state.permits_lookup(&click),
            "the previous turn cannot supply a frame"
        );
        camera.publish_test_frame(12);
        let observe = json!({"action":"observe"});
        assert!(state
            .before_dispatch(&[request(&observe)], |_| None)
            .is_none());
        result(
            &mut state,
            &mut vec![],
            observe,
            false,
            json!({"data":{"frame":12,
            "status":"inspection","captureMs":1,"evidence":{"delivery":"not_sent","uncertain":false}}}),
        );
        assert!(state.permits_lookup(&click));
        assert!(
            !state.permits_lookup(&json!({"action":"click","frame":12,"x":800,"y":250})),
            "a second visible window was never authorized"
        );
        assert!(!state.permits_lookup(
            &json!({"action":"click","frame":12,"x":470,"y":250,"intent":"submit"})
        ));
        camera.publish_test_frame(13);
        assert!(
            !state.permits_lookup(&click),
            "the original image is no longer current"
        );
    }

    #[test]
    fn control_task_small_verified_scrolls_advance_but_unchanged_scrolls_still_stop() {
        let words = ["scroll down"; 6].join("; ");
        for moved in [false, true] {
            let mut state = DesktopProgress::for_request(true, &words);
            state.task = crate::control_history::task::Checklist::start(&words);
            let mut messages = Vec::new();
            for n in 1..=6 {
                let args = json!({"action":"scroll","frame":n,"x":82,"y":210,"scroll_y":3});
                assert!(state.before_dispatch(&[request(&args)], |_| None).is_none());
                result(
                    &mut state,
                    &mut messages,
                    args,
                    false,
                    json!({"data":{
                        "frame":n+1,"baselineFrame":n,"status":"input_delivered","sameReceiver":true,
                        "screenChanged":false,"targetRegionChanged":moved,"inputEpochMatched":true,
                        "evidence":{"delivery":"delivered","effectObserved":true,"uncertain":false}
                    }}),
                );
                if state.stopped {
                    break;
                }
            }
            assert_eq!(state.task.position(), if moved { 6 } else { 0 });
            assert_eq!(state.stopped, !moved);
            assert_eq!(
                state.sequence.unwrap().remaining(),
                LIMIT - if moved { 6 } else { 3 }
            );
        }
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
        assert!(!update.contains("private") && !update.contains("打开窗口"));
        // The progress clock can contain either digit sequence. Inspect
        // complete numbers so it cannot accidentally match a coordinate.
        assert!(!update
            .split(|c: char| !c.is_ascii_digit())
            .any(|n| matches!(n, "321" | "512")));
    }

    #[test]
    fn fast_computer_use_corrections_preserve_budget_frame_floor_and_only_verified_facts() {
        let mut state = DesktopProgress::for_request(true, "Switch to another app");
        let mut messages = Vec::new();
        let switch = json!({"action":"press","key_sequence":"alt+tab","frame":7});
        assert!(state
            .before_dispatch(&[request(&switch)], |_| None)
            .is_none());
        result(
            &mut state,
            &mut messages,
            switch,
            false,
            json!({"data":{
                "frame":8,"status":"window_switched","inputEpochMatched":true,
                "foregroundVerified":true,"screenChanged":true,
                "evidence":{"delivery":"delivered","effectVerified":true,"effectObserved":true,"uncertain":false}
            }}),
        );
        for _ in 0..3 {
            state.user_steered(&mut messages);
            assert_eq!(state.correction_frame(), Some(8));
            assert_eq!(messages.len(), 1);
            let text = messages[0].text_content();
            assert!(text.contains(&format!(r#""stepsRemaining":{}"#, LIMIT - 1)));
            assert!(text.contains(r#""verifiedForeground":[["alt+tab",8]]"#));
        }
        let old = json!({"action":"click","frame":7,"x":55,"y":80});
        assert!(state.before_dispatch(&[request(&old)], |_| None).is_some());
        let click = json!({"action":"click","frame":8,"x":55,"y":80});
        assert!(state
            .before_dispatch(&[request(&click)], |_| None)
            .is_none());
        result(
            &mut state,
            &mut messages,
            click,
            false,
            json!({"data":{
                "frame":9,"screenChanged":true, "evidence":{"effectVerified":true}
            }}),
        );
        state.user_steered(&mut messages);
        assert_eq!(state.verified.len(), 1);
        assert_eq!(state.sequence.as_ref().unwrap().remaining(), LIMIT - 2);
    }

    #[test]
    fn fast_desktop_missing_frame_offers_a_correction_without_dispatch_or_extra_read() {
        let mut state = DesktopProgress::for_request(true, "click the button");
        let mut messages = Vec::new();
        let read = json!({"action":"observe"});
        assert!(state.before_dispatch(&[request(&read)], |_| None).is_none());
        result(
            &mut state,
            &mut messages,
            read,
            false,
            json!({"data":{"status":"inspection","frame":52}}),
        );
        let missing = json!({"action":"click","x":60,"y":80});
        let refusal = state
            .before_dispatch(&[request(&missing)], |number| {
                assert_eq!(number, Some(52));
                Some(blake3::hash(b"current"))
            })
            .unwrap();
        assert_eq!(refusal.action, LoopGuardAction::BlockToolCalls);
        assert!(refusal.reason.contains("FRAME 52"));
        assert!(state.reservation.is_none());
        result(
            &mut state,
            &mut messages,
            missing.clone(),
            true,
            json!({"code":"loop_guard_blocked","sideEffect":"not_started"}),
        );
        assert_eq!(state.sequence.as_ref().unwrap().remaining(), LIMIT - 1);
        assert!(messages
            .last()
            .unwrap()
            .text_content()
            .contains(r#""latestFrame":52"#));
        let expired = state
            .before_dispatch(&[request(&missing)], |_| None)
            .unwrap();
        assert!(!expired.reason.contains("FRAME 52"));
        assert!(state.latest_frame.is_none());
    }

    #[test]
    fn fast_desktop_named_correction_requires_a_new_complete_inspection() {
        let read = json!({"action":"observe"});
        let click = |frame| request(&json!({"action":"click","x":70,"y":110,"frame":frame}));
        let inspection = |frame| {
            json!({"data":{"frame":frame,"fullDesktop":true,"sameView":true,"sameReceiver":true,"baselineFrame":12,
            "status":"inspection","evidence":{"uncertain":false,"delivery":"not_sent"}}})
        };
        let prepare = |correction: &str| {
            let mut state = DesktopProgress::for_request(true, "click the icon");
            let mut messages = Vec::new();
            assert!(state.before_dispatch(&[request(&read)], |_| None).is_none());
            result(
                &mut state,
                &mut messages,
                read.clone(),
                false,
                inspection(12),
            );
            assert_eq!(state.correction_frame(), Some(12));
            state.apply_corrections(&mut messages, &[correction.into()]);
            assert!(state.take_check());
            assert!(!state.take_check());
            assert!(state.correction_frame().is_none());
            assert!(state.before_dispatch(&[click(12)], |_| None).is_some());
            assert!(state.before_dispatch(&[request(&read)], |_| None).is_none());
            (state, messages)
        };
        for bad in [
            "frame",
            "baselineFrame",
            "sameReceiver",
            "sameView",
            "fullDesktop",
            "evidence",
        ] {
            let (mut state, mut messages) = prepare("改点搜索框");
            let mut wrong = inspection(13);
            wrong["data"][bad] = Value::Null;
            result(&mut state, &mut messages, read.clone(), false, wrong);
            assert!(state.answer_only());
            assert!(state.before_dispatch(&[click(13)], |_| None).is_some());
        }
        for correction in [
            "不对，改点搜索框",
            "改選設定按鈕",
            "Click the search box instead.",
        ] {
            let (mut state, mut messages) = prepare(correction);
            result(
                &mut state,
                &mut messages,
                read.clone(),
                false,
                inspection(15),
            );
            assert!(!state.needs_observation());
            assert!(state.before_dispatch(&[click(12)], |_| None).is_some());
            assert!(state.before_dispatch(&[click(15)], |_| None).is_none());
        }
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
