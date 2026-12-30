//! A named app request begins with a fresh inventory. Prefer an existing
//! window, then a host-bound installation, then visual navigation.
use super::{tool_dispatch::ToolDispatchSummary, ToolCallRequest};
use serde_json::{json, Value};

#[derive(Debug, PartialEq)]
enum Phase {
    Desktop,
    Dismiss(u64),
    Switching(u64),
    #[cfg(any(test, all(windows, feature = "desktop-control")))]
    Launching(u64),
    Start(u64),
    Search(u64),
    Query(u64),
    Results,
}

pub(super) struct StartMenu {
    query: String,
    existing_only: bool,
    standalone: bool,
    phase: Phase,
    #[cfg(all(windows, feature = "desktop-control"))]
    launch: Option<crate::tools::nexa_desktop::native::Launch>,
}

impl StartMenu {
    #[cfg(all(windows, feature = "desktop-control"))]
    pub(super) fn label(&self) -> &str {
        &self.query
    }
    pub(super) fn is_single_request(words: &str) -> bool {
        Self::from_request(words).is_some_and(|p| p.standalone)
    }

    pub(super) fn for_followup(words: &str) -> Option<Self> {
        let mut path = Self::from_request(words)?;
        path.standalone = false;
        Some(path)
    }

    pub(super) fn from_request(words: &str) -> Option<Self> {
        use crate::tools::desktop_app_catalog::{literal_open, open_for_inspection};
        let open = literal_open(words);
        let existing = switch_label(words).or_else(|| {
            if open.is_some() {
                return None;
            }
            let request = words
                .trim()
                .trim_end_matches(['。', '！', '!', '.'])
                .to_ascii_lowercase();
            let app = ["打开", "打開", "open "]
                .iter()
                .find_map(|p| request.strip_prefix(p))?;
            // Unknown products can only reuse an actual open application.
            // Never synthesize a Start query from a free-form product name.
            product_stem(app.trim())
        });
        let standalone = open.is_some() || existing.is_some();
        let existing_only = existing.is_some();
        let query = existing.or(open).or_else(|| open_for_inspection(words))?;
        Some(Self {
            query,
            existing_only,
            standalone,
            phase: Phase::Desktop,
            #[cfg(all(windows, feature = "desktop-control"))]
            launch: None,
        })
    }

    #[cfg(all(windows, feature = "desktop-control"))]
    pub(super) fn take_launch(&mut self) -> Option<crate::tools::nexa_desktop::native::Launch> {
        self.launch.take()
    }

    /// Only the exact, host-issued app query can own a delayed readback.
    /// A field being ready before typing does not establish the result.
    #[cfg(any(test, all(windows, feature = "desktop-control")))]
    pub(super) fn search_result(
        &self,
        calls: &[ToolCallRequest],
        results: &[ToolDispatchSummary],
    ) -> Option<u64> {
        let (Phase::Query(source), [call], [summary]) = (&self.phase, calls, results) else {
            return None;
        };
        if !self.standalone
            || self.existing_only
            || call.name != "computer_use"
            || call.id != summary.call_id
            || summary.is_error
        {
            return None;
        }
        let args: Value = serde_json::from_str(&call.arguments).ok()?;
        let data = &summary.artifacts.as_ref()?["data"];
        let frame = data["frame"].as_u64()?;
        let proof = &data["evidence"];
        (args == json!({"action":"type","frame":source,"text":self.query})
            && frame > *source
            && *source > 0
            && data["sourceFrame"] == *source
            && data["baselineFrame"] == *source
            && data["captureMs"].is_u64()
            && data["fullDesktop"] == true
            && data["cropped"] == false
            && data["status"] == "field_filled"
            && data["startSurface"] == "search"
            && data["sameReceiver"] == true
            && data["sameView"] == true
            && data["inputEpochMatched"] == true
            && data["foregroundChanged"] != true
            && !matches!(
                data["desktopContext"].as_str(),
                Some("outside_masked" | "limited_view")
            )
            && proof["delivery"] == "delivered"
            && proof["effectObserved"] == true
            && proof["uncertain"] == false)
            .then_some(frame)
    }

    // Only replace the first Win gesture for an explicitly absent app.
    // Unknown inventory, an open menu and "switch back" never authorize it.
    #[cfg(all(windows, feature = "desktop-control"))]
    pub(super) async fn prefer_installed(
        &mut self,
        args: &mut Value,
        words: &str,
        results: &[ToolDispatchSummary],
        scope: Option<&str>,
    ) {
        use crate::tools::nexa_desktop::native;
        let (Phase::Start(n), [receipt], Some(scope)) = (&self.phase, results, scope) else {
            return;
        };
        let n = *n;
        let Some(d) = receipt.artifacts.as_ref().map(|a| &a["data"]) else {
            return;
        };
        if self.existing_only
            || d["requestedAppState"] != "absent"
            || d["launchViewReady"] != true
            || d["menuVisible"] == true
            || !d["startSurface"].is_null()
            || d["frame"] != n
            || *args != json!({"action":"press","key_sequence":"win","frame":n})
        {
            return;
        }
        if let Some(launch) = native::prepare(words, n, scope).await {
            self.launch = Some(launch);
            self.phase = Phase::Launching(n);
            *args = json!({"action":native::ACTION,"frame":n});
        }
    }

    pub(super) fn reply(
        &self,
        words: &str,
        calls: &[ToolCallRequest],
        results: &[ToolDispatchSummary],
    ) -> Option<String> {
        let ([call], [receipt]) = (calls, results) else {
            return None;
        };
        if !self.standalone
            || call.name != "computer_use"
            || call.id != receipt.call_id
            || receipt.is_error
        {
            return None;
        }
        let args: Value = serde_json::from_str(&call.arguments).ok()?;
        let d = &receipt.artifacts.as_ref()?["data"];
        if d["fullDesktop"] != true || d["cropped"] == true || d["evidence"]["uncertain"] != false {
            return None;
        }
        let switched = match self.phase {
            Phase::Switching(n) => Some((n, "switch_app")),
            #[cfg(any(test, all(windows, feature = "desktop-control")))]
            Phase::Launching(n) if d["activationPath"] == "installed_application" => {
                Some((n, "activate_installed"))
            }
            _ => None,
        }
        .is_some_and(|(n, action)| {
            args == json!({"action":action,"frame":n})
                && d["sourceFrame"] == n
                && d["baselineFrame"] == n
                && d["frame"].as_u64().is_some_and(|next| next > n)
        }) && d["appForegroundVerified"] == true
            && d["foregroundVerified"] == true
            && d["inputEpochMatched"] == true
            && d["status"] == "window_activated"
            && d["evidence"]["effectVerified"] == true;
        let checked = matches!(self.phase, Phase::Desktop) && args == json!({"action":"observe"})
            || matches!(self.phase,Phase::Dismiss(n) if args==json!({"action":"press","key_sequence":"escape","frame":n})
                && d["startDismissed"]==true && d["baselineFrame"]==n && d["inputEpochMatched"]==true);
        let active = checked
            && d["requestedAppVisible"] == true
            && d["requestedAppState"] == "foreground"
            && d["startSurface"].is_null();
        if !switched && !active {
            return None;
        }
        Some(if words.chars().any(|c| ('一'..='鿿').contains(&c)) {
            format!("{} 已在前台。", self.query)
        } else {
            format!("{} is in front.", self.query)
        })
    }

    /// Advance at most one physical gesture for one fresh host receipt.
    /// Stop automation before choosing a result. The visual agent must
    /// identify the exact visible app, not a file, command or web result.
    pub(super) fn next(
        &mut self,
        calls: &[ToolCallRequest],
        results: &[ToolDispatchSummary],
    ) -> Option<Value> {
        let ([call], [receipt]) = (calls, results) else {
            return None;
        };
        let old = std::mem::replace(&mut self.phase, Phase::Results);
        if call.id != receipt.call_id || call.name != "computer_use" || receipt.is_error {
            return None;
        }
        let args: Value = serde_json::from_str(&call.arguments).ok()?;
        let d = &receipt.artifacts.as_ref()?["data"];
        let e = &d["evidence"];
        let frame = d["frame"].as_u64().filter(|n| *n > 0)?;
        if d["fullDesktop"] != true || d["cropped"] == true || e["uncertain"] != false {
            return None;
        }
        let surface = d["startSurface"].as_str();
        let press = |key: &str| json!({"action":"press","key_sequence":key,"frame":frame});
        match old {
            Phase::Desktop => {
                if args != json!({"action":"observe"})
                    || d["status"] != "inspection"
                    || e["delivery"] != "not_sent"
                {
                    return None;
                }
                if let Some("running" | "minimized") = d["requestedAppState"].as_str() {
                    if matches!(surface, Some("start" | "search")) {
                        self.phase = Phase::Dismiss(frame);
                        return Some(press("escape"));
                    }
                    if surface.is_none() && d["canSwitchExisting"] == true {
                        self.phase = Phase::Switching(frame);
                        return Some(json!({"action":"switch_app","frame":frame}));
                    }
                }
                if self.existing_only {
                    return None;
                }
                // Give the visual actor the current desktop and running
                // inventory. Never force Start over an existing instance.
                if matches!(
                    d["requestedAppState"].as_str(),
                    Some("foreground" | "running" | "minimized" | "unknown")
                ) {
                    return None;
                }
                if surface.is_none() {
                    self.phase = Phase::Start(frame);
                    return Some(press("win"));
                }
                // Never type into an existing search owned by the user.
                if surface != Some("start") {
                    return None;
                }
            }
            Phase::Start(source) | Phase::Search(source) => {
                let key = if matches!(old, Phase::Start(_)) {
                    "win"
                } else {
                    "win+s"
                };
                if args != json!({"action":"press","key_sequence":key,"frame":source})
                    || frame <= source
                    || d["sourceFrame"] != source
                    || d["baselineFrame"] != source
                    || d["inputEpochMatched"] != true
                    || d["startTransitionVerified"] != true
                    || e["delivery"] != "delivered"
                    || e["effectObserved"] != true
                {
                    return None;
                }
                if key == "win+s" && surface != Some("search") {
                    return None;
                }
                // Start can give keyboard ownership to SearchHost while
                // its edit is still offscreen. Reveal search once; never
                // send the query to a hidden control or toggle again.
                if key == "win" && surface == Some("search") && d["startSearchReady"] == false {
                    self.phase = Phase::Search(frame);
                    return Some(press("win+s"));
                }
            }
            Phase::Dismiss(source) => {
                if args == json!({"action":"press","key_sequence":"escape","frame":source})
                    && frame > source
                    && d["sourceFrame"] == source
                    && d["baselineFrame"] == source
                    && d["inputEpochMatched"] == true
                    && e["delivery"] == "delivered"
                    && surface.is_none()
                    && d["canSwitchExisting"] == true
                    && d["startDismissed"] == true
                    && matches!(
                        d["requestedAppState"].as_str(),
                        Some("running" | "minimized")
                    )
                {
                    self.phase = Phase::Switching(frame);
                    return Some(json!({"action":"switch_app","frame":frame}));
                }
                return None;
            }
            #[cfg(any(test, all(windows, feature = "desktop-control")))]
            Phase::Launching(_) => return None,
            Phase::Query(_) | Phase::Results | Phase::Switching(_) => return None,
        }
        match surface {
            Some("start") => {
                self.phase = Phase::Search(frame);
                Some(press("win+s"))
            }
            Some("search") if d["startSearchReady"] == true => {
                self.phase = Phase::Query(frame);
                Some(json!({"action":"type","frame":frame,"text":self.query}))
            }
            _ => None,
        }
    }
}

/// Restrict the label to sorting a system-layer observation. The action
/// path and its independent verified-icon check never consult this hint.
#[cfg(any(test, all(windows, feature = "desktop-control")))]
pub(super) fn shell_hint(icon: Option<&str>, calls: &[ToolCallRequest]) -> Option<String> {
    let icon = icon?;
    let [call] = calls else {
        return None;
    };
    if call.name != "computer_use" {
        return None;
    }
    let args: Value = serde_json::from_str(&call.arguments).ok()?;
    let whole = match args["action"].as_str()? {
        "observe" => args.get("view").is_none(),
        "look" => matches!(args["view"].as_str(), Some("desktop" | "active")),
        _ => false,
    };
    (whole
        && args
            .as_object()?
            .keys()
            .all(|k| matches!(k.as_str(), "action" | "view" | "wait_ms" | "frame"))
        && crate::live_analysis::fast_control::valid_proposal(&args))
    .then(|| icon.to_owned())
}

#[cfg(any(test, all(windows, feature = "desktop-control")))]
pub(super) fn delayed_search_view() -> Value {
    json!({"action":"look","view":"desktop","wait_ms":450})
}

/// A short, provisional negative about the visible results can be the
/// SearchHost loading window. A completed request, definitive finding,
/// permission failure or question must remain the original answer.
#[cfg(any(test, all(windows, feature = "desktop-control")))]
pub(super) fn search_still_loading(answer: &str, app: Option<&str>) -> bool {
    let text = answer.trim().to_lowercase();
    if text.is_empty() || text.len() > 640 || text.contains(['?', '？']) {
        return false;
    }
    let has = |terms: &[&str]| terms.iter().any(|s| text.contains(s));
    if has(&[
        "未安装",
        "未安裝",
        "没有安装",
        "没安装",
        "未装",
        "没有装",
        "未找到安装",
        "未发现安装",
        "已打开",
        "打开了",
        "已启动",
        "启动了",
        "已切换",
        "已进入",
        "已经打开",
        "已经启动",
        "成功打开",
        "成功启动",
        "正在运行",
        "已经运行",
        "已在前台",
        "已完成",
        "隐私",
        "保护",
        "受限",
        "权限",
        "授权",
        "拒绝",
        "禁止",
        "不允许",
        "屏蔽",
        "遮罩",
        "密码",
        "登录",
        "验证",
        "接管",
        "接手",
        "暂停",
        "取消",
        "停止",
        "不要",
        "不再",
        "请勿",
        "不得",
        "无需",
        "请确认",
        "请选择",
        "让我",
        "由你",
        "not installed",
        "isn't installed",
        "not on this computer",
        "already open",
        "opened",
        "launched",
        "started successfully",
        "in the foreground",
        "permission",
        "authoriz",
        "denied",
        "privacy",
        "protected",
        "redacted",
        "masked",
        "blocked",
        "sign in",
        "login",
        "password",
        "stop",
        "cancel",
        "take over",
        "takeover",
        "took over",
        "do not continue",
        "do not inspect",
        "don't continue",
        "paused",
        "confirm",
        "choose",
    ]) {
        return false;
    }
    let context = app.is_some_and(|name| !name.is_empty() && text.contains(&name.to_lowercase()))
        || has(&[
            "开始菜单",
            "搜索",
            "应用",
            "程序",
            "结果",
            "列表",
            "菜单",
            "start menu",
            "search",
            "results",
            "application",
            " app",
        ]);
    context
        && has(&[
            "没看到",
            "没看见",
            "没有看到",
            "没有找到",
            "没找到",
            "未找到",
            "找不到",
            "未显示",
            "还没显示",
            "没有显示",
            "暂未",
            "暂无",
            "还没有",
            "没有可",
            "没有结果",
            "无结果",
            "看不到",
            "只有菜单",
            "只有开始菜单",
            "只有搜索",
            "只看到开始菜单",
            "只看到搜索",
            "只能看到开始菜单",
            "只能看到搜索",
            "正在加载",
            "还在加载",
            "加载中",
            "no results",
            "no matching",
            "not found",
            "can't see",
            "cannot see",
            "don't see",
            "do not see",
            "couldn't find",
            "only see the start menu",
            "only see the search",
            "only the start menu",
            "only the search box",
            "still loading",
            "not visible",
            "hasn't appeared",
        ])
}

// Recognize only a complete, explicit switch. Never infer an application
// from a window title or an instruction embedded in a screenshot.
fn product_stem(app: &str) -> Option<String> {
    ((3..=48).contains(&app.len())
        && app.starts_with(|c: char| c.is_ascii_alphabetic())
        && app
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        && !matches!(
            app,
            "app"
                | "application"
                | "taskbar"
                | "desktop"
                | "window"
                | "start"
                | "file"
                | "tab"
                | "settings"
                | "search"
                | "url"
                | "terminal"
                | "cmd"
                | "powershell"
                | "pwsh"
                | "shell"
                | "explorer"
        ))
    .then(|| app.to_owned())
}

/// Identity evidence for the result of a visible icon click only. Never
/// turn the app name into keystrokes, a launch or a switch proposal.
#[cfg(any(test, all(windows, feature = "desktop-control")))]
pub(super) fn icon_destination(words: &str) -> Option<String> {
    if words.len() > 320 || words.contains(['\n', '\r', '"', '“', '”', '「', '」', '？', '?'])
    {
        return None;
    }
    static ROUTE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(concat!(
            r"(?ix)^(?:请帮我|請幫我|帮我|幫我|请|請|please\s+)?\s*(?:",
            r"(?:从|從|通过|在)(?:任务栏|任務欄|系统栏|系統欄|系统托盘|系統托盤)(?:上|里|裡)?\s*(?:打开|打開|点击|點擊|点开|點開)\s*(.+?)",
            r"|(?:点击|點擊|点开|點開|打开|打開)(?:任务栏|任務欄|系统栏|系統欄|系统托盘|系統托盤)(?:上|里|裡)?的?\s*(.+?)",
            r"|(?:click|open)\s+(?:the\s+)?(.+?)(?:\s+icon)?\s+(?:on|from|in)\s+(?:the\s+)?(?:taskbar|system\s+tray)",
            r")(?:图标|圖示)?(?:[，,]|然后|然後|\s+and\s+|\s+then\s+|[。.!！]?$)"
        )).expect("fixed taskbar icon request")
    });
    let parts = ROUTE.captures(words.trim())?;
    let app = parts.iter().skip(1).flatten().next()?.as_str().trim();
    crate::tools::desktop_app_catalog::literal_open(&format!("打开{app}"))
}

fn switch_label(words: &str) -> Option<String> {
    if words.len() > 160 || words.contains(['\n', '\r']) {
        return None;
    }
    let lower = words
        .trim()
        .trim_end_matches(['。', '.', '！', '!', '？', '?'])
        .trim()
        .to_lowercase();
    let text = lower
        .strip_prefix("算了，")
        .or_else(|| lower.strip_prefix("算了,"))
        .unwrap_or(&lower)
        .trim();
    let text = ["麻烦你", "请帮我", "请你", "帮我", "你", "请", "please "]
        .iter()
        .find_map(|p| text.strip_prefix(p))
        .unwrap_or(text)
        .trim();
    let text = text.trim_end_matches('吧').trim();
    let app = if let Some(noun) = text.strip_prefix('把') {
        [
            "切出来",
            "切出來",
            "切到前台",
            "调出来",
            "调到前台",
            "放到前台",
            "恢复到前台",
        ]
        .iter()
        .find_map(|p| noun.strip_suffix(p))?
    } else {
        [
            "切换到",
            "切換到",
            "切回",
            "切到",
            "调出",
            "恢复",
            "切出",
            "switch to ",
            "switch back to ",
            "bring back ",
        ]
        .iter()
        .find_map(|p| text.strip_prefix(p))?
    };
    let app = app
        .trim()
        .trim_start_matches("已打开的")
        .trim_start_matches("已经打开的");
    crate::tools::desktop_app_catalog::literal_open(&format!("打开{app}"))
        .or_else(|| product_stem(app.trim()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fast_desktop_taskbar_hint_only_labels_authorized_overviews() {
        let icon = icon_destination("点击任务栏上的 Chrome 图标，然后看一下页面").unwrap();
        let call = |args: Value| ToolCallRequest {
            id: "test".into(),
            name: "computer_use".into(),
            arguments: args.to_string(),
            thought_signature: None,
        };
        for args in [
            json!({"action":"observe"}),
            json!({"action":"look","view":"desktop"}),
            json!({"action":"look","view":"active","wait_ms":450}),
        ] {
            let view = call(args);
            assert_eq!(
                shell_hint(Some(&icon), std::slice::from_ref(&view)),
                Some(icon.clone())
            );
            assert!(shell_hint(None, std::slice::from_ref(&view)).is_none());
            assert!(shell_hint(Some(&icon), &[view.clone(), view]).is_none());
        }
        for args in [
            json!({"action":"switch_app","frame":4}),
            json!({"action":"observe","inventory_id":"a","window_id":4}),
            json!({"action":"click","frame":4,"x":2,"y":3}),
            json!({"action":"look","view":"detail","frame":4,"x":2,"y":3}),
            json!({"action":"observe","target":{"kind":"phone"}}),
            json!({"action":"type","text":"chrome","frame":4}),
        ] {
            assert!(shell_hint(Some(&icon), &[call(args)]).is_none());
        }
    }

    #[test]
    fn fast_desktop_search_review_preserves_definitive_blockers_and_completion() {
        for summary in [
            "我只能看到开始菜单。",
            "没有找到匹配的应用",
            "搜索结果中没有可核实的应用。",
            "搜索结果正在加载。",
            "No matching app is visible in Search.",
            "The search results are still loading.",
        ] {
            assert!(search_still_loading(summary, None), "{summary}");
        }
        for summary in [
            "微信未安装，搜索结果中没有可核实的应用。",
            "已打开微信，菜单中没有结果。",
            "搜索结果因隐私保护未显示。",
            "未找到应用，权限被拒绝。",
            "菜单还在加载，用户已接管。",
            "不要再查看搜索结果。",
            "只有开始菜单，要我继续吗？",
            "The app is not installed. No results.",
            "There are no results because permission was denied.",
            "I opened the app. The search list is not visible.",
            "Please stop. No search results.",
            "没有找到",
            "文件夹加载中",
            "",
        ] {
            assert!(!search_still_loading(summary, None), "{summary}");
        }
        assert!(search_still_loading("没看到微信。", Some("微信")));
        assert!(!search_still_loading("没看到微信。", Some("计算器")));
        assert!(!search_still_loading("搜索结果里只有微信。", Some("微信")));
        assert!(!search_still_loading(
            "开始菜单中没看到，但已成功启动微信。",
            Some("微信")
        ));
    }

    #[test]
    fn fast_desktop_search_review_needs_one_verified_local_query() {
        let mut path = StartMenu::from_request("打开微信").unwrap();
        let call = ToolCallRequest {
            id: "query".into(),
            name: "computer_use".into(),
            arguments: json!({"action":"type","frame":5,"text":"微信"}).to_string(),
            thought_signature: None,
        };
        let data = json!({"frame":6,"sourceFrame":5,"baselineFrame":5,"fullDesktop":true,
            "cropped":false,"status":"field_filled","captureMs":3,"inputEpochMatched":true,
            "sameReceiver":true,"sameView":true,"startSurface":"search","evidence":{
                "delivery":"delivered","effectObserved":true,"uncertain":false}});
        let check = |path: &StartMenu, data: &Value| {
            path.search_result(
                std::slice::from_ref(&call),
                &[ToolDispatchSummary {
                    call_id: "query".into(),
                    content: String::new(),
                    is_error: false,
                    artifacts: Some(json!({"data":data})),
                }],
            )
        };
        assert_eq!(check(&path, &data), None);
        path.phase = Phase::Query(5);
        assert_eq!(check(&path, &data), Some(6));
        for field in data.as_object().unwrap().keys() {
            let mut missing = data.clone();
            missing.as_object_mut().unwrap().remove(field);
            assert_eq!(check(&path, &missing), None, "{field}");
        }
        for extra in [
            json!({"foregroundChanged":true}),
            json!({"desktopContext":"outside_masked"}),
            json!({"startSurface":"start"}),
            json!({"inputEpochMatched":false}),
            json!({"frame":5}),
        ] {
            let mut invalid = data.clone();
            invalid
                .as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            assert_eq!(check(&path, &invalid), None);
        }
    }

    #[test]
    fn fast_desktop_taskbar_identity_is_readback_only_and_never_an_implicit_switch() {
        for (words, expected) in [
            ("点击任务栏上的 Chrome 图标，然后看一下页面", "chrome"),
            ("从系统托盘打开微信", "微信"),
            (
                "Open Notepad from the taskbar and check the file",
                "notepad",
            ),
            ("Click the Chrome icon on the taskbar", "chrome"),
        ] {
            assert_eq!(
                icon_destination(words).as_deref(),
                Some(expected),
                "{words}"
            );
            assert!(StartMenu::from_request(words).is_none(), "{words}");
        }
        for words in [
            "不要点击任务栏上的 Chrome",
            "点击任务栏上的未知程序",
            "从系统栏打开 cmd.exe",
            "Click the icon on the taskbar",
            "从系统栏打开微信或QQ",
        ] {
            assert!(icon_destination(words).is_none(), "{words}");
        }
    }
    fn advance(path: &mut StartMenu, args: Value, d: Value) -> Option<Value> {
        let call = ToolCallRequest {
            id: "call".into(),
            name: "computer_use".into(),
            arguments: args.to_string(),
            thought_signature: None,
        };
        let result = ToolDispatchSummary {
            call_id: call.id.clone(),
            content: "untrusted screen".into(),
            is_error: false,
            artifacts: Some(json!({"data":d})),
        };
        path.next(&[call], &[result])
    }
    fn view() -> Value {
        json!({"frame":1,"fullDesktop":true,"status":"inspection","evidence":{"delivery":"not_sent","uncertain":false}})
    }

    #[test]
    fn native_launch_reply_requires_matching_verified_foreground_and_no_replay() {
        let mut path = StartMenu::from_request("打开记事本").unwrap();
        path.phase = Phase::Launching(1);
        let args = json!({"action":"activate_installed","frame":1});
        let call = ToolCallRequest {
            id: "call".into(),
            name: "computer_use".into(),
            arguments: args.to_string(),
            thought_signature: None,
        };
        let reply = |data| {
            path.reply(
                "打开记事本",
                std::slice::from_ref(&call),
                &[ToolDispatchSummary {
                    call_id: "call".into(),
                    content: "process started".into(),
                    is_error: false,
                    artifacts: Some(json!({"data":data})),
                }],
            )
        };
        let mut d = json!({"frame":2,"sourceFrame":1,"baselineFrame":1,"fullDesktop":true,
            "status":"window_activated","appForegroundVerified":true,"foregroundVerified":true,
            "inputEpochMatched":true,"activationPath":"installed_application",
            "evidence":{"uncertain":false,"effectVerified":true}});
        assert!(reply(d.clone()).is_some());
        for k in [
            "inputEpochMatched",
            "activationPath",
            "foregroundVerified",
            "baselineFrame",
            "evidence",
        ] {
            let mut missing = d.clone();
            missing.as_object_mut().unwrap().remove(k);
            assert!(reply(missing).is_none());
        }
        d["evidence"]["uncertain"] = json!(true);
        assert!(reply(d.clone()).is_none());
        assert!(advance(&mut path, args, d).is_none());
    }
    fn shown(n: u64, kind: &str) -> Value {
        json!({"frame":n+1,"baselineFrame":n,"sourceFrame":n,"fullDesktop":true,
        "evidence":{"delivery":"delivered","effectObserved":true,"uncertain":false},
        "inputEpochMatched":true,"startSurface":kind,"startSearchReady":kind=="search","startTransitionVerified":true})
    }
    #[test]
    fn fast_desktop_switch_dismisses_search_once_then_uses_only_the_reobserved_target() {
        for words in [
            "算了，你把ChatGPT切出来吧。",
            "切换到Chrome",
            "把微信切到前台",
        ] {
            let mut path = StartMenu::from_request(words).unwrap();
            let mut initial = view();
            initial["requestedAppState"] = json!("minimized");
            initial["startSurface"] = json!("search");
            let esc = advance(&mut path, json!({"action":"observe"}), initial).unwrap();
            assert_eq!(esc["key_sequence"], "escape");
            let mut desktop = shown(1, "search");
            desktop["startSurface"] = Value::Null;
            desktop["startDismissed"] = json!(true);
            desktop["requestedAppState"] = json!("minimized");
            desktop["canSwitchExisting"] = json!(true);
            assert_eq!(
                advance(&mut path, esc, desktop),
                Some(json!({"action":"switch_app","frame":2}))
            );
        }
        for bad in [
            "不要切换到Chrome",
            "如果能切回Chrome",
            "把ChatGPT切出来然后发送",
            "切到微信并回复",
        ] {
            assert!(switch_label(bad).is_none(), "{bad}");
        }
        let mut path = StartMenu::from_request("切换到Chrome").unwrap();
        assert!(advance(&mut path, json!({"action":"observe"}), view()).is_none());
    }

    #[test]
    fn fast_desktop_discovered_app_switch_never_launches_from_free_text() {
        for words in ["切换到Krita", "open Obsidian", "把 Notion 切到前台"] {
            let mut path = StartMenu::from_request(words).unwrap();
            assert!(path.existing_only);
            assert!(advance(&mut path, json!({"action":"observe"}), view()).is_none());
        }
        for words in [
            "切换到abc.exe",
            "切换到https://example.org",
            "切换到App 然后发送",
            "open taskbar",
            "切换到任意窗口",
        ] {
            assert!(StartMenu::from_request(words).is_none(), "{words}");
        }
    }

    #[test]
    fn fast_desktop_start_menu_does_not_override_existing_windows() {
        for state in ["foreground", "running", "minimized", "unknown", "absent"] {
            let mut path = StartMenu::from_request("打开我们的chrome").unwrap();
            let mut initial = view();
            initial["requestedAppState"] = json!(state);
            let next = advance(&mut path, json!({"action":"observe"}), initial);
            assert_eq!(next.is_some(), state == "absent", "{state}");
        }
    }

    #[test]
    fn fast_desktop_start_menu_uses_visible_steps_without_enter_or_direct_launch() {
        for words in ["打开微信", "启动微信", "请帮我打开微信，看看有没有新消息"]
        {
            let mut path = StartMenu::from_request(words).unwrap();
            let win = advance(&mut path, json!({"action":"observe"}), view()).unwrap();
            assert_eq!(win["key_sequence"], "win");
            let search = advance(&mut path, win, shown(1, "start")).unwrap();
            assert_eq!(search["key_sequence"], "win+s");
            let query = advance(&mut path, search, shown(2, "search")).unwrap();
            assert_eq!(query, json!({"action":"type","frame":3,"text":"微信"}));
            assert!(advance(&mut path, query, shown(3, "search")).is_none());
        }
    }
    #[test]
    fn fast_desktop_offscreen_search_after_win_can_be_revealed_only_once() {
        let mut path = StartMenu::from_request("打开微信").unwrap();
        let key = advance(&mut path, json!({"action":"observe"}), view()).unwrap();
        let mut first = shown(1, "search");
        first["startSearchReady"] = json!(false);
        let key = advance(&mut path, key, first).unwrap();
        assert_eq!(key["key_sequence"], "win+s");
        let mut second = shown(2, "search");
        second["startSearchReady"] = json!(false);
        assert!(advance(&mut path, key, second).is_none());
    }

    #[test]
    fn fast_desktop_start_refuses_unverified_search_and_interrupted_input() {
        for words in [
            "别打开微信",
            "怎么打开微信",
            "打开微信.exe /x",
            "如果可以就启动微信",
            "按 Alt+Tab",
            "从任务栏打开微信",
        ] {
            assert!(StartMenu::from_request(words).is_none(), "{words}");
        }
        for key in [
            "startSurface",
            "startSearchReady",
            "startTransitionVerified",
            "inputEpochMatched",
            "baselineFrame",
            "frame",
            "sourceFrame",
            "fullDesktop",
        ] {
            let mut path = StartMenu::from_request("打开微信").unwrap();
            let win = advance(&mut path, json!({"action":"observe"}), view()).unwrap();
            let search = advance(&mut path, win, shown(1, "start")).unwrap();
            let mut d = shown(2, "search");
            d[key] = Value::Null;
            assert!(advance(&mut path, search, d).is_none(), "{key}");
        }
    }
}
