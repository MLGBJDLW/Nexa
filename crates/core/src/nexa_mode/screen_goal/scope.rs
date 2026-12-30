//! Narrow an existing tool grant for tasks that explicitly start in
//! the current view. The same limits apply to direct and voice proposals.
use super::ScreenGoal;
use serde_json::Value;

#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub(crate) enum Scope {
    #[default]
    Navigate,
    Current,
    Visible,
    Scroll,
    Search,
}

impl Scope {
    pub(crate) fn restricted(self) -> bool {
        self != Self::Navigate
    }

    /// A correction can narrow an active request. A new operation outside
    /// the old scope requires a separate user request.
    pub(crate) fn intersect(self, other: Self) -> Self {
        use Scope::*;
        match (self, other) {
            (Navigate, scope) | (scope, Navigate) => scope,
            (Visible, _) | (_, Visible) => Visible,
            (Scroll, _) | (_, Scroll) => Scroll,
            (Current, _) | (_, Current) => Current,
            (Search, Search) => Search,
        }
    }

    fn offers(self, action: &str) -> bool {
        match action {
            "observe" | "look" | "highlight" | "annotate" => true,
            "scroll" => self != Self::Visible,
            "click" => matches!(self, Self::Current | Self::Search),
            "type" | "press" => self == Self::Search,
            _ => false,
        }
    }

    pub(crate) fn project(self, tool: &mut crate::llm::ToolDefinition) {
        if !self.restricted() {
            return;
        }
        tool.description = match self {
            Self::Visible => "Read the current screen. If needed, inspect detail with look. Do not change the page.",
            Self::Scroll => "Observe the current pane and use one requested scroll on its latest FRAME. Read back the new content. Never repeat a scroll at the edge.",
            Self::Search => "Search within the current page. Use only the user's literal query in its verified search box. Ctrl+F may locate visible text. Never use bare Enter, change apps, or submit a form.",
            _ => "Continue the lookup in the current window using the latest FRAME. You may observe, read detail with look, scroll, navigate with an ordinary left click, or mark the result. Never type, submit or switch apps.",
        }.into();
        if let Some(fields) = tool.parameters["properties"].as_object_mut() {
            fields.retain(|key, _| match key.as_str() {
                "action" | "frame" | "x" | "y" | "view" | "display_index" | "wait_ms"
                | "highlight_style" | "points" | "edits" => true,
                "scroll_x" | "scroll_y" | "wait_for" => self.offers("scroll"),
                "text" | "submit" | "key_sequence" => self == Self::Search,
                _ => false,
            });
            if let Some(actions) = fields
                .get_mut("action")
                .and_then(|a| a["enum"].as_array_mut())
            {
                actions.retain(|a| a.as_str().is_some_and(|action| self.offers(action)));
            }
            if let Some(key) = fields.get_mut("key_sequence") {
                *key = serde_json::json!({"type":"string","enum":["ctrl+f"]});
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn permits(self, args: &Value, frame: Option<u64>, request: &str) -> bool {
        self.permits_at(args, frame, request, false)
    }

    pub(crate) fn permits_at(
        self,
        args: &Value,
        frame: Option<u64>,
        request: &str,
        on_site: bool,
    ) -> bool {
        if !self.restricted() {
            return true;
        }
        let Some(action) = args["action"].as_str() else {
            return false;
        };
        if !self.offers(action) || !crate::live_analysis::fast_control::valid_proposal(args) {
            return false;
        }
        if self == Self::Search && frame.is_some() && args["frame"].as_u64() == frame {
            if action == "press" {
                return args["key_sequence"] == "ctrl+f";
            }
            if let Some(text) = args["text"]
                .as_str()
                .filter(|_| matches!(action, "click" | "type"))
            {
                let latest = crate::control_history::task::request_body(request)
                    .lines()
                    .next_back()
                    .unwrap_or_default();
                let operand = match super::browser_search_terms(latest) {
                    Some(terms) => {
                        if on_site {
                            terms.on_site
                        } else {
                            terms.initial
                        }
                    }
                    None => literal_search(request),
                };
                return !text.trim().is_empty()
                    && text.len() <= 512
                    && !text.chars().any(char::is_control)
                    && operand == Some(text)
                    && args["intent"].is_null()
                    && args["modifiers"].is_null()
                    && args["button"].as_str().unwrap_or("left") == "left"
                    && args["click_count"].as_u64().unwrap_or(1) == 1
                    && (args["submit"] != true
                        || crate::live_analysis::control_session::combined_query(args));
            }
        }
        ScreenGoal::permits_followup(args, frame)
    }
}

// A bare compound such as 搜索结果 describes a page. Keep looking for a
// separate imperative in the same request. Quoted operands stay intact.
pub(super) fn after_result_label(text: &str) -> Option<&str> {
    text.strip_prefix("搜索结果")
        .or_else(|| text.strip_prefix("检索结果"))
}

/// Only the search operand may be typed. Instructions, unrelated account
/// numbers and follow-up clauses are never part of the search query.
pub(super) fn literal_search(words: &str) -> Option<&str> {
    // DesktopProgress joins steering corrections with a newline. Use only
    // the newest clause, just as Sequence::refine_request does. An unrelated
    // correction must not retain permission to type the old operand.
    let words = crate::control_history::task::request_body(words)
        .lines()
        .next_back()?
        .trim();
    static VERB: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(concat!(
            r"(?ix)(?:搜索框|搜索栏)\s*(?:中|内|里)?\s*(?:输入|查找|查询|检索|搜索)",
            r"|(?:站内查(?:询)?|搜索|搜一下|检索)(?:一下)?",
            r"|\bsearch\s+(?:(?:this|the\s+current|the\s+active)\s+(?:tab|page|window|site)\s+)?for\s+",
            r"|\bctrl\s*\+\s*f(?:\s*(?:查找|输入|搜索|find\b|search\s+for\b))?"
        )).unwrap()
    });
    static END: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(concat!(
            r"(?ix)[，,；;。！？!?]|\s+(?:and\s+then|then|and\s+(?:read|look|show|check|tell|click|open|view))\s+",
            r"|\s+(?:on|in)\s+(?:this|the\s+current)\s+(?:page|tab|window|site)\b",
            r"|然后|接着|随后|再(?:查|看|点|读|告诉)|并(?:查|看|点|读|告诉)",
            r"|(?:看下|看一下|看看|查看|告诉我|读出)(?:搜索|查询)?结果"
        )).unwrap()
    });
    let verb = VERB
        .find_iter(words)
        .find(|v| after_result_label(&words[v.start()..]).is_none())?;
    let tail = words[verb.end()..]
        .trim_start_matches([' ', '\t', ':', '：'])
        .trim_start();
    // In “查看当前页面的搜索结果” the word 搜索 names the result
    // area. It is not an instruction to submit the text “结果”.
    let prefix = words[..verb.start()].trim_end();
    if verb.as_str() == "搜索"
        && (words[verb.end()..].starts_with(['框', '栏'])
            || (prefix.ends_with('的')
                || ["查看", "看看", "看下", "读出"]
                    .iter()
                    .any(|v| prefix.contains(v)))
                && [
                    "结果", "历史", "记录", "引擎", "功能", "选项", "范围", "设置", "词", "页面",
                ]
                .iter()
                .any(|noun| words[verb.end()..].starts_with(noun)))
    {
        return None;
    }
    for (left, right) in [
        ('“', '”'),
        ('「', '」'),
        ('『', '』'),
        ('"', '"'),
        ('\'', '\''),
        ('‘', '’'),
    ] {
        if let Some(body) = tail.strip_prefix(left) {
            return body
                .split_once(right)
                .map(|(term, _)| term.trim())
                .filter(|s| !s.is_empty());
        }
    }
    let term = END
        .find(tail)
        .map_or(tail, |end| &tail[..end.start()])
        .trim()
        .trim_end_matches('.')
        .trim();
    (!term.is_empty() && !term.contains(['\n', '\r', '“', '”', '「', '」', '"'])).then_some(term)
}

/// Referring to a UI pattern in prose, a code request or a design brief
/// is not a request to find that pattern on the user's computer.
pub(in crate::nexa_mode) fn discussion(text: &str) -> bool {
    static TOPIC: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(concat!(
            r"(?ix)^(?:请(?:你)?|帮我|给我|麻烦你|please\s+)*(?:翻译|解释|介绍|设计|写一|编写|生成|做一个|举例|假设|假如|",
            r"translate\b|explain\b|design\b|write\b|implement\b|generate\b|imagine\b|suppose\b)",
            r"|(?:图标素材|设计灵感|代码示例|是什么意思|什么意思|使用教程|示例代码|图标设计|组件的?用法)",
            r"|\b(?:code\s+example|example\s+code|icon\s+design|design\s+inspiration|button\s+icons?\s+for|tutorial\s+on)\b"
        )).unwrap()
    });
    TOPIC.is_match(text.trim())
}

/// Match English control names as words. ASCII boundaries also work for
/// an English control name embedded in a Chinese request.
pub(in crate::nexa_mode) fn english_control(text: &str) -> bool {
    static UI: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(?i)(?-u:\b)(?:buttons?|icons?|toolbars?|menus?|menu items?|checkbox(?:es)?|sliders?|text box(?:es)?|tab key|search box(?:es)?|address bar)(?-u:\b)").unwrap()
    });
    UI.is_match(text)
}

fn named_entry_control(text: &str) -> bool {
    static ENTRY: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(
            r"(?i)(?-u:\b)(?:buttons?|icons?|menu items?|search box(?:es)?|address bar)(?-u:\b)",
        )
        .unwrap()
    });
    ENTRY.is_match(text)
}

fn software_entry(text: &str) -> bool {
    if !text.contains("入口") && !text.contains("entry point") {
        return false;
    }
    // An entrance by itself can refer to a station, venue or street.
    // Require the name of a software feature or a digital surface.
    static ENTRY: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(concat!(
            r"(?ix)(?:界面|页面|网页|网站|浏览器|窗口|屏幕|应用|软件|菜单|侧栏|侧边栏|工具栏|控制台|任务栏|桌面)",
            r"|(?:设置|设定|配置|登录|注册|退出|账号|账户|个人中心|帮助|反馈|更新|导出|导入|上传|下载|订阅|充值|支付|订单|权限|通知|搜索|分享)(?:的)?入口",
            r"|(?-u:\b)(?:app|application|browser|dashboard|page|site|window|screen|settings|preferences|login|export|import|download|upload|sign\s+in)(?-u:\b)"
        )).unwrap()
    });
    ENTRY.is_match(text)
}

pub(crate) fn locate_entry(words: &str) -> bool {
    let text = crate::control_history::task::request_body(words)
        .trim()
        .to_lowercase();
    if text.len() > 360
        || text.contains(['\n', '\r', '\u{60}'])
        || discussion(&text)
        || (super::current_surface(&text) && literal_search(&text).is_some())
    {
        return false;
    }
    let has = |items: &[&str]| items.iter().any(|item| text.contains(item));
    !has(&[
        "打开",
        "进入",
        "点开",
        "点击",
        "切换",
        "然后",
        "输入",
        "翻译",
        "解释",
        "不要",
        "别看",
        "click ",
        "open ",
        "switch ",
        " then ",
        "translate ",
        "do not ",
        "don't ",
    ]) && has(&[
        "查找",
        "找一下",
        "找出",
        "帮我找",
        "在哪",
        "查一下",
        "find ",
        "locate ",
        "where is ",
    ]) && (named_entry_control(&text)
        || software_entry(&text)
        || has(&["按钮", "图标", "菜单项", "地址栏", "搜索框", "搜索栏"]))
}

pub(super) fn more(text: &str) -> bool {
    static MORE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(concat!(
            r"(?ix)^(?:(?:请|帮我|请帮我|继续|再)\s*)?",
            r"(?:(?:往下|向下|下)?(?:滚动|滑动|滚|滑)(?:一下)?\s*[,，]?\s*(?:查看更多|看看下面|看更多|看看还有什么|查看下方内容)",
            r"|(?:please\s+)?scroll(?:\s+down)?\s+(?:to\s+)?(?:see|view|show|read)\s+more(?:\s+(?:rows|items|results))?)[。.！!]*$"
        )).unwrap()
    });
    MORE.is_match(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn screen_goal_existing_results_preserve_inspection_without_authorizing_a_query() {
        for words in [
            "已有搜索结果但没看见官网",
            "已经有搜索结果了，没看到官网",
            "当前页面的检索结果中没有官网",
        ] {
            assert_eq!(literal_search(words), None, "{words}");
            assert!(!Scope::Search.permits(
                &json!({"action":"type","frame":5,"text":"结果但没看见","submit":true}),
                Some(5),
                words,
            ));
        }
        let words = "已有搜索结果但没看见官网";
        let goal = ScreenGoal::parse(words).unwrap();
        assert_eq!(goal.scope(), Scope::Current);
        for action in [
            json!({"action":"look","view":"active","wait_ms":300}),
            json!({"action":"scroll","frame":5,"x":350,"y":450,"scroll_y":-4}),
        ] {
            assert!(goal.scope().permits(&action, Some(5), words), "{action}");
        }
        for words in [
            "不要打开之前登录那个页",
            "先别打开之前登录的那个页",
            "不要搜索百炼官网",
        ] {
            assert!(ScreenGoal::parse(words).is_none(), "{words}");
        }
        assert_eq!(literal_search("已有搜索结果，请重新搜索百炼"), Some("百炼"));
        assert_eq!(literal_search("在当前页搜索“搜索结果”"), Some("搜索结果"));
        assert_eq!(literal_search("在当前页搜索结果"), None);
        let staged = "已有搜索结果，打开百炼官网并站内搜索 Token Plan";
        let action = |text: &str| json!({"action":"type","frame":5,"text":text,"submit":true});
        let scope = ScreenGoal::parse(staged).unwrap().scope();
        assert_eq!(scope, Scope::Search);
        assert!(!scope.permits_at(&action("百炼"), Some(5), staged, false));
        assert!(!scope.permits_at(&action("Token Plan"), Some(5), staged, false));
        assert!(scope.permits_at(&action("Token Plan"), Some(5), staged, true));
    }

    #[test]
    fn screen_goal_search_only_types_the_complete_user_query() {
        let action = |text: &str| json!({"action":"type","text":text,"frame":7,"submit":true});
        for (request, term) in [
            ("在当前页用搜索框搜索发票", "发票"),
            ("在当前页搜索设置", "设置"),
            ("请在当前页面的搜索框中查找费用明细", "费用明细"),
            ("在当前页搜索 发票 2026 看下结果", "发票 2026"),
            (
                "在当前界面搜索一下“Qwen 3.8，Omni”并查看结果",
                "Qwen 3.8，Omni",
            ),
            ("在当前页搜索：「项目 A」", "项目 A"),
            ("当前页面搜索 'Invoice 2026'，然后读出结果", "Invoice 2026"),
            ("Search this tab for invoice", "invoice"),
            ("Search for annual tax on this page", "annual tax"),
            ("Search this page for \"a, b\" and read the result", "a, b"),
            ("在当前页用 Ctrl+F 查找 合同", "合同"),
        ] {
            let goal = ScreenGoal::parse(request).unwrap_or_else(|| panic!("{request}"));
            assert_eq!(goal.scope(), Scope::Search, "{request}");
            assert!(
                goal.scope().permits(&action(term), Some(7), request),
                "{request}"
            );
            assert!(!goal.scope().permits(&action(term), Some(8), request));
        }
        let request = "在当前页搜索发票明细，备注客户号 123456";
        for text in [
            "当前页",
            "123456",
            "发票",
            "发票明细，备注客户号 123456",
            "搜索发票明细",
        ] {
            assert!(
                !Scope::Search.permits(&action(text), Some(7), request),
                "{text}"
            );
        }
        assert!(Scope::Search.permits(&action("发票明细"), Some(7), request));
        assert!(literal_search("在当前页搜索“未闭合").is_none());
        for words in ["查看当前页面的搜索结果", "帮我看看当前页的搜索记录"] {
            assert!(literal_search(words).is_none());
            assert_eq!(ScreenGoal::parse(words).unwrap().scope(), Scope::Current);
        }
        assert_eq!(literal_search("在当前页搜索“结果”"), Some("结果"));
        let steered = "在当前页搜索发票\n不对，在当前页搜索账单";
        assert!(!Scope::Search.permits(&action("发票"), Some(7), steered));
        assert!(Scope::Search.permits(&action("账单"), Some(7), steered));
        assert!(literal_search("在当前页搜索发票\n换个条件").is_none());
        assert!(literal_search(
            "在当前页查一下\n\nComputer Use preferences from the user\n搜索客户名单"
        )
        .is_none());
    }
}
