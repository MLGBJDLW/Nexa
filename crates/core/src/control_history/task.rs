//! Verified progress belongs to the task. Gestures, arguments and grants
//! belong to one request only. Never reconstruct input from this checklist.
use super::*;

/// The controller owns observation scheduling and termination, but can
/// never produce a gesture, carry a grant or silently activate another turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Drive {
    Observe,
    Replan,
    Pause,
    Report,
}

impl Drive {
    pub(crate) fn stage(self) -> &'static str {
        match self {
            Self::Observe => "control_task_observe",
            Self::Replan => "control_task_advanced",
            Self::Pause => "control_task_paused",
            Self::Report => "control_task_matched",
        }
    }
}

impl Note {
    /// The controller schedules at most one read per newly matched prefix.
    /// Calling this with an unchanged checkpoint must never schedule work.
    pub(crate) fn advance(&self, previous: &Self, fresh_view: bool) -> Option<Drive> {
        if previous.uncertain || previous.task.paused || !previous.task.pending() {
            return None;
        }
        if self.uncertain || self.task.paused {
            return Some(Drive::Pause);
        }
        if self.task.position() <= previous.task.position() {
            return None;
        }
        Some(if !self.task.pending() {
            Drive::Report
        } else if fresh_view {
            Drive::Replan
        } else {
            Drive::Observe
        })
    }
}

pub(crate) fn request_body(words: &str) -> &str {
    words
        .split_once("\n\nComputer Use preferences from the user\n")
        .map_or(words, |(request, _)| request)
}

#[derive(Debug, Serialize, Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Operation {
    Open,
    Click,
    Type,
    Scroll,
    Drag,
    Move,
    Field,
    Tab,
    ReverseTab,
}

/// These are progress hints for an explicit sequence, never a command parser.
fn requested(words: &str) -> Vec<Operation> {
    use crate::tools::verified_sequence::{explicit_assignments, explicit_chain, ChainAction};
    if words.len() > 4096
        || crate::nexa_mode::restrict_gestures(words)
        || crate::nexa_mode::observation_only(words)
        || crate::nexa_mode::guidance_only(words)
    {
        return Vec::new();
    }
    let words = request_body(words);
    if let Some((_, count)) = explicit_scroll(words) {
        return vec![Operation::Scroll; count];
    }
    if let Some(fields) = explicit_assignments(words) {
        return vec![Operation::Field; fields.len()];
    }
    if let Some(actions) = explicit_chain(words) {
        return actions
            .into_iter()
            .map(|action| match action {
                ChainAction::Click(_) => Operation::Click,
                ChainAction::Type(_) => Operation::Type,
            })
            .collect();
    }
    let text = words.to_lowercase();
    if text.contains(['?', '？', '`'])
        || crate::live_analysis::control_session::sensitive_words(words)
        || [
            "不要",
            "如果",
            "取消",
            "禁止",
            "除非",
            "请勿",
            "别",
            "等我",
            "关闭",
            "确认",
            "回车",
            "按键",
            "等一下",
            "直到",
            "等到",
            "先停",
            "don't",
            "do not",
            "if ",
            "unless ",
            "without ",
            "wait for ",
            "close ",
            "confirm ",
            "until ",
            "stop ",
            "except ",
            "cancel ",
            "not ",
        ]
        .iter()
        .any(|s| text.contains(s))
    {
        return Vec::new();
    }
    // Only complete clauses become progress hints. A separator inside a
    // quoted field leaves an unmatched quote and rejects the whole chain.
    static SPLIT: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(?i)(?:[,，;；。\r\n]+[ \t]*(?:然后|接着|随后|最后|再|下一步|and then |then |next |finally |and )?|[ \t]+(?:and then|then|and|next|finally|after that)[ \t]+|然后|接着|随后|最后)").unwrap()
    });
    static PREFIX: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(
            r"^(?:[-*•]|[0-9]{1,2}[.、)）]|第[一二三四五六七八九十0-9]{1,3}步[:：]?)[ \t]*",
        )
        .unwrap()
    });
    // Spoken Chinese often omits both punctuation and 然后. Split only
    // before an explicit second verb. Quoted fragments still have to pass
    // the balanced-argument check below, and a bare 再 is never a command.
    static AGAIN: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"再[ \t]*(?:点击|单击|点按|点开|点|选择|选中|输入|键入|滚动|拖动|拖拽|移动到|移到|按下?[ \t]*(?:shift\+)?tab|[向往][上下][滚滑])").unwrap()
    });
    let steps: Option<Vec<_>> = SPLIT
        .split(text.trim().trim_end_matches(['.', '。', '；', ';']))
        .flat_map(|part| {
            let mut start = 0;
            AGAIN
                .find_iter(part)
                .map(|m| m.start())
                .filter(move |&at| !part[..at].trim().is_empty())
                .chain(std::iter::once(part.len()))
                .map(move |end| {
                    let piece = &part[start..end];
                    start = end;
                    piece
                })
        })
        .map(|part| {
            let stripped = PREFIX.replace(part.trim(), "");
            let part = stripped
                .trim_start_matches("请帮我")
                .trim_start_matches("帮我")
                .trim_start_matches('请')
                .trim_start_matches("please ")
                .trim_start_matches("首先")
                .trim_start_matches('先')
                .trim_start_matches("first ")
                .trim_start_matches("再")
                .trim_start();
            match part {
                "press tab" | "按tab" | "按 tab" | "按下tab" | "按下 tab" => {
                    return Some(Operation::Tab)
                }
                "press shift+tab" | "按shift+tab" | "按 shift+tab" | "按下shift+tab"
                | "按下 shift+tab" => return Some(Operation::ReverseTab),
                _ if part.contains("press ") || part.contains("按下") => return None,
                _ => {}
            }
            [
                ("打开", Operation::Open),
                ("open ", Operation::Open),
                ("切换到", Operation::Open),
                ("switch to ", Operation::Open),
                ("点击", Operation::Click),
                ("单击", Operation::Click),
                ("点开", Operation::Click),
                ("选择", Operation::Click),
                ("选中", Operation::Click),
                ("聚焦", Operation::Click),
                ("点按", Operation::Click),
                ("点一下", Operation::Click),
                ("点", Operation::Click),
                ("click ", Operation::Click),
                ("tap ", Operation::Click),
                ("select ", Operation::Click),
                ("focus ", Operation::Click),
                ("滚动", Operation::Scroll),
                ("向下滚", Operation::Scroll),
                ("向上滚", Operation::Scroll),
                ("往下滚", Operation::Scroll),
                ("往上滚", Operation::Scroll),
                ("向下滑", Operation::Scroll),
                ("向上滑", Operation::Scroll),
                ("scroll ", Operation::Scroll),
                ("拖动", Operation::Drag),
                ("拖拽", Operation::Drag),
                ("drag ", Operation::Drag),
                ("移动到", Operation::Move),
                ("移到", Operation::Move),
                ("鼠标移到", Operation::Move),
                ("悬停在", Operation::Move),
                ("move to ", Operation::Move),
                ("move the pointer to ", Operation::Move),
                ("hover over ", Operation::Move),
                ("输入", Operation::Type),
                ("键入", Operation::Type),
                ("type ", Operation::Type),
            ]
            .into_iter()
            .find_map(|(verb, op)| {
                let value = part.strip_prefix(verb)?.trim();
                let value = [('「', '」'), ('“', '”'), ('"', '"')]
                    .into_iter()
                    .find_map(|(a, b)| value.strip_prefix(a)?.strip_suffix(b))
                    .unwrap_or(value);
                (!value.trim().is_empty() && !value.contains(['"', '「', '」', '“', '”']))
                    .then_some(op)
            })
        })
        .collect();
    steps
        .filter(|s| (2..=24).contains(&s.len()))
        .unwrap_or_default()
}

/// Exact literals only. A scroll count in a title, an embedded instruction
/// or an instruction to scroll *until* a condition never grants a batch.
pub(crate) fn explicit_scroll(words: &str) -> Option<(&'static str, usize)> {
    if words.len() > 100 || words.contains(['\n', '\r']) {
        return None;
    }
    let text = words
        .trim()
        .trim_end_matches(['。', '.'])
        .to_ascii_lowercase();
    let body = ["请帮我", "帮我", "请", "please "]
        .iter()
        .find_map(|p| text.strip_prefix(p))
        .unwrap_or(&text)
        .trim();
    let (direction, tail) = [
        ("向下滚动", "scroll_forward"),
        ("向上滚动", "scroll_backward"),
        ("scroll down ", "scroll_forward"),
        ("scroll up ", "scroll_backward"),
    ]
    .iter()
    .find_map(|(prefix, action)| Some((*action, body.strip_prefix(prefix)?)))?;
    let count = match tail.trim() {
        "两次" | "二次" | "2次" | "twice" | "two times" | "2 times" => 2,
        "三次" | "3次" | "three times" | "3 times" => 3,
        _ => return None,
    };
    Some((direction, count))
}

/// A confirmed accessibility event can be stronger than a pixel delta
/// (for example, a focused empty editor without a visible caret yet).
pub(super) fn verified_phone_event(result: &Value) -> bool {
    result["verified"] == true
        && matches!(
            (
                result["inputMethod"].as_str(),
                result["nativeEffect"].as_str()
            ),
            (
                Some("accessibility_click" | "accessibility_click_ancestor"),
                Some("target_clicked" | "editor_focused" | "selection_changed")
            ) | (Some("accessibility_scroll"), Some("target_scrolled"))
        )
}

/// Only positive no-delivery evidence can buy a fresh inspection. A
/// timeout, a withheld batch and a cancellation never qualify.
pub(crate) fn retryable_desktop_read(a: &Value) -> bool {
    let evidence = &a["data"]["evidence"];
    a["sideEffect"] == "not_started"
        && a.get("sequence").is_none()
        && a["actionOutcomeUnknown"] != true
        && evidence["delivery"] == "not_sent"
        && evidence["uncertain"] == false
        && matches!(
            a["code"].as_str(),
            Some(
                "computer_observation_stale"
                    | "computer_target_occluded"
                    | "desktop_capture_busy"
                    | "desktop_observation_superseded"
            )
        )
}

#[derive(Debug, Serialize, Deserialize, Clone, Default, PartialEq)]
#[serde(default)]
pub(crate) struct Checklist {
    steps: Vec<Operation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    request_hash: Option<String>,
    verified: usize,
    pub(super) paused: bool,
    pub(crate) resumed: bool,
}

impl Checklist {
    /// The typed workflow accepts only navigation within a pinned receiver.
    /// A model cannot change the class of the next authorized operation.
    pub(crate) fn workflow_navigation(&self) -> bool {
        (2..=24).contains(&self.steps.len())
            && self.steps.iter().all(|op| {
                matches!(
                    op,
                    Operation::Click
                        | Operation::Move
                        | Operation::Scroll
                        | Operation::Drag
                        | Operation::Type
                        | Operation::Tab
                        | Operation::ReverseTab
                )
            })
    }

    pub(crate) fn workflow_action(&self) -> Option<&'static str> {
        match self.steps.get(self.verified)? {
            Operation::Click => Some("click"),
            Operation::Move => Some("move"),
            Operation::Scroll => Some("scroll"),
            Operation::Drag => Some("drag"),
            Operation::Type => Some("type"),
            Operation::Tab | Operation::ReverseTab => Some("press"),
            _ => None,
        }
    }

    pub(crate) fn workflow_key(&self) -> Option<&'static str> {
        match self.steps.get(self.verified)? {
            Operation::Tab => Some("tab"),
            Operation::ReverseTab => Some("shift+tab"),
            _ => None,
        }
    }

    pub(crate) fn start(words: &str) -> Self {
        let steps = requested(words);
        Self {
            request_hash: (!steps.is_empty()).then(|| request_hash(request_body(words))),
            steps,
            ..Default::default()
        }
    }

    pub(crate) fn pending(&self) -> bool {
        self.verified < self.steps.len()
    }

    pub(crate) fn can_continue(&self) -> bool {
        self.pending() && !self.paused && self.verified > 0
    }

    pub(crate) fn position(&self) -> usize {
        self.verified
    }
    pub(crate) fn remaining(&self) -> usize {
        self.steps.len().saturating_sub(self.verified)
    }

    pub(crate) fn paused(&self) -> bool {
        self.paused
    }
    pub(crate) fn advances(&self, previous: &Self) -> bool {
        !self.paused
            && !previous.paused
            && self.request_hash == previous.request_hash
            && self.steps == previous.steps
            && self.resumed == previous.resumed
            && self.verified == previous.verified + 1
    }

    pub(crate) fn pause(&mut self) {
        if self.pending() {
            self.paused = true;
        }
    }

    fn accept(&mut self, operation: Operation) {
        if self.steps.get(self.verified) == Some(&operation) {
            self.verified += 1;
        }
    }

    pub(crate) fn observe(&mut self, args: &Value, artifacts: &Value, error: bool) {
        if !self.pending() || self.paused {
            return;
        }
        let phone = &artifacts["result"];
        if error
            && (retryable_desktop_read(artifacts)
                || (artifacts["kind"] == "phoneObservation"
                    && artifacts["sideEffect"] == "not_started"
                    && artifacts.get("sequence").is_none()
                    && phone["actionPerformed"] == false
                    && phone["retryable"] == true
                    && phone["actionOutcomeUnknown"] != true
                    && matches!(
                        phone["code"]
                            .as_str()
                            .or_else(|| artifacts["code"].as_str()),
                        Some("stale_observation" | "ui_unavailable" | "control_busy")
                    )))
        {
            return;
        }
        // A stale preflight can be corrected against the fresh replacement
        // view. Never convert a rejected proposal into a completed gesture.
        if error
            && artifacts["sideEffect"] == "not_started"
            && artifacts.get("sequence").is_none()
            && artifacts["actionOutcomeUnknown"] != true
            && artifacts["result"]["actionOutcomeUnknown"] != true
            && artifacts["data"]["evidence"]["uncertain"] != true
            && matches!(
                artifacts["data"]["evidence"]["delivery"].as_str(),
                None | Some("not_sent")
            )
            && matches!(
                artifacts["code"].as_str(),
                Some(
                    "computer_observation_stale"
                        | "invalid_tool_request"
                        | "computer_target_occluded"
                )
            )
        {
            return;
        }
        if let Some(batch) = artifacts.get("sequence") {
            let Some(summary) = BatchProgress::read(batch) else {
                self.paused = true;
                return;
            };
            for row in batch["steps"]
                .as_array()
                .unwrap()
                .iter()
                .take(summary.verified as usize)
            {
                match (row["action"].as_str(), row["check"].as_str()) {
                    (Some("set_text"), Some("field_value_matched")) => {
                        self.accept(Operation::Field)
                    }
                    (Some("click"), Some("editor_focus_matched" | "selection_matched")) => {
                        self.accept(Operation::Click)
                    }
                    (Some("type"), Some("field_value_matched")) => self.accept(Operation::Type),
                    (Some("move"), Some("cursor_at_target")) => self.accept(Operation::Move),
                    (Some("scroll"), Some("scroll_region_changed"))
                    | (Some("scroll_forward" | "scroll_backward"), Some("same_pane_scrolled")) => {
                        self.accept(Operation::Scroll)
                    }
                    (Some("screenshot"), Some("fresh_screenshot")) => {}
                    _ => {
                        self.paused = true;
                        return;
                    }
                }
            }
            self.paused = error || summary.unverified > 0 || summary.withheld > 0;
            return;
        }
        if artifacts["kind"] == "phoneObservation" {
            let result = &artifacts["result"];
            if error || result["code"].is_string() || result["actionOutcomeUnknown"] == true {
                self.paused = true;
                return;
            }
            if result["actionPerformed"] != true {
                return;
            }
            // A fresh, same-app native receipt is required even if Android
            // accepted dispatch. A transport acknowledgement alone is not
            // evidence that this action changed its intended receiver.
            if result["actionAccepted"] != true
                || result["actionOutcomeUnknown"] != false
                || result["deviceId"] != args["deviceId"]
                || result["deviceId"].as_str().is_none_or(str::is_empty)
                || result["containsSensitiveFields"] == true
                || result["observationPending"] == true
                || result["packageName"] != args["packageName"]
                || !result["packageName"]
                    .as_str()
                    .is_some_and(|s| !s.is_empty())
                || !result["observationId"]
                    .as_str()
                    .is_some_and(|s| !s.is_empty() && args["observationId"] != s)
                || (args["action"] != "open_app"
                    && !args["observationId"]
                        .as_str()
                        .is_some_and(|s| !s.is_empty()))
            {
                self.paused = true;
                return;
            }
            let changed = result["screenChanged"] == true || verified_phone_event(result);
            match (args["action"].as_str(), result["inputMethod"].as_str()) {
                (Some("open_app"), Some("package_intent")) if result["verified"] == true => {
                    self.accept(Operation::Open)
                }
                (
                    Some("scroll_forward" | "scroll_backward"),
                    Some("accessibility_scroll" | "swipe"),
                ) if changed => self.accept(Operation::Scroll),
                (
                    Some("click" | "tap"),
                    Some("accessibility_click" | "accessibility_click_ancestor" | "tap"),
                ) if changed && args["tapCount"].as_u64().unwrap_or(1) == 1 => {
                    self.accept(Operation::Click)
                }
                (Some("set_text"), Some("accessibility_set_text" | "native_input_connection"))
                    if result["textMatched"] == true && result["verified"] == true =>
                {
                    if self.steps.get(self.verified) == Some(&Operation::Field) {
                        self.accept(Operation::Field)
                    } else {
                        self.accept(Operation::Type)
                    }
                }
                _ => self.paused = true,
            }
            return;
        }
        let data = &artifacts["data"];
        let evidence = &data["evidence"];
        if error || evidence["uncertain"] == true || artifacts["actionOutcomeUnknown"] == true {
            self.paused = true;
            return;
        }
        let check = data["taskCheck"].as_str();
        let pointer = &data["pointerDispatch"];
        let local_check = evidence["effectObserved"] == true
            && data["sameReceiver"] == true
            && data["sameView"] == true
            && data["foregroundChanged"] == false
            && data["sourceFrame"] == args["frame"]
            && data["baselineFrame"] == args["frame"]
            && args["frame"]
                .as_u64()
                .zip(data["frame"].as_u64())
                .is_some_and(|(source, next)| source > 0 && next > source)
            && match (args["action"].as_str(), check) {
                (Some("move"), Some("cursor_at_target")) => {
                    data["status"] == "input_delivered"
                        && pointer["action"] == "move"
                        && pointer["requestedDelivered"] == true
                        && pointer["incompleteBatch"] == false
                }
                (Some("type"), Some("field_value_matched")) => {
                    data["status"] == "field_filled"
                        && data["focusChanged"] == false
                        && args["text"].as_str().is_some_and(|s| !s.is_empty())
                }
                _ => false,
            };
        if evidence["delivery"] != "delivered"
            || evidence["uncertain"] != false
            || data["inputEpochMatched"] != true
            || data["status"] == "hover_withheld"
            || evidence["viewCheck"] == "unconfirmed_receiver"
            || (evidence["viewCheck"] == "no_visible_change" && !local_check)
        {
            return;
        }
        let verified = evidence["effectVerified"] == true;
        let changed_target =
            evidence["effectObserved"] == true && data["targetRegionChanged"] == true;
        let transition = evidence["effectObserved"] == true
            && matches!(
                evidence["viewCheck"].as_str(),
                Some(
                    "selection_changed"
                        | "menu"
                        | "menu_closed"
                        | "popup"
                        | "popup_closed"
                        | "menu_changed"
                        | "focus_changed"
                        | "foreground"
                        | "shell_transition"
                )
            );
        match args["action"].as_str() {
            Some("open_app" | "switch_app" | "activate_installed")
                if verified && data["foregroundVerified"] == true =>
            {
                self.accept(Operation::Open)
            }
            Some("click") if verified || transition || changed_target => {
                self.accept(Operation::Click);
                if data["status"] == "field_filled" && verified {
                    self.accept(Operation::Type);
                }
            }
            Some("type") if verified || local_check => self.accept(Operation::Type),
            Some("press")
                if self.workflow_key().is_some()
                    && args["key_sequence"].as_str() == self.workflow_key()
                    && data["sameReceiver"] == true
                    && data["foregroundChanged"] == false
                    && data["focusChanged"] == true
                    && evidence["effectObserved"] == true =>
            {
                self.verified += 1;
            }
            Some("scroll") if changed_target => self.accept(Operation::Scroll),
            Some("drag") if verified || changed_target => self.accept(Operation::Drag),
            Some("move") if verified || local_check => self.accept(Operation::Move),
            _ => {}
        }
    }

    pub(crate) fn prompt(&self) -> String {
        let remaining = self.steps.get(self.verified..).unwrap_or_default();
        format!("The host matched {} of {} requested operations. Remaining operation classes in order: {remaining:?}. Reconcile with the current request and a fresh observation. Continue only the outstanding authorized work. Never replay an earlier effect. If blocked or the evidence is inconclusive, report the blocker.", self.verified, self.steps.len())
    }
}

pub(crate) fn resume_request(words: &str) -> bool {
    matches!(
        request_body(words).trim().to_lowercase().as_str(),
        "继续"
            | "继续上次任务"
            | "继续之前的任务"
            | "继续未完成的步骤"
            | "繼續"
            | "繼續上次任務"
            | "continue"
            | "continue the previous task"
            | "resume the previous task"
            | "resume"
    )
}

fn request_hash(words: &str) -> String {
    blake3::hash(words.as_bytes()).to_hex().to_string()
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq)]
pub(crate) struct LookupBinding {
    pub(crate) origin: String,
    request_hash: String,
    outcome: crate::nexa_mode::LookupOutcome,
}

impl LookupBinding {
    pub(crate) fn new(origin: &str, words: &str, outcome: crate::nexa_mode::LookupOutcome) -> Self {
        Self {
            origin: origin.into(),
            request_hash: request_hash(request_body(words).trim()),
            outcome,
        }
    }
}

/// Read the exact originating user message, never a tool record, the
/// conversation summary or the five-turn display history. A checkpoint
/// contains only the binding and progress, never a replayable command.
pub(crate) fn original_request(
    conn: &rusqlite::Connection,
    chat: &str,
    turn: &str,
    note: &Note,
) -> Result<Option<String>, CoreError> {
    let origin = note.task_id.as_deref().unwrap_or(turn);
    if !chat.starts_with("fast-control-")
        || note.uncertain
        || note.task.paused()
        || !note.task.pending()
        || note.task.resumed != (origin != turn)
    {
        return Ok(None);
    }
    let Some(original) = bound_user_request(conn, chat, turn, origin, false)? else {
        return Ok(None);
    };
    Ok(
        (note.task.request_hash.as_deref() == Some(request_hash(&original).as_str()))
            .then_some(original),
    )
}

fn bound_user_request(
    conn: &rusqlite::Connection,
    chat: &str,
    turn: &str,
    origin: &str,
    lookup: bool,
) -> Result<Option<String>, CoreError> {
    let Some((msg,stored)) = conn.query_row(
        "SELECT m.id,m.content FROM agent_task_runs c
         JOIN messages u ON u.id=c.user_message_id AND u.conversation_id=c.conversation_id
         JOIN agent_task_runs p ON p.turn_id=?3 AND p.conversation_id=c.conversation_id
         JOIN conversation_turns t ON t.id=p.turn_id AND t.conversation_id=p.conversation_id
         JOIN messages m ON m.id=p.user_message_id AND m.id=t.user_message_id AND m.conversation_id=p.conversation_id
         WHERE c.conversation_id=?1 AND c.turn_id=?2 AND m.role='user' AND u.role='user'
         AND m.display_artifact_kind='fastComputerUse' AND u.display_artifact_kind='fastComputerUse'
         AND (p.id=c.id OR (m.sort_order<u.sort_order AND p.finished_at IS NOT NULL))
         AND (?4=0 OR (p.status='completed' AND c.status='running' AND c.finished_at IS NULL
              AND unixepoch() - unixepoch(p.finished_at) BETWEEN 0 AND 1800))
         AND p.model IS c.model AND p.provider IS c.provider AND p.privacy_revision=c.privacy_revision
         AND json_extract(m.artifacts_json,'$.computerUseModel','$.computerUseSurface','$.pairedTargetId','$.controlSurface')
          IS json_extract(u.artifacts_json,'$.computerUseModel','$.computerUseSurface','$.pairedTargetId','$.controlSurface')",
        params![chat,turn,origin,lookup],
        |r| Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?)),
    ).optional()? else { return Ok(None) };
    Ok(Some(super::load(chat, &msg, "content", stored)?))
}

fn previous_control_turn(
    db: &rusqlite::Connection,
    chat: &str,
    turn: &str,
    lookup: bool,
) -> Result<Option<String>, CoreError> {
    Ok(db.query_row(
        "SELECT p.turn_id FROM agent_task_runs c JOIN messages m ON m.id=c.user_message_id
         JOIN messages u ON u.id=(SELECT id FROM messages WHERE conversation_id=?1 AND role='user'
           AND sort_order<m.sort_order ORDER BY sort_order DESC,rowid DESC LIMIT 1)
         JOIN agent_task_runs p ON p.user_message_id=u.id AND p.conversation_id=c.conversation_id
         WHERE c.conversation_id=?1 AND c.turn_id=?2 AND m.conversation_id=?1
         AND m.display_artifact_kind='fastComputerUse' AND u.display_artifact_kind='fastComputerUse'
         AND p.finished_at IS NOT NULL AND c.model IS p.model AND c.provider IS p.provider
         AND p.privacy_revision=c.privacy_revision
         AND (?3=0 OR (p.status='completed' AND p.rowid=(SELECT max(rowid) FROM agent_task_runs
            WHERE conversation_id=?1 AND rowid<c.rowid)
            AND NOT EXISTS(SELECT 1 FROM agent_task_runs WHERE conversation_id=?1 AND rowid>c.rowid)
            AND NOT EXISTS(SELECT 1 FROM conversations WHERE id=?1 AND (archived_at IS NOT NULL OR project_id IS NOT NULL))))
         AND json_extract(m.artifacts_json,'$.computerUseModel','$.computerUseSurface','$.pairedTargetId','$.controlSurface')
          IS json_extract(u.artifacts_json,'$.computerUseModel','$.computerUseSurface','$.pairedTargetId','$.controlSurface')
         ORDER BY p.rowid DESC LIMIT 1",
        params![chat,turn,lookup],|r| r.get(0)).optional()?)
}

impl Database {
    /// Recover only the topic of the immediately preceding verified lookup.
    /// Both its original request and any intervening nudge must belong to
    /// this actor and privacy scope. Time is measured from the first run,
    /// so repeated follow-ups cannot indefinitely extend an old objective.
    pub(crate) fn previous_screen_lookup(
        &self,
        chat: &str,
        turn: &str,
        followup: crate::nexa_mode::ScreenFollowup,
    ) -> Result<Option<(String, String)>, CoreError> {
        if !chat.starts_with("fast-control-") {
            return Ok(None);
        }
        let db = self.conn();
        let Some(prior) = previous_control_turn(&db, chat, turn, true)? else {
            return Ok(None);
        };
        let Some(binding) = read_note(&db, chat, &prior)?
            .filter(|n| !n.uncertain && !n.task.paused() && !n.task.pending())
            .and_then(|n| n.lookup)
            .filter(|binding| followup.permits(binding.outcome))
        else {
            return Ok(None);
        };
        let Some(words) = bound_user_request(&db, chat, turn, &binding.origin, true)? else {
            return Ok(None);
        };
        if request_hash(words.trim()) != binding.request_hash
            || !crate::nexa_mode::screen_goal(&words)
        {
            return Ok(None);
        }
        Ok(Some((binding.origin, words)))
    }

    pub(crate) fn resume_control_objective(
        &self,
        chat: &str,
        turn: &str,
        note: &Note,
    ) -> Result<String, CoreError> {
        original_request(&self.conn(), chat, turn, note)?.ok_or_else(|| {
            CoreError::InvalidInput(
                "The original control request could not be verified. Specify the remaining steps."
                    .into(),
            )
        })
    }

    /// The immediately preceding control request must match the same host,
    /// account, model and target. Never skip backwards over a newer request.
    pub(crate) fn previous_control_progress(
        &self,
        chat: &str,
        turn: &str,
        words: &str,
    ) -> Result<Option<Note>, CoreError> {
        if !chat.starts_with("fast-control-") || !resume_request(words) {
            return Ok(None);
        }
        let db = self.conn();
        let prior = previous_control_turn(&db, chat, turn, false)?;
        let Some(prior) = prior else { return Ok(None) };
        let Some(mut note) =
            read_note(&db, chat, &prior)?.filter(|n| n.task.pending() || n.uncertain)
        else {
            return Ok(None);
        };
        note.task_id.get_or_insert(prior);
        note.task.resumed = true;
        // An uncertain action remains fenced until the user clarifies it.
        note.task.paused = note.uncertain;
        Ok(Some(note))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn phone_batch(action: &str, second: &str) -> Value {
        let complete = second == "verified";
        let mut steps =
            vec![json!({"action":action,"status":"verified","check":"same_pane_scrolled"})];
        if complete {
            steps.push(steps[0].clone());
            steps.push(
                json!({"action":"screenshot","status":"verified","check":"fresh_screenshot"}),
            );
        } else {
            steps.push(json!({"action":action,"status":second}));
            steps.push(json!({"action":"screenshot","status":"not_started"}));
        }
        json!({"sequence":{"kind":"navigation","steps":steps,"total":3,"completed":if complete {3} else {1},"replay":false}})
    }

    #[test]
    fn control_task_driver_schedules_only_verified_fresh_local_steps() {
        let note = Note {
            task: Checklist::start("open Calendar then tap More then type June"),
            ..Default::default()
        };
        assert_eq!(note.task.remaining(), 3);
        let update = |previous: &Note, action: &str, method: &str, id: &str| {
            let mut after = previous.clone();
            let args = json!({"action":action,"deviceId":"local","packageName":"example.app","observationId":"before"});
            let receipt = json!({"kind":"phoneObservation","sideEffect":"may_have_occurred","result":{
                "actionAccepted":true,"actionPerformed":true,"actionOutcomeUnknown":false,
                "deviceId":"local","packageName":"example.app","observationId":id,
                "verified":true,"textMatched":action=="set_text","screenChanged":true,"inputMethod":method
            }});
            after.record("computer_use", false, Some(&receipt));
            after.task.observe(&args, &receipt, false);
            after
        };
        let opened = update(&note, "open_app", "package_intent", "open");
        assert_eq!(opened.advance(&note, true), Some(Drive::Replan));
        assert_eq!(opened.advance(&note, false), Some(Drive::Observe));
        assert_eq!(opened.advance(&opened, false), None);
        let stale = update(&opened, "tap", "tap", "before");
        assert_eq!(stale.advance(&opened, true), Some(Drive::Pause));
        let late = update(&stale, "tap", "tap", "late");
        assert_eq!(late.advance(&stale, true), None);
        assert_eq!(late.task.position(), 1);
        let tapped = update(&opened, "tap", "accessibility_click", "fresh");
        assert_eq!(tapped.advance(&opened, true), Some(Drive::Replan));
        let typed = update(&tapped, "set_text", "native_input_connection", "typed");
        assert_eq!(typed.advance(&tapped, true), Some(Drive::Report));
        assert!(!typed.task.pending());
        assert!(!typed.prompt().contains("example.app"));
        let mut pending = tapped.clone();
        pending.uncertain = true;
        assert_eq!(pending.advance(&tapped, true), Some(Drive::Pause));
        assert_eq!(typed.advance(&pending, true), None);
    }

    #[test]
    fn control_task_natural_navigation_parses_ordered_clauses_and_bounded_lists() {
        for (words, n) in [
            ("先点击列表，然后向下滚动，接着选中五月，最后移到日期", 4),
            ("先点列表再点五月再向下滚动", 3),
            ("请帮我点一下搜索再输入杭州再按下 Tab", 3),
            ("点击搜索然后再输入杭州", 2),
            (
                "Click History, then scroll down and select May, finally move to the date",
                4,
            ),
            ("1. 点击客户\n2. 输入杭州\n3. 向下滚动", 3),
            ("点击客户；输入杭州；向下滚动", 3),
            ("点击「列表」，再滚动到五月；选择“本周”", 3),
        ] {
            let task = Checklist::start(words);
            assert_eq!(task.remaining(), n, "{words}");
            assert!(task.workflow_navigation());
        }
        let launch = Checklist::start("打开时钟；点击闹钟；向下滚动");
        assert_eq!(launch.remaining(), 3);
        assert!(
            !launch.workflow_navigation(),
            "a long-running grant cannot switch apps"
        );
        assert!(Checklist::start(&["scroll down"; 24].join("\n")).workflow_navigation());
        for text in [
            "click A then click Submit",
            "点击「A；输入B」；点击C",
            "点击「再点击这里」再点其他标签",
            "输入「示例再点击按钮」",
            "请勿点击；滚动到最下方",
            "点击列表，然后等我确认，再选择五月",
            "click A and then stop here",
            "type \"a; click b\"",
            &["scroll down"; 25].join("\n"),
        ] {
            assert!(!Checklist::start(text).workflow_navigation(), "{text}")
        }
    }

    #[test]
    fn control_task_phone_native_events_and_transient_receipts_do_not_replay() {
        let mut note = Note {
            task: Checklist::start("点击列表；向下滚动"),
            ..Default::default()
        };
        let action = json!({"deviceId":"local","packageName":"demo","observationId":"first","action":"click"});
        for code in ["stale_observation", "control_busy", "ui_unavailable"] {
            let stale = json!({"kind":"phoneObservation","sideEffect":"not_started","result":{
                "code":code,"retryable":true,"actionPerformed":false}});
            note.task.observe(&action, &stale, true);
            assert!(!note.task.paused());
            assert_eq!(note.task.position(), 0);
        }
        let mut receipt = json!({"kind":"phoneObservation","sideEffect":"may_have_occurred","result":{
            "deviceId":"local","packageName":"demo","observationId":"new","actionAccepted":true,
            "actionPerformed":true,"actionOutcomeUnknown":false,"verified":true,"screenChanged":false,
            "inputMethod":"accessibility_click_ancestor","nativeEffect":"target_clicked"}});
        note.record("computer_use", false, Some(&receipt));
        note.task.observe(&action, &receipt, false);
        assert!(!note.uncertain && note.task.can_continue());
        receipt["result"]["inputMethod"] = json!("accessibility_scroll");
        receipt["result"]["nativeEffect"] = json!("target_scrolled");
        receipt["result"]["observationId"] = json!("last");
        note.record("computer_use", false, Some(&receipt));
        note.task.observe(&json!({"deviceId":"local","packageName":"demo","observationId":"new","action":"scroll_forward"}),&receipt,false);
        assert!(!note.task.pending() && !note.uncertain);
    }

    #[test]
    fn control_task_driver_excludes_sensitive_and_ambiguous_requests() {
        for words in [
            "open Mail then click Send",
            "点击新建；点击支付",
            "tap next then tap Delete",
            "click A then wait for B",
            "tap A then tap B if available",
        ] {
            assert!(!Checklist::start(words).pending(), "{words}");
        }
        for words in ["向下滚动两次", "please scroll up twice."] {
            assert_eq!(Checklist::start(words).remaining(), 2);
        }
        for words in [
            "不要向下滚动两次",
            "scroll down twice then click",
            "scroll up 4 times",
            "scroll up twice?",
            "scroll up twice\n",
        ] {
            assert!(explicit_scroll(words).is_none());
        }
        let mut task = Checklist::start("scroll down; scroll down");
        let mut receipt = phone_batch("scroll_forward", "verified");
        receipt["sequence"]["steps"][1]["check"] = json!("field_value_matched");
        task.observe(&Value::Null, &receipt, false);
        assert_eq!(task.position(), 1);
        assert!(task.paused());
    }

    #[test]
    fn control_task_phone_scroll_counts_only_verified_inputs_in_order() {
        for (request, action) in [
            ("scroll down; scroll down", "scroll_forward"),
            ("scroll up; scroll up", "scroll_backward"),
        ] {
            let receipt = phone_batch(action, "verified");
            let mut task = Checklist::start(request);
            task.observe(&Value::Null, &receipt, false);
            assert_eq!((task.position(), task.remaining()), (2, 0));
            assert!(!task.pending() && !task.can_continue());

            let mut longer = Checklist::start(&format!("{request}; scroll further"));
            longer.observe(&Value::Null, &receipt, false);
            assert_eq!((longer.position(), longer.remaining()), (2, 1));
            assert!(
                longer.can_continue(),
                "the screenshot is not a third scroll"
            );

            for failure in ["withheld", "unverified"] {
                let mut interrupted = Checklist::start(request);
                interrupted.observe(&Value::Null, &phone_batch(action, failure), true);
                assert_eq!((interrupted.position(), interrupted.remaining()), (1, 1));
                assert!(interrupted.pending() && !interrupted.can_continue());
                interrupted.observe(&Value::Null, &receipt, false);
                assert_eq!(
                    interrupted.position(),
                    1,
                    "late results cannot reopen a paused batch"
                );
            }
        }
    }

    #[cfg(windows)]
    fn control_fixture() -> (Database, &'static str) {
        let db = Database::open_memory().unwrap();
        let chat = "fast-control-progress";
        db.conn().execute_batch("INSERT INTO conversations(id,provider,model) VALUES('fast-control-progress','p','model');
            INSERT INTO messages(id,conversation_id,role,content,artifacts_json,sort_order) VALUES
            ('m1','fast-control-progress','user','first','{\"kind\":\"fastComputerUse\"}',1),
            ('m2','fast-control-progress','user','second','{\"kind\":\"fastComputerUse\"}',2);
            INSERT INTO conversation_turns(id,conversation_id,user_message_id) VALUES
            ('t1','fast-control-progress','m1'),('t2','fast-control-progress','m2');
            INSERT INTO agent_task_runs(id,turn_id,conversation_id,user_message_id,model,provider,status) VALUES
            ('r1','t1','fast-control-progress','m1','model','p','running'),
            ('r2','t2','fast-control-progress','m2','model','p','queued');").unwrap();
        (db, chat)
    }

    #[test]
    #[cfg(windows)]
    fn control_task_screen_lookup_only_recovers_the_immediately_preceding_user_goal() {
        use crate::nexa_mode::{LookupOutcome, ScreenFollowup};
        const WORDS: &str = "查看当前页里我的套餐剩余额度";
        let (db, chat) = control_fixture();
        db.conn()
            .execute("UPDATE messages SET content=?1 WHERE id='m1'", [WORDS])
            .unwrap();
        db.finish_agent_task_run("r1", "completed", None, None, None)
            .unwrap();
        db.conn()
            .execute_batch("UPDATE agent_task_runs SET status='running' WHERE id='r2';")
            .unwrap();
        let mut note = Note {
            lookup: Some(LookupBinding::new("t1", WORDS, LookupOutcome::Pending)),
            ..Default::default()
        };
        let restore = |kind| db.previous_screen_lookup(chat, "t2", kind).unwrap();
        assert!(restore(ScreenFollowup::Check).is_none());
        assert!(!serde_json::to_string(&note).unwrap().contains("套餐"));
        db.save_control_note(chat, "t1", &note).unwrap();
        assert_eq!(
            restore(ScreenFollowup::Check),
            Some(("t1".into(), WORDS.into()))
        );
        assert_eq!(restore(ScreenFollowup::Continue).unwrap().1, WORDS);
        for change in [
            "UPDATE agent_task_runs SET status='cancelled' WHERE id='r1'",
            "UPDATE agent_task_runs SET status='paused' WHERE id='r1'",
            "UPDATE agent_task_runs SET finished_at=datetime('now','-31 minutes') WHERE id='r1'",
            "UPDATE agent_task_runs SET provider='other' WHERE id='r2'",
            "UPDATE agent_task_runs SET model='other' WHERE id='r2'",
            "UPDATE agent_task_runs SET privacy_revision='other' WHERE id='r2'",
            "UPDATE messages SET content='查一下另一个账户余额' WHERE id='m1'",
            "UPDATE messages SET artifacts_json=json_set(artifacts_json,'$.controlSurface','paired') WHERE id='m2'",
            "UPDATE conversations SET archived_at=datetime('now') WHERE id='fast-control-progress'",
            "UPDATE messages SET sort_order=4 WHERE id='m2'; INSERT INTO messages(id,conversation_id,role,content,sort_order)
              VALUES('correction','fast-control-progress','user','取消',3)",
        ] {
            db.conn().execute_batch(&format!("SAVEPOINT change_scope; {change};")).unwrap();
            assert!(restore(ScreenFollowup::Check).is_none(),"{change}");
            db.conn().execute_batch("ROLLBACK TO change_scope; RELEASE change_scope;").unwrap();
        }
        note.uncertain = true;
        db.save_control_note(chat, "t1", &note).unwrap();
        assert!(restore(ScreenFollowup::Check).is_none());
        note.uncertain = false;
        note.lookup.as_mut().unwrap().outcome = LookupOutcome::Answered;
        db.save_control_note(chat, "t1", &note).unwrap();
        assert!(restore(ScreenFollowup::Continue).is_none());
        assert!(restore(ScreenFollowup::Recheck).is_some());
        note.lookup.as_mut().unwrap().outcome = LookupOutcome::Login;
        db.save_control_note(chat, "t1", &note).unwrap();
        assert!(restore(ScreenFollowup::Check).is_none());
        assert!(restore(ScreenFollowup::AfterLogin).is_some());
        assert!(restore(ScreenFollowup::RightTab).is_none());
        note.lookup.as_mut().unwrap().outcome = LookupOutcome::ChooseTab;
        db.save_control_note(chat, "t1", &note).unwrap();
        assert!(restore(ScreenFollowup::Check).is_none());
        assert!(restore(ScreenFollowup::LeftTab).is_some());
        assert!(restore(ScreenFollowup::RightTab).is_some());
    }

    #[test]
    #[cfg(windows)]
    fn control_task_notebook_follows_only_a_verified_live_continuation() {
        use crate::agent::scratchpad::{control_notes_prompt, prune_task_notes, TaskNotes};
        let (db, chat) = control_fixture();
        let mut note = Note {
            task: Checklist::start("open calculator; click History"),
            ..Default::default()
        };
        note.task.accept(Operation::Open);
        db.save_control_note(chat, "t1", &note).unwrap();
        let handle = |turn| {
            TaskNotes::admitted(chat, Some(turn))
                .unwrap()
                .bind_control(&db)
        };
        let original = handle("t1").unwrap();
        let path = Some("checks/private.md");
        original
            .execute(&db, "replace", path, Some("first"), 0, None)
            .unwrap();
        assert!(handle("t2").is_err());
        let prompt = control_notes_prompt(&db, chat, "t1").unwrap();
        assert!(prompt.contains("Saved pages"));
        assert!(!prompt.contains("private") && !prompt.contains("first"));
        db.finish_agent_task_run("r1", "completed", None, None, None)
            .unwrap();
        db.conn()
            .execute_batch(
                "UPDATE conversation_turns SET finished_at=datetime('now') WHERE id='t1';
            UPDATE agent_task_runs SET status='running' WHERE id='r2';",
            )
            .unwrap();
        assert!(original.execute(&db, "read", path, None, 0, None).is_err());
        let mut next = db
            .previous_control_progress(chat, "t2", "continue")
            .unwrap()
            .unwrap();
        db.save_control_note(chat, "t2", &next).unwrap();
        let resumed = handle("t2").unwrap();
        resumed
            .execute(&db, "append", path, Some(" second"), 0, None)
            .unwrap();
        db.conn()
            .execute("UPDATE agent_task_notes SET touched=0", [])
            .unwrap();
        prune_task_notes(&db.conn()).unwrap();
        assert_eq!(
            resumed.execute(&db, "read", path, None, 0, None).unwrap()["untrustedNote"],
            "first second"
        );
        let stored: String = db
            .conn()
            .query_row(
                "SELECT sealed_path||sealed_body FROM agent_task_notes",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(!stored.contains("private.md") && !stored.contains("first second"));
        db.conn()
            .execute(
                "UPDATE control_resume_notes SET task_id='t2' WHERE turn_id='t2'",
                [],
            )
            .unwrap();
        assert!(handle("t2").is_err());
        assert!(resumed.execute(&db, "read", path, None, 0, None).is_err());
        next.uncertain = true;
        db.save_control_note(chat, "t2", &next).unwrap();
        assert!(resumed.execute(&db, "clear", path, None, 0, None).is_err());
        assert!(handle("t2").is_err());
        assert_eq!(
            db.conn()
                .query_row(
                    "SELECT state FROM control_task_progress WHERE run_id='r2'",
                    [],
                    |r| r.get::<_, String>(0)
                )
                .unwrap(),
            "paused"
        );
        db.finish_agent_task_run("r2", "completed", None, None, None)
            .unwrap();
        prune_task_notes(&db.conn()).unwrap();
        assert_eq!(
            db.conn()
                .query_row("SELECT count(*) FROM agent_task_notes", [], |r| r
                    .get::<_, u32>(0))
                .unwrap(),
            0
        );
    }

    #[test]
    #[cfg(windows)]
    fn control_task_phone_scroll_persists_done_only_for_the_full_requested_prefix() {
        for (second, state) in [
            ("verified", "done"),
            ("withheld", "paused"),
            ("unverified", "paused"),
        ] {
            let (db, chat) = control_fixture();
            let mut note = Note {
                task: Checklist::start("scroll down; scroll down"),
                ..Default::default()
            };
            let mut receipt = phone_batch("scroll_forward", second);
            receipt["sideEffect"] = json!("may_have_occurred");
            let failed = second != "verified";
            note.record("computer_use", failed, Some(&receipt));
            note.task.observe(&Value::Null, &receipt, failed);
            db.save_control_note(chat, "t1", &note).unwrap();
            db.finish_agent_task_run("r1", "completed", None, None, None)
                .unwrap();
            let stored: String = db
                .conn()
                .query_row(
                    "SELECT state FROM control_task_progress WHERE run_id='r1'",
                    [],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(stored, state);
            let resumed = db
                .previous_control_progress(chat, "t2", "continue")
                .unwrap();
            assert_eq!(
                resumed.as_ref().map(|n| n.task.remaining()),
                failed.then_some(1)
            );
        }
    }

    #[test]
    #[cfg(windows)]
    fn control_task_resume_is_explicit_and_never_crosses_an_account_or_completed_turn() {
        let (db, chat) = control_fixture();
        let mut note = Note {
            task: Checklist::start("open calculator; click History"),
            ..Default::default()
        };
        note.task.accept(Operation::Open);
        db.save_control_note(chat, "t1", &note).unwrap();
        let state = || {
            db.conn()
                .query_row(
                    "SELECT state FROM control_task_progress WHERE run_id='r1'",
                    [],
                    |r| r.get::<_, String>(0),
                )
                .unwrap()
        };
        assert_eq!(state(), "active");
        assert!(db
            .previous_control_progress(chat, "t2", "继续")
            .unwrap()
            .is_none());
        db.finish_agent_task_run("r1", "completed", None, None, None)
            .unwrap();
        assert_eq!(state(), "paused");
        assert!(db
            .previous_control_progress(chat, "t2", "show the weather")
            .unwrap()
            .is_none());
        let resumed = db
            .previous_control_progress(chat, "t2", "继续")
            .unwrap()
            .unwrap();
        assert!(resumed.task.resumed);
        assert_eq!(resumed.task.remaining(), 1);
        for key in [
            "computerUseModel",
            "computerUseSurface",
            "pairedTargetId",
            "controlSurface",
        ] {
            let mut changed = json!({"kind":"fastComputerUse"});
            changed[key] = json!("other");
            db.conn()
                .execute(
                    "UPDATE messages SET artifacts_json=?1 WHERE id='m2'",
                    [changed.to_string()],
                )
                .unwrap();
            assert!(
                db.previous_control_progress(chat, "t2", "continue")
                    .unwrap()
                    .is_none(),
                "{key}"
            );
        }
        db.conn()
            .execute(
                "UPDATE messages SET artifacts_json=?1 WHERE id='m2'",
                [json!({"kind":"fastComputerUse"}).to_string()],
            )
            .unwrap();
        assert!(db
            .previous_control_progress(chat, "t2", "continue")
            .unwrap()
            .is_some());
        db.conn()
            .execute(
                "UPDATE agent_task_runs SET provider='other' WHERE id='r2'",
                [],
            )
            .unwrap();
        assert!(db
            .previous_control_progress(chat, "t2", "continue")
            .unwrap()
            .is_none());
        db.conn()
            .execute("UPDATE agent_task_runs SET provider='p' WHERE id='r2'", [])
            .unwrap();
        note.task.accept(Operation::Click);
        db.save_control_note(chat, "t1", &note).unwrap();
        assert_eq!(state(), "done");
        assert!(db
            .previous_control_progress(chat, "t2", "继续")
            .unwrap()
            .is_none());
    }
    #[test]
    fn control_task_accepts_only_target_bound_cursor_and_editor_checks() {
        let mut task = Checklist::start("移动到标题；输入杭州；点击列表");
        let mut data = json!({
            "frame":12, "sourceFrame":11, "baselineFrame":11, "status":"input_delivered",
            "sameView":true, "sameReceiver":true, "foregroundChanged":false,
            "inputEpochMatched":true, "taskCheck":"cursor_at_target",
            "pointerDispatch":{"action":"move","requestedDelivered":true,"incompleteBatch":false},
            "evidence":{"delivery":"delivered","uncertain":false,"effectVerified":false,
                "effectObserved":true,"viewCheck":"no_visible_change"}
        });
        let movement = json!({"action":"move","frame":11,"x":80,"y":100});
        for key in [
            "/taskCheck",
            "/frame",
            "/sourceFrame",
            "/baselineFrame",
            "/sameReceiver",
            "/inputEpochMatched",
            "/sameView",
            "/foregroundChanged",
            "/pointerDispatch/requestedDelivered",
            "/pointerDispatch/incompleteBatch",
            "/evidence/effectObserved",
        ] {
            let mut bad = data.clone();
            *bad.pointer_mut(key).unwrap() = Value::Null;
            task.observe(&movement, &json!({"data":bad}), false);
            assert_eq!(task.position(), 0, "{key}");
        }
        task.observe(&movement, &json!({"data":data}), false);
        assert_eq!(task.position(), 1);
        let typing = json!({"action":"type","frame":12,"text":"杭州"});
        data["frame"] = json!(13);
        data["sourceFrame"] = json!(12);
        data["baselineFrame"] = json!(12);
        data["status"] = json!("field_filled");
        data["focusChanged"] = json!(false);
        data["pointerDispatch"] = Value::Null;
        task.observe(&typing, &json!({"data":data}), false);
        assert_eq!(
            task.position(),
            1,
            "a cursor receipt cannot confirm a field"
        );
        data["taskCheck"] = json!("field_value_matched");
        data["focusChanged"] = json!(true);
        task.observe(&typing, &json!({"data":data}), false);
        assert_eq!(task.position(), 1);
        data["focusChanged"] = json!(false);
        task.observe(&typing, &json!({"data":data}), false);
        assert_eq!(task.position(), 2);
        assert!(task.can_continue());
    }

    #[test]
    fn control_task_only_progresses_from_matching_verified_receipts() {
        let mut task = Checklist::start("打开日历；点击周视图；滚动到下周");
        assert!(task.pending());
        let receipt = json!({"data":{"inputEpochMatched":true,"foregroundVerified":true,
            "evidence":{"delivery":"delivered","effectVerified":true,"uncertain":false}}});
        task.observe(&json!({"action":"click"}), &receipt, false);
        assert_eq!(task.position(), 0);
        task.observe(&json!({"action":"switch_app"}), &receipt, false);
        assert!(task.can_continue());
        let mut stale = receipt.clone();
        stale["data"]["evidence"]["viewCheck"] = json!("no_visible_change");
        task.observe(&json!({"action":"click"}), &stale, false);
        assert_eq!(task.position(), 1);
        task.observe(
            &json!({"action":"click"}),
            &json!({"sideEffect":"not_started","code":"computer_observation_stale"}),
            true,
        );
        assert!(task.can_continue());
        task.observe(&json!({"action":"click"}), &receipt, false);
        assert_eq!(task.position(), 2);
        let mut uncertain = receipt.clone();
        uncertain["data"]["evidence"]["uncertain"] = json!(true);
        task.observe(&json!({"action":"scroll"}), &uncertain, false);
        assert!(task.pending() && !task.can_continue());
        assert!(!task.prompt().contains("日历"));
        for words in [
            "继续",
            "请勿点击；输入标题",
            "如果看到窗口；点击按钮",
            "type \"a; click b\"",
        ] {
            assert!(!Checklist::start(words).pending());
        }
    }
}
