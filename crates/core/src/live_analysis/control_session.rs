//! Nexa Mode owns one short, revocable sequence per user request. A provider
//! proposes one step at a time. Only a fresh host receipt can open the next.
use super::NativeLiveProtocol;
use serde_json::{json, Value};
use std::time::{Duration, Instant};

pub const LIMIT: u8 = 24;
const STEP_BUDGET: Duration = Duration::from_secs(30);
pub const READBACK_BUDGET: Duration = Duration::from_millis(2400);
pub(super) const CONTROL_VIEW_TIMEOUT: Duration =
    READBACK_BUDGET.saturating_add(Duration::from_millis(600));
pub const HOVER_WITHHELD: &str = "Pointer moved. The click was withheld. Inspect the new view.";
pub const STALE_VIEW: &str = "Desktop target changed before dispatch. No input was sent.";
pub const TAB_STALE: &str = "browser_stale_no_input";
pub const TAB_UNAVAILABLE: &str = "browser_target_unavailable";
pub const TAB_INVALID: &str = "browser_invalid_point";
pub const TAB_LOST: &str = "browser_owner_changed";

fn can_reobserve(error: &str) -> bool {
    matches!(
        error,
        STALE_VIEW | TAB_STALE | TAB_UNAVAILABLE | TAB_INVALID | NOT_FOUND
    )
}
pub const NOT_FOUND: &str = "app_not_found_in_catalog";
pub const OPENED: &str = "launch_requested";
pub const REUSED: &str = "window_activated";
pub const INSPECTED: &str = "Inspection only. No input was sent.";
pub const HIGHLIGHTED: &str = "Guide shown. No input was sent.";
pub const SUBMITTED: &str =
    "Text verified and Enter delivered once. Inspect the resulting view. Do not submit again.";
pub const NO_EDITOR: &str = "focus_not_confirmed";
pub const SWITCHED: &str = "Alt+Tab changed the foreground. Verify the intended app and content in the new view before further input.";
pub const TAB_SENT: &str = "Tab shortcut delivered. Check the active tab and visible contents before continuing. Do not replay a close to test it.";

/// A host can attest to delivery and individual postconditions. A pixel
/// difference never attests to the user's goal, or even to a tab change.
pub(crate) fn evidence(status: &str, fresh: bool, click: bool) -> Value {
    let delivery = match status {
        "inspection" | "guide_shown" | NOT_FOUND | "stale_no_input" | TAB_LOST => "not_sent",
        "hover_withheld" => "partial",
        NO_EDITOR if click => "partial",
        NO_EDITOR => "not_sent",
        "unconfirmed" => "unknown",
        OPENED => "requested",
        _ => "delivered",
    };
    let observed = fresh && matches!(delivery, "requested" | "delivered" | "partial");
    let verified = match status {
        "window_switched" | REUSED if observed => Some("foreground_changed_or_activated"),
        _ => None,
    };
    let uncertain = delivery == "unknown" || delivery != "not_sent" && !fresh;
    json!({
        "delivery":delivery, "effectObserved":observed,
        "effectVerified":verified.is_some(), "verifiedEffect":verified,
        "uncertain":uncertain,
        "retry":match status {
            "stale_no_input"|NOT_FOUND=>"replan",
            NO_EDITOR=>"correct_focus",
            _ if uncertain=>"observe_only",
            _=>"no_replay",
        }
    })
}

pub(crate) fn receipt_status(
    outcome: Result<&str, &str>,
    has_text: bool,
    enter: bool,
    intent: Option<EditIntent>,
) -> &'static str {
    match outcome {
        Ok(INSPECTED) => "inspection",
        Ok(HOVER_WITHHELD) => "hover_withheld",
        Ok(HIGHLIGHTED) => "guide_shown",
        Ok(SUBMITTED) => "submitted",
        Ok(SWITCHED) => "window_switched",
        Ok(TAB_SENT) => "tab_shortcut_delivered",
        Ok(OPENED) => OPENED,
        Ok(REUSED) => REUSED,
        Ok(NOT_FOUND) | Err(NOT_FOUND) => NOT_FOUND,
        Ok(_) if has_text && enter => "submitted",
        Ok(_) if has_text && intent.is_none() => "field_filled",
        Ok(_) => "input_delivered",
        Err(NO_EDITOR) => NO_EDITOR,
        Err(TAB_LOST) => TAB_LOST,
        Err(reason) if can_reobserve(reason) => "stale_no_input",
        Err(_) => "unconfirmed",
    }
}

/// Editing hints are provided by the model. They describe the proposed
/// step and may require more review, but never confer input authority.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum EditIntent {
    Draft,
    Append,
    Revise,
    Submit,
}

impl EditIntent {
    pub fn read(args: &Value) -> Option<Self> {
        match args.get("intent")?.as_str()? {
            "draft" => Some(Self::Draft),
            "append" => Some(Self::Append),
            "revise" => Some(Self::Revise),
            "submit" => Some(Self::Submit),
            _ => None,
        }
    }
}

// This check can require a physical decision, never positively authorize a
// command. The user-configured tool permissions and audit still run below.
pub fn sensitive_action(words: &str, args: &serde_json::Value) -> bool {
    let key = args["key_sequence"]
        .as_str()
        .unwrap_or_default()
        .to_ascii_lowercase()
        .replace(' ', "");
    if args["intent"] == "submit"
        || matches!(
            key.as_str(),
            "shift+delete" | "shift+del" | "ctrl+enter" | "ctrl+shift+enter" | "alt+f4" | "alt+s"
        )
    {
        return true;
    }
    let value = args["text"].as_str().unwrap_or_default().to_lowercase();
    if [
        "rm -rf",
        "remove-item",
        "format c:",
        "del /",
        "shutdown /",
        "diskpart",
    ]
    .iter()
    .any(|p| value.contains(p))
    {
        return true;
    }
    if args["action"] != "click"
        && args["submit"] != true
        && !matches!(
            key.as_str(),
            "enter" | "return" | "delete" | "del" | "ctrl+s"
        )
    {
        return false;
    }
    sensitive_words(words)
}

pub(crate) fn sensitive_words(words: &str) -> bool {
    let intent = words.to_lowercase();
    if intent
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|word| {
            matches!(
                word,
                "send"
                    | "pay"
                    | "transfer"
                    | "submit"
                    | "post"
                    | "delete"
                    | "overwrite"
                    | "purchase"
                    | "publish"
            )
        })
    {
        return true;
    }
    [
        "支付",
        "转账",
        "下单",
        "购买",
        "付款",
        "删除",
        "清空",
        "覆盖",
        "发送",
        "发出去",
        "发吧",
        "发给",
        "发出",
        "发过去",
        "回过去",
        "回复他",
        "回复她",
        "发了吧",
        "发布",
        "提交",
    ]
    .iter()
    .any(|p| intent.contains(p))
}

pub fn draft_input(args: &Value) -> bool {
    matches!(args["action"].as_str(), Some("click" | "type"))
        && args["text"].is_string()
        && matches!(
            EditIntent::read(args),
            Some(EditIntent::Draft | EditIntent::Append | EditIntent::Revise)
        )
}

pub struct View {
    pub number: u64,
    pub jpeg: String,
    pub changed: bool,
}

#[derive(Default)]
pub(crate) struct Sequence {
    epoch: u64,
    count: u8,
    minimum_frame: Option<u64>,
    stalled: u8,
    rejected: u8,
    repeats: u8,
    last_changed: bool,
    toggled_media: bool,
    // An inspection can change framing without changing the foreground.
    // Keep an inconclusive switch blocked across look calls.
    switch_unconfirmed: bool,
    completed: Vec<&'static str>,
    closes: u8,
    allowed_closes: u8,
    previous: Option<blake3::Hash>,
    withheld: Option<blake3::Hash>,
    submitted: bool,
    filled: Option<blake3::Hash>,
    pub request_response: bool,
    pub active: bool,
}

pub(super) struct Step {
    pub epoch: u64,
    pub index: u8,
    pub gesture: String,
    pub frame: Option<u64>,
    after_frame: u64,
    pub more: bool,
    pub intent: Option<EditIntent>,
    draft_input: bool,
    window_switch: bool,
    operation: &'static str,
    prior: Vec<&'static str>,
    text: Option<blake3::Hash>,
    enter: bool,
    pub started: Instant,
    pub execution_ms: Option<u64>,
}

pub(crate) fn closes_tab(args: &Value) -> bool {
    args["action"] == "press"
        && matches!(
            args["key_sequence"]
                .as_str()
                .map(|s| s.to_ascii_lowercase().replace(' ', ""))
                .as_deref(),
            Some("ctrl+w" | "control+w" | "ctrl+f4" | "control+f4")
        )
}

// A page change after Ctrl+W is expected. It is never a reason to close
// the newly exposed page as well. A new request resets this bound.
pub(crate) fn close_limit(words: &str) -> u8 {
    // Whole utterances only. Never take a count from a quotation, a
    // negation, a range, a model proposal or the content of a page.
    static COUNT: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(concat!(
            r"(?ix)^(?:",
            r"(?:please\s+)?close\s+(?:the\s+)?(?:(?:next|last)\s+)?([2-8]|two|three|four|five|six|seven|eight)\s+tabs",
            r"|(?:请|麻烦)?(?:帮我)?(?:",
            r"(?:关掉|关闭)\s*(?:后面|最后|前面)?(?:的)?(?:那|这)?\s*([2-8二两三四五六七八])\s*个(?:标签页|页签|标签)",
            r"|把(?:后面|最后|前面)?(?:的)?(?:那|这)?\s*([2-8二两三四五六七八])\s*个(?:标签页|页签|标签)(?:全|都)?(?:关掉|关闭)",
            r"))[。.!！]?$"
        )).expect("fixed close-count grammar")
    });
    match COUNT
        .captures(words.trim())
        .and_then(|m| {
            m.iter()
                .skip(1)
                .flatten()
                .next()
                .map(|v| v.as_str().to_ascii_lowercase())
        })
        .as_deref()
    {
        Some("2" | "two" | "二" | "两") => 2,
        Some("3" | "three" | "三") => 3,
        Some("4" | "four" | "四") => 4,
        Some("5" | "five" | "五") => 5,
        Some("6" | "six" | "六") => 6,
        Some("7" | "seven" | "七") => 7,
        Some("8" | "eight" | "八") => 8,
        _ => 1,
    }
}

/// Only allowlisted action facts, never text, coordinates, titles or links.
pub(crate) fn operation(args: &Value) -> &'static str {
    match args["action"].as_str() {
        Some("click") if args["submit"] == true => "click + type + enter",
        Some("click") if args["text"].is_string() => "click + type",
        Some("type") if args["submit"] == true => "type + enter",
        Some("type") => "type",
        Some("click") => "click",
        Some("move") => "move",
        Some("drag") => "drag",
        Some("scroll") => "scroll",
        Some("look") => "look",
        Some("highlight") => "highlight",
        Some("observe") => "observe",
        Some("open_app") => "open_app",
        Some("open_url") => "open_url",
        Some("press") if closes_tab(args) => "ctrl+w",
        Some("press") if switches_window(args) => "alt+tab",
        Some("press") => match args["key_sequence"].as_str() {
            Some("enter" | "return") => "enter",
            Some("media_play_pause" | "mediaplaypause") => "media_play_pause",
            Some("ctrl+t") => "ctrl+t",
            Some("ctrl+shift+t") => "ctrl+shift+t",
            Some("ctrl+tab") => "ctrl+tab",
            Some("ctrl+shift+tab") => "ctrl+shift+tab",
            _ => "press",
        },
        _ => "input",
    }
}

pub(crate) fn signature(args: &Value) -> blake3::Hash {
    let mut shape = args.clone();
    if let Some(fields) = shape.as_object_mut() {
        fields.remove("frame");
        fields.remove("more");
        fields.remove("intent");
        fields.remove("hover_ms");
        fields.remove("wait_ms");
        fields.remove("wait_for");
        if fields.get("button").is_some_and(|b| b == "left") {
            fields.remove("button");
        }
        if fields.get("click_count").is_some_and(|n| n == 1) {
            fields.remove("click_count");
        }
        if fields.get("submit").is_some_and(|v| v == false) {
            fields.remove("submit");
        }
    }
    blake3::hash(shape.to_string().as_bytes())
}

/// The sequence guard and the Windows adapter must agree on every spelling
/// of a switch, including reverse navigation and the Option alias.
pub(crate) fn switches_window(args: &Value) -> bool {
    if args["action"] != "press" {
        return false;
    }
    let Some(sequence) = args["key_sequence"].as_str() else {
        return false;
    };
    let lower = sequence.to_ascii_lowercase();
    let keys: Vec<_> = lower.split('+').map(str::trim).collect();
    matches!(
        keys.as_slice(),
        ["alt" | "option", "tab"]
            | ["alt" | "option", "shift", "tab"]
            | ["shift", "alt" | "option", "tab"]
    )
}

impl Sequence {
    pub(crate) fn for_request(words: &str) -> Self {
        Self {
            allowed_closes: close_limit(words),
            ..Self::default()
        }
    }

    pub(crate) fn remaining(&self) -> u8 {
        LIMIT.saturating_sub(self.count)
    }

    // A relayed microphone request runs in the typed agent loop. Feed
    // its host receipts through the same transition as a socket request.
    pub(crate) fn record_desktop(&mut self, mut args: Value, data: &Value) -> bool {
        if data["elapsedMs"]
            .as_u64()
            .is_some_and(|ms| Duration::from_millis(ms) > STEP_BUDGET)
        {
            return false;
        }
        let Some(number) = data["frame"].as_u64() else {
            return false;
        };
        let outcome = match data["status"].as_str() {
            Some("inspection") => INSPECTED,
            Some("hover_withheld") => HOVER_WITHHELD,
            Some("window_switched") if data["evidence"]["effectVerified"] == true => SWITCHED,
            Some("tab_shortcut_delivered") => TAB_SENT,
            Some("submitted") => SUBMITTED,
            Some(NOT_FOUND) => NOT_FOUND,
            _ => "delivered",
        };
        let step = self.begin("computer_use", &mut args, &mut None);
        let result = if outcome == NOT_FOUND {
            Err(NOT_FOUND.into())
        } else {
            Ok(outcome.into())
        };
        let view = View {
            number,
            jpeg: String::new(),
            changed: data["screenChanged"] == true,
        };
        self.advance(&step, &result, &view)
    }

    pub fn stale_frame(&self, args: &Value) -> Option<u64> {
        self.minimum_frame
            .filter(|n| args["frame"].as_u64().is_some_and(|f| f < *n))
    }

    pub fn reset(&mut self) {
        *self = Self {
            epoch: self.epoch.wrapping_add(1),
            ..Self::default()
        };
    }

    pub fn accepts(&self, name: &str, args: &Value) -> bool {
        if name != "computer_use"
            || self.count >= LIMIT
            || !super::fast_control::valid_proposal(args)
        {
            return false;
        }
        let launch = matches!(args["action"].as_str(), Some("open_app" | "open_url"));
        if !launch
            && args["action"] != "observe"
            && !super::fast_control::absolute_look(args)
            && self
                .minimum_frame
                .is_some_and(|n| !args["frame"].as_u64().is_some_and(|f| f >= n))
        {
            return false;
        }
        if self.toggled_media
            && matches!(
                args["key_sequence"].as_str(),
                Some("media_play_pause" | "mediaplaypause")
            )
        {
            return false;
        }
        if self.switch_unconfirmed && switches_window(args) {
            return false;
        }
        if self.submitted && matches!(args["key_sequence"].as_str(), Some("enter" | "return")) {
            return false;
        }
        if self.filled.is_some_and(|old| {
            args["text"]
                .as_str()
                .is_some_and(|s| blake3::hash(s.as_bytes()) == old)
        }) {
            return false;
        }
        if closes_tab(args) && self.closes >= self.allowed_closes.max(1) {
            return false;
        }
        // Never replay submissions, typed text or a launch request.
        let shape = signature(args);
        if self.withheld == Some(shape) {
            return false;
        }
        if self.previous == Some(shape)
            && (launch
                || args.get("text").is_some()
                || args["submit"] == true
                || args["action"] == "type"
                || args["intent"] == "submit"
                || (!self.last_changed
                    && (self.repeats >= 3
                        || matches!(
                            args["key_sequence"].as_str(),
                            Some("ctrl+w" | "ctrl+t" | "alt+f4" | "enter" | "return")
                        ))))
        {
            return false;
        }
        true
    }

    pub(super) fn begin(
        &mut self,
        _name: &str,
        args: &mut Value,
        speech: &mut Option<(String, String)>,
    ) -> Step {
        if self.count == 0 && self.allowed_closes == 0 {
            self.allowed_closes = speech.as_ref().map_or(1, |(_, words)| close_limit(words));
        }
        let shape = signature(args);
        self.repeats = if !self.last_changed && self.previous == Some(shape) {
            self.repeats.saturating_add(1)
        } else {
            1
        };
        self.previous = Some(shape);
        self.count += 1;
        self.active = false;
        self.request_response = false;
        // Omission means inspect the outcome. A sentence is never split or
        // counted to decide how many actions the user authorized.
        let more = args
            .as_object_mut()
            .and_then(|a| a.remove("more"))
            .is_none_or(|v| v == true);
        // All steps keep the caller's immutable utterance identity. Provider
        // call IDs still distinguish individual effects in the action ledger.
        if matches!(
            args["key_sequence"].as_str(),
            Some("media_play_pause" | "mediaplaypause")
        ) {
            self.toggled_media = true;
        }
        Step {
            text: args["text"].as_str().map(|s| blake3::hash(s.as_bytes())),
            enter: args["submit"] == true
                || matches!(args["key_sequence"].as_str(), Some("enter" | "return")),
            epoch: self.epoch,
            index: self.count,
            gesture: args["action"].as_str().unwrap_or_default().into(),
            frame: args["frame"].as_u64(),
            after_frame: args["frame"].as_u64().max(self.minimum_frame).unwrap_or(0),
            more: more && self.count < LIMIT,
            intent: EditIntent::read(args),
            draft_input: draft_input(args),
            window_switch: switches_window(args),
            operation: operation(args),
            prior: self
                .completed
                .iter()
                .skip(self.completed.len().saturating_sub(4))
                .cloned()
                .collect(),
            started: Instant::now(),
            execution_ms: None,
        }
    }

    pub(super) fn advance(
        &mut self,
        step: &Step,
        outcome: &Result<String, String>,
        view: &View,
    ) -> bool {
        let stale = outcome.as_deref().err().is_some_and(|e| can_reobserve(e));
        let inspect = outcome.as_deref().ok() == Some(INSPECTED);
        // An unlabelled edit is not a completed task. Inspect its result
        // before accepting a stop, regardless of how the field was focused.
        let check_field = step.text.is_some() && step.intent.is_none();
        let missed = outcome.as_ref().is_err_and(|e| e == NO_EDITOR);
        if self.epoch != step.epoch
            || step.index != self.count
            || self.count >= LIMIT
            || step.started.elapsed() > STEP_BUDGET
            || !step.fresh(view)
            || (!stale && !missed && (outcome.is_err() || !(step.more || inspect || check_field)))
        {
            return false;
        }
        let switched = step.window_switch && outcome.as_deref().ok() == Some(SWITCHED);
        self.last_changed = (view.changed || switched) && !stale;
        if stale && outcome.as_deref().err().is_some_and(|e| e != NOT_FOUND) {
            // Nothing crossed the input boundary. A new proposal must still
            // reference new evidence, but it may choose the same gesture.
            self.previous = None;
            if step.gesture == "press" && step.operation == "media_play_pause" {
                self.toggled_media = false;
            }
        }
        if let Some(text) = step.text.filter(|_| outcome.is_ok()) {
            self.submitted = outcome.as_deref().ok() == Some(SUBMITTED) || step.enter;
            self.filled = Some(text);
        } else if step.enter && outcome.is_ok() && self.filled.is_some() {
            self.submitted = true;
        }
        if outcome.as_deref().ok() == Some(HOVER_WITHHELD) {
            self.withheld = self.previous;
            self.completed.push("move");
        } else if !stale && !missed && !inspect && outcome.as_deref().ok() != Some(HIGHLIGHTED) {
            if step.window_switch {
                self.switch_unconfirmed = !switched;
            }
            if step.operation == "ctrl+w" {
                self.closes = if outcome.as_deref().ok() == Some(TAB_SENT) && view.changed {
                    self.closes.saturating_add(1)
                } else {
                    self.allowed_closes
                };
            }
            self.completed.push(step.operation);
        }
        self.rejected = if stale || missed {
            self.rejected.saturating_add(1)
        } else {
            0
        };
        self.stalled = if self.last_changed || inspect || stale {
            0
        } else {
            self.stalled.saturating_add(1)
        };
        if self.rejected >= 3 || self.stalled >= 3 || self.repeats >= 4 {
            return false;
        }
        self.minimum_frame = Some(view.number);
        self.active = true;
        self.request_response = true;
        true
    }
}

impl Step {
    /// Store only fixed host vocabulary and numeric timing in the existing
    /// bounded session history. No provider call IDs, labels or field values.
    pub fn diagnostic(
        &self,
        result: &Result<String, String>,
        view: Option<&View>,
        advance: bool,
    ) -> String {
        let status = receipt_status(
            result.as_deref().map_err(String::as_str),
            self.text.is_some(),
            self.enter,
            self.intent,
        );
        let fresh = view.filter(|v| self.fresh(v));
        let reason = match result.as_deref().map_err(String::as_str) {
            Err(code @ (TAB_STALE | TAB_INVALID | TAB_UNAVAILABLE | TAB_LOST)) => code,
            _ if self.needs_view(result) && fresh.is_none() => "readback_unavailable",
            _ if self.started.elapsed() > STEP_BUDGET => "step_timeout",
            _ if self.index >= LIMIT => "step_budget",
            _ => status,
        };
        let elapsed = self.started.elapsed().as_millis() as u64;
        json!({"step":self.index,"operation":self.operation,"status":status,"reason":reason,
            "frame":self.frame,"nextFrame":fresh.map(|v|v.number),"continue":advance,
            "elapsedMs":elapsed,"executionMs":self.execution_ms,
            "readbackMs":self.execution_ms.map(|t|elapsed.saturating_sub(t))})
        .to_string()
    }

    pub fn fresh(&self, view: &View) -> bool {
        view.number > self.after_frame
    }

    pub fn needs_view(&self, result: &Result<String, String>) -> bool {
        result.is_ok()
            || result
                .as_ref()
                .is_err_and(|e| can_reobserve(e) || e == NO_EDITOR)
    }
    pub fn receipt(
        &self,
        result: &Result<String, String>,
        view: Option<&View>,
        advance: bool,
        metadata: Option<Value>,
    ) -> String {
        let view = view.filter(|v| self.fresh(v));
        let status = receipt_status(
            result.as_deref().map_err(String::as_str),
            self.text.is_some(),
            self.enter,
            self.intent,
        );
        let draft_written = result.is_ok() && self.draft_input;
        let next = if view.is_none()
            && self.needs_view(result)
            && result.as_deref() != Ok(HIGHLIGHTED)
        {
            "No fresh view is available. Stop. Do not claim success or repeat any part of this input."
        } else if !advance {
            "Stop. Never repeat this input. Wait for a new user request."
        } else if status == "hover_withheld" {
            "Only the pointer moved. The click was withheld. Do not replay it. Inspect the new view and wait if the user is in control."
        } else if status == "submitted" {
            "Enter was delivered once. Check the resulting view. Do not repeat the input."
        } else if status == "focus_not_confirmed" {
            "Focus was not confirmed. No text or Enter was sent. Inspect the new image. Correct the aim or use a different visible route."
        } else if status == "field_filled" {
            "Text input was delivered without Enter. Inspect the field and compare it with the goal. Do not retype. If the caller requested a search and the visible query is correct, finish it once. Leave drafts unsent. Stop silently when complete."
        } else if status == "stale_no_input" {
            "No input was sent. Re-evaluate the new frame and use a different point or keyboard shortcut."
        } else if status == NOT_FOUND {
            "No input sent. Check the taskbar, desktop or Start search using the new image. Do not retry the same app name."
        } else if status == "inspection" {
            "Use the numbered view and coordinates relative to that view only."
        } else if self.operation == "ctrl+w" {
            "Check the tab strip and new page. Never repeat a close to test whether it worked. Handle any save prompt with the user. Continue only with remaining requested work."
        } else if self.window_switch {
            if status == "window_switched" {
                "Inspect the new foreground and its contents. Check the intended document or conversation before input. Return with alt+tab only if the task calls for it."
            } else {
                "The foreground switch is unverified. Do not toggle again. Inspect the desktop or taskbar to locate the intended window."
            }
        } else if view.is_some_and(|v| !v.changed) {
            "The input was sent, but the view looks similar. Check focus or a different visual strategy. Do not repeat a toggle, close, submission or typed text."
        } else {
            "Check the latest image. Continue only with remaining user-requested actions. Stop immediately if complete."
        };
        let tab_reason =
            result.as_deref().err().map(String::as_str).filter(|code| {
                matches!(*code, TAB_STALE | TAB_UNAVAILABLE | TAB_INVALID | TAB_LOST)
            });
        let mut result = json!({"step":self.index,"action":self.gesture,"frame":self.frame,"intent":self.intent,
            "previousInputs":self.prior,"operation":self.operation,
            "draftInput":draft_written,
            "status":status,"elapsedMs":self.started.elapsed().as_millis() as u64,
            "executionMs":self.execution_ms,
            "readbackMs":self.execution_ms.map(|t|(self.started.elapsed().as_millis() as u64).saturating_sub(t)),
            "nextFrame":view.map(|v|v.number),"screenChanged":view.map(|v|v.changed),
            "stepsRemaining":if advance {LIMIT-self.index}else{0},"next":next});
        result["evidence"] = evidence(status, view.is_some(), self.gesture == "click");
        if let Some(reason) = tab_reason {
            result["reason"] = json!(reason);
        }
        result["decision"] = json!(if !advance {
            "stop"
        } else if matches!(status, "stale_no_input" | NOT_FOUND | NO_EDITOR) {
            "replan"
        } else {
            "inspect_next_frame"
        });
        tracing::debug!(
            step = self.index,
            operation = self.operation,
            status,
            frame = self.frame,
            next_frame = view.map(|v| v.number),
            elapsed_ms = self.started.elapsed().as_millis() as u64,
            advance,
            reason = tab_reason.unwrap_or(status),
            "Fast control receipt"
        );
        if let Some(info) = metadata.filter(|m| {
            m["frame"]
                .as_u64()
                .is_some_and(|n| view.is_some_and(|v| v.number == n))
        }) {
            result["observation"] = info;
        }
        result.to_string()
    }
}

pub(super) fn supports_steps(protocol: NativeLiveProtocol) -> bool {
    matches!(
        protocol,
        NativeLiveProtocol::OpenAiRealtime
            | NativeLiveProtocol::GeminiLive
            | NativeLiveProtocol::QwenRealtime
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fast_tab_sequence_requires_fresh_views_and_exhausts_the_request_budget() {
        for protocol in [
            NativeLiveProtocol::GeminiLive,
            NativeLiveProtocol::OpenAiRealtime,
            NativeLiveProtocol::QwenRealtime,
        ] {
            assert!(supports_steps(protocol));
        }
        let mut sequence = Sequence::default();
        for n in 1..=LIMIT {
            let mut args = json!({"frame":n,"action":"click","x":40,"y":100+n,"more":true});
            assert!(sequence.accepts("computer_use", &args));
            let step = sequence.begin("computer_use", &mut args, &mut None);
            assert!(args.get("more").is_none());
            let view = View {
                number: u64::from(n) + 1,
                jpeg: String::new(),
                changed: true,
            };
            assert_eq!(
                sequence.advance(&step, &Ok("sent".into()), &view),
                n < LIMIT
            );
            assert!(!sequence.accepts("computer_use", &args));
        }
        assert!(!sequence.accepts(
            "computer_use",
            &json!({"frame":25,"action":"click","x":50,"y":60})
        ));
        sequence.reset();
        let mut args = json!({"frame":50,"action":"click","x":10,"y":55,"hover_ms":600});
        let step = sequence.begin("computer_use", &mut args, &mut None);
        let view = View {
            number: 51,
            jpeg: String::new(),
            changed: true,
        };
        assert!(sequence.advance(&step, &Ok(HOVER_WITHHELD.into()), &view));
        args["frame"] = json!(51);
        assert!(!sequence.accepts("computer_use", &args));
        assert!(sequence.accepts("computer_use", &json!({"action":"look","view":"active"})));
    }

    #[test]
    fn only_explicit_host_facts_verify_effects_and_stale_inputs_can_replan() {
        for changed in [false, true] {
            let mut seq = Sequence::default();
            let mut input = json!({"action":"click","frame":9,"x":100,"y":400});
            let step = seq.begin("computer_use", &mut input, &mut None);
            let view = View {
                number: 10,
                jpeg: String::new(),
                changed,
            };
            let sent = Ok("sent".into());
            let report: Value = serde_json::from_str(&step.receipt(
                &sent,
                Some(&view),
                true,
                Some(json!({"frame":9})),
            ))
            .unwrap();
            assert!(report.get("observation").is_none());
            assert_eq!(report["evidence"]["effectVerified"], false);
            assert_eq!(report["evidence"]["effectObserved"], true);
            let lost: Value =
                serde_json::from_str(&step.receipt(&sent, None, false, None)).unwrap();
            assert_eq!(lost["evidence"]["delivery"], "delivered");
            assert_eq!(lost["evidence"]["uncertain"], true);
            assert_eq!(lost["evidence"]["retry"], "observe_only");
        }
        let mut seq = Sequence::default();
        assert!(perform(
            &mut seq,
            1,
            "media_play_pause",
            Err(STALE_VIEW.into()),
            false
        ));
        let chord = |n| json!({"action":"press","frame":n,"key_sequence":"media_play_pause"});
        assert!(!seq.accepts("computer_use", &chord(1)));
        assert!(seq.accepts("computer_use", &chord(2)));
        assert!(perform(
            &mut seq,
            2,
            "media_play_pause",
            Ok("ok".into()),
            false
        ));
        assert!(!seq.accepts("computer_use", &chord(3)));
        seq.reset();
        assert!(perform(&mut seq, 3, "alt+tab", Ok(SWITCHED.into()), false));
        assert!(seq.accepts(
            "computer_use",
            &json!({"action":"press","frame":4,"key_sequence":"alt+tab"})
        ));
    }
    fn perform(
        seq: &mut Sequence,
        n: u64,
        key: &str,
        out: Result<String, String>,
        changed: bool,
    ) -> bool {
        let mut args = json!({"frame":n,"action":"press","key_sequence":key});
        let step = seq.begin(
            "computer_use",
            &mut args,
            &mut Some(("id".into(), "去看天气".into())),
        );
        seq.advance(
            &step,
            &out,
            &View {
                number: n + 1,
                jpeg: String::new(),
                changed,
            },
        )
    }
    #[test]
    fn stale_receipts_and_unframed_look_cannot_advance_on_old_pixels() {
        let mut seq = Sequence::default();
        let mut action = json!({"action":"click","x":100,"y":200,"frame":42});
        let step = seq.begin("computer_use", &mut action, &mut None);
        let stale = Err(STALE_VIEW.into());
        let mut view = View {
            number: 42,
            changed: true,
            jpeg: String::new(),
        };
        assert!(!seq.advance(&step, &stale, &view));
        view.number = 43;
        assert!(seq.advance(&step, &stale, &view));
        let mut look = json!({"action":"look","view":"active"});
        let step = seq.begin("computer_use", &mut look, &mut None);
        assert!(!seq.advance(&step, &Ok(INSPECTED.into()), &view));
        view.number = 44;
        assert!(seq.advance(&step, &Ok(INSPECTED.into()), &view));
    }

    #[test]
    fn missed_focus_allows_a_corrected_point_only_on_new_evidence() {
        let mut seq = Sequence::default();
        let click =
            |y, n| json!({"action":"click","x":500,"y":y,"frame":n,"text":"example","more":false});
        let step = seq.begin("computer_use", &mut click(380, 1), &mut None);
        let miss = Err(NO_EDITOR.into());
        assert!(step.needs_view(&miss));
        let mut view = View {
            number: 1,
            changed: false,
            jpeg: String::new(),
        };
        assert!(!seq.advance(&step, &miss, &view));
        view.number = 2;
        assert!(seq.advance(&step, &miss, &view));
        assert!(seq.completed.is_empty());
        assert!(!seq.accepts("computer_use", &click(380, 2)));
        assert!(!seq.accepts("computer_use", &click(490, 1)));
        assert!(seq.accepts("computer_use", &click(490, 2)));
        assert!(step
            .receipt(&miss, Some(&view), true, None)
            .contains("focus_not_confirmed"));
    }

    #[test]
    fn sensitive_phrases_and_compound_draft_receipts_cover_both_languages() {
        for words in [
            "帮我发出去",
            "发吧",
            "回过去",
            "click send",
            "click pay",
            "click transfer!",
            "确认付款",
        ] {
            assert!(
                sensitive_action(words, &json!({"action":"click"})),
                "{words}"
            );
        }
        assert!(!sensitive_action(
            "show sender name",
            &json!({"action":"click"})
        ));
        let mut seq = Sequence::default();
        let mut args =
            json!({"action":"click","frame":2,"x":30,"y":400,"text":"收到","intent":"draft"});
        let step = seq.begin("computer_use", &mut args, &mut None);
        let receipt: Value =
            serde_json::from_str(&step.receipt(&Ok("ok".into()), None, false, None)).unwrap();
        assert_eq!(receipt["draftInput"], true);
        assert!(!receipt.to_string().contains("收到"));
        let failed: Value =
            serde_json::from_str(&step.receipt(&Err("failed".into()), None, false, None)).unwrap();
        assert_eq!(failed["draftInput"], false);
    }

    #[test]
    fn changed_receipts_allow_deliberate_repeats_and_keep_one_utterance() {
        for chord in ["ctrl+t", "enter", "alt+tab"] {
            for changed in [true, false] {
                let mut seq = Sequence::default();
                let outcome = if chord == "alt+tab" && changed {
                    SWITCHED
                } else {
                    "sent"
                };
                assert!(perform(&mut seq, 1, chord, Ok(outcome.into()), changed));
                assert!(!seq.accepts(
                    "computer_use",
                    &json!({"frame":1,"action":"press","key_sequence":chord})
                ));
                assert_eq!(
                    seq.accepts(
                        "computer_use",
                        &json!({"frame":2,"action":"press","key_sequence":chord})
                    ),
                    changed
                );
                let mut utterance = Some(("same".to_owned(), "继续".to_owned()));
                let mut app = json!({"action":"open_app","app":"Editor"});
                assert!(seq.accepts("computer_use", &app));
                let _step = seq.begin("computer_use", &mut app, &mut utterance);
                assert_eq!(utterance.unwrap().0, "same");
            }
        }
    }

    #[test]
    fn edit_continuation_checks_an_unsubmitted_field_and_never_double_types_or_enters() {
        let mut sequence = Sequence::default();
        let input =
            json!({"action":"click","frame":767,"x":500,"y":380,"text":"Nexa Test","more":false});
        let mut user = Some(("speech".into(), "帮我搜一下 Nexa Test".into()));
        let mut click = input.clone();
        let step = sequence.begin("computer_use", &mut click, &mut user);
        let view = View {
            number: 768,
            changed: true,
            jpeg: String::new(),
        };
        assert!(sequence.advance(&step, &Ok("input delivered".into()), &view));
        assert!(!sequence.accepts(
            "computer_use",
            &json!({"action":"type","frame":768,"text":"Nexa Test"})
        ));
        let enter = json!({"action":"press","frame":768,"key_sequence":"enter"});
        assert!(sequence.accepts("computer_use", &enter));
        assert!(perform(&mut sequence, 768, "enter", Ok("ok".into()), true));
        assert!(!sequence.accepts(
            "computer_use",
            &json!({"action":"press","frame":769,"key_sequence":"enter"})
        ));
        sequence.reset();
        let mut sent = input.clone();
        sent["more"] = json!(true);
        let step = sequence.begin("computer_use", &mut sent, &mut user);
        assert!(sequence.advance(&step, &Ok(SUBMITTED.into()), &view));
        assert!(!sequence.accepts("computer_use", &enter));
        sequence.reset();
        let mut draft = input;
        draft["intent"] = json!("draft");
        let step = sequence.begin(
            "computer_use",
            &mut draft,
            &mut Some(("new".into(), "只输入 Nexa Test，不要搜".into())),
        );
        assert!(!sequence.advance(&step, &Ok("input delivered".into()), &view));
    }

    #[test]
    fn a_changed_page_does_not_authorize_closing_the_next_tab() {
        for (words, limit) in [
            ("关掉刚才新建的那个标签页。", 1),
            ("关闭两个标签页", 2),
            ("close 3 tabs", 3),
            ("请帮我关闭这两个页签", 2),
            ("把后面那四个页签全关掉", 4),
            ("Please close the last three tabs.", 3),
            ("不要关闭三个标签页", 1),
            ("don't close 3 tabs", 1),
            ("close 30 tabs", 1),
        ] {
            let mut seq = Sequence::default();
            for n in 0..=limit {
                let mut args = json!({"action":"press","key_sequence":"ctrl+w","frame":206+n});
                assert_eq!(seq.accepts("computer_use", &args), n < limit);
                if n == limit {
                    break;
                }
                let step = seq.begin(
                    "computer_use",
                    &mut args,
                    &mut Some(("caller".into(), words.into())),
                );
                let view = View {
                    number: 207 + n,
                    changed: true,
                    jpeg: String::new(),
                };
                assert!(seq.advance(&step, &Ok(TAB_SENT.into()), &view));
            }
        }
    }

    #[test]
    fn browser_progress_requires_ordered_evidence_and_never_replays_an_uncertain_close() {
        let mut seq = Sequence::default();
        assert!(perform(&mut seq, 5, "ctrl+t", Err(STALE_VIEW.into()), true));
        assert!(seq.completed.is_empty());
        assert!(perform(&mut seq, 6, "ctrl+t", Ok("ok".into()), true));
        assert!(perform(
            &mut seq,
            7,
            "ctrl+shift+tab",
            Ok("ok".into()),
            true
        ));
        assert_eq!(seq.completed, ["ctrl+t", "ctrl+shift+tab"]);
        seq.reset();
        assert!(perform(
            &mut seq,
            8,
            "ctrl+w",
            Ok("delivered".into()),
            false
        ));
        let mut look = json!({"action":"look","view":"active"});
        let inspect = seq.begin("computer_use", &mut look, &mut None);
        assert!(seq.advance(
            &inspect,
            &Ok(INSPECTED.into()),
            &View {
                number: 10,
                jpeg: String::new(),
                changed: true
            }
        ));
        for key in ["ctrl+w", "ctrl+f4"] {
            assert!(!seq.accepts(
                "computer_use",
                &json!({"action":"press","frame":10,"key_sequence":key})
            ));
        }
        assert_eq!(
            seq.stale_frame(&json!({"action":"press","frame":8,"key_sequence":"ctrl+r"})),
            Some(10)
        );
    }

    #[test]
    fn window_switch_requires_new_evidence_and_allows_a_verified_return() {
        let mut seq = Sequence::default();
        let switch = |n| json!({"frame":n,"action":"press","key_sequence":"alt+tab"});
        let mut args = switch(10);
        let step = seq.begin("computer_use", &mut args, &mut None);
        let view = View {
            number: 11,
            jpeg: String::new(),
            changed: false,
        };
        let delivered = Ok("sent".into());
        assert!(seq.advance(&step, &delivered, &view));
        assert!(step
            .receipt(&delivered, Some(&view), true, None)
            .contains("Do not toggle"));
        let mut look = json!({"action":"look","view":"desktop"});
        assert!(seq.accepts("computer_use", &look));
        let inspect = seq.begin("computer_use", &mut look, &mut None);
        let overview = View {
            number: 12,
            changed: true,
            ..view
        };
        assert!(seq.advance(&inspect, &Ok(INSPECTED.into()), &overview));
        assert!(!seq.accepts("computer_use", &switch(12)));
        seq.reset();
        assert!(perform(&mut seq, 20, "alt+tab", delivered.clone(), true));
        assert!(
            !seq.accepts("computer_use", &switch(21)),
            "animation cannot verify a switch"
        );
        seq.reset();
        assert!(perform(&mut seq, 20, "alt+tab", Ok(SWITCHED.into()), true));
        assert!(!seq.accepts("computer_use", &switch(20)));
        assert!(seq.accepts("computer_use", &switch(21)));
        assert!(perform(&mut seq, 21, "alt+tab", delivered, true));
        assert!(!seq.accepts(
            "computer_use",
            &json!({"action":"type","frame":21,"text":"wrong window"})
        ));
        assert!(seq.accepts(
            "computer_use",
            &json!({"action":"type","frame":22,"text":"returned"})
        ));
    }
    #[test]
    fn progress_not_clause_count_controls_continuation() {
        let mut seq = Sequence::default();
        for i in 1..=6 {
            assert!(perform(
                &mut seq,
                i,
                if i % 2 == 1 { "ctrl+l" } else { "tab" },
                Ok("ok".into()),
                i % 3 == 0
            ));
        }
        for i in 7..=9 {
            assert_eq!(perform(&mut seq, i, "tab", Ok("ok".into()), false), i < 9);
        }
    }
    #[test]
    fn stale_before_dispatch_recovers_after_progress_but_uncertain_input_never_repeats() {
        let mut seq = Sequence::default();
        for i in 1..=6 {
            let result = if i % 3 == 0 {
                Ok("done".into())
            } else {
                Err(STALE_VIEW.into())
            };
            assert!(perform(
                &mut seq,
                i,
                if i % 3 == 0 { "ctrl+l" } else { "tab" },
                result,
                true
            ));
        }
        assert!(!perform(
            &mut seq,
            7,
            "ctrl+w",
            Err("uncertain".into()),
            true
        ));
        seq.reset();
        for i in 1..=3 {
            assert_eq!(
                perform(&mut seq, i, "tab", Err(STALE_VIEW.into()), false),
                i < 3
            );
        }
    }
    #[test]
    fn stale_frames_cancellation_and_toggle_replay_are_rejected() {
        let mut seq = Sequence::default();
        let mut args = json!({"action":"press","key_sequence":"media_play_pause","frame":15});
        let step = seq.begin("computer_use", &mut args, &mut None);
        let view = View {
            number: 16,
            jpeg: String::new(),
            changed: true,
        };
        assert!(seq.advance(&step, &Ok("ok".into()), &view));
        assert!(!seq.accepts("computer_use", &args));
        args["frame"] = json!(16);
        assert!(!seq.accepts("computer_use", &args));
        args["key_sequence"] = json!("ctrl+l");
        assert!(seq.accepts("computer_use", &args));
        seq.reset();
        assert!(!seq.advance(&step, &Ok("ok".into()), &view));
    }
}
