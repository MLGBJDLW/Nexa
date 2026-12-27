//! Text and realtime calls use the same private workspace. Only receiver
//! identity survives delivery. No clipboard, draft contents or recipient.
use super::{control_session, invalid, CoreError, Desktop, ToolRegistry, Value, BACKEND};
use control_session::EditIntent;
use std::{collections::HashSet, sync::Arc};

type Receiver = (u64, u32, u64);

#[derive(Default)]
pub(in crate::tools) struct DraftGuard {
    protected: HashSet<Receiver>,
    close_turn: Option<String>,
    closes: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Decision {
    review: bool,
    writes: bool,
    protect: bool,
    release: bool,
}

impl DraftGuard {
    fn review_close(&mut self, turn: Option<&str>, words: &str) -> Result<bool, CoreError> {
        let Some(turn) = turn else { return Ok(true) };
        if self.close_turn.as_deref() != Some(turn) {
            self.close_turn = Some(turn.to_owned());
            self.closes = 0;
        }
        // Reserve before dispatch. A denial or uncertain result may only
        // make a later close MORE restrictive, never grant one.
        self.closes = self.closes.saturating_add(1);
        if self.closes > control_session::close_limit(words) {
            return Err(invalid(
                "This request's close limit was reached. Do not close another tab.",
            ));
        }
        Ok(self.closes > 1)
    }
    fn check(
        &self,
        receiver: Option<Receiver>,
        words: &str,
        args: &Value,
    ) -> Result<Decision, CoreError> {
        let intent = EditIntent::read(args);
        let same = receiver.is_some_and(|id| self.protected.contains(&id));
        let key = args["key_sequence"]
            .as_str()
            .unwrap_or_default()
            .to_ascii_lowercase()
            .replace(' ', "");
        let commit = matches!(
            key.as_str(),
            "enter" | "return" | "ctrl+enter" | "ctrl+shift+enter" | "alt+s"
        );
        let edit = matches!(
            intent,
            Some(EditIntent::Draft | EditIntent::Revise | EditIntent::Append)
        );
        let input = args["text"].as_str().is_some_and(|s| !s.is_empty());
        let submit = intent == Some(EditIntent::Submit);
        if (edit && commit) || (args["submit"] == true && intent.is_some()) || (submit && input) {
            return Err(invalid(
                "Draft edits and submission require separate actions.",
            ));
        }
        if submit && !self.protected.is_empty() && !same {
            return Err(invalid(
                "The draft window changed. Verify the intended recipient before sending.",
            ));
        }
        let sensitive = control_session::sensitive_action(words, args);
        let query = words.to_lowercase();
        let search = input
            && intent.is_none()
            && !sensitive
            && !control_session::sensitive_words(words)
            && ["搜", "查找", "search ", "find "]
                .iter()
                .any(|word| query.contains(word));
        // An unlabelled write may itself be a draft. A model-supplied intent
        // never downgrades a click on an already protected window.
        let protect = input && !search && args["submit"] != true;
        let review = sensitive
            || submit
            || (same
                && (commit || args["action"] == "click" || (args["submit"] == true && !search)));
        Ok(Decision {
            review,
            writes: input,
            protect,
            release: search || submit || args["submit"] == true || (same && commit),
        })
    }

    fn begin_input(&mut self, receiver: Option<Receiver>, decision: Decision) {
        // Even an intended search or combined submission can stop between
        // inserting text and pressing Enter. Keep only receiver identity.
        if let Some(id) = receiver.filter(|_| decision.writes) {
            self.protected.insert(id);
        }
    }

    fn delivered(&mut self, receiver: Option<Receiver>, decision: Decision) {
        if let Some(id) = receiver {
            if decision.protect {
                self.protected.insert(id);
            } else if decision.release {
                self.protected.remove(&id);
            }
        }
    }
}

pub(crate) struct Proposal {
    _owner: Arc<Desktop>,
    guard: tokio::sync::OwnedMutexGuard<DraftGuard>,
    receiver: Option<Receiver>,
    decision: Decision,
}

impl Proposal {
    pub(crate) fn begin_input(&mut self) {
        self.guard.begin_input(self.receiver, self.decision);
    }

    pub(crate) fn requires_review(&self) -> bool {
        self.decision.review
    }
    pub(crate) fn delivered(mut self) {
        self.guard.delivered(self.receiver, self.decision);
    }
}

pub(crate) fn prepare(
    tools: &ToolRegistry,
    name: &str,
    scope: Option<&str>,
    turn: Option<&str>,
    words: &str,
    args: &Value,
) -> Result<Option<Proposal>, CoreError> {
    if name != BACKEND {
        return Ok(None);
    }
    if !matches!(args["action"].as_str(), Some("press" | "click" | "type")) {
        return Ok(None);
    }
    let scope = scope.ok_or_else(|| invalid("A desktop workspace is required."))?;
    let camera = tools
        .get(BACKEND)
        .and_then(|t| t.desktop_camera(scope))
        .ok_or_else(|| invalid("Desktop session unavailable."))?;
    let receiver = camera.receiver(args);
    if args["action"] == "click" {
        if let Some(intent) = camera
            .desktop_point(args)
            .and_then(super::computer_use_tool::button_intent)
        {
            if args["intent"] != intent {
                return Err(invalid(format!("This control requires intent={intent} and an explicit one-time review. No input was sent.")));
            }
        }
    }
    if receiver.is_none() && args["action"] != "press" {
        return Err(invalid(control_session::STALE_VIEW));
    }
    // Keep voice and text frame stores separate. Serialize only the review
    // and receipt for this workspace, including during a microphone handoff.
    let owner = Desktop::for_conversation(scope);
    let mut guard = owner
        .drafts
        .clone()
        .try_lock_owned()
        .map_err(|_| invalid("An earlier desktop input is still pending."))?;
    let mut decision = guard.check(receiver, words, args)?;
    decision.review |= args.get("confirm_ms").is_some();
    if control_session::closes_tab(args) {
        decision.review |= guard.review_close(turn, words)?;
    }
    Ok(Some(Proposal {
        _owner: owner,
        guard,
        receiver,
        decision,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn interrupted_writes_require_review_and_only_confirmed_delivery_can_release_it() {
        let editor = Some((51, 12, 123));
        for (request, write) in [
            (
                "write",
                json!({"action":"type","text":"draft","intent":"draft"}),
            ),
            (
                "search for something",
                json!({"action":"click","text":"term","submit":true}),
            ),
        ] {
            let mut guard = DraftGuard::default();
            let decision = guard.check(editor, request, &write).unwrap();
            let click = json!({"action":"click"});
            let enter = json!({"action":"press","key_sequence":"enter"});
            assert!(!guard.check(editor, "", &click).unwrap().review);
            // Cancellation drops the proposal after begin_input. There is
            // no completion callback on this path.
            guard.begin_input(editor, decision);
            assert!(guard.check(editor, "", &click).unwrap().review);
            let send = guard.check(editor, "", &enter).unwrap();
            assert!(send.review);
            guard.begin_input(editor, send);
            assert!(guard.check(editor, "", &enter).unwrap().review);
            guard.delivered(editor, send);
            assert!(!guard.check(editor, "", &click).unwrap().review);
        }
    }

    #[test]
    fn nexa_desktop_close_review_tracks_one_turn_and_requires_explicit_approval() {
        let mut gate = DraftGuard::default();
        assert!(!gate.review_close(Some("one"), "close 2 tabs").unwrap());
        assert!(gate.review_close(Some("one"), "close 2 tabs").unwrap());
        assert!(gate.review_close(Some("one"), "close 2 tabs").is_err());
        assert!(!gate.review_close(Some("two"), "关掉当前标签").unwrap());
        assert!(gate.review_close(Some("two"), "关掉当前标签").is_err());
        assert!(gate.review_close(None, "close 3 tabs").unwrap());
    }

    #[test]
    fn protected_click_cannot_borrow_a_grant_even_if_the_model_omits_or_changes_intent() {
        let mut guard = DraftGuard::default();
        let editor = Some((51, 12, 123));
        let input = json!({"action":"click","text":"收到","intent":"draft"});
        let draft = guard.check(editor, "帮我回复", &input).unwrap();
        guard.delivered(editor, draft);
        for args in [
            json!({"action":"click"}),
            json!({"action":"click","intent":"revise"}),
            json!({"action":"press","key_sequence":"Enter"}),
        ] {
            assert!(guard.check(editor, "继续", &args).unwrap().review);
        }
        let enter = json!({"action":"press","key_sequence":"enter"});
        assert!(
            !guard
                .check(Some((51, 12, 124)), "继续", &enter)
                .unwrap()
                .review
        );
        assert!(guard
            .check(
                editor,
                "编辑",
                &json!({"action":"press","key_sequence":"enter","intent":"revise"})
            )
            .is_err());
        assert!(guard
            .check(
                editor,
                "编辑",
                &json!({"action":"type","text":"a","intent":"draft","submit":true})
            )
            .is_err());
        let send = json!({"action":"click","intent":"submit"});
        assert!(guard.check(Some((88, 11, 321)), "发送", &send).is_err());
        let submit = guard.check(editor, "发送", &send).unwrap();
        assert!(submit.review);
        assert!(guard.check(editor, "继续", &enter).unwrap().review);
        guard.delivered(editor, submit);
        assert!(!guard.check(editor, "继续", &enter).unwrap().review);
    }

    #[test]
    fn a_delivered_search_releases_only_its_window() {
        let mut guard = DraftGuard::default();
        let a = Some((51, 12, 100));
        let b = Some((88, 7, 102));
        for window in [a, b] {
            let plan = guard
                .check(
                    window,
                    "补一句",
                    &json!({"action":"type","intent":"append","text":"abc"}),
                )
                .unwrap();
            guard.delivered(window, plan);
        }
        let search = json!({"action":"type","text":"文件传输助手","submit":true});
        let plan = guard
            .check(a, "在微信里搜一下文件传输助手", &search)
            .unwrap();
        assert!(!plan.review);
        assert!(guard.check(a, "搜一下再发出去", &search).unwrap().review);
        guard.delivered(a, plan);
        let enter = json!({"action":"press","key_sequence":"enter"});
        assert!(!guard.check(a, "继续", &enter).unwrap().review);
        assert!(guard.check(b, "继续", &enter).unwrap().review);
    }
}
