//! Feedback for unfamiliar UIs after an actual, authorized visual observation.
//! The fallback does not request a first image or grant any new operations.
use super::{discussion, navigation, progress_only, Followup, LookupOutcome, Review, ScreenGoal};
use serde_json::Value;

fn mentions(text: &str, terms: &[&str]) -> bool {
    terms.iter().any(|term| text.contains(term))
}

// These are reasons to yield control to the user. They must take priority
// over a progress phrase such as "opened" in the very same answer.
pub(super) fn blocked(text: &str) -> bool {
    ScreenGoal::stop_requested(text)
        || mentions(
            text,
            &[
                "权限",
                "登录",
                "验证码",
                "口令",
                "密码",
                "授权",
                "接管",
                "已停止",
                "已暂停",
                "已取消",
                "选哪",
                "哪个账号",
                "需要你确认",
                "需要你先",
                "需要您",
                "请您",
                "请你先",
                "手动操作",
                "哪一个",
                "无法安全",
                "不确定是否已",
                "请你确认",
                "请确认是否",
                "请选择",
                "需要你选择",
                "请指定",
                "permission",
                "not authorized",
                "access denied",
                "sign in",
                "log in",
                "login",
                "captcha",
                "password",
                "verification code",
                "take over",
                "took over",
                "paused",
                "stopped",
                "cancelled",
                "canceled",
                "which one",
                "which account",
                "please choose",
                "please select",
                "need your approval",
                "please confirm",
                "need you to",
                "cannot safely",
            ],
        )
}

const MENU: &[&str] = &["菜单", "下拉列表", "menu", "dropdown", "drop-down"];
const POPUP: &[&str] = &["弹窗", "弹框", "对话框", "popup", "pop-up", "dialog"];
const NOTICE: &[&str] = &["通知", "提醒", "notification", "toast"];

/// The last requested clause is only a veto on premature completion. It is
/// never copied to a tool, used to select controls, or interpreted as consent.
fn last_clause(query: &str) -> &str {
    static NEXT: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(?:[，,。;；\n]+|然后|接着|最后|再进入|再打开|并进入|并打开|\s+(?:and then|then|and)\s+)").unwrap()
    });
    NEXT.split(query)
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .last()
        .unwrap_or(query)
}

impl ScreenGoal {
    pub(crate) fn requires_handoff(answer: &str) -> bool {
        blocked(&answer.trim().to_lowercase())
    }

    pub(super) fn intermediate(&self, text: &str) -> bool {
        if !self.navigation.has_action() {
            return false;
        }
        let query = self.query.to_lowercase();
        let end = last_clause(&query);
        let report = text.trim_end_matches(['。', '.', '!', '！']);
        let last = last_clause(report);
        let pending = progress_only(text);
        if mentions(
            last,
            &[
                "接下来",
                "下一步",
                "需要我继续",
                "是否继续",
                "要我继续",
                "稍等",
                "正在查",
                "我会继续",
                "我将继续",
                "next step",
                "i will ",
                "i'll ",
                "let me ",
                "shall i continue",
                "would you like me to continue",
                "still loading",
            ],
        ) || pending
            && mentions(
                last,
                &["我来", "我会", "我将", "正在", "继续吗", "i’m ", "i'm "],
            )
        {
            return true;
        }
        let click = ["点击", "单击", "点一下", "click ", "tap "];
        let direct_click = end == query.trim_end_matches(['。', '.'])
            && click.iter().any(|verb| {
                end.trim_start_matches("please ")
                    .trim_start_matches('请')
                    .starts_with(verb)
            });
        // If all the user requested was one click, opening a popup does
        // not create permission to work inside it.
        if direct_click && mentions(last, &["已点击", "已单击", "clicked", "tapped"]) {
            return false;
        }
        // A menu or popup may itself be the requested destination. A
        // notification elsewhere on the desktop cannot establish arrival.
        if let Some(overlay) = self.navigation.overlay() {
            let requested = match overlay {
                navigation::Overlay::Menu => mentions(end, MENU),
                navigation::Overlay::Popup => mentions(end, POPUP) || mentions(end, NOTICE),
            };
            if !requested {
                return true;
            }
        }
        if [MENU, POPUP, NOTICE]
            .into_iter()
            .any(|surface| mentions(last, surface) && !mentions(end, surface))
        {
            return true;
        }
        if !pending {
            return false;
        }
        // A receipt describing only a click/focus is enough for a literal
        // click request. For a destination it leaves the result outstanding.
        if self.navigation.unrelated_change && !direct_click {
            return true;
        }
        if mentions(last, &["已点击", "已单击", "已聚焦", "clicked", "focused"])
            && !mentions(end, &click)
        {
            return true;
        }
        if end != query.trim_end_matches(['。', '.']) {
            let target = [
                "再进入",
                "进入",
                "再打开",
                "打开",
                "切换到",
                "go to ",
                "open ",
                "select ",
            ]
            .into_iter()
            .find_map(|prefix| end.strip_prefix(prefix))
            .unwrap_or(end)
            .trim()
            .trim_end_matches('.');
            return !target.is_empty() && !text.contains(target);
        }
        false
    }

    pub(crate) fn from_observation(
        words: &str,
        args: &Value,
        receipt: &Value,
        pixels: bool,
    ) -> Option<Self> {
        let request = crate::control_history::task::request_body(words).trim();
        let data = &receipt["data"];
        if !pixels
            || receipt["actionOutcomeUnknown"] == true
            || receipt["sideEffect"] == "may_have_occurred"
            || data["inputEpochMatched"] == false
            || !matches!(args["action"].as_str(), Some("observe" | "look"))
            || data["status"] != "inspection"
            || data["evidence"]["delivery"] != "not_sent"
            || data["evidence"]["uncertain"] != false
            || data["frame"].as_u64().unwrap_or_default() == 0
            || !data["captureMs"].is_u64()
            || request.is_empty()
            || request.len() > 4096
            || crate::nexa_mode::restrict_gestures(request)
            || crate::nexa_mode::hybrid::forbids_screen(request)
            || crate::live_analysis::control_session::sensitive_words(request)
            || discussion(request)
            || Followup::parse(request).is_some()
            || Self::stop_requested(request)
        {
            return None;
        }
        Some(Self {
            query: request.to_owned(),
            observed_only: true,
            chinese: request.chars().any(|c| ('一'..='鿿').contains(&c)),
            ..Default::default()
        })
    }

    pub(super) fn review_observed(&mut self, text: &str, can_retry: bool) -> Review {
        if blocked(text) {
            return Review::Accept;
        }
        if self.navigation.uncertain_effect() {
            return self.replan(false);
        }
        if navigation::absent(text)
            || (!self.navigation.has_action() && progress_only(text))
            || self.intermediate(text)
        {
            return self.replan(can_retry);
        }
        Review::Accept
    }

    /// A fresh intermediate surface is useful context for the next decision.
    /// It does not authorize another click, or another copy of the same view.
    pub(super) fn replan(&mut self, can_retry: bool) -> Review {
        if !can_retry
            || self.navigation.uncertain_effect()
            || self.stalled >= 2
            || self.recoveries >= 8
        {
            if !self.observed_only && !self.navigation.uncertain_effect() {
                self.outcome = Some(LookupOutcome::Pending);
            }
            return Review::Replace(
                if self.chinese {
                    "我还无法核实目标是否达成，已暂停操作。"
                } else {
                    "I paused because I couldn't verify the requested result."
                }
                .into(),
            );
        }
        self.stalled += 1;
        self.recoveries += 1;
        let after_input = self.navigation.has_action();
        let guidance = if after_input {
            "This is an intermediate step. Check the user's final destination or result against the latest frame. If unfinished, continue from the visible state using only outstanding authorized steps. Never replay a delivered input. Report a concrete obstacle if blocked."
        } else if self.stalled == 1 {
            "The task is unresolved. Reinspect the approved view. Look for the functional equivalent of the requested control, including icons, a collapsed menu, tabs and other visible panes. Continue only within the original request."
        } else {
            "The initial route missed. Use one different evidence source such as a closer look at a relevant visible area. Never repeat an earlier input or assume the user wanted a different action. Give the exact obstacle when no safe route remains."
        };
        self.recovery = Some(guidance.into());
        Review::Continue {
            observe: !after_input
                && self.stalled == 1
                && self.quiet_views == 0
                && self.hints_from.is_none(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const PANEL: &str = "把那个能看分镜的面板调出来";

    fn fresh(words: &str) -> ScreenGoal {
        let args = json!({"action":"observe"});
        let receipt = json!({"data":{"frame":1,"status":"inspection","captureMs":8,
            "evidence":{"delivery":"not_sent","uncertain":false}}});
        let mut goal = ScreenGoal::from_observation(words, &args, &receipt, true).unwrap();
        goal.observe("start", &args, &receipt, false, true);
        goal
    }

    fn step(goal: &mut ScreenGoal, source: u64, relevant: bool, menu: bool) {
        let receipt = json!({"data":{"frame":source+1,"sourceFrame":source,"baselineFrame":source,
            "sameReceiver":true, "sameView":true, "captureMs":4, "inputEpochMatched":true,
            "screenChanged":true, "targetRegionChanged":relevant, "menuVisible":menu,
            "status":"input_delivered","evidence":{"delivery":"delivered",
                "effectObserved":true,"uncertain":false}}});
        goal.observe(
            "navigate",
            &json!({"action":"click","frame":source,"x":source*50,"y":130}),
            &receipt,
            false,
            true,
        );
    }

    #[test]
    fn screen_goal_unfamiliar_panel_recovers_six_real_steps_but_not_desktop_noise() {
        let mut goal = fresh(PANEL);
        for n in 1..=6 {
            step(&mut goal, n, true, n == 1);
            let draft = if n == 1 {
                "已打开菜单。"
            } else {
                "已点击下一层选项。"
            };
            assert!(
                matches!(
                    goal.review(draft, true),
                    Review::Continue { observe: false }
                ),
                "step {n}"
            );
            assert_eq!(goal.recovery_view(), None);
        }
        step(&mut goal, 7, true, false);
        assert!(matches!(
            goal.review("已打开分镜面板。", true),
            Review::Accept
        ));
        assert_eq!(goal.outcome(), None);

        let mut unrelated = fresh(PANEL);
        for n in 1..=3 {
            step(&mut unrelated, n, false, false);
            let result = unrelated.review("有一条新通知。", true);
            if n < 3 {
                assert!(matches!(result, Review::Continue { observe: false }));
            } else {
                assert!(matches!(result, Review::Replace(_)));
            }
        }
        let mut bounded = fresh(PANEL);
        for n in 1..=9 {
            step(&mut bounded, n, true, false);
            let result = bounded.review("已点击下一层选项。", true);
            assert_eq!(
                matches!(result, Review::Continue { observe: false }),
                n <= 8
            );
        }
    }

    #[test]
    fn screen_goal_progress_needs_an_authorized_correlated_action() {
        let read = json!({"action":"observe"});
        let base = json!({"data":{"frame":1,"captureMs":4,"status":"inspection",
            "evidence":{"delivery":"not_sent","uncertain":false}}});
        for path in [
            "/actionOutcomeUnknown",
            "/sideEffect",
            "/data/inputEpochMatched",
        ] {
            let mut receipt = base.clone();
            match path {
                "/actionOutcomeUnknown" => receipt["actionOutcomeUnknown"] = json!(true),
                "/sideEffect" => receipt["sideEffect"] = json!("may_have_occurred"),
                _ => receipt["data"]["inputEpochMatched"] = json!(false),
            }
            assert!(ScreenGoal::from_observation(PANEL, &read, &receipt, true).is_none());
        }
        for words in ["停止。", "Stop!", "取消任务"] {
            assert!(ScreenGoal::from_observation(words, &read, &base, true).is_none());
        }
        let mut goal = fresh(PANEL);
        step(&mut goal, 1, false, false);
        assert!(matches!(
            goal.review("已打开分镜面板。", true),
            Review::Continue { observe: false }
        ));
        // A new timestamp and changed pixels on an independent read do not reset the retry count.
        let mut next = base.clone();
        next["data"]["frame"] = json!(3);
        next["data"]["screenChanged"] = json!(true);
        goal.observe("refresh", &read, &next, false, true);
        assert!(matches!(
            goal.review("已打开菜单。", true),
            Review::Continue { observe: false }
        ));
        step(&mut goal, 4, true, false); // no observed frame 4
        assert!(matches!(
            goal.review("已打开菜单。", true),
            Review::Replace(_)
        ));
    }

    #[test]
    fn screen_goal_intermediate_surfaces_yield_to_blockers_and_explicit_destinations() {
        let mut goal = fresh(PANEL);
        step(&mut goal, 1, true, true);
        for text in [
            "未获授权，已停止。",
            "请先登录。",
            "操作已暂停。",
            "用户接管了鼠标。",
            "出现两个同名项目，请选择一个。",
            "Please choose which one.",
            "Stop.",
        ] {
            assert!(matches!(goal.review(text, true), Review::Accept), "{text}");
        }
        assert!(matches!(
            goal.review("已打开菜单。", false),
            Review::Replace(_)
        ));
        goal.observe(
            "uncertain",
            &json!({"action":"click","frame":2}),
            &json!({"data":{"evidence":{"uncertain":true}}}),
            true,
            false,
        );
        assert!(matches!(
            goal.review("已打开菜单。", true),
            Review::Replace(_)
        ));

        for (ask, complete, menu) in [
            ("打开右键菜单", "已打开右键菜单。", true),
            (
                "Click the Settings button",
                "Clicked the Settings button.",
                true,
            ),
            (
                "Show the storyboard panel",
                "The storyboard panel is now visible.",
                false,
            ),
        ] {
            let mut ordinary = fresh(ask);
            step(&mut ordinary, 1, true, menu);
            assert!(
                matches!(ordinary.review(complete, true), Review::Accept),
                "{ask}"
            );
        }
    }
    #[test]
    fn screen_goal_unfamiliar_apps_can_replan_only_after_an_approved_view() {
        let ask = "把那个能看分镜的面板调出来";
        let inspect = json!({"action":"observe"});
        let view = json!({"data":{"frame":5,"status":"inspection","captureMs":8,
            "evidence":{"delivery":"not_sent","uncertain":false}}});
        assert!(ScreenGoal::from_observation(ask, &inspect, &view, false).is_none());
        assert!(
            ScreenGoal::from_observation(ask, &json!({"action":"click"}), &view, true).is_none()
        );
        for words in [
            "只看当前屏幕",
            "不要截图",
            "帮我删除此项目",
            "那你查一下",
            "不用操作，解释一下",
        ] {
            assert!(
                ScreenGoal::from_observation(words, &inspect, &view, true).is_none(),
                "{words}"
            );
        }
        let mut goal = ScreenGoal::from_observation(ask, &inspect, &view, true).unwrap();
        assert!(!goal.start_with_view());
        goal.observe("view", &inspect, &view, false, true);
        assert!(matches!(
            goal.review("没看到对应的控件。", true),
            Review::Continue { observe: true }
        ));
        assert!(matches!(
            goal.review("我来找一下。", true),
            Review::Continue { observe: false }
        ));
        assert!(matches!(
            goal.review("需要你确认选哪个项目。", true),
            Review::Accept
        ));
        assert!(goal.outcome().is_none());
        assert!(goal.recovery_view().is_none());
    }
}
