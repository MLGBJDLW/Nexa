use super::*;
use crate::llm::{Message, Role};
use serde_json::json;

const REQUEST: &str = "我在搜索框已经输入了百炼，请打开官网并搜索 Token Plan";

#[test]
fn screen_goal_destination_requires_more_than_an_intermediate_menu_or_other_pixels() {
    const QUERY: &str = "打开当前应用的设置面板，再进入高级选项";
    for overlay in [true, false] {
        let mut goal = ScreenGoal::parse(QUERY).unwrap();
        assert!(goal.navigation.destination());
        observe(&mut goal, 1, &[]);
        let mut first = delivered();
        first["data"]["targetRegionChanged"] = json!(overlay);
        first["data"]["menuVisible"] = json!(overlay);
        goal.observe("menu", &click(), &first, false, true);
        let draft = if overlay {
            "已打开菜单。"
        } else {
            "已打开设置面板。"
        };
        assert!(matches!(
            goal.review(draft, true),
            Review::Continue { observe: false }
        ));
        assert_eq!(goal.recovery_view(), None);
        assert_ne!(goal.outcome(), Some(LookupOutcome::Answered));
        if !overlay {
            assert!(matches!(
                goal.review("已进入高级选项。", true),
                Review::Continue { observe: false }
            ));
        }
        let mut next = delivered();
        next["data"]["sourceFrame"] = json!(2);
        next["data"]["baselineFrame"] = json!(2);
        next["data"]["frame"] = json!(3);
        next["data"]["menuVisible"] = json!(false);
        goal.observe(
            "advanced",
            &json!({"action":"click","frame":2,"x":150,"y":130}),
            &next,
            false,
            true,
        );
        assert!(matches!(
            goal.review("已进入高级选项。", true),
            Review::Accept
        ));
    }
    for (request, answer, menu) in [
        ("在这个软件里打开项目面板", "已打开项目面板。", false),
        ("在这个软件里打开工具菜单", "已打开工具菜单。", true),
    ] {
        let mut goal = ScreenGoal::parse(request).unwrap();
        observe(&mut goal, 1, &[]);
        let mut click_result = delivered();
        click_result["data"]["menuVisible"] = json!(menu);
        goal.observe("click", &click(), &click_result, false, true);
        assert!(
            matches!(goal.review(answer, true), Review::Accept),
            "{request}"
        );
    }
}

fn observe(goal: &mut ScreenGoal, frame: u64, hints: &[Value]) {
    let view = json!({"frame":frame,"controlCount":hints.len(),"controlHints":hints});
    goal.observe(
        "inspection",
        &json!({"action":"observe"}),
        &json!({"data":{
            "frame":frame,"controlCount":hints.len(),"captureMs":4,"status":"inspection",
            "sameReceiver":true,"evidence":{"delivery":"not_sent","uncertain":false}
        }}),
        false,
        true,
    );
    let message = Message::text_with_name(
        Role::Tool,
        format!("FRAME {frame} Host observation\n{view}"),
        "inspection",
    );
    goal.reconcile_hints(&[message]);
}

fn click() -> Value {
    json!({"action":"click","frame":1,"x":410,"y":340})
}

fn delivered() -> Value {
    json!({"data":{"frame":2,"sourceFrame":1,"baselineFrame":1,"sameReceiver":true,"captureMs":4,
        "inputEpochMatched":true,"status":"input_delivered","screenChanged":true,"targetRegionChanged":true,
        "evidence":{"delivery":"delivered","effectObserved":true,"uncertain":false}}})
}

fn field_goal(req: &str, mutate: impl FnOnce(&mut Value)) -> ScreenGoal {
    let mut g = ScreenGoal::parse(req).unwrap();
    observe(&mut g, 1, &[]);
    let mut receipt = delivered();
    receipt["data"]["searchReuseVerified"] = json!(true);
    mutate(&mut receipt);
    g.observe("click", &click(), &receipt, false, true);
    g.review("点了一下搜索框，还是没有找到官网。", true);
    g
}

#[test]
fn screen_goal_only_the_exact_verified_preload_can_recover_once() {
    let draft = "没有什么东西。";
    let mut g = field_goal(REQUEST, |_| {});
    assert_eq!(
        g.take_verified_search(draft),
        Some(json!({"action":"type","frame":2,"text":"百炼","submit":true}))
    );
    assert_eq!(g.take_verified_search(draft), None);
    for field in [
        "searchReuseVerified",
        "sameReceiver",
        "inputEpochMatched",
        "baselineFrame",
        "captureMs",
    ] {
        let mut g = field_goal(REQUEST, |receipt| receipt["data"][field] = Value::Null);
        assert_eq!(g.take_verified_search(draft), None, "{field}");
    }
    for request in [
        "打开百炼官网并搜索 Token Plan",
        "搜索框已输入了旧词，打开北极星官网并搜索指南",
    ] {
        assert_eq!(
            field_goal(request, |_| {}).take_verified_search(draft),
            None
        );
    }
    for draft in [
        "没有看到官网，可能登录账号不一致。",
        "没找到，是否继续？",
        "需要授权。",
        "已在官网。",
    ] {
        assert!(
            field_goal(REQUEST, |_| {})
                .take_verified_search(draft)
                .is_none(),
            "{draft}"
        );
    }
    let mut changed = field_goal(REQUEST, |_| {});
    changed.refresh(Some(3));
    assert_eq!(changed.take_verified_search(draft), None);
    let mut uncertain = field_goal(REQUEST, |r| {
        r["data"]["evidence"]["uncertain"] = json!(true)
    });
    assert_eq!(uncertain.take_verified_search(draft), None);
}

#[test]
fn screen_goal_only_click_without_writing_may_recover_combined_action() {
    for (sent, eligible) in [(false, true), (true, false)] {
        let mut goal = ScreenGoal::parse(REQUEST).unwrap();
        observe(&mut goal, 1, &[]);
        let mut r = delivered();
        r["data"]["textSent"] = json!(sent);
        r["data"]["submitSent"] = json!(false);
        r["data"]["searchInput"] = json!("focus_only");
        r["data"]["searchReuseVerified"] = json!(true);
        let mut args = click();
        args["text"] = json!("百炼");
        args["submit"] = json!(true);
        goal.observe("click", &args, &r, false, true);
        assert!(matches!(
            goal.review("没看到结果", true),
            Review::Continue { .. }
        ));
        assert_eq!(goal.take_verified_search("没看到结果").is_some(), eligible);
    }
}

#[test]
fn screen_goal_second_query_requires_both_a_scoped_link_and_document_transition() {
    for (role, tag, source, changed, ambiguous, permit) in [
        ("link", "official_result", "uia", true, false, true),
        ("link", "official_result", "uia", true, true, false),
        ("link", "official_result", "uia", false, false, false),
        ("link", "result_link", "uia", true, false, false),
        ("visual_text", "official_result", "ocr", true, false, false),
        ("button", "search_submit", "uia", true, false, false),
    ] {
        let mut goal = ScreenGoal::parse(REQUEST).unwrap();
        observe(
            &mut goal,
            1,
            &[
                json!({"role":role,"match":tag,"source":source,"x":410,"y":340,"ambiguous":ambiguous}),
            ],
        );
        let mut r = delivered();
        r["data"]["searchDocumentChanged"] = json!(changed);
        goal.observe("click", &click(), &r, false, true);
        assert_eq!(goal.site_reached(), permit, "{tag}/{role}/{changed}");
        assert!(
            matches!(goal.review("已打开官网。", true), Review::Continue { .. }),
            "opening is intermediate"
        );
        assert!(!goal.scope().permits_at(
            &json!({"action":"type","frame":2,"text":"别的词","submit":true}),
            Some(2),
            REQUEST,
            goal.site_reached()
        ));
        goal.refresh(Some(3));
        assert!(!goal.site_reached());
    }
}

#[test]
fn screen_goal_tabs_rebind_a_positional_clue_to_new_controls_only() {
    let word = "切换到之前那个项目记录页签";
    let tab = |x| json!({"role":"tab_item","match":"tab_target","source":"uia","x":x,"y":140,"ambiguous":true});
    let mut goal = ScreenGoal::parse(word).unwrap();
    observe(&mut goal, 1, &[tab(350), tab(200)]);
    assert!(goal.needs_clarification());
    assert!(matches!(goal.review("已进入", true), Review::Replace(_)));
    assert_eq!(goal.outcome(), Some(LookupOutcome::ChooseTab));
    for (words, x) in [("右边那个", 630), ("左边的", 210)] {
        let nudge = Followup::parse(words).unwrap();
        assert!(nudge.permits(LookupOutcome::ChooseTab));
        assert!(!nudge.permits(LookupOutcome::Login));
        assert!(!nudge.permits(LookupOutcome::Pending));
        let mut next = ScreenGoal::parse(word).unwrap();
        next.resolve_followup(nudge);
        assert!(next.needs_clarification());
        observe(&mut next, 2, &[tab(630), tab(210)]);
        assert!(!next.needs_clarification());
        assert_eq!(next.chosen_tab(), Some((2, x, 140)));
        observe(&mut next, 3, &[tab(620)]);
        assert!(next.needs_clarification() && next.chosen_tab().is_none());
    }
}

#[test]
fn screen_goal_application_navigation_is_distinct_from_public_or_literal_requests() {
    for words in [
        "打开刚才那个登录页",
        "回到那个设置页面",
        "在这个软件里打开项目面板",
        "帮我打开之前那个控制台的页签",
        "Switch to the previous account login tab",
    ] {
        let g = ScreenGoal::parse(words).unwrap_or_else(|| panic!("missed {words}"));
        assert!(g.start_with_view());
        assert!(g.prefer_existing());
        assert!(matches!(g.scope(), Scope::Current | Scope::Navigate));
    }
    for words in [
        "切回上个窗口",
        "切回刚才的窗口",
        "切到上一个标签页",
        "帮我查一下这里的租金",
        "看看这里有没有地铁站",
        "从这里到北京有多远",
        "怎么打开那个登录页",
        "Don't open the login tab",
        "请翻译这句话，打开官网并搜索",
        "介绍一下打开网页的方法",
    ] {
        assert!(!screen_goal(words), "{words}");
    }
}
