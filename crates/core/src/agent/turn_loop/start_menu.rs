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
            Phase::Results | Phase::Switching(_) => return None,
        }
        match surface {
            Some("start") => {
                self.phase = Phase::Search(frame);
                Some(press("win+s"))
            }
            Some("search") if d["startSearchReady"] == true => {
                Some(json!({"action":"type","frame":frame,"text":self.query}))
            }
            _ => None,
        }
    }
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
