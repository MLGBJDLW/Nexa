//! Outcome tracking for navigation. A user can name a destination without
//! knowing its literal title, which element reaches it, or how many actions
//! it will take. The host tracks observations, never a predetermined path.
use super::{browser_search_terms, scope};
use serde_json::{json, Value};

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
enum Objective {
    ExistingTab,
    Destination,
    OfficialSite,
    Search,
}

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    #[default]
    Inspect,
    Focus,
    Entered,
    Submitted,
    Transition,
    Arrived,
    Results,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Overlay {
    Menu,
    Popup,
}

#[derive(Debug, Default)]
pub(super) struct Navigation {
    objective: Option<Objective>,
    pub(super) existing: bool,
    pub(super) in_place: bool,
    pub(super) search: bool,
    pub(super) on_site: bool,
    pub(super) asks_finding: bool,
    state: State,
    search_after_open: bool,
    pending_site: bool,
    site_search_sent: bool,
    waiting_for_result: bool,
    reached: bool,
    ambiguous: bool,
    selected: bool,
    choose_right: Option<bool>,
    chosen: Option<(u64, u64)>,
    hints: Vec<Hint>,
    submitted: bool,
    may_have_acted: bool,
    no_change: bool,
    probe_skipped: bool,
    activity: bool,
    overlay: Option<Overlay>,
    pub(super) unrelated_change: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Tab,
    Search,
    Submit,
    Official,
    Result,
    Label,
}

#[derive(Debug)]
struct Hint {
    kind: Kind,
    x: u64,
    y: u64,
    strong: bool,
    native_link: bool,
    ambiguous: bool,
}

impl Hint {
    fn read(v: &Value) -> Option<Self> {
        let role = v["role"].as_str()?;
        let tag = v["match"].as_str()?;
        let kind = match tag {
            "tab_login" | "tab_target" => Kind::Tab,
            "official_result" => Kind::Official,
            "search_control" => Kind::Search,
            "search_submit" => Kind::Submit,
            "result_link" => Kind::Result,
            "query_term" if role == "tab_item" => Kind::Tab,
            "query_term" | "plan" | "usage_detail" | "remaining" | "status" | "expiration"
            | "date" | "billing" | "quota" | "usage" => Kind::Label,
            _ => return None,
        };
        let (x, y) = (v["x"].as_u64()?, v["y"].as_u64()?);
        if x > 1000 || y > 1000 {
            return None;
        }
        Some(Self {
            kind,
            x,
            y,
            strong: role != "visual_text" && v["source"] == "uia" && v["confidence"] == "strong",
            native_link: role == "link" && v["source"] == "uia",
            ambiguous: v["ambiguous"] == true,
        })
    }
    fn distance(&self, x: u64, y: u64) -> u64 {
        self.x
            .abs_diff(x)
            .saturating_add(self.y.abs_diff(y).saturating_mul(2))
    }
}

fn includes(text: &str, terms: &[&str]) -> bool {
    terms.iter().any(|s| text.contains(s))
}

impl Navigation {
    pub(super) fn parse(request: &str, current: bool) -> Self {
        let s = request.to_lowercase();
        let has = |terms: &[&str]| includes(&s, terms);
        // Leave literal previous/next window shortcuts to the existing
        // host key handler. A bare application name has a separate route.
        if crate::nexa_mode::LiteralNavigation::parse(request).is_some()
            || matches!(
                s.trim_end_matches(['！', '!', '。', '.']),
                "打开控制台" | "打开终端" | "打开浏览器" | "打开文件管理器"
            )
        {
            return Self::default();
        }
        if has(&[
            "假如",
            "举个例子",
            "怎么用",
            "假设",
            "翻译",
            "先不要",
            "别操作",
            "不要操作",
            "无需操作",
            "等我",
            "不允许",
            "只解释",
            "教我",
            "写一个",
            "帮我写",
            "写代码",
            "打开方式",
            "新建标签",
            "新开标签",
            "关闭标签",
            "关闭这个",
            "关掉",
            "操作教程",
            "example of",
            "write code",
            "how to ",
            "don't ",
            "do not ",
            "close tab",
            "new tab",
            "if i ",
        ]) || request.contains(['\r', '\n', '\u{60}'])
        {
            return Self::default();
        }
        let tab = has(&[
            "标签页",
            "页签",
            "选项卡",
            "那个标签",
            "那个网页",
            "登录页",
            "登陆页",
            "登入页",
            "登录界面",
            "登陆界面",
            "登录画面",
            "login tab",
            "login page",
            "sign-in page",
            "sign in page",
            "the tab",
            "open tab",
            " tab ",
            " tab.",
        ]) || s.ends_with(" tab");
        let existing = has(&[
            "原来",
            "原先",
            "之前",
            "刚刚",
            "刚才",
            "刚打开",
            "开着",
            "已有",
            "已经有",
            "之前的",
            "那个",
            "那一页",
            "上次",
            "切回",
            "切到",
            "回到",
            "找回",
            "已打开",
            "切换到",
            "前面",
            "刚用",
            "already open",
            "existing",
            "previous",
            "earlier",
            "go back",
            "switch to",
            "return to",
            "the one",
            "that tab",
        ]);
        let site = has(&[
            "官网",
            "官方网站",
            "官方站点",
            "官方网页",
            "official site",
            "official page",
            "official website",
            "official portal",
        ]);
        let login = has(&[
            "登录",
            "登陆",
            "登入",
            "登账号",
            "登帐号",
            "login",
            "log in",
            "sign in",
            "sign-in",
        ]);
        let pane = has(&[
            "页面",
            "界面",
            "网页",
            "面板",
            "窗口",
            "设置页",
            "侧栏",
            "控制台",
            "列表",
            "工具栏",
            "菜单",
            "应用里",
            "软件里",
            "程序里",
            "弹窗",
            "文档页",
            "窗口里",
            "导航栏",
            "界面上",
            "窗口中",
            "设置里",
            "应用中",
            "软件中",
            "程序中",
            "this app",
            "this application",
            "this pane",
            "this program",
            "this editor",
            "this window",
            "panel",
            "window",
            "dashboard",
            "dialog",
            "settings page",
        ]);
        let search_context = has(&[
            "搜索框",
            "搜索页",
            "搜索栏",
            "搜索引擎",
            "查询框",
            "搜索结果",
            "检索框",
            "必应",
            "bing",
            "search bar",
            "search field",
            "search box",
            "search results",
            "search page",
        ]);
        let switch = has(&[
            "切换到",
            "切到",
            "切回",
            "回到",
            "找回",
            "调出来",
            "切过去",
            "换到",
            "切换一下",
            "转到",
            "带我去",
            "switch to",
            "go back to",
            "return to",
            "bring up",
        ]);
        let requested = has(&[
            "帮我打开",
            "给我打开",
            "请打开",
            "去打开",
            "再打开",
            "直接打开",
            "点开",
            "进入",
            "访问",
            "前往",
            "进去",
            "带我去",
            "帮我点",
            "找到并",
            "打开一下",
            "帮我找",
            "拿出来",
            "给我找",
            "请找",
            "打开它",
            "选择那个",
            "切一下",
            "点进去",
            "find the",
            "open that",
            "go to ",
            "navigate to ",
            "please open",
            "bring up",
            "visit the",
            "find my",
            "open my",
            "can you open",
        ]) || s.starts_with("打开")
            || s.starts_with("找一下")
            || s.starts_with("找到")
            || s.starts_with("open ")
            || switch;
        let current_app = current
            || search_context
            || has(&[
                "本窗口",
                "这个软件",
                "当前应用",
                "这个应用",
                "这款软件",
                "当前程序",
                "这个程序",
                "这个工具",
                "这个编辑器",
                "这个界面",
                "这个网站",
                "这个浏览器",
                "当前界面",
                "this app",
                "this pane",
                "this program",
                "this editor",
            ]);
        let past_only = has(&[
            "我已经打开",
            "我刚打开",
            "已经打开了",
            "i have opened",
            "i've opened",
            "i opened",
        ]) && !requested;
        let open = requested || (!past_only && has(&["打开", "open ", "go to "]));
        let explicit_search = has(&[
            "搜索",
            "搜一下",
            "搜一搜",
            "帮我搜",
            "检索",
            "站内查",
            "search ",
            "look up ",
        ]);
        let terms = browser_search_terms(request);
        let official_search = site
            && (open
                || (explicit_search
                    && !has(&[
                        "地址是什么",
                        "网址是什么",
                        "哪个是官网",
                        "哪个是官方",
                        "官网在哪",
                        "怎么找",
                        "where is",
                        "what is",
                    ])));
        let within_app = current_app
            && has(&[
                "查一下",
                "帮我查",
                "搜索",
                "检索",
                "寻找",
                "找一下",
                "找到",
                "帮我找",
                "查看",
                "看看",
                "查下",
                "look up ",
                "find ",
                "search ",
                "check ",
            ]);
        let target_tab = (tab || login && existing) && open && !past_only;
        let new_search = (current_app || terms.is_some())
            && explicit_search
            && !has(&[
                "搜索结果是什么",
                "有哪些搜索结果",
                "查看搜索结果",
                "看一下搜索结果",
                "搜索历史",
                "搜索框在哪",
                "search history",
            ])
            && (scope::literal_search(request).is_some()
                || terms.is_some()
                || has(&[
                    "用这个词",
                    "搜一下",
                    "继续搜",
                    "按搜索",
                    "点搜索",
                    "开始搜索",
                    "执行搜索",
                    "run the search",
                ]));
        let objective = if official_search {
            Some(Objective::OfficialSite)
        } else if target_tab {
            Some(Objective::ExistingTab)
        } else if new_search {
            Some(Objective::Search)
        } else if (pane || current_app) && open && !past_only
            || (existing && switch)
                && !has(&[
                    "上一个应用",
                    "上一窗口",
                    "前一个窗口",
                    "上一个窗口",
                    "刚才那个窗口",
                    "下一个窗口",
                    "上一标签",
                    "上一个标签",
                    "下一个标签",
                ])
        {
            Some(Objective::Destination)
        } else {
            None
        };
        let existing = target_tab || (existing && pane && open);
        let search = terms.is_some_and(|t| t.initial.is_some() || t.on_site.is_some())
            || (new_search && terms.is_none() && scope::literal_search(request).is_some());
        let asks_finding = has(&[
            "余额",
            "剩余",
            "余量",
            "用量",
            "多少",
            "告诉我",
            "结果是什么",
            "读出",
            "列出",
            "查状态",
            "订单状态",
            "账单状态",
            "什么时候",
            "到期日",
            "报告",
            "具体内容",
            "然后看",
            "并查看",
            "再看",
            "帮我查",
            "查一下",
            "tell me",
            "how much",
            "how many",
            "report ",
            "what is ",
            "read out",
            "check my",
            "and check",
            "remaining",
        ]);
        Self {
            objective,
            existing,
            search,
            in_place: (current_app
                || target_tab
                || within_app
                || (pane && existing && !has(&["窗口", "应用程序", "window"])))
                && (objective.is_some() || within_app),
            search_after_open: site && terms.is_some_and(|t| t.on_site.is_some()),
            asks_finding,
            ..Default::default()
        }
    }

    pub(super) fn active(&self) -> bool {
        self.objective.is_some()
    }
    pub(super) fn destination(&self) -> bool {
        self.objective == Some(Objective::Destination)
    }
    pub(super) fn overlay(&self) -> Option<Overlay> {
        self.overlay
    }
    pub(super) fn awaiting_results(&self) -> bool {
        self.pending_site || self.waiting_for_result || self.state == State::Submitted
    }
    pub(super) fn has_existing_target(&self) -> bool {
        self.existing || self.in_place || self.objective == Some(Objective::OfficialSite)
    }
    pub(super) fn is_tab(&self) -> bool {
        self.objective == Some(Objective::ExistingTab)
    }
    pub(super) fn reset_view(&mut self) {
        self.chosen = None;
        self.hints.clear();
        self.ambiguous = false;
        self.selected = false;
    }
    pub(super) fn select_side(&mut self, nudge: super::Followup) {
        if self.is_tab() {
            self.choose_right = match nudge {
                super::Followup::LeftTab => Some(false),
                super::Followup::RightTab => Some(true),
                _ => None,
            };
        }
    }

    pub(super) fn chosen_tab(&self) -> Option<(u64, u64)> {
        (!self.reached).then_some(self.chosen).flatten()
    }

    pub(super) fn changed_view(&mut self) {
        self.reset_view();
        self.overlay = None;
        if self.destination() {
            self.reached = false;
        }
        self.pending_site = false;
        self.on_site = false;
    }

    pub(super) fn allows_site_input(&self) -> bool {
        self.on_site && !self.site_search_sent && !self.may_have_acted
    }
    pub(super) fn can_reuse_field(&self) -> bool {
        self.state == State::Focus
            && !self.submitted
            && !self.on_site
            && !self.site_search_sent
            && !self.reached
            && !self.may_have_acted
    }

    /// All controls are from one host-projected tool result. A label can
    /// guide a fresh inspection, never grant a keypress or arbitrary text.
    pub(super) fn set_hints(&mut self, values: &[Value]) {
        self.reset_view();
        self.hints = values.iter().take(28).filter_map(Hint::read).collect();
        if self.is_tab() {
            let mut strong = 0;
            for hint in self.hints.iter().filter(|h| h.kind == Kind::Tab) {
                if hint.strong {
                    strong += 1;
                }
                self.ambiguous |= hint.ambiguous;
            }
            self.ambiguous |= strong > 1;
            // A short positional reply applies only to two currently
            // matching, directly visible native tabs on the same row.
            // Never reuse an old coordinate or silently retarget a new set.
            if let Some(right) = self.choose_right {
                let mut tabs = values
                    .iter()
                    .filter(|row| {
                        row["role"] == "tab_item"
                            && row["source"] == "uia"
                            && row["ambiguous"] == true
                            && matches!(row["match"].as_str(), Some("tab_login" | "tab_target"))
                    })
                    .filter_map(|v| Some((v["x"].as_u64()?, v["y"].as_u64()?)))
                    .filter(|(x, y)| *x <= 1000 && *y <= 1000)
                    .collect::<Vec<_>>();
                tabs.sort_unstable();
                if let [a, b] = tabs.as_slice() {
                    if a.1.abs_diff(b.1) <= 20 && a.0.abs_diff(b.0) > 56 {
                        self.chosen = Some(if right { *b } else { *a });
                        self.ambiguous = false;
                    }
                }
            }
            self.selected = values.iter().any(|row| {
                row["selected"] == true
                    && row["source"] == "uia"
                    && row["role"] == "tab_item"
                    && row["confidence"] == "strong"
                    && matches!(row["match"].as_str(), Some("tab_target" | "tab_login"))
            });
        }
    }

    fn target(&self, args: &Value) -> Option<&Hint> {
        let (x, y) = (args["x"].as_u64()?, args["y"].as_u64()?);
        self.hints
            .iter()
            .filter(|h| {
                (!h.ambiguous || self.chosen == Some((h.x, h.y)))
                    && h.x.abs_diff(x) <= 68
                    && h.y.abs_diff(y) <= 25
            })
            .min_by_key(|hint| hint.distance(x, y))
    }

    pub(super) fn observe(&mut self, args: &Value, data: &Value, navigated: bool) {
        let target = self.target(args);
        let kind = target.map(|h| h.kind);
        let official_link = target.is_some_and(|h| h.kind == Kind::Official && h.native_link);
        let had_native_tab = self.hints.iter().any(|h| h.kind == Kind::Tab && h.strong);
        self.reset_view();
        self.probe_skipped = data["semanticStatus"] == "skipped";
        let changed = data["screenChanged"] == true;
        self.no_change = !changed;
        // A transient menu/dialog can be the requested destination, or
        // merely a way to get there. Keep that distinction across a read.
        self.overlay = match data["evidence"]["viewCheck"].as_str() {
            Some("menu") => Some(Overlay::Menu),
            Some("popup") => Some(Overlay::Popup),
            Some("menu_closed" | "popup_closed") => None,
            _ if data["menuVisible"] == true => Some(Overlay::Menu),
            _ if navigated
                || data["menuVisible"] == false && self.overlay == Some(Overlay::Menu) =>
            {
                None
            }
            _ => self.overlay,
        };
        if self.on_site && (data["sameReceiver"] == false || data["searchDocumentChanged"] == true)
        {
            self.on_site = false;
        }
        if !navigated {
            if self.pending_site
                && data["sameReceiver"] == true
                && data["inputEpochMatched"] != false
                && data["searchDocumentChanged"] == true
            {
                self.on_site = true;
                self.reached = true;
                self.pending_site = false;
                self.submitted = false;
                self.state = State::Arrived;
                return;
            }
            if self.waiting_for_result
                && changed
                && data["sameReceiver"] == true
                && data["inputEpochMatched"] != false
            {
                self.waiting_for_result = false;
                self.state = State::Results;
            }
            return;
        }
        self.pending_site = false;
        self.activity = true;
        self.unrelated_change = changed && !relevant_change(args, data);
        if self.destination() {
            self.reached = false;
        }
        let searched = data["status"] == "submitted"
            && data["browserSearchVerified"] == true
            && data["sameReceiver"] == true
            && data["baselineFrame"]
                .as_u64()
                .zip(args["frame"].as_u64())
                .is_some_and(|(base, origin)| {
                    origin <= base && base < data["frame"].as_u64().unwrap_or_default()
                });
        if searched {
            self.site_search_sent |= self.on_site;
            self.submitted = true;
            self.state = State::Submitted;
            self.waiting_for_result = !changed;
            return;
        }
        if data["searchInput"] == "focus_only"
            || data["searchReuseVerified"] == true
            || (args["action"] == "click"
                && args["text"].is_null()
                && (kind == Some(Kind::Search) || data["focusChanged"] == true && !changed))
        {
            self.state = State::Focus;
            return;
        }
        if args["text"].is_string() {
            self.state = State::Entered;
            return;
        }
        // A focus change, scroll, animation, or suggestion dropdown must
        // not unlock a second search. A visible, non-editing navigation
        // must have a fresh same-window readback and a matching source.
        let landed = args["action"] == "click"
            && args["submit"] != true
            && data["sameReceiver"] == true
            && data["baselineFrame"] == args["frame"]
            && data["searchInput"].is_null()
            && !matches!(kind, Some(Kind::Search | Kind::Submit));
        if landed && self.objective == Some(Objective::OfficialSite) && official_link {
            // A matched result can open a menu, preview or ad. Only a
            // separate document identity observation can arm the term.
            self.pending_site = self.search_after_open && data["searchDocumentChanged"] != true;
            self.on_site = self.search_after_open && data["searchDocumentChanged"] == true;
            self.reached = self.on_site || (!self.search_after_open && changed);
            self.waiting_for_result = false;
            self.state = if self.reached {
                State::Arrived
            } else {
                State::Transition
            };
            if self.on_site {
                self.submitted = false;
            }
            return;
        }
        if kind == Some(Kind::Submit) && args["action"] == "click" {
            self.submitted = true;
            // A search-looking button alone cannot bind the on-site term.
            self.waiting_for_result = !changed;
            self.state = State::Submitted;
        } else if landed
            && (changed
                || self.destination()
                    && (data["targetRegionChanged"] == true || self.overlay.is_some()))
            || data["foregroundVerified"] == true && data["evidence"]["effectVerified"] == true
        {
            self.state = State::Arrived;
            let matches_target = match self.objective {
                Some(Objective::ExistingTab) => {
                    kind == Some(Kind::Tab) || kind.is_none() && !had_native_tab
                }
                Some(Objective::OfficialSite) => false,
                // A changed clock or unrelated notification is insufficient.
                // The answer must still identify the intended destination.
                Some(Objective::Destination) => relevant_change(args, data),
                _ => false,
            };
            if matches_target {
                self.reached = true;
            }
        } else if self.state != State::Focus {
            self.state = State::Transition;
        }
    }

    pub(super) fn uncertain(&mut self) {
        self.may_have_acted = true;
        self.changed_view();
    }
    pub(super) fn has_action(&self) -> bool {
        self.activity
    }
    pub(super) fn uncertain_effect(&self) -> bool {
        self.may_have_acted
    }

    pub(super) fn blocker(&self, zh: bool) -> Option<&'static str> {
        let pair = if self.may_have_acted {
            (
                "上一步可能已经生效，但新画面无法核实。我已停止输入，避免重复操作。",
                "The last action may have taken effect. I stopped input to avoid repeating it.",
            )
        } else if self.pending_site {
            ("已点开候选链接，但还不能核实是否进入了新页面。我没有输入站内搜索词。","I opened the candidate link but could not verify a new document. I withheld the site search.")
        } else if self.is_tab() && !self.reached {
            (
                "还没能确认哪个页签符合描述。能告诉我它大致的位置、图标或标题中的一个词吗？",
                "I couldn't identify the tab. Which side, icon or title word distinguishes it?",
            )
        } else if self.state == State::Focus {
            (
                "当前只确认了输入框获得焦点，没有确认搜索已发出。",
                "The field has focus. I could not confirm a search was sent.",
            )
        } else if self.awaiting_results() {
            (
                "搜索已发出，但还没核实结果页。我没有重复提交。",
                "The search was sent. I could not verify the results and did not submit it again.",
            )
        } else if self.active() {
            ("当前画面还无法确认目标。能给我一个位置、图标或附近文字的线索吗？","I couldn't verify the destination. Can you give me a position, icon or nearby label?")
        } else {
            return None;
        };
        Some(if zh { pair.0 } else { pair.1 })
    }

    pub(super) fn clarification(&self) -> bool {
        self.is_tab()
            && !self.reached
            && ((self.ambiguous && !self.selected)
                || self.choose_right.is_some() && self.chosen.is_none())
    }

    pub(super) fn complete(&self, text: &str, has_finding: bool) -> bool {
        if self.may_have_acted || self.clarification() || absent(text) {
            return false;
        }
        if self.search_after_open {
            return self.site_search_sent && !self.waiting_for_result;
        }
        let current = includes(
            text,
            &[
                "已在",
                "当前就是",
                "当前已经",
                "当前显示",
                "现在就在",
                "already on ",
                "already open",
                "currently showing",
            ],
        );
        match self.objective {
            None => true,
            Some(Objective::ExistingTab) => {
                self.reached || self.selected && (current || has_finding)
            }
            Some(Objective::Destination) => {
                self.reached || (current && !self.activity || self.asks_finding) && has_finding
            }
            Some(Objective::OfficialSite) => {
                self.reached
                    || (self.activity
                        && self.state == State::Arrived
                        && !self.search_after_open
                        && includes(
                            text,
                            &[
                                "官网",
                                "官方页面",
                                "官方网站",
                                "official site",
                                "official website",
                            ],
                        ))
            }
            Some(Objective::Search) => {
                self.submitted && !self.waiting_for_result
                    || self.state == State::Results && has_finding
            }
        }
    }

    pub(super) fn only_navigation(&self) -> bool {
        self.active() && !self.asks_finding
    }

    pub(super) fn instruction(&self) -> &'static str {
        if let Some(right) = self.choose_right.filter(|_| !self.reached) {
            return if right {
                "The user chose the RIGHT of the matching tabs. Re-identify both in this FRAME, check the titles and use only the right-hand tab. If their positions are unclear, stop."
            } else {
                "The user chose the LEFT of the matching tabs. Re-identify both in this FRAME, check the titles and use only the left-hand tab. If their positions are unclear, stop."
            };
        }
        if self.clarification() {
            return "Several equally plausible tabs are visible. Do not click. Ask for a single distinguishing clue such as left/right or a visible word.";
        }
        if self.may_have_acted {
            return "An earlier action could have taken effect. Read the new image, never replay it, and report only a verified result or the exact unresolved transition.";
        }
        if self.pending_site {
            return "The link was clicked. Its destination has not been confirmed. Wait for a fresh view to verify the new document. Do not enter the on-site term yet.";
        }
        if self.waiting_for_result || self.state == State::Submitted {
            return "A search was sent. Do not type or submit it again. Inspect the result list, not suggestions or the focused field. Allow one fresh view for loading. Check actual destination and organization, avoid sponsored lookalikes.";
        }
        if self.on_site && self.search_after_open && !self.site_search_sent {
            return "Navigation changed the page. First check the displayed site and domain. Only on the intended destination use its own search control for the second user-specified term. Do not go back to the search engine.";
        }
        if matches!(self.state, State::Focus | State::Entered) {
            return "The previous action only focused or filled an editor. No completed search is established. Do not click the same field or append its contents. In a verified search box use the user's exact term with submit=true, or inspect the visible search button. Never use an unrelated editor.";
        }
        match self.objective {
            Some(Objective::ExistingTab) if self.selected=>"The matching tab may already be active. Check its content before deciding whether any click is needed.",
            Some(Objective::ExistingTab)=>"Locate the existing target by meaning, app, context and icon. Prioritize visible tabs over similarly named page buttons. Inspect small text with detail, check the tab overflow/menu if needed. Do not relaunch or create a tab. Verify selected content, and stop before authentication.",
            Some(Objective::OfficialSite) if self.reached=>"Check the actual site domain and identity before reporting success. Never treat a search result title or an advertisement as proof.",
            Some(Objective::OfficialSite)=>"Find the real first-party destination in the current surface. A focused field or suggestion list is not a results page. If a query is already present, inspect its search control. Check result identity and domain before entering the site. Avoid ads. Continue with the next requested objective on that site.",
            Some(Objective::Search)=>"Inspect the current search state. Reuse matching existing text without appending. When authorized, use one verified search. Read the results after the page updates. Never submit another form.",
            Some(Objective::Destination)=>"Resolve the user's description against visible controls, sections and icons in the current app. Reuse an open page or pane first. If the first view misses, inspect the relevant menu, tab overflow or a different region. Verify the destination after navigation.",
            None=>"",
        }
    }

    pub(super) fn repair(&self) -> &'static str {
        if self.probe_skipped {
            "Some control metadata is unavailable. Inspect the visible pixels or a targeted detail. Missing metadata does not mean a missing target."
        } else if self.no_change || self.state == State::Focus {
            "Do not repeat the same point. Distinguish focus from arrival. Check a different visible route or the next search step."
        } else {
            "Re-evaluate from the latest frame. Use a different anchor, menu or detail before giving up. Explain any actual obstacle precisely."
        }
    }

    /// Recovery can request a read only. A hint alone can never dispatch
    /// input. Coordinates live only inside the current controller turn.
    pub(super) fn recovery_view(&self, frame: u64, attempt: u8) -> Option<Value> {
        if !self.active() || self.may_have_acted || self.clarification() {
            return None;
        }
        if self.awaiting_results() {
            return match attempt {
                1 => Some(json!({"action":"look","view":"active","wait_ms":300})),
                2 => Some(json!({"action":"look","view":"active","wait_ms":650})),
                _ => None,
            };
        }
        if self.destination() && self.has_action() {
            // Review the already-returned current image before asking for
            // any further observation. A click is never a recovery proposal.
            return None;
        }
        if attempt != 1 {
            return None;
        }
        let focus = self
            .hints
            .iter()
            .filter(|h| {
                !h.ambiguous
                    && matches!(
                        (self.objective, h.kind),
                        (Some(Objective::ExistingTab), Kind::Tab)
                            | (Some(Objective::OfficialSite), Kind::Official)
                            | (Some(Objective::Destination), Kind::Label)
                    )
            })
            .min_by_key(|h| !h.strong)?;
        Some(json!({"action":"look","view":"detail","frame":frame,"x":focus.x,"y":focus.y}))
    }
}

/// Input and a later projected frame have already been correlated by
/// ScreenGoal::observe. Only a change tied to the input can renew progress.
pub(super) fn relevant_change(args: &Value, data: &Value) -> bool {
    let evidence = &data["evidence"];
    if data["foregroundVerified"] == true && evidence["effectVerified"] == true {
        return true;
    }
    data["sameReceiver"] == true
        && data["sameView"] != false
        && data["baselineFrame"] == args["frame"]
        && (data["targetRegionChanged"] == true
            || data["searchDocumentChanged"] == true
            || args["action"] == "click"
                && data["clickTransitionVerified"] == true
                && matches!(
                    evidence["viewCheck"].as_str(),
                    Some("menu" | "menu_closed" | "popup" | "popup_closed")
                ))
}

pub(super) fn absent(text: &str) -> bool {
    includes(
        text,
        &[
            "没找到",
            "没有找到",
            "未找到",
            "没看见",
            "没看到",
            "没搜到",
            "没有搜到",
            "没发现",
            "没有发现",
            "没有任何",
            "什么也没有",
            "没有什么",
            "没有显示",
            "找不到",
            "无法找到",
            "看不到",
            "没什么东西",
            "没东西",
            "暂时没有",
            "暂无结果",
            "没有结果",
            "没有相关",
            "未显示",
            "没显示",
            "还未显示",
            "空白页面",
            "空白的",
            "还是空白",
            "没有可用",
            "无法定位",
            "没能打开",
            "尚未打开",
            "无法打开",
            "没有打开",
            "没能看到",
            "暂时无法",
            "没法继续",
            "无法继续",
            "没能确认",
            "不能确认",
            "没查到",
            "没查出来",
            "未能查到",
            "未能定位",
            "没看清",
            "not found",
            "nothing here",
            "nothing there",
            "no results",
            "nothing visible",
            "no matching",
            "couldn't find",
            "could not find",
            "can't find",
            "cannot find",
            "can't see",
            "cannot see",
            "didn't find",
            "unable to find",
            "haven't opened",
            "not visible",
            "unable to open",
            "still loading",
        ],
    )
}
