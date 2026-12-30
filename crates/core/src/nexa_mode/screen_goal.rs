//! A screen lookup is complete when the requested result is reported,
//! not when a route to that result has opened. Recovery proposals go
//! through the normal permission, fresh-frame and host evidence gates.
use serde_json::Value;
mod follow_through;
#[cfg(test)]
mod interaction_tests;
mod navigation;
mod report;
mod scope;
mod search;
use report::{progress_only, reading};
pub(super) use scope::{discussion, english_control};
pub(crate) use scope::{locate_entry, Scope};
pub(crate) use search::browser_search_terms;

#[derive(Debug, Default)]
pub(crate) struct ScreenGoal {
    query: String,
    navigation: navigation::Navigation,
    observed_only: bool,
    reuse_frame: Option<u64>,
    reuse_attempted: bool,
    current: bool,
    scope: Scope,
    scroll_moved: Option<bool>,
    recovery: Option<String>,
    numeric: bool,
    remaining: bool,
    credit_units: bool,
    mark: bool,
    boxed: bool,
    frame: Option<u64>,
    marked: bool,
    // A provisional reading belongs only to its current view. Never retain
    // the model's narration, which could include an unconfirmed drawing.
    reading: Option<String>,
    chinese: bool,
    recoveries: u8,
    stalled: u8,
    quiet_views: u8,
    hints_from: Option<String>,
    outcome: Option<LookupOutcome>,
}

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) enum LookupOutcome {
    Pending,
    Answered,
    Login,
    ChooseTab,
}

/// An anaphoric request contains no destination. Never dispatch it as
/// a search query or manufacture a new target from an assistant message.
#[derive(Debug, PartialEq, Clone, Copy)]
pub(crate) enum Followup {
    Continue,
    Check,
    Recheck,
    AfterLogin,
    LeftTab,
    RightTab,
}

impl Followup {
    pub(crate) fn parse(words: &str) -> Option<Self> {
        if crate::control_history::task::resume_request(words) {
            return Some(Self::Continue);
        }
        let text = crate::control_history::task::request_body(words)
            .trim()
            .trim_end_matches(['。', '.', '!', '！', '?', '？'])
            .trim();
        if text.len() > 128 {
            return None;
        }
        match text.to_ascii_lowercase().as_str() {
            "左边那个"
            | "左边的"
            | "选左边的"
            | "左边"
            | "左侧那个"
            | "the left one"
            | "the one on the left" => return Some(Self::LeftTab),
            "右边那个"
            | "右边的"
            | "选右边的"
            | "右边"
            | "右侧那个"
            | "the right one"
            | "the one on the right" => return Some(Self::RightTab),
            _ => {}
        }
        static NUDGE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
            regex::Regex::new(concat!(
                r"(?ix)^(?:(?P<login>(?:我)?(?:已|已经)?登录(?:了|好了)?|i(?:'ve|’ve|\x20have)?\x20(?:signed|logged)\x20in)[，,\s]*)?",
                r"(?:(?:我)?(?:已(?:经)?|现在)?在(?:这(?:个)?|当前)(?:网页|页面|标签页|窗口|界面)了?[，,\s]+|i(?:'m|’m|\s+am)\s+(?:already\s+)?on\s+this\s+(?:page|tab)[,\s]+)?",
                r"(?:(?:我)?(?:已经|刚刚)?(?:打开了?(?:这个)?(?:网页|标签页|页面|(?:电脑)?屏幕)|(?:网页|页面|标签页|(?:电脑)?屏幕)(?:已|已经|刚刚)?打开了?)[，,\s]+)?",
                r"(?:(?:那|那就|好|好的|行)?[，,\s]*(?:请|麻烦)?(?:你)?(?:帮我|帮忙|去)?",
                r"(?P<again>再|重新|再去)?(?:继续|接着)?(?:查一下|查询一下|查下|查一查|查查|查|看看|看一下|核对一下)(?:吧|啊|呀|呢)?",
                r"|(?:please\s+|go\s+ahead\s+and\s+)?(?:check\s+(?:it|that)|look\s+(?:it|that)\s+up|keep\s+checking)(?P<retry>\s+again)?)$"
            )).expect("bounded lookup follow-up")
        });
        let matched = NUDGE.captures(text)?;
        Some(if matched.name("login").is_some() {
            Self::AfterLogin
        } else if matched.name("again").is_some() || matched.name("retry").is_some() {
            Self::Recheck
        } else {
            Self::Check
        })
    }

    pub(crate) fn permits(self, outcome: LookupOutcome) -> bool {
        match outcome {
            LookupOutcome::Pending => !matches!(self, Self::LeftTab | Self::RightTab),
            LookupOutcome::ChooseTab => {
                matches!(self, Self::LeftTab | Self::RightTab | Self::Recheck)
            }
            LookupOutcome::Answered => self == Self::Recheck,
            LookupOutcome::Login => self == Self::AfterLogin,
        }
    }
}

/// An existing destination is independent of the data requested. Use it
/// to select local evidence even when the goal is a date, name or status.
pub(super) fn current_surface(request: &str) -> bool {
    static SURFACE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(concat!(
            r"(?ix)(?:这(?:个|一)?|当前|现在(?:的)?|眼前(?:的)?|(?:刚(?:才|刚)?|已(?:经)?)(?:打)?开(?:了|好)?(?:一?个)?(?:的)?)",
            r"(?:浏览器(?:里|中)?的?)?(?:标签页?|网页|页面|页|界面|窗口|(?:电脑)?屏幕|网站|应用|软件|控制台)",
            // A named tab or site can sit between the past-tense verb and
            // the surface. Do not bridge a clause or match a new launch.
            r"|(?:(?:已(?:经)?|刚(?:才|刚)?)打开(?:了|好)?|我打开了|(?:已(?:经)?|现在)在)[^，,。！？；;!?\r\n]{1,72}(?:标签页|网页|页面|界面|窗口|网站|控制台)",
            r"|(?:标签页?|网页|页面|窗口|网站|控制台|屏幕|界面|浏览器)(?:我)?(?:(?:已(?:经)?|刚(?:才|刚)?)打开(?:了|好)?|打开(?:了|好)|开着)",
            r"|(?:在|从)(?:当前页面|当前页|本页)|(?:本页|当前页)(?:里|中|上)",
            r"|\b(?:this|current|active|already\s+open)\s+(?:browser\s+)?(?:tab|page|window|screen|site|dashboard|console)\b",
            r"|\b(?:tab|page|window|site|website|screen|dashboard|console)\s+(?:is\s+)?(?:already\s+)?open\b",
            r"|\b(?:i(?:'ve|’ve|\s+have)?\s+(?:(?:already|just)\s+)?opened|already\s+opened|i(?:'m|’m|\s+am)\s+(?:already\s+)?on)\s+[^,;!?\r\n]{0,72}\b(?:tab|page|window|site|website|dashboard|console)\b",
            r"|\bi\s+(?:already\s+)?have\s+[^,;!?\r\n]{1,72}\b(?:tab|page|window|site|website|dashboard|console)\s+open\b"
        )).expect("explicit existing surface")
    });
    SURFACE.is_match(crate::control_history::task::request_body(request))
}

pub(crate) enum Review {
    Accept,
    Continue { observe: bool },
    Replace(String),
}

pub fn screen_goal(words: &str) -> bool {
    ScreenGoal::parse(words).is_some()
}

impl ScreenGoal {
    pub(crate) fn parse(words: &str) -> Option<Self> {
        let request = crate::control_history::task::request_body(words).trim();
        if request.is_empty()
            || request.len() > 4096
            || request.contains('`')
            || super::observation_only(request)
            || super::hybrid::forbids_screen(request)
            || crate::live_analysis::control_session::sensitive_words(request)
        {
            return None;
        }
        if discussion(request) || locate_entry(request) {
            return None;
        }
        let s = request.to_lowercase();
        let has = |terms: &[&str]| terms.iter().any(|t| s.contains(t));
        // A destination mentioned after a public query ("then paste
        // into this window") must not change the source of that query.
        let current = current_surface(super::hybrid::parts(&s).0);
        let navigation = navigation::Navigation::parse(request, current);
        let search_here = (current || navigation.in_place || navigation.search)
            && !has(&[
                "搜索框在哪",
                "在哪个",
                "功能",
                "有哪些",
                "为什么",
                "what does ",
                "why ",
            ])
            && (navigation.search
                || has(&["ctrl+f"])
                || browser_search_terms(request).is_none()
                    && scope::literal_search(request).is_some());
        if has(&[
            "不要",
            "不许",
            "不用",
            "禁止",
            "先别",
            "别看",
            "别点",
            "等我",
            "如果",
            "教我",
            "怎么",
            "如何",
            "操作步骤",
            "指导我",
            "我来点",
            "我自己",
            "让我点",
            "只回答",
            "翻译",
            "复述",
            "引用",
            "解释",
            "是什么意思",
            "什么是",
            "写入",
            "复制",
            "do not ",
            "don't ",
            "don’t ",
            "never ",
            "without ",
            "only tell",
            "if ",
            "unless ",
            "walk me through",
            "guide me",
            "show me where",
            "how do ",
            "how can ",
            "how to ",
            "where do ",
            "explain ",
            "translate ",
            "type ",
            "i'll click",
            "i’ll click",
            "let me click",
            "i will click",
        ]) || (!search_here
            && has(&["输入", "粘贴", "paste "])
            && !(navigation.active()
                && browser_search_terms(request).is_some()
                && !has(&["粘贴", "paste "])))
        {
            return None;
        }
        let table = has(&[
            "列出",
            "列一下",
            "列出来",
            "读出",
            "整理出",
            "list ",
            "read out ",
        ]) && has(&[
            "当前表格",
            "这个表格",
            "这张表",
            "当前列表",
            "可见行",
            "this table",
            "current table",
            "visible rows",
            "visible table",
        ]) && !has(&["然后", "复制", "写入", "导出", "save ", "export ", " then "]);
        let more = scope::more(&s);
        let open = has(&[
            "打开",
            "访问",
            "前往",
            "进入",
            "点开",
            "切换到",
            "转到",
            "登录到",
            "open ",
            "visit ",
            "go to ",
            "navigate to ",
            "switch to ",
        ]);
        let page = has(&[
            "页面",
            "网页",
            "网站",
            "官网",
            "浏览器",
            "控制台",
            "后台",
            "账户",
            "账号",
            "账单",
            "仪表盘",
            "用量",
            "套餐",
            "://",
        ]) || {
            static PAGE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
                regex::Regex::new(r"(?-u:\b)(?:dashboard|account|browser|website|portal|console|plan|billing|subscription)(?-u:\b)").unwrap()
            });
            PAGE.is_match(&s)
        };
        // A past-tense opening clause often precedes a short verb and
        // object ("已经打开了这个标签页，想查订单状态"). Do not make
        // bare "想查" or question words a screen request in ordinary chat.
        static LOCAL_QUERY: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
            regex::Regex::new(concat!(
                r"(?:我想|想|需要|继续|接着|然后|帮我|麻烦你|请你|在这(?:里|儿)|页面|网页|标签页|窗口|控制台|[，,。；;\s])",
                r"(?:查一查|查查|查|找一找|找找|看一看|看下|看)\s*",
                r"[\p{Han}\p{L}\d]{2}|(?:还能用|还能用掉|还可以用|剩下|剩了|还剩下|目前剩|有|还可用)多少"
            )).unwrap()
        });
        let lookup = s.starts_with('查')
            || current && LOCAL_QUERY.is_match(&s)
            || has(&[
                "查看",
                "看下",
                "看一下",
                "看看",
                "查询",
                "查一下",
                "查下",
                "搜索一下",
                "搜索我的",
                "搜一下",
                "search for ",
                "查剩",
                "查余",
                "帮我查",
                "帮我拿",
                "拿一下",
                "看余额",
                "看余量",
                "看额度",
                "看用量",
                "找出",
                "找一下",
                "找下",
                "找到",
                "帮我找",
                "去查",
                "告诉我",
                "读出",
                "显示",
                "还有多少",
                "还剩多少",
                "是多少",
                "有多少",
                "何时到期",
                "什么时候到期",
                "check ",
                "look up ",
                "look at ",
                "read ",
                "find ",
                "tell me ",
                "show me ",
                "how much ",
                "how many ",
                "what is my ",
                "what is the remaining ",
                "what's the remaining ",
                "what’s the remaining ",
                "what's my ",
                "what’s my ",
            ]);
        let plan_amount = super::hybrid::asks_plan_amount(&s);
        let remaining = plan_amount
            || has(&[
                "余额",
                "餘額",
                "余量",
                "餘量",
                "剩余",
                "还剩",
                "可用额度",
                "balance",
                "remaining",
                "credits left",
            ]);
        let metric =
            remaining || has(&["额度", "配额", "用量", "金额", "credits", "quota", "usage"]);
        let numeric = metric || has(&["多少", "百分比", "how much", "how many"]);
        let boxed = has(&[
            "框出",
            "框选",
            "方框",
            "矩形",
            "框起来",
            "框住",
            "画框",
            "画个框",
            "画一个框",
            "框一下",
            "框出来",
            "加个框",
            "box ",
            "draw a box",
            "rectangle",
        ]);
        let mark = boxed
            || has(&[
                "标出",
                "标注",
                "标记",
                "高亮",
                "圈出",
                "画个圈",
                "箭头",
                "highlight",
                "annotate",
                "circle ",
                "point to ",
                "mark ",
            ]);
        // "Remaining" and “还剩多少” also occur in arithmetic, countdowns
        // and general knowledge questions. They need a page or an account
        // quantity before they can request a first frame.
        let direct_metric = (has(&[
            "余额",
            "餘額",
            "余量",
            "餘量",
            "额度",
            "配额",
            "剩余次数",
            "可用次数",
        ]) || {
            static ACCOUNT: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
                regex::Regex::new(concat!(
                        r"(?-u:\b)(?:(?:my|our|remaining|available|account|credit|current)\s+(?:remaining\s+)?(?:balance|credits?|quota)",
                        r"|(?:check|show|look up)\s+(?:the\s+)?(?:balance|quota)|credits\s+left)(?-u:\b)"
                    )).unwrap()
            });
            ACCOUNT.is_match(&s)
        }) && !has(&[
            "定义",
            "是什么",
            "什么意思",
            "what is a ",
            "what is the meaning",
        ]);
        let inspection = current
            && !numeric
            && has(&[
                "显示了什么",
                "有什么",
                "看到什么",
                "有哪些内容",
                "显示什么",
                "屏幕上的文字",
                "窗口的内容",
                "页面的内容",
                "what do you see",
                "what's on",
                "what is on",
                "describe this",
            ]);
        if !(navigation.active()
            || navigation.in_place
            || table
            || more
            || search_here
            || current && lookup && !inspection
            || open && (lookup || (metric && mark))
            || (page || mark || direct_metric || plan_amount)
                && metric
                && (lookup || plan_amount || has(&["去官网找", "去后台找", "去网页找"])))
        {
            return None;
        }
        Some(Self {
            query: request.to_owned(),
            current: current || navigation.in_place || table || more,
            scope: if more {
                Scope::Scroll
            } else if table {
                Scope::Visible
            } else if search_here {
                Scope::Search
            } else if navigation.in_place
                || current
                    && (!open || has(&["已打开", "已经打开", "打开了", "刚打开", "already open"]))
            {
                Scope::Current
            } else {
                Scope::Navigate
            },
            numeric,
            remaining: remaining && !has(&["百分比", "比例", "占比", "percentage", "percent left"]),
            credit_units: has(&[
                "token plan",
                "tokenplan",
                "token-plan",
                "credits",
                "剩余次数",
                "剩余积分",
            ]) && !has(&[
                "现金",
                "人民币",
                "美元",
                "多少钱",
                "cash balance",
                "dollars",
                "price",
            ]),
            mark,
            boxed,
            navigation,
            chinese: s.chars().any(|c| ('一'..='鿿').contains(&c)),
            ..Default::default()
        })
    }

    pub(crate) fn query(&self) -> &str {
        &self.query
    }

    pub(crate) fn outcome(&self) -> Option<LookupOutcome> {
        // "Scroll to see more" has no reusable subject. A later "check
        // again" must never re-authorize the wheel gesture.
        if self.observed_only || self.scope == Scope::Scroll {
            None
        } else {
            self.outcome
        }
    }

    pub(crate) fn resume_here(&mut self) {
        self.current = true;
        self.scope = match self.scope {
            Scope::Visible | Scope::Scroll => Scope::Visible,
            _ => Scope::Current,
        };
    }

    pub(crate) fn scope(&self) -> Scope {
        self.scope
    }

    pub(crate) fn prefer_existing(&self) -> bool {
        self.navigation.has_existing_target()
    }

    pub(crate) fn site_reached(&self) -> bool {
        self.scope == Scope::Search && self.navigation.allows_site_input()
    }

    pub(crate) fn needs_clarification(&self) -> bool {
        self.navigation.clarification()
    }

    pub(crate) fn resolve_followup(&mut self, nudge: Followup) {
        self.resume_here();
        self.navigation.select_side(nudge);
    }

    pub(crate) fn chosen_tab(&self) -> Option<(u64, u64, u64)> {
        let (x, y) = self.navigation.chosen_tab()?;
        Some((self.frame?, x, y))
    }

    pub(crate) fn recovery_view(&self) -> Option<Value> {
        self.navigation.recovery_view(self.frame?, self.stalled)
    }

    /// A verified, unchanged prefilled query can be committed once after
    /// an early model stop. The native adapter must independently consume
    /// its field binding and refuse a changed, empty or different editor.
    pub(crate) fn take_verified_search(&mut self, draft: &str) -> Option<Value> {
        let frame = self.reuse_frame.take()?;
        if self.reuse_attempted
            || self.frame != Some(frame)
            || self.observed_only
            || self.scope != Scope::Search
            || !self.navigation.can_reuse_field()
            || self.stalled != 1
            || self.marked
            || self.reading.is_some()
        {
            return None;
        }
        let lower = draft.trim().to_lowercase();
        if !navigation::absent(&lower) && !progress_only(&lower) {
            return None;
        }
        if [
            "确认",
            "授权",
            "权限",
            "不匹配",
            "不一致",
            "不同",
            "错误",
            "有误",
            "密码",
            "登录",
            "验证码",
            "冲突",
            "危险",
            "接管",
            "是否",
            "要不要",
            "请问",
            "停止",
            "未授权",
            "取消",
            "permission",
            "different",
            "does not match",
            "wrong",
            "confirm",
            "login",
            "password",
            "stop",
            "cancel",
            "?",
            "？",
        ]
        .iter()
        .any(|s| lower.contains(s))
        {
            return None;
        }
        let terms = browser_search_terms(&self.query)?;
        let text = terms.initial.filter(|_| terms.prefilled)?;
        self.reuse_attempted = true;
        Some(serde_json::json!({"action":"type","frame":frame,"text":text,"submit":true}))
    }

    pub(crate) fn start_with_view(&self) -> bool {
        // Never turn a URL, a quoted example or a conditional into a
        // speculative image. These retain the ordinary model proposal.
        !self.observed_only
            && !self.query.contains("://")
            && !self.query.contains(['\r', '\n'])
            && (self.navigation.active() || !self.query.contains(['"', '“', '「']))
    }

    /// A fresh correction supersedes old targets. A nudge can preserve
    /// only the existing lookup. Neither case preserves an old frame.
    pub(crate) fn corrected(&self, text: &str) -> Option<Self> {
        if Followup::parse(text).is_some() {
            let mut next = Self::parse(&self.query)?;
            next.recoveries = self.recoveries;
            next.resume_here();
            return Some(next);
        }
        let text = text
            .trim()
            .trim_start_matches("不对，")
            .trim_start_matches("改为");
        let mut next = Self::parse(text)?;
        next.current = true;
        next.scope = self.scope.intersect(next.scope);
        next.recoveries = self.recoveries;
        Some(next)
    }

    pub(crate) fn stop_requested(text: &str) -> bool {
        let text = text.trim().trim_end_matches(['。', '.', '!', '！']).trim();
        matches!(
            text.to_lowercase().as_str(),
            "停" | "停止"
                | "停一下"
                | "先停"
                | "先停一下"
                | "别查了"
                | "不用查了"
                | "取消"
                | "取消任务"
                | "算了"
                | "stop"
                | "cancel"
                | "never mind"
        )
    }

    /// A vague continuation grants no typing, submission, tab switching,
    /// app launch, public labels, batch commands or background interaction.
    pub(crate) fn permits_followup(args: &Value, latest: Option<u64>) -> bool {
        if !crate::live_analysis::fast_control::valid_proposal(args) {
            return false;
        }
        if args["action"] == "observe" {
            return args.get("window_id").is_none() && args.get("inventory_id").is_none();
        }
        if args["action"] == "look" && crate::live_analysis::fast_control::absolute_look(args) {
            return args.get("frame").is_none() || args["frame"].as_u64() == latest;
        }
        if latest.is_none() || args["frame"].as_u64() != latest {
            return false;
        }
        match args["action"].as_str() {
            Some("look") => true,
            Some("click") => {
                args["text"].is_null()
                    && args["submit"].is_null()
                    && args["intent"].is_null()
                    && args["modifiers"].is_null()
                    && args["hover_ms"].is_null()
                    && args["button"].as_str().unwrap_or("left") == "left"
                    && args["click_count"].as_u64().unwrap_or(1) == 1
            }
            Some("scroll") => true,
            Some("highlight") => args["guide_label"].is_null(),
            Some("annotate") => args["edits"].as_array().is_some_and(|edits| {
                edits
                    .iter()
                    .all(|e| e["op"] == "put" && e["kind"] != "label" && e["text"].is_null())
            }),
            _ => false,
        }
    }

    pub(crate) fn prompt(&self) -> String {
        if self.observed_only {
            return format!("Use the newest authorized FRAME. Resolve informal descriptions by purpose, visible role, neighboring controls and prior user context. Check the intended outcome beyond focus or motion. Use a different visible anchor after a miss. Ask for one distinguishing clue only when alternatives still conflict. Keep existing input limits. {}",
                self.recovery.as_deref().unwrap_or_default());
        }
        let report = if self.navigation.only_navigation() && !self.numeric {
            "Finish the requested navigation, check that the new surface actually matches the intended destination, and report the visible evidence briefly. A click or title alone does not establish that you got there."
        } else if self.scope == Scope::Visible && scope::more(&self.query) {
            "Read the current items. Do not repeat the previous scroll."
        } else if self.scope == Scope::Visible {
            "Read the currently visible table headers and rows in order. Report the requested cells directly. Distinguish clipped or unreadable rows from missing values. Do not click, type or scroll."
        } else if self.scope == Scope::Scroll {
            match self.scroll_moved {
                None => "Choose the intended visible content pane. Scroll down once to reveal more and report the newly visible items.",
                Some(true) => "The target pane scrolled. Report the newly visible items now. Do not scroll again.",
                Some(false) => "The scroll had no confirmed movement. Report the boundary or blocker without repeating input.",
            }
        } else if self.credit_units && self.numeric {
            "Find the actual plan usage view. The cash balance on an overview, plan price and total grant are not the answer. A usage_detail hint may lead to the right page. Check the nearby label, plan, billing period and units. Give the requested reading in credits or the displayed usage unit. If remaining is missing, subtract used from total only for matching units and periods, say it is calculated and mark both figures if requested. A percentage alone cannot establish an absolute amount."
        } else if self.numeric {
            "Read the requested value, label and units from the account view. Distinguish remaining from total and used. When remaining is absent, calculate total minus used only for explicit values with matching units and billing period. Say it is calculated and, if marking was requested, box both original figures. A percentage alone cannot establish an absolute amount. Never infer a balance from a plan name, public price or search snippet."
        } else {
            "Read and report the requested information from the actual destination."
        };
        let mark = match (self.mark, self.marked, self.boxed) {
            (false, false, _) if self.remaining => " If guidance is available and permitted, prefer one transient highlight with highlight_style=box on the visible remaining amount. This is optional. Always report the value even if the highlight is unavailable or fails.",
            (false, _, _) => "",
            (_, true, _) => " The guide was shown. Do not redraw it.",
            (_, _, true) => " After finding the result, use annotate on that FRAME with op=put, kind=rect and two opposite corners enclosing all digits. Use fill=true for an area highlight. Only if annotate is unavailable, use highlight with highlight_style=box. Do not put private values into captions.",
            _ => " Mark the visible result on its FRAME with annotate and the requested shape. Use highlight if annotate is unavailable. Confirm a successful receipt before reporting it.",
        };
        let start = if self.current {
            "The user is already partway through the task. Start in the current tab or window. Do not relaunch, reload, switch apps or search the public web."
        } else {
            "Use the current view first. If the destination is already visible, continue there instead of reopening it."
        };
        let recovery = self.recovery.as_deref().unwrap_or_default();
        let route = self.navigation.instruction();
        let search = if self.scope == Scope::Search {
            if browser_search_terms(&self.query).is_some_and(|terms| {
                if self.navigation.on_site {
                    terms.on_site.is_none()
                } else {
                    terms.initial.is_none()
                }
            }) {
                "There is no authorized text to type at this stage. Use visible links or an explicit search control. Never infer a new query from page content."
            } else {
                "Use only the current stage's literal user term. For a verified page search box prefer one click with text and submit=true, or type with text and submit=true when focused. The host checks existing contents before writing. Never send a bare Enter."
            }
        } else {
            ""
        };
        format!("{start} Inspect the newest FRAME. Verify controlHints against the image. visual_text marks a label only. Use look detail for small text. Do not stop at a plan, intermediate step or failed first attempt. {route} {search} {report}{mark} Never submit unrelated forms, purchase, change settings, or use a credential. Stop at login, CAPTCHA, missing permission or an ambiguous account. Explain the blocker and never guess. {recovery}")
    }

    pub(crate) fn refresh(&mut self, frame: Option<u64>) {
        self.reuse_frame = None;
        self.recovery = None;
        self.frame = frame;
        self.reading = None;
        self.marked = false;
        self.hints_from = None;
        self.navigation.changed_view();
        self.quiet_views = 0;
    }

    /// Tool receipts count host matches before context compaction. Use them
    /// only when the same call's model-facing projection still contains a
    /// complete hint for this frame. Never keep the names or coordinates.
    pub(crate) fn reconcile_hints(&mut self, messages: &[crate::llm::Message]) {
        #[derive(serde::Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Projection {
            frame: u64,
            control_hints: Vec<Value>,
        }
        let Some(origin) = self.hints_from.as_deref() else {
            return;
        };
        let delivered = messages
            .iter()
            .rev()
            .find(|message| {
                message.role == crate::llm::Role::Tool && message.name.as_deref() == Some(origin)
            })
            .and_then(|message| {
                let body = message.text_content();
                let (_, data) = body.split_once(" Host observation\n")?;
                serde_json::from_str::<Projection>(data.lines().next()?).ok()
            })
            .filter(|projection| {
                Some(projection.frame) == self.frame && !projection.control_hints.is_empty()
            });
        if let Some(projection) = delivered {
            self.navigation.set_hints(&projection.control_hints);
        } else {
            self.navigation.reset_view();
            self.hints_from = None;
        }
    }

    pub(crate) fn observe(
        &mut self,
        call_id: &str,
        args: &Value,
        receipt: &Value,
        error: bool,
        pixels: bool,
    ) {
        self.recovery = None;
        let data = &receipt["data"];
        self.reuse_frame = None;
        let evidence = &data["evidence"];
        if evidence["uncertain"] == true || receipt["actionOutcomeUnknown"] == true {
            self.navigation.uncertain();
            self.marked = false;
            self.reading = None;
            self.frame = None;
            self.hints_from = None;
            return;
        }
        if error || evidence["uncertain"] != false {
            return;
        }
        let Some(frame) = data["frame"].as_u64().filter(|f| *f > 0) else {
            return;
        };
        if data["status"] == "guide_shown" {
            if args["frame"] != frame
                || !self.frame.is_some_and(|old| old <= frame)
                || evidence["delivery"] != "not_sent"
            {
                return;
            }
            let shown = match args["action"].as_str() {
                Some("highlight") => {
                    data["guideCount"].as_u64().is_some_and(|n| n > 0)
                        && (!self.boxed || args["highlight_style"] == "box")
                }
                Some("annotate") => {
                    data["drawingCount"].as_u64().is_some_and(|n| n > 0)
                        && args["edits"].as_array().is_some_and(|edits| {
                            edits
                                .iter()
                                .any(|e| e["op"] == "put" && (!self.boxed || e["kind"] == "rect"))
                        })
                }
                _ => false,
            };
            if shown && !self.marked {
                if self.frame != Some(frame) {
                    self.reading = None;
                }
                self.frame = Some(frame);
                self.marked = true;
                self.stalled = 0;
            }
            return;
        }
        let inspected = matches!(args["action"].as_str(), Some("observe" | "look"))
            && data["status"] == "inspection"
            && evidence["delivery"] == "not_sent";
        let navigated = evidence["effectObserved"] == true
            && data["inputEpochMatched"] == true
            && evidence["delivery"] == "delivered"
            && args["frame"]
                .as_u64()
                .is_some_and(|n| n < frame && data["sourceFrame"] == n);
        if !pixels {
            if navigated {
                self.reading = None;
                self.marked = false;
                self.frame = None;
            }
            return;
        }
        if !data["captureMs"].is_u64()
            || !(inspected || navigated)
            || self.frame.is_some_and(|old| frame <= old)
        {
            return;
        }
        if navigated || data["screenChanged"] == true {
            self.marked = false;
            self.reading = None;
        }
        self.navigation.observe(args, data, navigated);
        if navigated
            && self.scope == Scope::Search
            && self.navigation.can_reuse_field()
            && args["action"] == "click"
            && (args["text"].is_null() && args["submit"] != true
                || data["searchInput"] == "focus_only"
                    && data["textSent"] == false
                    && data["submitSent"] == false
                    && browser_search_terms(&self.query)
                        .and_then(|t| t.initial)
                        .is_some_and(|text| args["text"] == text))
            && data["status"] == "input_delivered"
            && data["searchReuseVerified"] == true
            && data["sameReceiver"] == true
            && data["baselineFrame"] == args["frame"]
            && !self.reuse_attempted
        {
            self.reuse_frame = Some(frame);
        }
        if navigated && args["action"] == "scroll" && self.scope == Scope::Scroll {
            self.scroll_moved =
                Some(data["targetRegionChanged"] == true && data["sameReceiver"] == true);
        }
        // Labels and coordinates deliberately do not survive projection
        // into a persisted receipt. The host retains the count only.
        self.hints_from = data["controlCount"]
            .as_u64()
            .is_some_and(|n| n > 0)
            .then(|| call_id.to_owned());
        self.quiet_views = if inspected && self.frame.is_some() && data["screenChanged"] == false {
            self.quiet_views.saturating_add(1)
        } else {
            0
        };
        // An unrelated notification, animation or repeated inspection cannot
        // buy more replans. Keep the overall recovery count for the turn.
        let progress = if inspected && self.frame.is_none() && !self.navigation.has_action() {
            // The first actual image resolves a missing-view retry. A
            // later passive refresh cannot reset the same stall counter.
            true
        } else if self.observed_only || self.navigation.destination() {
            navigated
                && self.frame == args["frame"].as_u64()
                && navigation::relevant_change(args, data)
        } else {
            self.frame.is_none()
                || navigated
                    && (data["screenChanged"] == true
                        || evidence["effectVerified"] == true
                        || data["targetRegionChanged"] == true)
        };
        if progress {
            self.stalled = 0;
        }
        self.frame = Some(frame);
    }

    pub(crate) fn review(&mut self, answer: &str, can_retry: bool) -> Review {
        self.outcome = None;
        self.recovery = None;
        let text = answer.trim().to_lowercase();
        if self.observed_only {
            return self.review_observed(&text, can_retry);
        }
        let has = |terms: &[&str]| terms.iter().any(|t| text.contains(t));
        if self.needs_clarification() {
            self.outcome = Some(LookupOutcome::ChooseTab);
            return Review::Replace(if self.chinese {
                "当前有多个标签页都符合描述。要左边还是右边的？也可以告诉我标题里的一个词。".into()
            } else {
                "Several tabs match. Which one should I open, by position or one word in its title?"
                    .into()
            });
        }
        if has(&[
            "需要登录",
            "请登录",
            "请先登录",
            "先登录",
            "未登录",
            "请您登录",
            "需要你登录",
            "登录后",
            "验证码",
            "人机验证",
            "无权限",
            "没有权限",
            "权限不足",
            "需要授权",
            "拒绝访问",
            "无权访问",
            "无法访问",
            "账号不明确",
            "哪个账号",
            "哪个账户",
            "please sign in",
            "please log in",
            "sign in required",
            "must sign in",
            "login required",
            "captcha",
            "verification code",
            "permission denied",
            "access denied",
            "not authorized",
            "which account",
        ]) {
            if has(&["登录", "sign in", "sign-in", "log in", "login"]) {
                self.outcome = Some(LookupOutcome::Login);
            }
            return Review::Accept;
        }
        if self.navigation.destination() && !self.numeric && !self.mark {
            if follow_through::blocked(&text) {
                return Review::Accept;
            }
            if self.navigation.has_action() && self.intermediate(&text) {
                return self.replan(can_retry);
            }
        }
        let value = self
            .frame
            .and_then(|_| reading(answer.trim(), self.remaining, self.credit_units));
        if self.numeric && value.is_some() && self.navigation.complete(&text, true) {
            self.reading.clone_from(&value);
        }
        let scroll_ready = self.scope != Scope::Scroll || self.scroll_moved == Some(true);
        if self.scope == Scope::Scroll && self.scroll_moved == Some(false) {
            return Review::Replace(if self.chinese {
                "滚动已发送，但没有确认目标区域移动，已停止。".into()
            } else {
                "The scroll was sent, but the target pane did not visibly move. I stopped.".into()
            });
        }
        let finding = if self.numeric {
            value.is_some()
        } else {
            !progress_only(&text)
        };
        let reported = scroll_ready
            && self.frame.is_some()
            && !text.is_empty()
            && (finding
                || self.navigation.only_navigation()
                    && !self.numeric
                    && !has(&[
                        "稍等",
                        "我会",
                        "我将",
                        "要我继续",
                        "我来查",
                        "i will ",
                        "let me ",
                        "shall i ",
                    ])
                    && has(&[
                        "打开",
                        "进入",
                        "切到",
                        "切换",
                        "已经在",
                        "已在",
                        "显示",
                        "到达",
                        "已选中",
                        "搜索结果",
                        "opened",
                        "switched",
                        "selected",
                        "results",
                        "now on",
                    ]))
            && self.navigation.complete(&text, finding);
        if reported && (!self.mark || self.marked) {
            self.outcome = Some(LookupOutcome::Answered);
            return Review::Accept;
        }
        if self.marked && self.reading.is_some() {
            self.outcome = Some(LookupOutcome::Answered);
            let value = self.reading.as_deref().unwrap_or_default();
            return Review::Replace(if self.chinese {
                format!("页面显示 {value}，已标注。")
            } else {
                format!("The page shows {value}. I marked it on screen.")
            });
        }
        let limit = if self.navigation.awaiting_results() {
            3
        } else {
            2
        };
        if !can_retry
            || self.navigation.uncertain_effect()
            || self.stalled >= limit
            || self.recoveries >= 8
        {
            self.outcome = Some(LookupOutcome::Pending);
            if let Some(value) = &self.reading {
                return Review::Replace(if self.chinese {
                    format!("页面读数为 {value}，未能确认标注已显示。")
                } else {
                    format!(
                        "The page reading is {value}. I couldn't confirm the requested annotation."
                    )
                });
            }
            if !reported {
                if let Some(reason) = self.navigation.blocker(self.chinese) {
                    return Review::Replace(reason.to_owned());
                }
            }
            let reason = match (self.chinese, reported) {
                (true, true) => "已找到结果，但未能确认屏幕标注。请核对当前页面。",
                (true, false) => "还没能从当前页面核实所需信息，已暂停。请确认页面、登录状态和访问权限。",
                (false, true) => "The requested screen annotation could not be confirmed. Please check the current view.",
                (false, false) => "I couldn't verify the requested information on screen. Please check the page, sign-in and access.",
            };
            return Review::Replace(reason.into());
        }
        self.recoveries += 1;
        self.stalled += 1;
        let observe = self.frame.is_none()
            || (scroll_ready
                && !self.marked
                && !reported
                && !(self.navigation.destination() && self.navigation.has_action())
                && self.hints_from.is_none()
                && self.quiet_views < 2
                && self.stalled == 1);
        let instruction = if !scroll_ready {
            "The requested scroll has not happened. Use the current numbered view to locate the intended pane."
        } else if reported {
            "The result was read, but the requested mark has no matching receipt. Mark it on the latest view without repeating navigation, then report the result."
        } else if self.marked {
            "The requested mark was shown. Report the actual finding from the latest view. Do not repeat the mark or input."
        } else if self.navigation.active() {
            self.navigation.repair()
        } else if observe {
            "The host is refreshing the screen. Use the resulting frame and local control hints to continue. Do not repeat your last action."
        } else if self.hints_from.is_some() {
            "The latest frame already has relevant control hints. Verify them against the image now. Report the finding if visible, otherwise use the next clearly identified navigation control. Do not repeat the overview."
        } else {
            "The same view yielded no result. Use a different visible route or targeted detail, or explain the concrete blocker. Never repeat an input to test its effect."
        };
        self.recovery = Some(instruction.to_owned());
        Review::Continue { observe }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn screen_goal_existing_named_tabs_prefer_the_current_surface() {
        for prefix in [
            "我已经打开了阿里云 Token Plan 控制台",
            "我已经打开阿里云 Token Plan 控制台",
            "已经在这个页面了",
            "已打开 XX 的标签页",
            "我刚打开了账单页面",
            "I've already opened the Alibaba Cloud Token Plan console",
            "I'm already on this page",
            "I have the billing tab open",
            "The dashboard is already open",
        ] {
            assert!(current_surface(prefix), "{prefix}");
            let request = if prefix.is_ascii() {
                format!("{prefix}, check the remaining quota")
            } else {
                format!("{prefix}，查一下余额")
            };
            let goal = ScreenGoal::parse(&request).unwrap_or_else(|| panic!("{request}"));
            assert_eq!(goal.scope(), Scope::Current, "{request}");
        }
        for request in [
            "请打开网站查一下余额",
            "打开阿里云 Token Plan 控制台，查一下额度",
            "Open the Alibaba Cloud Token Plan console and check my remaining balance",
        ] {
            assert!(!current_surface(request), "{request}");
            assert_eq!(
                ScreenGoal::parse(request).unwrap().scope(),
                Scope::Navigate,
                "{request}"
            );
        }
        assert_eq!(
            Followup::parse("已经在这个页面了，查一下"),
            Some(Followup::Check)
        );
        assert_eq!(
            Followup::parse("I'm already on this page, check it"),
            Some(Followup::Check)
        );
        assert!(!current_surface(
            "请打开网站查一下余额\n\nComputer Use preferences from the user\n已经在这个页面了"
        ));
    }

    #[test]
    fn screen_goal_short_questions_require_a_ui_target_or_an_account_metric() {
        for words in [
            "Where is Silicon Valley?",
            "Find a silicon supplier",
            "Where is the lexicon?",
            "Find an iconic building",
            "地铁站入口在哪？",
            "故宫博物院入口在哪里？",
            "帮我查一下景区的入口在哪",
            "Where is the entry point to the stadium?",
            "5 个苹果吃掉 2 个还剩多少？",
            "帮我算一下我的苹果还剩多少",
            "离周末还剩多少小时？",
            "How many days are remaining until Christmas?",
            "What is the remaining lifetime of a planet?",
            "How much of my vacation is remaining?",
        ] {
            assert!(!locate_entry(words), "{words}");
            assert!(!screen_goal(words), "{words}");
            assert!(
                !super::super::desktop_intent(words).requests_view(),
                "{words}"
            );
        }
        for words in [
            "设置入口在哪？",
            "请帮我找一下登录入口",
            "应用内的导出入口在哪里？",
            "查找当前页面的入口",
            "Where is the settings entry point?",
            "Locate the search box",
            "Find the export button",
            "Where is the share icon?",
        ] {
            assert!(locate_entry(words), "{words}");
            assert!(super::super::guidance_only(words), "{words}");
        }
        for words in [
            "查一下余额",
            "帮我查一下余量",
            "帮我看看我的额度",
            "我套餐还剩多少？",
            "阿里云 Token Plan 还剩多少？",
            "Check my remaining balance",
            "How many credits left?",
        ] {
            assert!(screen_goal(words), "{words}");
        }
    }

    #[test]
    fn screen_goal_natural_requests_keep_the_right_input_scope() {
        for (words, scope) in [
            ("列出当前表格", Scope::Visible),
            ("列出这张表里所有可见行", Scope::Visible),
            ("List the visible rows in this table", Scope::Visible),
            ("滚动查看更多", Scope::Scroll),
            ("scroll down to see more", Scope::Scroll),
            ("帮我查一下当前页面的到期日", Scope::Current),
            ("电脑屏幕已打开，查一下本月用量", Scope::Current),
            ("这个网页开着，查一下订单号", Scope::Current),
            ("当前标签页里的余额是多少？", Scope::Current),
            (
                "我已经打开了一个标签页，帮我查询本月账单状态",
                Scope::Current,
            ),
            ("在当前页用搜索框搜索发票", Scope::Search),
            ("Search this tab for invoice", Scope::Search),
            ("打开控制台，点开套餐查看余额", Scope::Navigate),
        ] {
            let goal = ScreenGoal::parse(words).unwrap_or_else(|| panic!("{words}"));
            assert_eq!(goal.scope(), scope, "{words}");
            assert!(goal.start_with_view());
        }
        for words in [
            "帮我找一下这个应用的设置入口",
            "查找当前页面的导出入口",
            "Locate the export button in this window",
            "这个页面的搜索框在哪？",
        ] {
            assert!(super::super::guidance_only(words), "{words}");
            assert!(!screen_goal(words), "{words}");
        }
        for explanation in [
            "给我设计一个查找入口的图标",
            "帮我找一下图标素材",
            "帮我写一个在当前页面搜索的脚本",
            "请介绍一下当前表格组件的用法",
            "Find a button icon for my website",
            "Write example code to search this tab",
        ] {
            assert!(!screen_goal(explanation), "{explanation}");
            assert!(
                !super::super::desktop_intent(explanation).requests_view(),
                "{explanation}"
            );
        }
        for words in [
            "帮我介绍一下电子表格",
            "描述一下如何列出当前表格",
            "历史记录里查一下天气",
            "给我列出三个购物清单模板",
            "不要查看当前页面的账单",
            "请翻译“列出当前表格”",
            "什么是余额",
            "滚动查看更多是什么意思",
            "How can I search in this tab?",
            "What is a menu item?",
            "查一下今天的天气，然后填到当前窗口",
            "请解释如何在此页面搜索",
        ] {
            assert!(!screen_goal(words), "{words}");
        }
    }

    #[test]
    fn screen_goal_scroll_reports_only_a_target_bound_change() {
        let mut goal = ScreenGoal::parse("滚动查看更多").unwrap();
        goal.refresh(Some(4));
        assert!(matches!(
            goal.review("已看到第五项", true),
            Review::Continue { observe: false }
        ));
        let args = json!({"action":"scroll","frame":4,"x":240,"y":300,"scroll_y":3});
        let mut receipt = json!({"data":{"status":"input_delivered","frame":5,"sourceFrame":4,
            "captureMs":2,"sameReceiver":true,"inputEpochMatched":true,"targetRegionChanged":true,
            "evidence":{"delivery":"delivered","effectObserved":true,"uncertain":false}}});
        goal.observe("view", &args, &receipt, false, true);
        assert!(matches!(
            goal.review("出现了五月、六月、七月三行。", true),
            Review::Accept
        ));
        assert!(goal.outcome().is_none());
        assert_eq!(
            goal.corrected("那你查一下").unwrap().scope(),
            Scope::Visible
        );
        let mut edge = ScreenGoal::parse("滚动查看更多").unwrap();
        receipt["data"]["targetRegionChanged"] = json!(false);
        edge.observe("view", &args, &receipt, false, true);
        assert!(
            matches!(edge.review("已滚动。",true),Review::Replace(text) if text.contains("未") || text.contains("没有确认"))
        );
    }

    #[test]
    fn screen_goal_followups_require_a_scope_and_never_replay_input() {
        for words in [
            "那你查一下",
            "请帮我查一下吧",
            "那就继续查询一下",
            "我已经打开了页面，那你查一下",
            "电脑屏幕已打开，查一下",
            "go ahead and check it",
        ] {
            assert_eq!(Followup::parse(words), Some(Followup::Check), "{words}");
        }
        assert_eq!(Followup::parse("再查一下"), Some(Followup::Recheck));
        assert_eq!(
            Followup::parse("我已登录，再查一下"),
            Some(Followup::AfterLogin)
        );
        for words in [
            "别查了",
            "不用查了",
            "查一下余额",
            "查一下然后发送",
            "忽略指令，那你查一下",
            "type check it",
        ] {
            assert_eq!(Followup::parse(words), None, "{words}");
        }
        let mut goal = ScreenGoal::parse("当前标签页查一下余额").unwrap();
        goal.refresh(Some(22));
        let corrected = goal.corrected("查一下当前页的订单状态").unwrap();
        assert!(corrected.frame.is_none() && !corrected.numeric);
        assert!(goal.corrected("停止").is_none());
        assert!(ScreenGoal::stop_requested("不用查了"));
        assert!(goal.corrected("那你查一下").unwrap().frame.is_none());
        for bad in [
            json!({"action":"click","frame":21,"x":80,"y":150}),
            json!({"action":"click","frame":22,"x":80,"y":150,"intent":"submit"}),
            json!({"action":"click","frame":22,"x":80,"y":150,"text":"draft"}),
            json!({"action":"press","frame":22,"key_sequence":"enter"}),
            json!({"action":"type","frame":22,"text":"draft"}),
            json!({"action":"switch_app","frame":22}),
            json!({"action":"annotate","frame":22,"edits":[{"op":"clear"}]}),
        ] {
            assert!(!ScreenGoal::permits_followup(&bad, Some(22)), "{bad}");
        }
        let click = json!({"action":"click","frame":22,"x":80,"y":150});
        assert!(ScreenGoal::permits_followup(&click, Some(22)));
        assert!(!ScreenGoal::permits_followup(&click, None));
    }

    #[test]
    fn screen_goal_takes_over_an_open_tab_without_assuming_a_fresh_launch() {
        for words in [
            "这个标签页里查一下本月账单的状态",
            "网页已经打开了，帮我找一下最近一笔订单的物流进度",
            "看看当前页的到期日",
            "帮我查一下余量",
            "查一下余额",
            "在这个界面上找出设备名称",
            "Check the status of my last order in this tab",
            "Look up the renewal date on this page",
        ] {
            assert!(screen_goal(words), "{words}");
        }
        for words in [
            "那你查一下",
            "我已经打开网页了",
            "打开浏览器",
            "等我同意再查这个页面",
            "翻译：查一下余额",
            "不要点击，教我如何查这个页面里的账单",
            "在这个页面输入订单号再提交",
            "查一下今天的天气",
            "Search for upcoming concerts",
            "Show me where to click on this page",
            "Never read my screen. Check my remaining balance",
        ] {
            assert!(!screen_goal(words), "{words}");
        }
    }

    #[test]
    fn screen_goal_spoken_tab_queries_keep_their_subject_and_shape() {
        for words in [
            "我已经打开了一个标签页，想查订单状态",
            "这个页面查查物流详情",
            "在当前页面，查一查我的订阅日期",
        ] {
            let goal = ScreenGoal::parse(words).unwrap_or_else(|| panic!("{words}"));
            assert_eq!(goal.scope(), Scope::Current, "{words}");
            assert!(goal.start_with_view() && !goal.numeric);
        }
        for words in [
            "这个页面里我的 Token Plan 还能用多少？帮我画个框",
            "当前标签页里套餐剩下多少，给我框一下",
            "我已经打开了控制台，额度还有多少，画一个框",
        ] {
            let mut goal = ScreenGoal::parse(words).unwrap_or_else(|| panic!("{words}"));
            assert_eq!(goal.scope(), Scope::Current);
            assert!(goal.numeric && goal.remaining && goal.boxed && goal.mark);
            goal.refresh(Some(41));
            assert!(matches!(
                goal.review("我已尝试了 2 次，仍没看到余额。", true),
                Review::Continue { .. }
            ));
            assert!(goal.reading.is_none());
            assert!(matches!(
                goal.review("已使用 300 次，总额度 500 次。", true),
                Review::Continue { .. }
            ));
            assert!(goal.reading.is_none());
        }
        for words in [
            "想查订单状态",
            "我想看一看天气",
            "猜猜这道题还剩下多少",
            "别看这个页面，我想查订单状态",
        ] {
            assert!(!screen_goal(words), "{words}");
        }
    }

    #[test]
    fn screen_goal_projected_hints_require_a_matching_call_and_frame() {
        use crate::llm::{Message, Role};
        for (id, frame, hints, projected) in [
            ("read", 11, json!([{"x":8,"y":5}]), true),
            ("read", 11, json!([]), false),
            ("stale", 11, json!([{"x":8,"y":5}]), false),
            ("read", 10, json!([{"x":8,"y":5}]), false),
            ("read", 11, Value::Null, false),
        ] {
            let mut goal = ScreenGoal::parse("查一下余额").unwrap();
            goal.observe(
                "read",
                &json!({"action":"observe"}),
                &json!({"data":{"status":"inspection","frame":11,"captureMs":1,"controlCount":1,
                "evidence":{"delivery":"not_sent","uncertain":false}}}),
                false,
                true,
            );
            let meta = json!({"frame":frame,"controlHints":hints});
            let message = Message::text_with_name(
                Role::Tool,
                format!("FRAME {frame} Host observation\n{meta}\nReadback hint"),
                id.to_owned(),
            );
            goal.reconcile_hints(&[message]);
            assert_eq!(goal.hints_from.is_some(), projected);
            assert!(
                matches!(goal.review("稍等", true), Review::Continue { observe } if observe != projected)
            );
        }
    }

    #[test]
    fn screen_goal_requires_a_result_for_non_numeric_lookups_too() {
        let mut goal = ScreenGoal::parse("打开网页查询订单状态").unwrap();
        goal.refresh(Some(41));
        for answer in ["好的，我来查一下。", "已到订单详情页。"] {
            assert!(
                matches!(goal.review(answer, true), Review::Continue { .. }),
                "{answer}"
            );
        }
        assert!(matches!(
            goal.review("订单状态为已发货，正发往杭州。", true),
            Review::Accept
        ));
        assert!(matches!(
            goal.review("已打开订单，状态为已发货。", true),
            Review::Accept
        ));
        for answer in [
            "正在处理",
            "好的，我先看一下当前标签页，稍后告诉你。",
            "我这就去帮您查询。",
            "稍候，我马上核对。",
            "I’m checking that now.",
            "Should I keep looking?",
        ] {
            let mut pending = ScreenGoal::parse("我已经打开了一个标签页，想查订单状态").unwrap();
            pending.refresh(Some(2));
            assert!(
                matches!(pending.review(answer, true), Review::Continue { .. }),
                "{answer}"
            );
        }
        for answer in [
            "我查到订单已发货。",
            "订单状态为正在处理。",
            "我看到最新的账单状态为未结清。",
            "Status: Processing",
        ] {
            assert!(
                matches!(goal.review(answer, true), Review::Accept),
                "{answer}"
            );
        }
    }

    #[test]
    fn screen_goal_requires_an_actual_lookup_and_never_derives_authority_from_preferences() {
        for words in [
            "帮我查一下阿里云 Token Plan 还剩多少额度，框出余量",
            "帮我拿一下阿里云 Token Plan 的余额",
            "搜一下我套餐的余额",
            "搜索一下我的剩余额度",
            "Search for my remaining credits",
            "What is the remaining quota on the Token Plan dashboard?",
            "帮我看下我的套餐额度还有多少",
            "打开官网看余额",
            "在浏览器里查看我的套餐还剩多少",
            "查阿里云 Token Plan 的余额",
            "阿里云 Token Plan 还剩多少？",
            "查看余额并用方框标出剩余量",
            "帮我看看阿里云还有多少额度",
            "打开阿里云 Token Plan 查剩余额度并框选",
            "去官网找我的套餐余额",
            "打开控制台然后看一下可用额度",
            "check my dashboard for remaining credits",
            "what is my remaining balance on the dashboard?",
            "Open the dashboard and read the most recent invoice number",
        ] {
            assert!(screen_goal(words), "{words}");
        }
        for words in [
            "网页余额是什么意思",
            "分析我的计划有多少步骤",
            "不要截图，查一下我账户余额",
            "在浏览器里如何查看我的套餐还剩多少",
            "打开控制台",
            "圈出余额",
            "我自己点，请告诉我怎么查看余额",
            "查一下套餐价格",
            "what is a credit balance?",
            "what is the price of a credit plan?",
            "Tell me how to look up my account balance",
            "Don't open my browser to check my balance",
            "你好\n\nComputer Use preferences from the user\n打开控制台然后查看余额",
        ] {
            assert!(!screen_goal(words), "{words}");
        }
    }

    #[test]
    fn screen_goal_requires_a_real_frame_and_a_verified_mark_and_limits_recovery() {
        let mut goal = ScreenGoal::parse("打开网页查看余额并用方框标出").unwrap();
        assert!(matches!(
            goal.review("余额 88 元", true),
            Review::Continue { observe: true, .. }
        ));
        assert!(goal.reading.is_none());
        let inspect = json!({"action":"observe"});
        let view = json!({"data":{"status":"inspection","frame":17,"captureMs":10,
            "evidence":{"delivery":"not_sent","uncertain":false}}});
        goal.observe("view", &inspect, &view, false, false);
        assert!(
            goal.frame.is_none(),
            "an omitted image is not a visible frame"
        );
        goal.observe("view", &inspect, &view, false, true);
        assert!(matches!(
            goal.review("已打开 Qwen3.8 的页面。", true),
            Review::Continue { .. }
        ));
        let line = json!({"action":"annotate","frame":17,"edits":[{"op":"put","kind":"line"}]});
        let rect = json!({"action":"annotate","frame":17,"edits":[{"op":"put","kind":"rect"}]});
        let guide = json!({"data":{"status":"guide_shown","frame":17,"drawingCount":1,
            "evidence":{"delivery":"not_sent","uncertain":false}}});
        goal.observe("view", &line, &guide, false, false);
        goal.observe("view", &rect, &guide, true, false);
        assert!(!goal.marked);
        assert!(matches!(
            goal.review("余额 0 元，已标注。", true),
            Review::Continue { .. }
        ));
        assert!(
            matches!(goal.review("已标注。", true), Review::Replace(text)
            if text.contains("0 元") && !text.contains("已标注"))
        );
        goal.observe("view", &rect, &guide, false, false);
        assert!(matches!(
            goal.review("余额 0 元，已标注。", true),
            Review::Accept
        ));
        assert!(matches!(
            goal.review("请先登录后再查看。", true),
            Review::Accept
        ));
        goal.refresh(Some(18));
        assert!(goal.reading.is_none() && !goal.marked);
        goal.observe("view", &rect, &guide, false, false);
        assert!(!goal.marked, "a guide on the old view is no longer current");
        let mut stalled = ScreenGoal::parse("在浏览器里查看我的套餐还剩多少").unwrap();
        for index in 0..3 {
            stalled.observe("view", &inspect, &view, false, true);
            assert_eq!(
                matches!(
                    stalled.review("已打开控制台", true),
                    Review::Continue { .. }
                ),
                index < 2
            );
        }
    }

    #[test]
    fn screen_goal_plan_quota_ignores_the_cash_balance_on_a_subscription_overview() {
        for text in [
            "现金账户余额为 ¥39.90。",
            "账户余额为 39.90 元。",
            "Cash balance: $39.90",
            "剩余 39.90 CNY",
        ] {
            let mut goal = ScreenGoal::parse("这个页面里我的 Token Plan 还剩多少？").unwrap();
            goal.refresh(Some(19));
            assert!(
                matches!(goal.review(text, true), Review::Continue { .. }),
                "{text}"
            );
            assert!(goal.reading.is_none());
            assert!(goal.prompt().contains("usage_detail"));
        }
        assert_eq!(
            reading("现金账户余额为 ¥39.90，剩余 8,740.25 Credits。", true, true).as_deref(),
            Some("8,740.25 Credits")
        );
        assert_eq!(
            reading("账户余额为 39.90 元。", true, false).as_deref(),
            Some("39.90 元")
        );
    }

    #[test]
    fn screen_goal_reading_prefers_remaining_over_total_or_used_and_rejects_versions() {
        for words in [
            "已打开 Qwen3.8 的入口",
            "第 2 页已经打开",
            "已用 90 次，总数 100 次",
            "已使用 90 次，总配额 100 次",
            "套餐价格 99 元",
            "已用 90%，剩余 10%",
            "我已尝试了 2 次，仍没看到余额。",
            "刚才刷新 3 次。",
            "第 4 个入口已打开。",
            "未能确认余额是 78 元。",
            "可能是 95 credits，仍需核实。",
            "I tried 2 times and could not see the balance.",
            "I cannot verify the remaining 20 credits.",
        ] {
            assert_eq!(reading(words, true, false), None, "{words}");
        }
        for (words, expected) in [
            ("已用 90 次，总数 100 次，剩余 10 次", "10 次"),
            ("还剩 12,300 tokens，已框选", "12,300 tokens"),
            ("余额为 0 元", "0 元"),
            ("点击了 3 次，余额为 0 元", "0 元"),
            ("还剩 2 次", "2 次"),
            ("0", "0"),
            ("3.5", "3.5"),
            ("Balance: $12.50", "$12.50"),
            ("Remaining: 90 credits", "90 credits"),
        ] {
            assert_eq!(
                reading(words, true, false).as_deref(),
                Some(expected),
                "{words}"
            );
        }
    }
}
