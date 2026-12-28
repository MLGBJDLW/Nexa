//! Text and realtime calls use the same private workspace. Only receiver
//! identity survives delivery. No clipboard, draft contents or recipient.
use super::{control_session, invalid, CoreError, Desktop, ToolRegistry, Value, BACKEND};
use control_session::EditIntent;
use std::{collections::HashSet, sync::Arc};

type Receiver = (u64, u32, u64);

#[derive(Default)]
pub(in crate::tools) struct DraftGuard {
    protected: HashSet<Receiver>,
    // An explicit "leave this unsent" is a hard constraint even when the
    // workspace allows every user-authorized action without a review.
    unsent: HashSet<Receiver>,
    close_turn: Option<String>,
    closes: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Decision {
    review: bool,
    writes: bool,
    protect: bool,
    release: bool,
    keep_unsent: bool,
}

#[derive(Default)]
struct Target {
    browser: bool,
    editor: bool,
    taskbar: bool,
    chat: bool,
}

fn multiline(args: &Value) -> bool {
    args["text"]
        .as_str()
        .is_some_and(|s| s.contains(['\r', '\n']))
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
    #[cfg(test)]
    fn check(
        &self,
        receiver: Option<Receiver>,
        words: &str,
        args: &Value,
    ) -> Result<Decision, CoreError> {
        self.check_target(receiver, words, args, Target::default())
    }

    fn check_target(
        &self,
        receiver: Option<Receiver>,
        words: &str,
        args: &Value,
        target: Target,
    ) -> Result<Decision, CoreError> {
        let intent = EditIntent::read(args);
        let same = receiver.is_some_and(|id| self.protected.contains(&id));
        let locked = receiver.is_some_and(|id| self.unsent.contains(&id));
        let draft_only = control_session::draft_only(words);
        let restricted = draft_only || (locked && !control_session::explicit_send(words));
        let commit = args["action"] == "press" && control_session::submission(args);
        let edit = matches!(
            intent,
            Some(EditIntent::Draft | EditIntent::Revise | EditIntent::Append)
        );
        let input = args["text"].as_str().is_some_and(|s| !s.is_empty());
        let submit = intent == Some(EditIntent::Submit);
        // Desktop text entry uses Shift+Enter for line breaks. Preserve
        // multiline documents. A chat composer may rebind that shortcut.
        if restricted && target.chat && multiline(args) {
            return Err(invalid(
                "Cannot verify the newline shortcut in this chat. Keep the unsent draft on a single line. No text was typed.",
            ));
        }
        if (edit && commit) || (args["submit"] == true && intent.is_some()) || (submit && input) {
            return Err(invalid(
                "Draft edits and submission require separate actions.",
            ));
        }
        if (submit && !self.protected.is_empty() && !same)
            || (control_session::submission(args)
                && control_session::explicit_send(words)
                && !self.unsent.is_empty()
                && !locked)
        {
            return Err(invalid(
                "The draft window changed. Verify the intended recipient before sending.",
            ));
        }
        // The controller will independently verify focus and the actual
        // query before Enter. Never exempt a bare Enter or the draft window.
        let lookup = !locked
            && target.browser
            && intent.is_none()
            && control_session::lookup_requested(words);
        let browser_query = lookup && control_session::combined_query(args);
        let click = args["action"] == "click";
        if restricted {
            if control_session::submission(args) && !browser_query {
                return Err(invalid(
                    "The user requested an unsent draft. No send, submit or Enter is allowed. For a requested lookup use a separate browser search field with text and submit=true.",
                ));
            }
            if click && !target.editor && !target.taskbar && !lookup {
                return Err(invalid(
                    "Cannot verify that this click avoids sending the draft. No input sent. Use the focused editor, verify an editable field or switch windows with Alt+Tab.",
                ));
            }
            if args["action"] == "press"
                && args["key_sequence"].as_str().is_some_and(|key| {
                    matches!(
                        key.trim().to_ascii_lowercase().as_str(),
                        "space" | "spacebar"
                    )
                })
            {
                return Err(invalid(
                    "A focused button could send this draft. No input sent.",
                ));
            }
        }
        if matches!(intent, Some(EditIntent::Append | EditIntent::Revise))
            && !self.unsent.is_empty()
            && !locked
            && !same
        {
            return Err(invalid(
                "The unsent draft belongs to another window. Return to the original editor and verify it before revising.",
            ));
        }
        let sensitive = control_session::sensitive_action(words, args);
        let search = browser_query
            || (!locked
                && !draft_only
                && input
                && intent.is_none()
                && !sensitive
                && !control_session::sensitive_words(words)
                && control_session::lookup_requested(words));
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
            keep_unsent: draft_only
                && !browser_query
                && (same || protect || (target.editor && !lookup)),
        })
    }

    fn begin_input(&mut self, receiver: Option<Receiver>, decision: Decision) {
        // Even an intended search or combined submission can stop between
        // inserting text and pressing Enter. Keep only receiver identity.
        if let Some(id) = receiver.filter(|_| decision.writes || decision.keep_unsent) {
            self.protected.insert(id);
            if decision.keep_unsent {
                self.unsent.insert(id);
            }
        }
    }

    fn delivered(&mut self, receiver: Option<Receiver>, decision: Decision) {
        if let Some(id) = receiver {
            if decision.keep_unsent {
                self.protected.insert(id);
                self.unsent.insert(id);
            } else if decision.protect {
                self.protected.insert(id);
            } else if decision.release {
                self.protected.remove(&id);
                self.unsent.remove(&id);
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
    let form = crate::tools::verified_sequence::desktop_bound(args);
    if !form && !matches!(args["action"].as_str(), Some("press" | "click" | "type")) {
        return Ok(None);
    }
    let scope = scope.ok_or_else(|| invalid("A desktop workspace is required."))?;
    let camera = tools
        .get(BACKEND)
        .and_then(|t| t.desktop_camera(scope))
        .ok_or_else(|| invalid("Desktop session unavailable."))?;
    let form_steps;
    let args = if form {
        use crate::tools::verified_sequence as plan;
        let refused = || invalid(plan::INVALID);
        super::sequence::bound_fields(&camera, args).ok_or_else(refused)?;
        if !args["commands"]
            .as_array()
            .is_some_and(|steps| plan::matches_named_steps(words, steps))
        {
            return Err(refused());
        }
        form_steps = plan::desktop(args).ok_or_else(refused)?;
        for step in &form_steps {
            if step["action"] == "click"
                && camera
                    .desktop_point(step)
                    .and_then(super::computer_use_tool::button_intent)
                    .is_some()
            {
                return Err(refused());
            }
        }
        // A leading selection may precede a write. Arm the same receiver's
        // draft protection before even the first click can occur.
        form_steps
            .iter()
            .find(|s| s["text"].is_string())
            .unwrap_or(&form_steps[0])
    } else {
        args
    };
    let receiver = camera.receiver(args);
    // Do not probe a button at old coordinates when this frame cannot
    // identify the receiver. The dispatcher classifies STALE_VIEW before
    // approval as an observation failure, never a failed click.
    if receiver.is_none() && args["action"] != "press" {
        return Err(invalid(control_session::STALE_VIEW));
    }
    if args["action"] == "click" {
        if let Some(intent) = camera
            .desktop_point(args)
            .and_then(super::computer_use_tool::button_intent)
        {
            if args["intent"] != intent {
                return Err(invalid(format!("This control requires intent={intent}. Check that the user requested this action. No input was sent.")));
            }
        }
    }
    // Keep voice and text frame stores separate. Serialize only the review
    // and receipt for this workspace, including during a microphone handoff.
    let owner = Desktop::for_conversation(scope);
    let mut guard = owner
        .drafts
        .clone()
        .try_lock_owned()
        .map_err(|_| invalid("An earlier desktop input is still pending."))?;
    let mut target = Target::default();
    if control_session::draft_only(words) || receiver.is_some_and(|id| guard.unsent.contains(&id)) {
        if multiline(args) {
            // The host generates this application-only label. Never retain
            // it or infer the receiver from the user's or model's words.
            target.chat = camera.receiver_label(args).is_some_and(|label| {
                let name = label
                    .split_once(" (window ")
                    .map_or(label.as_str(), |(name, _)| name);
                matches!(
                    name.to_ascii_lowercase().as_str(),
                    "wechat.exe" | "weixin.exe" | "qq.exe" | "tim.exe"
                )
            });
        }
        if args["action"] == "click" {
            target.taskbar = receiver.is_some_and(|id| taskbar(id.0));
            target.editor = receiver
                .zip(camera.desktop_point(args))
                .is_some_and(|(id, point)| {
                    super::computer_use_tool::editor_identity(id, Some(point)).is_some()
                });
        }
        if (args["submit"] == true || args["action"] == "click")
            && control_session::lookup_requested(words)
        {
            target.browser = args["frame"]
                .as_u64()
                .is_some_and(|frame| camera.foreground_browser_frame() == Some(frame));
        }
    }
    let mut decision = guard.check_target(receiver, words, args, target)?;
    if form {
        if decision.review
            || receiver.is_none_or(|id| guard.protected.contains(&id) || guard.unsent.contains(&id))
        {
            return Err(invalid(
                "A previous draft needs separate review. No form input was sent.",
            ));
        }
        decision.protect = decision.writes;
        decision.release = false;
    }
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

fn taskbar(window: u64) -> bool {
    use windows::Win32::{Foundation::HWND, UI::WindowsAndMessaging::GetClassNameW};
    let mut class = [0; 64];
    let len = unsafe { GetClassNameW(HWND(window as usize as *mut _), &mut class) };
    len > 0
        && matches!(
            String::from_utf16_lossy(&class[..len as usize]).as_str(),
            "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" | "NotifyIconOverflowWindow"
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn draft_only_blocks_send_before_typing_and_across_corrections_and_window_switches() {
        let mut guard = DraftGuard::default();
        let chat = Some((51, 12, 123));
        let other = Some((88, 11, 321));
        let request = "只起草不发送";
        let edit = json!({"action":"type","intent":"draft","text":"hello"});
        let click = json!({"action":"click","x":1,"y":1});
        let submit = json!({"action":"click","intent":"submit"});
        for args in [&click, &submit] {
            assert!(guard.check(chat, request, args).is_err());
        }
        let decision = guard.check(chat, request, &edit).unwrap();
        // Cancellation after the first write must preserve the same boundary.
        guard.begin_input(chat, decision);
        for args in [
            click.clone(),
            submit.clone(),
            json!({"action":"press","key_sequence":"Control + Return"}),
            json!({"action":"press","key_sequence":"shift+enter"}),
            json!({"action":"press","key_sequence":"Alt+S"}),
            json!({"action":"press","key_sequence":"space"}),
            json!({"action":"type","text":"hello","submit":true}),
        ] {
            assert!(guard.check(chat, "改成周五", &args).is_err(), "{args}");
        }
        let multiline = json!({"action":"type","intent":"draft","text":"first\r\nsecond"});
        assert!(guard
            .check_target(
                chat,
                "改成周五",
                &multiline,
                Target {
                    chat: true,
                    ..Target::default()
                }
            )
            .is_err());
        assert!(guard.check(other, request, &multiline).is_ok());
        assert!(guard
            .check_target(
                other,
                "换行",
                &multiline,
                Target {
                    chat: true,
                    ..Target::default()
                }
            )
            .is_ok());
        for target in [
            Target {
                editor: true,
                ..Target::default()
            },
            Target {
                taskbar: true,
                ..Target::default()
            },
        ] {
            assert!(guard.check_target(chat, request, &click, target).is_ok());
        }
        for key in ["alt+tab", "ctrl+a", "end", "backspace"] {
            let args = json!({"action":"press","key_sequence":key});
            assert!(guard.check(chat, request, &args).is_ok(), "{key}");
        }
        let append = json!({"action":"type","intent":"append","text":"Friday"});
        assert!(guard.check(other, "补一句", &append).is_err());
        let append = guard.check(chat, "补一句", &append).unwrap();
        guard.delivered(chat, append);
        assert!(guard.check(chat, "继续", &submit).is_err());
        assert!(guard.check(other, "现在发送", &submit).is_err());
        assert!(guard
            .check(
                other,
                "现在发送",
                &json!({"action":"press","key_sequence":"return"})
            )
            .is_err());
        let final_send = guard.check(chat, "现在发送", &submit).unwrap();
        guard.begin_input(chat, final_send);
        assert!(guard.check(chat, "继续", &submit).is_err());
        guard.delivered(chat, final_send);
        assert!(!guard.check(chat, "继续", &click).unwrap().review);
    }

    #[test]
    fn draft_search_must_use_separate_verified_browser_and_preserve_unsent_receiver() {
        let chat = Some((51, 12, 123));
        let browser = Some((88, 11, 321));
        let mut guard = DraftGuard::default();
        let words = "查价格，回微信加到草稿，别发送";
        let edit = json!({"action":"type","intent":"draft","text":"hello"});
        let first = guard.check(chat, words, &edit).unwrap();
        guard.delivered(chat, first);
        let query = json!({"action":"type","text":"price","submit":true});
        let verified = || Target {
            browser: true,
            ..Target::default()
        };
        assert!(guard.check(browser, words, &query).is_err());
        assert!(guard.check_target(chat, words, &query, verified()).is_err());
        for invalid in [
            json!({"action":"type","text":"\n","submit":true}),
            json!({"action":"type","text":"   ","submit":true}),
            json!({"action":"type","text":"price","submit":true,"intent":"submit"}),
            json!({"action":"click","intent":"submit"}),
        ] {
            assert!(
                guard
                    .check_target(browser, words, &invalid, verified())
                    .is_err(),
                "{invalid}"
            );
        }
        let enter = json!({"action":"press","key_sequence":"enter"});
        assert!(guard
            .check_target(browser, words, &enter, verified())
            .is_err());
        let search = guard
            .check_target(browser, words, &query, verified())
            .unwrap();
        guard.begin_input(browser, search);
        guard.delivered(browser, search);
        assert!(guard.check(chat, "继续", &enter).is_err());
        assert!(!guard.check(browser, "继续", &enter).unwrap().review);
    }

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
