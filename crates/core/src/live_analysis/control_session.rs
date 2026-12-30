//! Nexa Mode owns one short, revocable sequence per user request. A provider
//! proposes one step at a time. Only a fresh host receipt can open the next.
use super::NativeLiveProtocol;
use serde_json::{json, Value};
use std::time::{Duration, Instant};

// Reads, focus changes and corrections also consume a turn. Leave room
// for a multi-window task without increasing the destructive-action cap.
pub const LIMIT: u8 = 96;
const MAX_CLOSES: u8 = 24;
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
pub const DESKTOP_BLOCKED: &str = "desktop_input_withheld";

/// Only a host receipt from before the first input may attest to a
/// permission refusal. Never infer this from an app or provider message.
pub(crate) fn withheld_input_code(meta: &Value) -> Option<&str> {
    let data = &meta["data"];
    (meta["sideEffect"] == "not_started"
        && data["status"] == "input_withheld"
        && data["evidence"]["delivery"] == "not_sent"
        && data["evidence"]["uncertain"] == false
        && data["inputFailure"] == meta["code"])
        .then_some(meta["code"].as_str()?)
}

pub fn desktop_refusal(meta: &Value) -> bool {
    matches!(
        withheld_input_code(meta),
        Some(
            "desktop_target_elevated"
                | "desktop_integrity_unavailable"
                | "desktop_target_protected"
        )
    )
}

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
pub const BUTTON_SUBMITTED: &str =
    "A submission button was activated. Verify its effect. Never press it again.";
/// Untrusted UI labels can add a restriction but can never authorize input.
pub fn submission_label(label: &str) -> bool {
    let key: String = label
        .chars()
        .take(96)
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect();
    matches!(
        key.as_str(),
        "send"
            | "sendmessage"
            | "submit"
            | "post"
            | "pay"
            | "paynow"
            | "purchase"
            | "confirmpurchase"
            | "placeorder"
            | "buy"
            | "publish"
            | "sendnow"
            | "发送"
            | "发送消息"
            | "發送"
            | "送出"
            | "提交"
            | "支付"
            | "付款"
            | "确认付款"
            | "发布"
            | "下单"
            | "立即付款"
            | "立即支付"
            | "確認付款"
            | "送信"
            | "支払う"
            | "보내기"
            | "senden"
            | "pagar"
            | "enviar"
            | "envoyer"
            | "отправить"
    )
}
/// Recognized button names can only narrow a proposal. A bare plus or
/// unrecognized icon is never interpreted as evidence of a close.
pub fn close_label(label: &str) -> bool {
    let key = label.trim().to_lowercase();
    matches!(
        key.as_str(),
        "close"
            | "close tab"
            | "close window"
            | "close this tab"
            | "关闭"
            | "关掉"
            | "关闭标签页"
            | "关闭窗口"
            | "关闭此标签页"
            | "關閉"
            | "閉じる"
            | "×"
            | "✕"
            | "✖"
            | "❌"
            | "schließen"
            | "cerrar"
            | "fermer"
    ) || ["close tab ", "close window ", "关闭标签页 ", "关闭窗口 "]
        .iter()
        .any(|start| key.starts_with(start))
}

pub const SUBMITTED: &str =
    "Text verified and Enter delivered once. Inspect the resulting view. Do not submit again.";
pub const NO_EDITOR: &str = "focus_not_confirmed";
const SEARCH_FOCUS_ONLY: &str = "search_focus_only";
pub const SWITCHED: &str = "Alt+Tab changed the foreground. Verify the intended app and content in the new view before further input.";
pub const TAB_SENT: &str = "Tab shortcut delivered. Check the active tab and visible contents before continuing. Do not replay a close to test it.";

/// A host can attest to delivery and individual postconditions. A pixel
/// difference never attests to the user's goal, or even to a tab change.
/// Only a matched readback can attest to an effect. Browser adapters
/// bind their readback to the tab, desktop input also needs receiver and
/// input-generation evidence. Switching deliberately changes receivers.
pub(crate) fn matched_view(status: &str, frame: u64, meta: &Value) -> bool {
    if meta["frame"].as_u64() != Some(frame) {
        return false;
    }
    if meta["backend"] == "browser" {
        return meta["sameReceiver"] == true;
    }
    if status == REUSED || status == "window_switched" {
        return meta["inputEpochMatched"] != false && meta["foregroundVerified"] == true;
    }
    meta["sameReceiver"] == true
        && meta["inputEpochMatched"] == true
        && meta["baselineFrame"].as_u64().is_some_and(|n| n < frame)
}

pub(crate) fn evidence(status: &str, fresh: bool, click: bool) -> Value {
    let delivery = match status {
        "inspection" | "guide_shown" | NOT_FOUND | "stale_no_input" | TAB_LOST
        | DESKTOP_BLOCKED => "not_sent",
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

/// Classify a post-action view without claiming that the user's task
/// succeeded. Only the host can correlate a newly visible menu or owner
/// with a dispatched click. A different window or changed pixels alone
/// never release an uncertain delivery.
pub(crate) fn readback_evidence(
    status: &str,
    source: Option<u64>,
    view: &View,
    meta: &Value,
    click: bool,
) -> Value {
    let matched = matched_view(status, view.number, meta)
        && meta["startKeySent"] != true
        && !(click
            && status == "input_delivered"
            && (meta["foregroundChanged"] == true
                || (!meta["shellClickSource"].is_null() && meta["foregroundChanged"] != false)));
    let correlated = status == "input_delivered"
        && meta["backend"] == "desktop_gdi"
        && meta["sameView"] == true
        && meta["frame"].as_u64() == Some(view.number)
        && source.is_some_and(|n| n > 0 && n < view.number && meta["baselineFrame"] == n)
        && meta["inputEpochMatched"] == true;
    let transition = click
        && correlated
        && meta["clickTransitionVerified"] == true
        && matches!(
            meta["clickTransition"].as_str(),
            Some("menu" | "menu_closed" | "popup" | "popup_closed" | "foreground")
        );
    let start = correlated
        && meta["startTransitionVerified"] == true
        && matches!(meta["startSurface"].as_str(), Some("start" | "search"));
    let app = click
        && correlated
        && meta["activationPath"] == "visible_icon"
        && meta["appForegroundVerified"] == true
        && meta["foregroundChanged"] == true;
    // Both transports consume the same host-derived transition. A label
    // read from the screen, a cursor marker or a changed hash cannot
    // establish either end of a handoff between shell processes.
    let shell = correlated
        && match (
            click,
            meta["shellClickSource"].as_str(),
            meta["shellTransition"].as_str(),
        ) {
            (
                true,
                Some("taskbar"),
                Some("taskbar" | "tray" | "shell_panel" | "start" | "search"),
            )
            | (true, Some("tray" | "shell_panel"), Some("taskbar")) => view.changed,
            (false, None, Some("taskbar" | "shell_panel")) => true,
            _ => false,
        };
    let shell_navigation =
        correlated && !click && (meta["startDismissed"] == true || meta["taskbarFocused"] == true);
    let mut proof = evidence(
        status,
        matched || transition || start || app || shell_navigation || shell,
        click,
    );
    if !matches!(proof["delivery"].as_str(), Some("delivered" | "partial")) {
        return proof;
    }
    let check = if app {
        "visible_app_foreground"
    } else if start {
        "start_visible"
    } else if shell_navigation {
        if meta["startDismissed"] == true {
            "start_dismissed"
        } else {
            "taskbar_focused"
        }
    } else if shell {
        "shell_transition"
    } else if transition {
        meta["clickTransition"].as_str().unwrap_or("transition")
    } else if !matched {
        "unconfirmed_receiver"
    } else if proof["effectVerified"] == true {
        "verified_foreground"
    } else if meta["menuChanged"] == true {
        "menu_changed"
    } else if meta["selectionChanged"] == true {
        "selection_changed"
    } else if meta["focusChanged"] == true {
        "focus_changed"
    } else if meta["targetRegionChanged"] == true {
        "target_changed"
    } else if !view.changed && meta["sameView"] == true {
        "no_visible_change"
    } else {
        "inspect_view"
    };
    proof["viewCheck"] = json!(check);
    proof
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
        Ok(SUBMITTED | BUTTON_SUBMITTED) => "submitted",
        Ok(SWITCHED) => "window_switched",
        Ok(TAB_SENT) => "tab_shortcut_delivered",
        Ok(OPENED) => OPENED,
        Ok(REUSED) => REUSED,
        Ok(NOT_FOUND) | Err(NOT_FOUND) => NOT_FOUND,
        Ok(_) if enter || intent == Some(EditIntent::Submit) => "submitted",
        Ok(_) if has_text && intent.is_none() => "field_filled",
        Ok(_) => "input_delivered",
        Err(NO_EDITOR) => NO_EDITOR,
        Err(TAB_LOST) => TAB_LOST,
        Err(DESKTOP_BLOCKED) => DESKTOP_BLOCKED,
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
        || args["intent"] == "local_save"
        || args["intent"] == "close"
        || args["button"] == "middle"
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
    sensitive_words(words) || (args["action"] == "click" && asks_for_new_tab_after_close(words))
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

/// A user's restriction survives ordinary edits and an excursion to another
/// application. An action's intent, visible page text and tool receipts may
/// never remove it.
pub fn draft_only(words: &str) -> bool {
    static RESTRICTION: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(concat!(
            r"(?ix)(?:",
            r"(?:不(?:要|用|许|准|需要|能)?|别|勿|禁止|无需|暂缓|先停下)(?:\s*(?:再|先|直接|自动|替我|帮我|给[我他她]|真的|现在|立即|马上|按|点(?:击)?)){0,3}\s*",
            r"(?:发送|發送|提交|发布|发出|发给|发过去|发消息|发了|发吧|发(?:$|[，。！,.!?？\s]))",
            r"|(?:只(?:要|需|是|用)?|仅(?:需|仅)?|先)(?:帮我|替我)?(?:起草|拟稿|拟一[份封条]|写(?:个|一份|一封)?草稿|保存草稿|存草稿)",
            r"|(?:保留|留在|存为|留作|保存为)(?:在)?草稿|等我(?:确认|同意|看过)再发|我自己发",
            r"|\b(?:(?:do\s+not|don['’]?t|never|without|no|avoid)\s+(?:actually\s+|automatically\s+|click(?:ing)?\s+)?(?:send(?:ing)?|submit(?:ting)?|publish(?:ing)?|post(?:ing)?)",
            r"|(?:just|only)\s+(?:write\s+(?:a\s+)?)?draft|draft\s+only|(?:leave|keep)\s+(?:(?:it|this)\s+)?(?:as\s+a\s+draft|unsent))\b)"
        )).expect("fixed draft restriction grammar")
    });
    RESTRICTION.is_match(words)
}

/// A full, standalone user command is needed to release an unsent draft.
/// Do not interpret a quoted sentence, a question or a correction as consent.
pub(crate) fn explicit_send(words: &str) -> bool {
    static SEND: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(concat!(
            r"(?ix)^(?:",
            r"(?:好(?:的|了)?[，,]?\s*)?(?:现在|可以|确认)?(?:请|麻烦)?(?:你)?(?:帮我)?(?:把(?:这条|这封|刚才的)?(?:草稿|消息|邮件))?(?:发送|发出去|发出|发过去|发吧)(?:吧|了|出去|给他|给她)?",
            r"|(?:please\s+)?send(?:\s+(?:it|this|the\s+(?:draft|message|email)))?(?:\s+now)?(?:\s+please)?",
            r")[。.!！]?$"
        )).expect("fixed send grammar")
    });
    SEND.is_match(words.trim())
}

fn lookup_request_text(words: &str) -> &str {
    words
        .split("\n\nComputer Use preferences from the user\n")
        .next()
        .unwrap_or(words)
}

pub(crate) fn lookup_requested(words: &str) -> bool {
    let words = lookup_request_text(words).to_lowercase();
    [
        "搜",
        "查找",
        "查一下",
        "查下",
        "查查",
        "查价",
        "查价格",
        "比价",
        "价格",
        "多少钱",
        "报价",
        "search ",
        "look up ",
        "find ",
        "price",
        "cost of ",
    ]
    .iter()
    .any(|s| words.contains(s))
}

fn lookup_and_return(words: &str) -> bool {
    let words = lookup_request_text(words);
    let lower = words.to_lowercase();
    lookup_requested(words)
        && (draft_only(words)
            || [
                "回到",
                "回去",
                "回来",
                "返回",
                "切回",
                "再补",
                "填回",
                "草稿",
                "return to",
                "back to",
                "come back",
                "draft",
            ]
            .iter()
            .any(|s| lower.contains(s)))
}

// A model-supplied "more" flag or an application name alone is not evidence
// that the user requested work beyond a browser query. Keep only a digest
// for an explicit address, with case-sensitive path and query preserved.
#[derive(Clone, Copy)]
enum BrowserFollowup {
    Search,
    Address(blake3::Hash),
}

impl BrowserFollowup {
    fn requested(words: &str, screen_goal: bool) -> Option<Self> {
        let request = lookup_request_text(words);
        if sensitive_words(request) || submission_label(request) {
            return None;
        }
        static QUERY: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
            regex::Regex::new(r#"(?i)(?:https?://|www\.)[^\s"'<>，。！？；、]+|搜|查找|查一下|查查|查询|查詢|检索|檢索|\b(?:search|find|look\s+up)\s+"#)
                .expect("browser navigation in user request")
        });
        // The remaining work can be a visible result, e.g. a quota to read
        // and outline. No specific navigation verb is required after it.
        // An explicit URL still binds the verified query to that exact URL.
        if screen_goal {
            let address = QUERY.find_iter(request).find(|m| {
                m.as_str().contains("://") || m.as_str().to_ascii_lowercase().starts_with("www.")
            });
            return Some(address.map_or(Self::Search, |m| {
                Self::Address(blake3::hash(
                    m.as_str().trim_end_matches(['.', ',', ';']).as_bytes(),
                ))
            }));
        }
        let query = QUERY.find(request)?;
        let rest = request[query.end()..].to_lowercase();
        if ![
            "然后",
            "然後",
            "接着",
            "接著",
            "再点",
            "再點",
            "再打开",
            "再打開",
            "点开",
            "點開",
            "点击",
            "點擊",
            "点一下",
            "點一下",
            "打开第",
            "打開第",
            "第一条",
            "第一條",
            "第一个结果",
            "第一個結果",
            "并打开",
            "並打開",
            "并查看",
            "並查看",
            "ctrl+f",
            "ctrl+tab",
            "then ",
            "and open ",
            "and click ",
            "and select ",
            "and inspect ",
            "and read ",
            "and check ",
            "first result",
        ]
        .iter()
        .any(|phrase| rest.contains(phrase))
        {
            return None;
        }
        let token = query.as_str().trim_end_matches(['.', ',', ';']);
        if token.contains("://") || token.to_ascii_lowercase().starts_with("www.") {
            Some(Self::Address(blake3::hash(token.as_bytes())))
        } else {
            Some(Self::Search)
        }
    }

    fn matches(self, text: &str) -> bool {
        match self {
            Self::Search => true,
            Self::Address(digest) => digest == blake3::hash(text.as_bytes()),
        }
    }
}

/// Only the desktop adapter can verify that this shape targeted the
/// focused browser search field and that its exact query was present.
pub(crate) fn combined_query(args: &Value) -> bool {
    args["submit"] == true
        && args["intent"].is_null()
        && matches!(args["action"].as_str(), Some("type" | "click"))
        && args["text"]
            .as_str()
            .is_some_and(|text| !text.trim().is_empty() && !text.chars().any(char::is_control))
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
    // Typed and voice requests share begin(). Neither a missing transcript
    // nor a later copy of the original speech may replace an existing scope.
    request_bound: bool,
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
    named_app_reached: bool,
    completed: Vec<&'static str>,
    closes: u8,
    allowed_closes: u8,
    previous: Option<blake3::Hash>,
    withheld: Option<blake3::Hash>,
    submitted: bool,
    local_writes: Vec<blake3::Hash>,
    // Only host-confirmed focus changes open a new field. Never use a
    // model-supplied ID or a change of coordinates as that proof.
    filled: Vec<(blake3::Hash, Option<blake3::Hash>)>,
    field: Option<blake3::Hash>,
    closing: bool,
    // A new tab in an explicit close-then-create task is a *different*
    // operation. Allow at most one following navigation click, subject to
    // independent button checks and approval, never another close.
    create_requested: bool,
    closed_at: Option<(u64, u64)>,
    sending: bool,
    draft_only: bool,
    return_after_lookup: bool,
    browser_followup: Option<BrowserFollowup>,
    screen_goal: bool,
    lookup_scope: crate::nexa_mode::LookupScope,
    lookup_query: Option<String>,
    site_reached: bool,
    searched_site: bool,
    searched_term: Option<blake3::Hash>,
    reply_only: bool,
    searched: bool,
    pending: Option<u8>,
    pub request_response: bool,
    pub active: bool,
}

pub(crate) struct Step {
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
    batch_effects: Vec<BatchEffect>,
    enter: bool,
    lookup: bool,
    site_query: bool,
    screen_goal: bool,
    reply_after_guide: bool,
    local_write: bool,
    closing: bool,
    clicked_at: Option<(u64, u64)>,
    pub started: Instant,
    pub execution_ms: Option<u64>,
}

/// Retain one digest per original command, including clicks. Dropping
/// non-text steps would shift the receipt index of a later write.
enum BatchEffect {
    Selection(blake3::Hash),
    Write(&'static str, blake3::Hash),
}

fn click_signature(step: &Value) -> blake3::Hash {
    signature(&json!({"action":"click","x":step["x"],"y":step["y"]}))
}

fn chord(args: &Value) -> String {
    args["key_sequence"]
        .as_str()
        .unwrap_or_default()
        .to_ascii_lowercase()
        .split('+')
        .map(|k| match k.trim() {
            "control" => "ctrl",
            "option" => "alt",
            "return" => "enter",
            k => k,
        })
        .collect::<Vec<_>>()
        .join("+")
}

pub(crate) fn closes_tab(args: &Value) -> bool {
    (args["action"] == "press"
        && matches!(
            chord(args).as_str(),
            "ctrl+w" | "ctrl+f4" | "alt+f4" | "ctrl+shift+w"
        ))
        || (args["action"] == "click" && (args["intent"] == "close" || args["button"] == "middle"))
}

pub(crate) fn submission(args: &Value) -> bool {
    args["submit"] == true
        || args["intent"] == "submit"
        || (args["action"] == "press"
            && (chord(args).split('+').any(|s| s == "enter") || chord(args) == "alt+s"))
}

// Counts may narrow a sequence, never grant permission to close anything.
// Require a complete affirmative request. Quoted instructions, ranges,
// background text and model arguments cannot increase the default.
fn close_request(words: &str) -> Option<u8> {
    static COUNT: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(concat!(
            r"(?ix)^(?:",
            r"(?:please\s+)?close\s+(?:the\s+)?(?:(?:next|last|first)\s+)?([1-9]|1[0-9]|2[0-4]|one|two|three|four|five|six|seven|eight|nine|ten)\s+(?:tabs?|windows?)(?:\s+please)?",
            r"|(?:请|麻烦)?(?:你)?(?:帮我)?(?:",
            r"(?:关掉|关闭|关)\s*(?:后面|最后|前面|前|后)?(?:的)?(?:那|这)?\s*([1-9]|1[0-9]|2[0-4]|[一二两三四五六七八九十]{1,3})\s*个?(?:标签页|页签|标签|窗口)",
            r"|把(?:后面|最后|前面|前|后)?(?:的)?(?:那|这)?\s*([1-9]|1[0-9]|2[0-4]|[一二两三四五六七八九十]{1,3})\s*个?(?:标签页|页签|标签|窗口)(?:全|都)?(?:关掉|关闭|关)",
            r")(?:吧|一下)?)[。.!！]?$"
        )).expect("fixed close-count grammar")
    });
    let digits = COUNT
        .captures(words.trim())?
        .iter()
        .skip(1)
        .flatten()
        .next()?
        .as_str()
        .to_ascii_lowercase();
    let unit = |s: &str| match s {
        "one" | "一" => Some(1),
        "two" | "二" | "两" => Some(2),
        "three" | "三" => Some(3),
        "four" | "四" => Some(4),
        "five" | "五" => Some(5),
        "six" | "六" => Some(6),
        "seven" | "七" => Some(7),
        "eight" | "八" => Some(8),
        "nine" | "九" => Some(9),
        "ten" => Some(10),
        _ => None,
    };
    let count = if let Some((a, b)) = digits.split_once('十') {
        (match a {
            "" => 1,
            "二" => 2,
            _ => return None,
        }) * 10
            + if b.is_empty() { 0 } else { unit(b)? }
    } else {
        unit(&digits).or_else(|| digits.parse::<u8>().ok())?
    };
    (1..=MAX_CLOSES).contains(&count).then_some(count)
}

pub(crate) fn asks_for_new_tab_after_close(words: &str) -> bool {
    static NEXT: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(concat!(
            r"(?i)(?:关掉|关闭|close\b)[^。！？.!?\n]{0,120}",
            r"(?:(?:然后|接着|再|之后)\s*(?:新建|创建|打开)\s*(?:一个)?(?:新|空白)?(?:标签页?|页签)",
            r"|\b(?:and(?:\s+then)?|then)\s+(?:open|create|add)\s+(?:a\s+)?(?:new\s+)?(?:blank\s+)?tab\b)"
        )).expect("fixed close and create grammar")
    });
    NEXT.is_match(words)
}

pub(crate) fn close_limit(words: &str) -> u8 {
    close_request(words).unwrap_or(1)
}

/// Only allowlisted action facts, never text, coordinates, titles or links.
pub(crate) fn operation(args: &Value) -> &'static str {
    match args["action"].as_str() {
        Some("click") if closes_tab(args) => "close",
        Some("click") if args["intent"] == "submit" => "submit",
        Some("click") if args["submit"] == true => "click + type + enter",
        Some("click") if args["text"].is_string() => "click + type",
        Some("type") if args["submit"] == true => "type + enter",
        Some("type") => "type",
        Some("click") => "click",
        Some(crate::tools::verified_sequence::ACTION) => "verified_sequence",
        Some("move") => "move",
        Some("drag") => "drag",
        Some("scroll") => "scroll",
        Some("look") => "look",
        Some("highlight") => "highlight",
        Some("annotate") => "annotate",
        Some("observe") => "observe",
        Some("open_app") => "open_app",
        Some("switch_app") => "switch_app",
        Some("activate_installed") => "activate_installed",
        Some("list_windows") => "list_windows",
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
        fields.remove("confirm_ms");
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
    /// The host supplies this only after validating the destination view.
    /// A model-supplied URL, a search completion or the query text alone
    /// cannot authorize the on-site term.
    pub(crate) fn set_site_reached(&mut self, reached: bool) {
        self.site_reached = reached;
    }

    fn site_query(&self, args: &Value) -> bool {
        self.site_reached
            && !self.searched_site
            && self
                .lookup_query
                .as_deref()
                .and_then(crate::nexa_mode::browser_search_terms)
                .and_then(|plan| plan.on_site)
                .is_some_and(|term| {
                    args["text"] == term
                        && Some(blake3::hash(term.as_bytes())) != self.searched_term
                })
    }

    pub(crate) fn for_request(words: &str) -> Self {
        let mut sequence = Self::default();
        sequence.bind_initial_request(words);
        sequence
    }

    pub(crate) fn bind_initial_request(&mut self, words: &str) {
        if self.count != 0 || self.request_bound || words.trim().is_empty() {
            return;
        }
        self.request_bound = true;
        self.allowed_closes = close_limit(words);
        self.closing = close_request(words).is_some()
            || ["关闭", "关掉", "close tab", "close the", "close window"]
                .iter()
                .any(|s| words.to_lowercase().contains(s));
        self.create_requested = self.closing && asks_for_new_tab_after_close(words);
        self.draft_only = draft_only(words);
        self.return_after_lookup = lookup_and_return(words);
        let goal = crate::nexa_mode::ScreenGoal::parse(lookup_request_text(words));
        self.screen_goal = goal.is_some();
        self.lookup_scope = goal.as_ref().map(|g| g.scope()).unwrap_or_default();
        self.lookup_query = (self.lookup_scope == crate::nexa_mode::LookupScope::Search)
            .then(|| lookup_request_text(words).to_owned());
        self.browser_followup = BrowserFollowup::requested(words, self.screen_goal);
        self.sending = !self.draft_only && (sensitive_words(words) || submission_label(words));
    }

    fn lookup(&self, args: &Value) -> bool {
        combined_query(args)
            && (self.return_after_lookup
                || (!self.draft_only
                    && !self.sending
                    && self.browser_followup.is_some_and(|task| {
                        args["text"].as_str().is_some_and(|text| task.matches(text))
                    })))
    }

    fn commits(&self, args: &Value) -> bool {
        submission(args)
            || (self.sending && args["intent"] == "local_save")
            || (self.sending
                && args["action"] == "click"
                && !args["text"].is_string()
                && !self.filled.is_empty()
                && args["intent"].is_null())
    }

    fn closes(&self, args: &Value) -> bool {
        if closes_tab(args) {
            return true;
        }
        if !self.closing || args["action"] != "click" {
            return false;
        }
        let new_tab = self.closed_at.is_some_and(|(x, y)| {
            self.create_requested
                && args["intent"].is_null()
                && args["text"].is_null()
                && args["button"].as_str().unwrap_or("left") == "left"
                && args["click_count"].as_u64().unwrap_or(1) == 1
                && (args["x"].as_u64().is_some_and(|px| x.abs_diff(px) > 24)
                    || args["y"].as_u64().is_some_and(|py| y.abs_diff(py) > 24))
        });
        !new_tab && (self.closes > 0 || !args["text"].is_string())
    }

    pub(crate) fn focus(&mut self, field: Option<blake3::Hash>) {
        self.field = field;
    }

    pub(crate) fn remaining(&self) -> u8 {
        LIMIT.saturating_sub(self.count)
    }

    /// A verified checklist advance can be smaller than the whole-screen
    /// change threshold. It breaks a stall without clearing a single input
    /// receipt, the previous operation, the frame floor or the step budget.
    pub(crate) fn verified_progress(&mut self) {
        self.stalled = 0;
        self.repeats = 0;
    }

    /// A steering message belongs to the current request. Keep the receipt
    /// floor and all delivery fences, even if the new words suggest a retry.
    pub(crate) fn refine(&mut self) {
        self.field = None;
        self.verified_progress();
    }

    pub(crate) fn refine_request(&mut self, words: &str) {
        if words.trim().is_empty() {
            return;
        }
        self.request_bound = true;
        self.refine();
        self.site_reached = false;
        if explicit_send(words) {
            self.draft_only = false;
            self.sending = true;
        } else if draft_only(words) {
            self.draft_only = true;
            self.sending = false;
        }
        self.return_after_lookup |=
            lookup_and_return(words) || (self.draft_only && lookup_requested(words));
        let next_goal = crate::nexa_mode::ScreenGoal::parse(lookup_request_text(words));
        let screen_goal = next_goal.is_some();
        if let Some(goal) = &next_goal {
            self.lookup_scope = self.lookup_scope.intersect(goal.scope());
        }
        self.lookup_query = next_goal
            .as_ref()
            .filter(|goal| {
                self.lookup_scope == crate::nexa_mode::LookupScope::Search
                    && goal.scope() == crate::nexa_mode::LookupScope::Search
            })
            .map(|goal| goal.query().to_owned());
        if let Some(next) = BrowserFollowup::requested(words, screen_goal) {
            self.browser_followup = Some(next);
        }
        self.screen_goal |= screen_goal;
    }

    pub(crate) fn can_refine(&self) -> bool {
        !self.submitted && self.pending.is_none() && self.remaining() > 0
    }

    pub(crate) fn delivery_limits(&self) -> Value {
        json!({"submitted": self.submitted, "closes": self.closes,
            "closesRemaining": self.allowed_closes.max(1).saturating_sub(self.closes)})
    }

    /// The reservation is taken before approval and dispatch. Only that
    /// exact attempt can advance. A refusal still consumes the step.
    pub(crate) fn finish_desktop(&mut self, step: &Step, data: &Value, failed: bool) -> bool {
        if step.epoch != self.epoch || self.pending != Some(step.index) {
            return false;
        }
        // One sequence can have a verified prefix and an uncertain final
        // write. A fresh view cannot authorize a repeat as a single gesture.
        for (i, effect) in step.batch_effects.iter().enumerate() {
            let row = &data["sequence"]["steps"][i];
            let action = match effect {
                BatchEffect::Selection(_) => "click",
                BatchEffect::Write(action, _) => *action,
            };
            if failed
                && row["action"] == action
                && matches!(row["status"].as_str(), Some("not_started" | "withheld"))
            {
                continue;
            }
            match effect {
                BatchEffect::Selection(key) => self.local_writes.push(*key),
                BatchEffect::Write(_, value) => self.filled.push((*value, None)),
            }
        }
        if failed && data["status"] != "stale_no_input" {
            self.pending = None;
            self.rejected = self.rejected.saturating_add(1);
            return self.remaining() > 0 && self.rejected < 3;
        }
        // The adapter measures from dispatch, after any human review.
        // The original frame still needs its own independent freshness,
        // ownership and input-epoch checks before the action can run.
        let elapsed = data["elapsedMs"]
            .as_u64()
            .map(Duration::from_millis)
            .unwrap_or_else(|| step.started.elapsed());
        if elapsed > STEP_BUDGET {
            return false;
        }
        let Some(number) = data["frame"].as_u64() else {
            self.pending = None;
            return matches!(
                step.gesture.as_str(),
                "highlight" | "annotate" | "list_windows"
            ) && self.remaining() > 0;
        };
        let outcome = match data["status"].as_str() {
            Some("input_delivered")
                if step.gesture == "click"
                    && step.text.is_some()
                    && data["searchInput"] == "focus_only"
                    && data["textSent"] == false
                    && data["submitSent"] == false
                    && data["sameReceiver"] == true
                    && data["inputEpochMatched"] == true
                    && data["evidence"]["delivery"] == "delivered"
                    && data["evidence"]["uncertain"] == false
                    && data["evidence"]["effectObserved"] == true
                    && data["sourceFrame"].as_u64() == step.frame
                    && data["baselineFrame"].as_u64() == step.frame
                    && step.frame.is_some_and(|n| n < number) =>
            {
                SEARCH_FOCUS_ONLY
            }
            Some("inspection") => INSPECTED,
            Some("hover_withheld") => HOVER_WITHHELD,
            Some("window_switched") if data["evidence"]["effectVerified"] == true => SWITCHED,
            Some("window_activated") => REUSED,
            Some("tab_shortcut_delivered") => TAB_SENT,
            Some("submitted")
                if data["browserSearchVerified"] == true
                    && (!step.screen_goal || (data["sameReceiver"] == true
                        && data["inputEpochMatched"] == true
                        && data["evidence"]["uncertain"] == false
                        && data["sourceFrame"].as_u64().is_some()
                        && data["baselineFrame"].as_u64().is_some()))
                    && data["inputEpochMatched"] != false
                    && data["sameReceiver"] != false
                    && data["evidence"]["uncertain"] != true
                    && data.get("sourceFrame").is_none_or(|n| n.as_u64() == step.frame)
                    // A compound click/type/Enter takes a new image before
                    // Enter. Its readback baseline may follow the source.
                    && data.get("baselineFrame").is_none_or(|n| {
                        n.as_u64().zip(step.frame).is_some_and(|(base, source)| source <= base && base < number)
                    }) =>
            {
                SUBMITTED
            }
            Some("submitted") => BUTTON_SUBMITTED,
            Some("guide_shown") => HIGHLIGHTED,
            Some("stale_no_input") => STALE_VIEW,
            Some(NOT_FOUND) => NOT_FOUND,
            _ => "delivered",
        };
        let result = if matches!(outcome, NOT_FOUND | STALE_VIEW) {
            Err(outcome.into())
        } else {
            Ok(outcome.into())
        };
        let view = View {
            number,
            jpeg: String::new(),
            changed: data["screenChanged"] == true,
        };
        self.advance_timed(step, &result, &view, elapsed)
    }

    #[cfg(all(windows, feature = "desktop-control"))]
    pub(crate) fn advance_observation(&mut self, frame: u64) {
        self.minimum_frame = self.minimum_frame.max(Some(frame));
    }

    pub(super) fn at_start(&self) -> bool {
        self.count == 0 && self.pending.is_none()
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
            || self.reply_only
            || self.pending.is_some()
            || self.count >= LIMIT
            || !super::fast_control::valid_proposal(args)
        {
            return false;
        }
        if self.lookup_scope.restricted()
            && (!self.lookup_scope.permits_at(
                args,
                args["frame"].as_u64(),
                self.lookup_query.as_deref().unwrap_or_default(),
                self.site_reached,
            ) || (self.lookup_scope == crate::nexa_mode::LookupScope::Scroll
                && args["action"] == "scroll"
                && self.completed.contains(&"scroll")))
        {
            return false;
        }
        if args["action"] == crate::tools::verified_sequence::ACTION
            && args["commands"]
                .as_array()
                .is_none_or(|steps| steps.len() > usize::from(self.remaining()))
        {
            return false;
        }
        let launch = matches!(args["action"].as_str(), Some("open_app" | "open_url"));
        if !launch
            && !matches!(args["action"].as_str(), Some("observe" | "list_windows"))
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
        if self.named_app_reached && args["action"] == "switch_app" {
            return false;
        }
        if self.switch_unconfirmed && switches_window(args) {
            return false;
        }
        // A compound search still has to pass the desktop's browser and
        // focused-search-field checks. Never substitute a bare Enter.
        if submission(args)
            && ((self.draft_only && !self.lookup(args))
                || (self.searched
                    && (args["intent"] != "submit" || !self.sending)
                    && !(combined_query(args) && self.site_query(args))))
        {
            return false;
        }
        // After a commit allow observation and scrolling, never a second
        // send via another chord, text payload or a slightly shifted click.
        if self.submitted
            && !matches!(
                args["action"].as_str(),
                Some("observe" | "look" | "list_windows" | "highlight" | "annotate" | "scroll")
            )
        {
            return false;
        }
        if args["text"].as_str().is_some_and(|s| {
            let hash = blake3::hash(s.as_bytes());
            self.filled.iter().any(|(old, field)| {
                *old == hash && (field.is_none() || self.field.is_none() || *field == self.field)
            })
        }) {
            return false;
        }
        if crate::tools::verified_sequence::desktop_bound(args)
            && args["commands"].as_array().is_some_and(|steps| {
                steps.iter().any(|s| {
                    (s["action"] == "click" && self.local_writes.contains(&click_signature(s)))
                        || s["text"].as_str().is_some_and(|v| {
                            let hash = blake3::hash(v.as_bytes());
                            self.filled.iter().any(|(old, _)| *old == hash)
                        })
                })
            })
        {
            return false;
        }
        if self.closes(args)
            && (self.closes >= self.allowed_closes.max(1)
                || args["click_count"].as_u64().unwrap_or(1) > 1)
        {
            return false;
        }
        if self.commits(args) && args["click_count"].as_u64().unwrap_or(1) > 1 {
            return false;
        }
        // Never replay submissions, typed text or a launch request.
        let shape = signature(args);
        if self.local_writes.contains(&shape)
            || (args["action"] == "click" && self.local_writes.contains(&click_signature(args)))
        {
            return false;
        }
        if self.withheld == Some(shape) {
            return false;
        }
        if self.previous == Some(shape)
            && (launch
                || (args.get("text").is_some() && self.field.is_none())
                || args["submit"] == true
                || (args["action"] == "type" && self.field.is_none())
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

    pub(crate) fn begin(
        &mut self,
        _name: &str,
        args: &mut Value,
        speech: &mut Option<(String, String)>,
    ) -> Step {
        if let Some((_, words)) = speech.as_ref() {
            self.bind_initial_request(words);
        }
        let shape = signature(args);
        self.repeats = if !self.last_changed && self.previous == Some(shape) {
            self.repeats.saturating_add(1)
        } else {
            1
        };
        self.previous = Some(shape);
        let cost = if args["action"] == crate::tools::verified_sequence::ACTION {
            args["commands"].as_array().map_or(1, |steps| {
                steps
                    .len()
                    .min(crate::tools::verified_sequence::MAX_NAMED_STEPS) as u8
            })
        } else {
            1
        };
        self.count = self.count.saturating_add(cost);
        self.pending = Some(self.count);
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
            batch_effects: if crate::tools::verified_sequence::desktop_bound(args) {
                args["commands"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|s| {
                        if s["action"] == "click" {
                            BatchEffect::Selection(click_signature(s))
                        } else {
                            let action = if s["action"] == "type" {
                                "type"
                            } else {
                                "set_text"
                            };
                            BatchEffect::Write(
                                action,
                                blake3::hash(s["text"].as_str().unwrap_or_default().as_bytes()),
                            )
                        }
                    })
                    .collect()
            } else {
                Vec::new()
            },
            enter: self.commits(args),
            lookup: self.lookup(args),
            site_query: self.site_query(args),
            screen_goal: self.screen_goal,
            reply_after_guide: false,
            local_write: args["intent"] == "local_save",
            closing: self.closes(args),
            clicked_at: if args["action"] == "click" {
                args["x"].as_u64().zip(args["y"].as_u64())
            } else {
                None
            },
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
        self.advance_timed(step, outcome, view, step.started.elapsed())
    }

    fn advance_timed(
        &mut self,
        step: &Step,
        outcome: &Result<String, String>,
        view: &View,
        elapsed: Duration,
    ) -> bool {
        let stale = outcome.as_deref().err().is_some_and(|e| can_reobserve(e));
        let inspect = outcome.as_deref().ok() == Some(INSPECTED);
        // An unlabelled edit is not a completed task. Inspect its result
        // before accepting a stop, regardless of how the field was focused.
        let check_field = step.text.is_some() && step.intent.is_none();
        let missed = outcome.as_ref().is_err_and(|e| e == NO_EDITOR);
        if self.epoch != step.epoch
            || step.index != self.count
            || self.pending != Some(step.index)
            || self.count >= LIMIT
            || elapsed > STEP_BUDGET
            || !step.fresh(view)
            || (!stale && !missed && (outcome.is_err() || !(step.more || inspect || check_field)))
        {
            return false;
        }
        self.pending = None;
        self.named_app_reached |=
            step.gesture == "switch_app" && matches!(outcome.as_deref(), Ok(REUSED | INSPECTED));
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
        if outcome.is_ok()
            && !matches!(
                outcome.as_deref(),
                Ok(HOVER_WITHHELD | INSPECTED | NOT_FOUND | SEARCH_FOCUS_ONLY)
            )
        {
            if step.lookup && outcome.as_deref() == Ok(SUBMITTED) {
                // The browser verified the query and delivered Enter exactly
                // once. This is not permission to submit the original draft.
                self.searched = true;
                self.searched_site |= step.site_query;
                self.searched_term = step.text;
            } else {
                self.submitted |=
                    step.enter || matches!(outcome.as_deref(), Ok(SUBMITTED | BUTTON_SUBMITTED));
            }
            if step.local_write {
                // A label is untrusted. A save on an unchanged surface
                // cannot open a retry opportunity, even at another point.
                self.submitted |= !view.changed;
                if let Some(key) = self.previous {
                    self.local_writes.push(key);
                }
            }
            if let Some(text) = step.text {
                self.filled.push((text, self.field));
            }
        }
        if outcome.as_deref().ok() == Some(HOVER_WITHHELD) {
            self.withheld = self.previous;
            self.completed.push("move");
        } else if outcome.as_deref().ok() == Some(SEARCH_FOCUS_ONLY) {
            self.withheld = self.previous;
            self.completed.push("click");
        } else if !stale && !missed && !inspect && outcome.as_deref().ok() != Some(HIGHLIGHTED) {
            if step.window_switch {
                self.switch_unconfirmed = !switched;
            }
            self.closed_at = None;
            if step.closing {
                if self.create_requested && view.changed {
                    self.closed_at = step.clicked_at;
                }
                self.closes = if view.changed
                    && (outcome.as_deref().ok() == Some(TAB_SENT) || step.gesture == "click")
                {
                    self.closes.saturating_add(1)
                } else {
                    self.allowed_closes.max(1)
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
        self.reply_only = step.reply_after_guide;
        self.active = true;
        self.request_response = true;
        true
    }
}

impl Step {
    /// In a native voice turn, an early more=false is advisory for a
    /// lookup. Only a new, owner-bound host observation can reopen it.
    /// The ordinary response, cancellation and budget gates still apply.
    pub(super) fn live_goal_readback(
        &mut self,
        result: &Result<String, String>,
        view: &View,
        metadata: Option<&Value>,
    ) {
        if !self.screen_goal || !self.fresh(view) || self.closing || self.local_write {
            return;
        }
        let (Ok(outcome), Some(meta)) = (result.as_deref(), metadata) else {
            return;
        };
        if outcome == HIGHLIGHTED && self.gesture == "highlight" && meta["frame"] == view.number {
            // Deliver the requested spoken result without allowing another
            // gesture on the caller's behalf after the final mark.
            self.reply_after_guide = true;
            self.more = true;
            return;
        }
        if self.enter || matches!(outcome, SUBMITTED | BUTTON_SUBMITTED) {
            if self.lookup && outcome == SUBMITTED && self.bound_query(view, meta) {
                self.more = true;
            }
            return;
        }
        if self.more
            || !matches!(
                self.gesture.as_str(),
                "click" | "scroll" | "switch_app" | "press" | "move"
            )
        {
            return;
        }
        let status = receipt_status(Ok(outcome), self.text.is_some(), self.enter, self.intent);
        let proof = readback_evidence(status, self.frame, view, meta, self.gesture == "click");
        if proof["effectObserved"] == true
            && proof["uncertain"] == false
            && (view.changed || proof["effectVerified"] == true)
        {
            self.more = true;
        }
    }

    pub(super) fn bound_query(&self, view: &View, meta: &Value) -> bool {
        meta["backend"] == "desktop_gdi"
            && matched_view("submitted", view.number, meta)
            && self
                .frame
                .zip(meta["baselineFrame"].as_u64())
                .is_some_and(|(source, baseline)| source <= baseline)
    }

    pub(super) fn requires_query_proof(&self, outcome: &Result<String, String>) -> bool {
        self.screen_goal && self.lookup && outcome.as_deref() == Ok(SUBMITTED)
    }

    /// Store only fixed host vocabulary and numeric timing in the existing
    /// bounded session history. No provider call IDs, labels or field values.
    pub fn diagnostic(
        &self,
        result: &Result<String, String>,
        view: Option<&View>,
        advance: bool,
        timing: Option<&Value>,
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
            "frame":self.frame,"nextFrame":fresh.map(|v|v.number),"continue":advance,"turnTiming":timing,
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
        let next = if status == DESKTOP_BLOCKED {
            "Windows could not authorize the target. No input was sent. Stop and ask the user to take over or reopen the app with ordinary permissions."
        } else if view.is_none() && self.needs_view(result) && result.as_deref() != Ok(HIGHLIGHTED)
        {
            "No fresh view is available. Stop. Do not claim success or repeat any part of this input."
        } else if !advance {
            "Stop. Never repeat this input. Wait for a new user request."
        } else if self.reply_after_guide {
            "The requested mark was shown. Reply with [REPLY] and the result visible on the screen, including the value and unit if requested. No further actions."
        } else if status == "hover_withheld" {
            "Only the pointer moved. The click was withheld. Do not replay it. Inspect the new view and wait if the user is in control."
        } else if self.lookup && result.as_deref() == Ok(SUBMITTED) {
            "The browser verified the query and delivered Enter once. Check the new result page. Continue only the requested next step on fresh visible evidence. If returning to a draft, verify its original window and leave it unsent. Do not repeat the query or press Enter again."
        } else if status == "submitted" {
            "One submission was delivered. Check the resulting view. Do not repeat the input."
        } else if status == "focus_not_confirmed" {
            "Focus was not confirmed. No text or Enter was sent. Inspect the new image. Correct the aim or use a different visible route."
        } else if status == "field_filled" {
            "Text input was delivered without Enter. Inspect the field and compare it with the goal. Do not retype. If the caller requested a search and the visible query is correct, finish it once. Leave drafts unsent. Stop silently when complete."
        } else if status == "stale_no_input" {
            "No input was sent. Re-evaluate the new frame and use a different point or keyboard shortcut."
        } else if status == NOT_FOUND {
            "No input sent. Check the taskbar, desktop or Start search using the new image. Do not retry the same app name."
        } else if status == REUSED {
            "The host activated the requested app. Verify its foreground and content on this frame. Do not relaunch it. Continue only the remaining requested work."
        } else if status == "inspection" && self.gesture == "switch_app" {
            "The requested app was already visible. No input was sent. Verify the current frame and continue only the remaining requested work."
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
            "stepsRemaining":if advance && !self.reply_after_guide {LIMIT-self.index}else{0},"next":next});
        let click = self.gesture == "click"
            && ((self.text.is_none() && !self.enter) || status == NO_EDITOR);
        result["evidence"] = match view.zip(metadata.as_ref()) {
            Some((v, m)) => readback_evidence(status, self.frame, v, m, click),
            None => evidence(status, false, self.gesture == "click"),
        };
        if let Some(reason) = tab_reason {
            result["reason"] = json!(reason);
        }
        result["decision"] = json!(if !advance {
            "stop"
        } else if self.reply_after_guide {
            "report_only"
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
            | NativeLiveProtocol::OpenRouterRealtime
            | NativeLiveProtocol::GeminiLive
            | NativeLiveProtocol::QwenRealtime
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn draft_restrictions_are_sticky_until_a_standalone_send_command() {
        let enter = json!({"action":"press","frame":10,"key_sequence":"enter"});
        for words in [
            "只起草一条回复",
            "先别发，改成周五",
            "写到微信但不要直接发送",
            "先写个草稿，我自己发",
            "Draft only. I'll send it myself.",
            "Don't send it yet.",
            "Leave it unsent.",
            "Check the price without sending anything.",
        ] {
            assert!(draft_only(words), "{words}");
            let mut s = Sequence::default();
            s.bind_initial_request(words);
            assert!(!s.accepts("computer_use", &enter));
            for correction in [
                "补一句谢谢",
                "继续",
                "要发送吗？",
                "如果可以就发出去",
                "输入“现在发送”",
                "send it?",
                "do not send it",
            ] {
                assert!(!explicit_send(correction), "{correction}");
                s.refine_request(correction);
                assert!(!s.accepts("computer_use", &enter));
            }
            s.refine_request("现在发送吧");
            assert!(s.accepts("computer_use", &enter));
        }
        for words in [
            "发送",
            "发出去吧",
            "现在把这条消息发送",
            "Please send it now.",
        ] {
            assert!(explicit_send(words), "{words}");
            assert!(!draft_only(words));
        }
    }

    #[test]
    fn screen_goal_voice_and_typed_lookups_never_turn_a_read_into_submission() {
        let click = json!({"action":"click","x":260,"y":380,"frame":5});
        let scroll = json!({"action":"scroll","frame":5,"x":260,"y":380,"scroll_y":2});
        let search = json!({"action":"type","frame":5,"text":"发票","submit":true});
        let bare_enter = json!({"action":"press","frame":5,"key_sequence":"enter"});
        for words in ["列出当前表格", "滚动查看更多", "查一下这个标签页的订单状态"]
        {
            let seq = Sequence::for_request(words);
            assert!(seq.accepts("computer_use", &json!({"action":"observe"})));
            assert!(!seq.accepts("computer_use", &search), "{words}");
            assert!(!seq.accepts("computer_use", &bare_enter), "{words}");
            assert_eq!(
                seq.accepts("computer_use", &scroll),
                words != "列出当前表格",
                "{words}"
            );
            assert_eq!(
                seq.accepts("computer_use", &click),
                words.starts_with('查'),
                "{words}"
            );
        }
        let mut seq = Sequence::for_request("在当前页用搜索框搜索发票");
        assert!(seq.accepts("computer_use", &search));
        assert!(!seq.accepts("computer_use", &bare_enter));
        assert!(!seq.accepts(
            "computer_use",
            &json!({"action":"type","frame":5,"text":"private field","submit":true})
        ));
        seq.refine_request("换个目标");
        assert!(!seq.accepts("computer_use", &search));
        seq.refine_request("在当前页搜索明细");
        assert!(!seq.accepts("computer_use", &search));
        assert!(seq.accepts(
            "computer_use",
            &json!({"action":"type","frame":6,"text":"明细","submit":true})
        ));
    }

    #[test]
    fn page_search_first_observation_keeps_typed_voice_and_corrected_permissions() {
        let observe = |seq: &mut Sequence, mut speech: Option<(String, String)>| {
            let mut args = json!({"action":"observe"});
            assert!(seq.accepts("computer_use", &args));
            let step = seq.begin("computer_use", &mut args, &mut speech);
            assert!(seq.finish_desktop(
                &step,
                &json!({"status":"inspection","frame":30,
                "captureMs":5,"evidence":{"delivery":"not_sent","uncertain":false}}),
                false
            ));
        };
        let words = "在当前页用搜索框搜索发票";
        let original = json!({"action":"type","frame":30,"text":"发票","submit":true});
        let replacement = json!({"action":"type","frame":30,"text":"明细","submit":true});
        let enter = json!({"action":"press","frame":30,"key_sequence":"enter"});
        let mut typed = Sequence::for_request(words);
        typed.bind_initial_request("");
        typed.refine_request("   ");
        observe(&mut typed, None);
        assert!(typed.accepts("computer_use", &original));
        assert!(!typed.accepts("computer_use", &replacement));
        assert!(!typed.accepts("computer_use", &enter));
        let mut spoken = Sequence::default();
        spoken.bind_initial_request("  ");
        observe(&mut spoken, Some(("asr".into(), words.into())));
        assert!(spoken.accepts("computer_use", &original));
        assert!(!spoken.accepts("computer_use", &replacement));
        assert!(!spoken.accepts("computer_use", &enter));
        let mut corrected = Sequence::for_request(words);
        corrected.refine_request("在当前页搜索明细");
        observe(&mut corrected, Some(("asr".into(), words.into())));
        assert!(!corrected.accepts("computer_use", &original));
        assert!(corrected.accepts("computer_use", &replacement));
        assert!(!corrected.accepts("computer_use", &enter));
        let mut draft = Sequence::for_request("只起草一条回复");
        observe(&mut draft, None);
        assert!(!draft.accepts("computer_use", &enter));
        draft.reset();
        draft.bind_initial_request("关闭两个标签页");
        assert_eq!(draft.allowed_closes, 2);
        assert!(!draft.draft_only);
    }

    #[test]
    fn page_search_requires_a_host_verified_site_and_never_replays_a_stage() {
        let words = "我在 Bing 搜索框已经输入了百炼，帮我打开官网，然后站内搜索 Token Plan";
        let first =
            json!({"action":"click","frame":31,"x":350,"y":165,"text":"百炼","submit":true});
        let second = json!({"action":"type","frame":34,"text":"Token Plan","submit":true});
        let other = json!({"action":"type","frame":34,"text":"other","submit":true});
        let enter = json!({"action":"press","frame":34,"key_sequence":"enter"});
        let mut seq = Sequence::for_request(words);
        let observation = seq.begin("computer_use", &mut json!({"action":"observe"}), &mut None);
        assert!(seq.finish_desktop(
            &observation,
            &json!({"status":"inspection","frame":31,
            "captureMs":5,"evidence":{"delivery":"not_sent","uncertain":false}}),
            false
        ));
        assert!(seq.accepts("computer_use", &first));
        for forbidden in [&second, &other, &enter] {
            assert!(!seq.accepts("computer_use", forbidden));
        }
        let step = seq.begin("computer_use", &mut first.clone(), &mut None);
        let mut receipt = json!({"frame":33,"sourceFrame":31,"baselineFrame":32,
            "status":"submitted","browserSearchVerified":true,"screenChanged":true,
            "searchInput":"reused","textSent":false,"submitSent":true,"sameReceiver":true,
            "inputEpochMatched":true,"evidence":{"uncertain":false,"effectObserved":true,"delivery":"delivered"}});
        assert!(seq.finish_desktop(&step, &receipt, false));
        let mut nav = json!({"action":"click","frame":33,"x":370,"y":338});
        assert!(seq.accepts("computer_use", &nav));
        let link = seq.begin("computer_use", &mut nav, &mut None);
        assert!(seq.finish_desktop(&link,&json!({"frame":34,"sourceFrame":33,"baselineFrame":33,
            "status":"input_delivered","screenChanged":true,"sameReceiver":true,"inputEpochMatched":true,
            "evidence":{"uncertain":false,"effectObserved":true,"delivery":"delivered"}}),false));
        let repeat = json!({"action":"type","frame":34,"text":"百炼","submit":true});
        for forbidden in [&repeat, &second, &other, &enter] {
            assert!(!seq.accepts("computer_use", forbidden));
        }
        seq.set_site_reached(true);
        assert!(seq.accepts("computer_use", &second));
        let mut stale = second.clone();
        stale["frame"] = json!(33);
        for forbidden in [&repeat, &stale, &other, &enter] {
            assert!(!seq.accepts("computer_use", forbidden));
        }
        seq.set_site_reached(false);
        assert!(!seq.accepts("computer_use", &second));
        seq.set_site_reached(true);
        let step = seq.begin("computer_use", &mut second.clone(), &mut None);
        receipt["frame"] = json!(36);
        receipt["sourceFrame"] = json!(34);
        receipt["baselineFrame"] = json!(35);
        receipt["searchInput"] = json!("typed");
        receipt["textSent"] = json!(true);
        assert!(seq.finish_desktop(&step, &receipt, false));
        for mut forbidden in [repeat, second.clone(), other, enter] {
            forbidden["frame"] = json!(36);
            assert!(!seq.accepts("computer_use", &forbidden));
        }
        // The initial view can already show results or the destination.
        let mut direct = Sequence::for_request(words);
        direct.set_site_reached(true);
        assert!(direct.accepts("computer_use", &second));
        assert!(!direct.accepts("computer_use", &first));
        direct.refine_request("换一个目标");
        assert!(!direct.accepts("computer_use", &second));
    }

    #[test]
    fn page_search_focus_only_can_replan_on_fresh_evidence_without_replaying_the_click() {
        let words = "我在 Bing 搜索框已经输入了百炼，帮我打开官网，然后站内搜索 Token Plan";
        let click =
            json!({"action":"click","frame":31,"x":350,"y":165,"text":"百炼","submit":true});
        let query = json!({"action":"type","frame":32,"text":"百炼","submit":true});
        let receipt = json!({"frame":32,"sourceFrame":31,"baselineFrame":31,"status":"input_delivered",
            "screenChanged":false,"sameReceiver":true,"inputEpochMatched":true,
            "evidence":{"uncertain":false,"effectObserved":true,"delivery":"delivered"},
            "searchInput":"focus_only","textSent":false,"submitSent":false});
        let check = |data: &Value| {
            let mut seq = Sequence::for_request(words);
            let step = seq.begin("computer_use", &mut click.clone(), &mut None);
            assert!(seq.finish_desktop(&step, data, false));
            seq
        };
        let seq = check(&receipt);
        assert!(seq.accepts("computer_use", &query));
        assert!(!seq.accepts(
            "computer_use",
            &json!({"action":"type","frame":31,"text":"百炼","submit":true})
        ));
        let mut fresh_click = click.clone();
        fresh_click["frame"] = json!(32);
        assert!(!seq.accepts("computer_use", &fresh_click));
        for key in [
            "sourceFrame",
            "baselineFrame",
            "sameReceiver",
            "inputEpochMatched",
            "evidence",
            "searchInput",
            "textSent",
            "submitSent",
        ] {
            let mut missing = receipt.clone();
            missing.as_object_mut().unwrap().remove(key);
            assert!(!check(&missing).accepts("computer_use", &query), "{key}");
        }
        let mut uncertain = receipt.clone();
        uncertain["evidence"]["uncertain"] = json!(true);
        assert!(!check(&uncertain).accepts("computer_use", &query));
    }

    #[test]
    fn screen_goal_continues_only_a_bound_browser_lookup() {
        for words in [
            "打开阿里云 Token Plan 查剩余额度并框选",
            "查下阿里云 Token Plan，框出剩余额度",
            "Open my dashboard and check the remaining quota",
        ] {
            let mut seq = Sequence::for_request(words);
            let mut query = json!({"action":"type","frame":31,"text":"Alibaba Cloud Token Plan","submit":true,"more":false});
            assert!(seq.accepts("computer_use", &query));
            let step = seq.begin("computer_use", &mut query, &mut None);
            let receipt = json!({"frame":33,"sourceFrame":31,"baselineFrame":32,"status":"submitted",
                "browserSearchVerified":true,"screenChanged":true,"sameReceiver":true,
                "inputEpochMatched":true,"evidence":{"uncertain":false}});
            assert!(seq.finish_desktop(&step, &receipt, false));
            assert!(
                seq.accepts(
                    "computer_use",
                    &json!({"action":"click","frame":33,"x":400,"y":230})
                ),
                "{words}"
            );
            query["frame"] = json!(33);
            assert!(!seq.accepts("computer_use", &query));
            assert!(!seq.accepts(
                "computer_use",
                &json!({"action":"press","frame":33,"key_sequence":"enter"})
            ));
            assert!(!seq.accepts(
                "computer_use",
                &json!({"action":"click","frame":33,"x":400,"y":230,"intent":"submit"})
            ));

            for missing in [
                "browserSearchVerified",
                "sameReceiver",
                "inputEpochMatched",
                "sourceFrame",
                "baselineFrame",
                "evidence",
            ] {
                let mut seq = Sequence::for_request(words);
                query["frame"] = json!(31);
                let step = seq.begin("computer_use", &mut query, &mut None);
                let mut incomplete = receipt.clone();
                incomplete.as_object_mut().unwrap().remove(missing);
                assert!(seq.finish_desktop(&step, &incomplete, false));
                assert!(!seq.can_refine(), "{missing}");
                assert!(!seq.accepts(
                    "computer_use",
                    &json!({"action":"click","frame":33,"x":400,"y":230})
                ));
            }
        }
    }

    #[test]
    fn screen_goal_live_advances_on_fresh_navigation_then_only_reports_the_mark() {
        let mut seq = Sequence::for_request("打开阿里云 Token Plan 查剩余额度并框选");
        let mut frame = 11;
        for (mut args, status) in [
            (
                json!({"action":"press","key_sequence":"ctrl+l"}),
                "delivered",
            ),
            (
                json!({"action":"type","text":"Alibaba Cloud Token Plan","submit":true}),
                SUBMITTED,
            ),
            (json!({"action":"click","x":110,"y":380}), "delivered"),
            (
                json!({"action":"highlight","x":650,"y":362,"highlight_style":"box"}),
                HIGHLIGHTED,
            ),
        ] {
            args["frame"] = json!(frame);
            args["more"] = json!(false);
            assert!(seq.accepts("computer_use", &args), "{args}");
            let mut step = seq.begin("computer_use", &mut args, &mut None);
            assert!(!step.more);
            let meta = json!({"frame":frame+1,"baselineFrame":frame,"backend":"desktop_gdi",
                "inputEpochMatched":true,"sameReceiver":true});
            frame += 1;
            let view = View {
                number: frame,
                jpeg: String::new(),
                changed: true,
            };
            let result = Ok(status.to_owned());
            step.live_goal_readback(&result, &view, Some(&meta));
            assert!(step.more, "{args}");
            assert!(seq.advance(&step, &result, &view));
            if status == HIGHLIGHTED {
                let report: Value =
                    serde_json::from_str(&step.receipt(&result, Some(&view), true, Some(meta)))
                        .unwrap();
                assert_eq!(report["stepsRemaining"], 0);
                assert_eq!(report["decision"], "report_only");
                assert!(report["next"].as_str().unwrap().contains("[REPLY]"));
                assert!(seq.request_response);
            }
        }
        assert!(!seq.accepts(
            "computer_use",
            &json!({"action":"click","frame":frame,"x":1,"y":2})
        ));
        assert!(!seq.accepts(
            "computer_use",
            &json!({"action":"highlight","frame":frame,"x":650,"y":362})
        ));
        seq.reset();
        assert!(seq.accepts(
            "computer_use",
            &json!({"action":"click","frame":frame,"x":1,"y":2})
        ));
    }

    #[test]
    fn screen_goal_live_does_not_override_unconfirmed_navigation_or_an_explicit_limit() {
        let words = "打开阿里云 Token Plan 查剩余额度并框选";
        let proof = json!({"frame":20,"baselineFrame":19,"backend":"desktop_gdi",
            "inputEpochMatched":true,"sameReceiver":true});
        for (request, changed, status, mut meta) in [
            ("点一下按钮", true, "delivered", proof.clone()),
            (
                "只告诉我怎么打开控制台查剩余额度",
                true,
                "delivered",
                proof.clone(),
            ),
            (
                "打开控制台查剩余额度然后支付",
                true,
                "delivered",
                proof.clone(),
            ),
            (words, false, "delivered", proof.clone()),
            (words, true, BUTTON_SUBMITTED, proof.clone()),
            (words, true, "delivered", Value::Null),
            (words, true, "lost", proof.clone()),
        ] {
            let mut seq = Sequence::for_request(request);
            let mut args = json!({"action":"click","frame":19,"x":100,"y":200,"more":false});
            let mut step = seq.begin("computer_use", &mut args, &mut None);
            let view = View {
                number: 20,
                jpeg: String::new(),
                changed,
            };
            if status == "lost" {
                meta["sameReceiver"] = json!(false);
            }
            let result = Ok(status.to_owned());
            step.live_goal_readback(&result, &view, Some(&meta));
            assert!(!step.more, "{request} {status}");
            assert!(!seq.advance(&step, &result, &view));
        }
        let address = "Open https://example.org/Account and check the remaining quota.";
        let seq = Sequence::for_request(address);
        let query = |text: &str| json!({"action":"type","frame":19,"text":text,"submit":true});
        assert!(seq.lookup(&query("https://example.org/Account")));
        assert!(!seq.lookup(&query("https://example.org/account")));
        assert!(!seq.lookup(&query("unrelated query")));
    }

    #[test]
    fn fast_verified_browser_query_can_continue_navigation_but_never_repeat_enter() {
        for words in [
            "打开 Chrome 搜索本地天气，然后点击第一个结果",
            "用 Chrome 搜索天氣，再點第一個結果。",
            "Open https://example.org then click the guide.",
            "Search for a manual and open the first result",
        ] {
            let mut seq = Sequence::for_request(words);
            let text = if words.contains("https://") {
                "https://example.org"
            } else {
                "fixture"
            };
            let mut query = json!({"action":"type","frame":46,"text":text,"submit":true});
            assert!(seq.accepts("computer_use", &query), "{words}");
            let step = seq.begin("computer_use", &mut query, &mut None);
            let verified = json!({"frame":47,"sourceFrame":46,"baselineFrame":46,
                "status":"submitted","browserSearchVerified":true,"screenChanged":true,
                "sameReceiver":true,"inputEpochMatched":true,"evidence":{"uncertain":false}});
            assert!(seq.finish_desktop(&step, &verified, false));
            assert!(!seq.finish_desktop(&step, &verified, false));
            assert!(seq.can_refine(), "{words}");
            for args in [
                json!({"action":"press","frame":47,"key_sequence":"ctrl+f"}),
                json!({"action":"press","frame":47,"key_sequence":"ctrl+tab"}),
                json!({"action":"click","frame":47,"x":150,"y":300}),
            ] {
                assert!(seq.accepts("computer_use", &args), "{words} {args}");
            }
            for args in [
                json!({"action":"click","frame":46,"x":150,"y":300}),
                json!({"action":"press","frame":47,"key_sequence":"enter"}),
                json!({"action":"press","frame":47,"key_sequence":"ctrl+return"}),
                json!({"action":"click","frame":47,"x":150,"y":300,"intent":"submit"}),
                json!({"action":"type","frame":47,"text":"another query","submit":true}),
            ] {
                assert!(!seq.accepts("computer_use", &args), "{words} {args}");
            }
        }
    }

    #[test]
    fn fast_browser_lookup_preserves_source_and_last_compound_step() {
        let words = "Open https://example.org/Case then click the guide";
        for (text, baseline, allowed) in [
            ("https://example.org/Case", 48, true),
            ("https://example.org/case", 48, false),
            ("https://example.org/Case", 45, false),
            ("https://example.org/Case", 49, false),
        ] {
            let mut seq = Sequence::for_request(words);
            let mut args =
                json!({"action":"click","x":123,"y":456,"frame":46,"text":text,"submit":true});
            let step = seq.begin("computer_use", &mut args, &mut None);
            let proof = json!({
                "status":"submitted","browserSearchVerified":true,"sourceFrame":46,
                "baselineFrame":baseline,"frame":49,"sameReceiver":true,"inputEpochMatched":true,
                "evidence":{"uncertain":false}
            });
            assert!(seq.finish_desktop(&step, &proof, false));
            assert_eq!(seq.can_refine(), allowed, "baseline={baseline}, {text}");
        }
    }

    #[test]
    fn fast_lookup_needs_the_host_receipt_and_the_original_users_followup() {
        let task = "Chrome 搜索测试，接着点开第一个结果";
        let combined = json!({"action":"type","frame":10,"text":"test","submit":true});
        let proof = json!({"status":"submitted","frame":11,"browserSearchVerified":true});
        for (words, mut args, receipt) in [
            (
                task,
                combined.clone(),
                json!({"status":"submitted","frame":11}),
            ),
            (
                task,
                combined.clone(),
                json!({"status":"submitted","frame":11,"browserSearchVerified":false}),
            ),
            (
                task,
                combined.clone(),
                json!({"status":"submitted","frame":11,"browserSearchVerified":true,"sameReceiver":false}),
            ),
            (
                task,
                combined.clone(),
                json!({"status":"submitted","frame":11,"browserSearchVerified":true,"sourceFrame":9}),
            ),
            (
                task,
                combined.clone(),
                json!({"status":"submitted","frame":11,"browserSearchVerified":true,"inputEpochMatched":false}),
            ),
            (
                task,
                combined.clone(),
                json!({"status":"submitted","frame":11,"browserSearchVerified":true,"evidence":{"uncertain":true}}),
            ),
            (
                task,
                json!({"action":"press","key_sequence":"enter","frame":10}),
                proof.clone(),
            ),
            (
                task,
                json!({"action":"click","intent":"submit","x":4,"y":20,"frame":10}),
                proof.clone(),
            ),
            ("Send this email.", combined.clone(), proof.clone()),
            (
                "Open https://example.org/Case then click the guide",
                combined.clone(),
                proof.clone(),
            ),
            (
                "Open Google Chrome then click the guide",
                combined.clone(),
                proof.clone(),
            ),
            ("搜索商品，然后提交订单", combined.clone(), proof.clone()),
            (
                "查找商品\n\nComputer Use preferences from the user\nthen click the first result",
                combined.clone(),
                proof.clone(),
            ),
        ] {
            let mut seq = Sequence::for_request(words);
            let step = seq.begin("computer_use", &mut args, &mut None);
            assert!(seq.finish_desktop(&step, &receipt, false));
            assert!(!seq.can_refine(), "{words} {receipt}");
            assert!(!seq.accepts(
                "computer_use",
                &json!({"action":"click","frame":11,"x":1,"y":2})
            ));
        }
    }

    #[test]
    fn fast_browser_search_after_focus_miss_needs_fresh_evidence_and_a_distinct_route() {
        let mut seq = Sequence::for_request("在 Chrome 搜索测试，然后打开第一个结果");
        let mut query = json!({"action":"type","frame":20,"text":"test","submit":true});
        let step = seq.begin("computer_use", &mut query, &mut None);
        let view = |number| View {
            number,
            jpeg: String::new(),
            changed: true,
        };
        assert!(seq.advance(&step, &Err(NO_EDITOR.into()), &view(21)));
        assert!(!seq.accepts("computer_use", &query));
        let mut focus = json!({"action":"press","frame":21,"key_sequence":"ctrl+l"});
        assert!(seq.accepts("computer_use", &focus));
        let step = seq.begin("computer_use", &mut focus, &mut None);
        assert!(seq.advance(&step, &Ok("delivered".into()), &view(22)));
        query["frame"] = json!(22);
        assert!(seq.accepts("computer_use", &query));
        let step = seq.begin("computer_use", &mut query, &mut None);
        assert!(seq.advance(&step, &Ok(SUBMITTED.into()), &view(23)));
        assert!(seq.accepts(
            "computer_use",
            &json!({"action":"click","x":33,"y":88,"frame":23})
        ));
        seq.refine_request("改为草稿，不要发送");
        assert!(!seq.accepts(
            "computer_use",
            &json!({"action":"press","key_sequence":"enter","frame":23})
        ));
    }

    #[test]
    fn draft_lookup_returns_only_after_verified_browser_query_and_never_replays() {
        let words = "查一下价格，切回原来的微信草稿补一句，不要发出去";
        let mut search = json!({"action":"type","frame":10,"text":"product price","submit":true});
        let mut seq = Sequence::for_request(words);
        assert!(seq.accepts("computer_use", &search));
        let step = seq.begin("computer_use", &mut search, &mut None);
        assert!(seq.finish_desktop(
            &step,
            &json!({
                "status":"submitted","browserSearchVerified":true,"frame":11,"screenChanged":true
            }),
            false
        ));
        assert!(seq.can_refine());
        assert!(seq.accepts(
            "computer_use",
            &json!({
                "action":"press","frame":11,"key_sequence":"alt+tab"
            })
        ));
        seq.refine_request("不对，是含税价，改成周五");
        assert!(seq.accepts(
            "computer_use",
            &json!({
                "action":"type","intent":"append","frame":11,"text":"Friday"
            })
        ));
        for args in [
            json!({"action":"press","frame":11,"key_sequence":"enter"}),
            json!({"action":"click","frame":11,"x":2,"y":9,"intent":"submit"}),
            json!({"action":"type","frame":11,"text":"slightly different price","submit":true}),
        ] {
            assert!(!seq.accepts("computer_use", &args), "{args}");
        }
        for (request, verified) in [(words, false), ("Send it once", true)] {
            let mut s = Sequence::for_request(request);
            let step = s.begin("computer_use", &mut search, &mut None);
            assert!(s.finish_desktop(&step, &json!({
                "status":"submitted","browserSearchVerified":verified,"frame":11,"screenChanged":true
            }), false));
            assert!(!s.can_refine());
        }
    }

    #[test]
    fn fast_button_receipt_fences_shifted_click_and_second_submission() {
        let mut seq = Sequence::for_request("send it once");
        let mut args = json!({"action":"click","frame":31,"x":320,"y":150});
        let step = seq.begin("computer_use", &mut args, &mut None);
        assert!(seq.advance(
            &step,
            &Ok(BUTTON_SUBMITTED.into()),
            &View {
                number: 32,
                changed: true,
                jpeg: String::new()
            }
        ));
        assert!(!seq.accepts(
            "computer_use",
            &json!({"action":"click","frame":32,"x":322,"y":150})
        ));
        assert!(!seq.accepts(
            "computer_use",
            &json!({"action":"type","text":"other","submit":true,"frame":32})
        ));
        assert!(submission_label(" Pay now "));
        assert!(!submission_label("View payments"));
    }

    #[test]
    fn fast_commit_is_latched_across_all_encodings_and_views() {
        let attempts = [
            json!({"action":"type","text":"abc","submit":true,"frame":7}),
            json!({"action":"click","text":"xyz","submit":true,"frame":7,"x":6,"y":8}),
            json!({"action":"click","intent":"submit","frame":7,"x":8,"y":10}),
            json!({"action":"press","key_sequence":"enter","frame":7}),
            json!({"action":"press","key_sequence":"ctrl+enter","frame":7}),
        ];
        for first in &attempts {
            let mut s = Sequence::for_request("Send once");
            assert!(s.accepts("computer_use", first), "{first}");
            let step = s.begin("computer_use", &mut first.clone(), &mut None);
            assert!(!s.accepts("computer_use", first));
            assert!(s.finish_desktop(&step, &json!({"status":"input_delivered","frame":8}), false));
            assert!(!s.finish_desktop(&step, &json!({"frame":9}), false));
            let look = s.begin("computer_use", &mut json!({"action":"observe"}), &mut None);
            assert!(s.finish_desktop(&look, &json!({"status":"inspection","frame":9}), false));
            for mut next in attempts.clone() {
                next["frame"] = json!(9);
                assert!(!s.accepts("computer_use", &next), "{first} then {next}");
            }
            assert!(!s.accepts(
                "computer_use",
                &json!({"action":"click","frame":9,"x":9,"y":10})
            ));
        }
    }

    #[test]
    fn fast_local_save_needs_review_and_never_downgrades_a_commit() {
        let mut save = json!({"action":"click","intent":"local_save","frame":80,"x":110,"y":665});
        assert!(sensitive_action("save locally", &save));
        for (request, changed, other) in [
            ("save locally", true, true),
            ("save locally", false, false),
            ("发送消息", true, false),
        ] {
            let mut s = Sequence::for_request(request);
            assert!(s.accepts("computer_use", &save));
            let step = s.begin("computer_use", &mut save, &mut None);
            assert!(s.finish_desktop(
                &step,
                &json!({"status":"input_delivered","frame":81,"screenChanged":changed}),
                false
            ));
            assert!(!s.accepts(
                "computer_use",
                &json!({"action":"click","frame":81,"x":110,"y":665,"confirm_ms":2500})
            ));
            assert_eq!(
                s.accepts(
                    "computer_use",
                    &json!({"action":"click","frame":81,"x":600,"y":810,"intent":"local_save"})
                ),
                other
            );
        }
        for (key, v) in [
            ("click_count", json!(2)),
            ("button", json!("middle")),
            ("modifiers", json!(["ctrl"])),
            ("text", json!("x")),
            ("submit", json!(true)),
        ] {
            let mut bad = save.clone();
            bad[key] = v;
            assert!(!Sequence::for_request("save").accepts("computer_use", &bad));
        }
    }

    #[test]
    fn fast_close_then_new_tab_is_distinct_and_bounded() {
        let mut s =
            Sequence::for_request("用鼠标关掉旧稿这个标签，再新建一个空白标签。保留其他标签。");
        assert!(asks_for_new_tab_after_close(
            "Close the old tab and then open a new tab."
        ));
        assert!(!asks_for_new_tab_after_close("关闭当前标签，不要再关闭。"));
        let mut a = json!({"action":"click","intent":"close","x":500,"y":100,"frame":1});
        let step = s.begin("computer_use", &mut a, &mut None);
        assert!(s.finish_desktop(
            &step,
            &json!({"status":"input_delivered","frame":2,"screenChanged":true}),
            false
        ));
        for bad in [
            json!({"action":"click","x":504,"y":103,"frame":2}),
            json!({"action":"click","x":625,"y":100,"intent":"close","frame":2}),
            json!({"action":"click","x":625,"y":100,"button":"middle","frame":2}),
            json!({"action":"click","x":625,"y":100,"click_count":2,"frame":2}),
            json!({"action":"press","key_sequence":"ctrl+w","frame":2}),
        ] {
            assert!(!s.accepts("computer_use", &bad));
        }
        let mut new_tab = json!({"action":"click","x":625,"y":100,"frame":2});
        assert!(s.accepts("computer_use", &new_tab));
        let add = s.begin("computer_use", &mut new_tab, &mut None);
        assert!(s.finish_desktop(
            &add,
            &json!({"status":"input_delivered","frame":3,"screenChanged":true}),
            false
        ));
        assert!(!s.accepts(
            "computer_use",
            &json!({"action":"click","x":700,"y":100,"frame":3})
        ));
        assert!(close_label("×") && close_label("Close tab Old") && !close_label("＋"));
    }

    #[test]
    fn verified_sequence_chain_fences_only_delivered_or_uncertain_steps() {
        let args = json!({"frame":8,"action":"verified_sequence","commands":[
            {"action":"click","label":"Notes","x":10,"y":50},
            {"action":"click","label":"Search","x":10,"y":120},
            {"action":"type","text":"June"}
        ]});
        for (status, allowed) in [
            ("not_started", true),
            ("withheld", true),
            ("unverified", false),
            ("verified", false),
        ] {
            let mut seq = Sequence::default();
            assert!(seq.accepts("computer_use", &args));
            let step = seq.begin("computer_use", &mut args.clone(), &mut None);
            let data = json!({"sequence":{"steps":[
                {"action":"click","status":"verified"},
                {"action":"click","status":"verified"},
                {"action":"type","status":status}
            ]}});
            assert!(seq.finish_desktop(&step, &data, true));
            seq.refine();
            assert!(!seq.accepts("computer_use", &args));
            assert!(!seq.accepts(
                "computer_use",
                &json!({"action":"click","x":10,"y":50,"frame":20})
            ));
            assert_eq!(
                seq.accepts(
                    "computer_use",
                    &json!({"action":"type","text":"June","frame":20})
                ),
                allowed
            );
        }
    }

    #[test]
    fn verified_sequence_charges_every_named_step_before_dispatch() {
        let mut seq = Sequence::default();
        let mut args = json!({"action":"verified_sequence","frame":1,"commands":
            (0..6).map(|i| json!({"action":"set_text","field":format!("City{i}"),"text":"Rome","x":100,"y":100+i*50})).collect::<Vec<_>>()});
        assert!(seq.accepts("computer_use", &args));
        seq.begin("computer_use", &mut args, &mut None);
        assert_eq!(seq.remaining(), LIMIT - 6);
    }

    #[test]
    fn verified_sequence_form_replay_fence_covers_partial_and_uncertain_writes() {
        let args = json!({"frame":8,"action":"verified_sequence","commands":[
            {"action":"set_text","field":"A","x":10,"y":50,"text":"April"},
            {"action":"set_text","field":"B","x":10,"y":120,"text":"May"},
            {"action":"set_text","field":"C","x":10,"y":180,"text":"June"}
        ]});
        let mut seq = Sequence::default();
        assert!(seq.accepts("computer_use", &args));
        let step = seq.begin("computer_use", &mut args.clone(), &mut None);
        assert_eq!(seq.remaining(), LIMIT - 3);
        let data = json!({"sequence":{"steps":[
            {"action":"set_text","status":"verified"},
            {"action":"set_text","status":"unverified"},
            {"action":"set_text","status":"not_started"}
        ]}});
        assert!(seq.finish_desktop(&step, &data, true));
        seq.refine();
        assert!(!seq.accepts("computer_use", &args));
        for (value, allowed) in [("April", false), ("May", false), ("June", true)] {
            let retry = json!({"action":"type","frame":15,"text":value});
            assert_eq!(seq.accepts("computer_use", &retry), allowed);
        }
    }

    #[test]
    fn fast_close_and_field_limits_are_target_aware() {
        assert_eq!(close_limit("麻烦你帮我关闭最后十二个标签页。"), 12);
        assert_eq!(close_limit("不要关闭十二个标签页"), 1);
        assert_eq!(close_limit("关闭二十五个标签页"), 1);
        let mut s = Sequence::for_request("close the tab");
        let mut a = json!({"action":"click","intent":"close","x":1,"y":1,"frame":42});
        assert!(s.accepts("computer_use", &a));
        let step = s.begin("computer_use", &mut a, &mut None);
        assert!(s.finish_desktop(
            &step,
            &json!({"status":"input_delivered","frame":43,"screenChanged":true}),
            false
        ));
        assert!(!s.accepts(
            "computer_use",
            &json!({"action":"press","frame":43,"key_sequence":"alt+f4"})
        ));
        assert!(!s.accepts(
            "computer_use",
            &json!({"action":"click","frame":43,"x":2,"y":1})
        ));
        s.reset();
        s.focus(Some(blake3::hash(b"first")));
        let mut edit = json!({"action":"type","text":"fixture","frame":44});
        let step = s.begin("computer_use", &mut edit, &mut None);
        assert!(s.finish_desktop(&step, &json!({"status":"field_filled","frame":45}), false));
        edit["frame"] = json!(45);
        assert!(!s.accepts("computer_use", &edit));
        s.focus(Some(blake3::hash(b"second")));
        assert!(s.accepts("computer_use", &edit));
    }

    #[test]
    fn fast_desktop_menu_transition_requires_a_trusted_click_and_exact_readback() {
        let view = View {
            number: 20,
            changed: true,
            jpeg: String::new(),
        };
        let meta = json!({"frame":20,"baselineFrame":19,"backend":"desktop_gdi","sameView":true,
            "sameReceiver":false,"clickTransitionVerified":true,"clickTransition":"menu","inputEpochMatched":true});
        let check = |m: &Value| readback_evidence("input_delivered", Some(19), &view, m, true);
        let proof = check(&meta);
        assert_eq!(proof["uncertain"], false);
        assert_eq!(proof["viewCheck"], "menu");
        assert_eq!(proof["effectVerified"], false);
        for field in [
            "frame",
            "baselineFrame",
            "backend",
            "sameView",
            "clickTransitionVerified",
            "clickTransition",
            "inputEpochMatched",
        ] {
            let mut missing = meta.clone();
            missing[field] = Value::Null;
            assert_eq!(check(&missing)["uncertain"], true, "{field}");
        }
        for (status, click) in [
            ("submitted", true),
            ("input_delivered", false),
            ("field_filled", true),
        ] {
            assert_eq!(
                readback_evidence(status, Some(19), &view, &meta, click)["uncertain"],
                true
            );
        }
        let mut same = meta.clone();
        same["sameReceiver"] = json!(true);
        same["clickTransitionVerified"] = json!(false);
        let still = View {
            changed: false,
            ..view
        };
        assert_eq!(
            readback_evidence("input_delivered", Some(19), &still, &same, true)["viewCheck"],
            "no_visible_change"
        );
    }

    #[test]
    fn fast_effect_needs_receiver_epoch_and_correlated_frame() {
        let mut meta =
            json!({"baselineFrame":1,"frame":2,"sameReceiver":true,"inputEpochMatched":true});
        assert!(matched_view("input_delivered", 2, &meta));
        assert!(!matched_view("input_delivered", 3, &meta));
        for key in ["sameReceiver", "inputEpochMatched"] {
            meta[key] = json!(false);
            let proof = evidence(
                "input_delivered",
                matched_view("input_delivered", 2, &meta),
                true,
            );
            assert_eq!(proof["effectObserved"], false);
            assert_eq!(proof["uncertain"], true);
            meta[key] = json!(true);
        }
        assert!(!matched_view("window_switched", 2, &meta));
        meta["foregroundVerified"] = json!(true);
        assert!(matched_view("window_switched", 2, &meta));
    }

    #[test]
    fn fast_desktop_taskbar_handoff_requires_matching_shell_and_input_evidence() {
        let view = View {
            number: 43,
            changed: true,
            jpeg: String::new(),
        };
        let mut meta = json!({"backend":"desktop_gdi","frame":43,"baselineFrame":42,
            "sameView":true,"inputEpochMatched":true,"sameReceiver":true,"foregroundChanged":true,
            "shellClickSource":"taskbar","shellTransition":"tray"});
        let check = |m: &Value| readback_evidence("input_delivered", Some(42), &view, m, true);
        for panel in ["tray", "shell_panel", "start", "search"] {
            meta["shellTransition"] = json!(panel);
            let proof = check(&meta);
            assert_eq!(proof["viewCheck"], "shell_transition");
            assert_eq!(proof["uncertain"], false);
            assert_eq!(proof["effectVerified"], false);
        }
        for field in [
            "shellClickSource",
            "shellTransition",
            "inputEpochMatched",
            "baselineFrame",
            "sameView",
        ] {
            let mut missing = meta.clone();
            missing[field] = Value::Null;
            assert_eq!(check(&missing)["uncertain"], true, "{field}");
        }
        meta["shellTransition"] = json!("unrelated_app");
        assert_eq!(check(&meta)["uncertain"], true);
        meta["shellTransition"] = json!("shell_panel");
        meta["sameReceiver"] = json!(false);
        meta["shellClickSource"] = Value::Null;
        let keyed = readback_evidence("input_delivered", Some(42), &view, &meta, false);
        assert_eq!(keyed["viewCheck"], "shell_transition");
        assert_eq!(check(&meta)["uncertain"], true);
    }

    #[test]
    fn fast_desktop_review_wait_is_separate_from_the_native_step_deadline() {
        for (elapsed, advances) in [(Some(350), true), (Some(31_000), false), (None, false)] {
            let mut sequence = Sequence::for_request("Click the taskbar icon");
            let mut click = json!({"action":"click","frame":14,"x":500,"y":990});
            let mut step = sequence.begin("computer_use", &mut click, &mut None);
            step.started -= Duration::from_secs(45);
            let data = json!({"status":"input_delivered","elapsedMs":elapsed,"frame":15,"screenChanged":true});
            assert_eq!(sequence.finish_desktop(&step, &data, false), advances);
            assert!(!sequence.accepts("computer_use", &click));
        }
    }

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
            &json!({"frame":LIMIT+1,"action":"click","x":50,"y":60})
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
            assert_eq!(report["evidence"]["effectObserved"], false);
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
                    changed && chord != "enter"
                );
                if chord == "enter" {
                    // Even a changed view cannot authorize a second commit.
                    assert!(seq.accepts("computer_use", &json!({"action":"look","view":"active"})));
                    assert!(!seq.accepts(
                        "computer_use",
                        &json!({"action":"click","frame":2,"x":1,"y":1})
                    ));
                    seq.reset();
                }
                let mut utterance = Some(("same".to_owned(), "继续".to_owned()));
                let mut app = json!({"action":"press","key_sequence":"win","frame":2});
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
