//! Resolve a user's reference to visible controls. This module has no host
//! handle or input methods. It returns only fixed categories, never labels.
use super::{contains_term, normalize, platform};

pub(super) const ROUTES: &[&str] = &[
    "tab_login",
    "tab_target",
    "official_result",
    "search_control",
    "search_submit",
    "result_link",
];

const ENTITIES: &[&[&str]] = &[
    &[
        "百炼",
        "百煉",
        "bailian",
        "alibaba cloud bailian",
        "model studio",
        "modelstudio",
    ],
    &[
        "阿里云",
        "阿里雲",
        "aliyun",
        "ali cloud",
        "alicloud",
        "alibaba cloud",
        "alibabacloud",
    ],
    &["腾讯云", "騰訊雲", "tencent cloud", "tencentcloud"],
    &["华为云", "華為雲", "huawei cloud", "huaweicloud"],
    &["github", "git hub"],
    &["飞书", "飛書", "feishu", "lark"],
    &["微信", "wechat"],
    &["千问", "通义千问", "qwen", "tongyi"],
    &["微软", "microsoft"],
    &["google", "谷歌"],
    &["notion"],
];

const TOPICS: &[&[&str]] = &[
    &[
        "设置",
        "設置",
        "首选项",
        "偏好设置",
        "偏好設定",
        "settings",
        "preferences",
    ],
    &[
        "项目记录",
        "项目历史",
        "项目日志",
        "專案記錄",
        "project history",
        "project records",
        "project activity",
        "project log",
    ],
    &[
        "控制台",
        "管理后台",
        "儀表板",
        "仪表盘",
        "dashboard",
        "console",
    ],
    &[
        "聊天记录",
        "对话历史",
        "聊天历史",
        "chat history",
        "conversation history",
    ],
    &["下载记录", "下载内容", "downloads", "download history"],
    &["帮助", "幫助", "documentation", "docs", "help"],
];

const LOGIN: &[&str] = &[
    "登录", "登陆", "登入", "登錄", "sign in", "signin", "log in", "login",
];
const OFFICIAL: &[&str] = &[
    "官网",
    "官網",
    "官方网站",
    "官方網站",
    "官方主页",
    "official site",
    "official website",
    "official homepage",
];
const DECOYS: &[&str] = &[
    "广告",
    "廣告",
    "推广",
    "推廣",
    "赞助",
    "贊助",
    "非官网",
    "非官方",
    "代理商",
    "sponsored",
    "promoted",
    "advertisement",
    "ad",
    "ads",
    "unofficial",
    "not official",
];
const HELP: &[&str] = &[
    "帮助",
    "文档",
    "教程",
    "指南",
    "help",
    "documentation",
    "docs",
    "tutorial",
    "guide",
    "faq",
];
const PLAN: &[&str] = &["token plan", "tokenplan", "套餐", "订阅", "subscription"];
fn has(text: &str, words: &[&str]) -> bool {
    words.iter().any(|needle| contains_term(text, needle))
}

/// Keep quoted titles intact and remove only conversational framing. No
/// spelling correction, fuzzy edit distance or inferred domain can select
/// an account. Unknown, unquoted titles need an explicit tab reference.
fn subject(words: &str, tab: bool, official: bool) -> Option<String> {
    let head = words
        .split(['，', ',', '。', '；', ';', '\n'])
        .next()?
        .trim();
    let quoted = [('“', '”'), ('「', '」'), ('"', '"'), ('‘', '’')]
        .into_iter()
        .find_map(|(left, right)| head.split_once(left)?.1.split_once(right).map(|v| v.0));
    let value = if let Some(title) = quoted {
        normalize(title)
    } else {
        let text = normalize(head);
        let mut current = text.as_str();
        let prefixes = [
            "请你",
            "请",
            "帮我",
            "给我",
            "切换到",
            "切回",
            "打开",
            "回到",
            "找到",
            "找一下",
            "找回",
            "刚才",
            "刚刚",
            "原先",
            "原来",
            "上次",
            "刚打开",
            "开着",
            "已有",
            "已打开",
            "切到",
            "我之前",
            "之前",
            "那个",
            "前面",
            "带有",
            "包含",
            "写着",
            "有",
            "我",
            "的",
            "please ",
            "open ",
            "return to ",
            "go back to ",
            "switch to ",
            "switch back to ",
            "find ",
            "my ",
            "the ",
            "previous ",
            "earlier ",
            "tab with ",
        ];
        while let Some(rest) = prefixes.iter().find_map(|p| current.strip_prefix(p)) {
            current = rest.trim();
        }
        // In 登录那个页 the demonstrative follows the action. Strip the
        // whole unquoted suffix, preserving any product or custom title.
        if tab {
            static LOGIN_PAGE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
                regex::Regex::new(r"(?:登录|登陆|登入|登錄)(?:过|過)?的?那一?(?:个|個)?(?:页|页面|网页|标签页|页签|界面)$").unwrap()
            });
            if let Some(suffix) = LOGIN_PAGE.find(current) {
                current = current[..suffix.start()].trim_end();
            }
        }
        if official && !tab {
            if let Some(tail) = [
                "已经输入了",
                "已经打了",
                "输入了",
                "搜索了",
                "搜了",
                "search for ",
                "typed ",
            ]
            .iter()
            .find_map(|p| current.rsplit_once(p).map(|item| item.1))
            {
                current = tail.trim();
            }
        }
        let suffixes = [
            "标签页",
            "标签",
            "页签",
            "选项卡",
            "登录页面",
            "登录页",
            "登陆页",
            "登入页",
            "登录界面",
            "登录画面",
            "页面",
            "文档",
            "窗口",
            "界面",
            "官网",
            "官方网站",
            "页",
            "的",
            " tab",
            " page",
            " document",
            " window",
            " login",
            " sign in",
            " settings",
            " official site",
            " official website",
        ];
        while let Some(rest) = suffixes.iter().find_map(|s| current.strip_suffix(s)) {
            current = rest.trim();
        }
        if !tab && !official {
            return None;
        }
        current.to_owned()
    };
    let length = value.chars().count();
    (length >= if value.is_ascii() { 3 } else { 2 }
        && length <= 64
        && value.chars().any(char::is_alphabetic)
        && !matches!(
            value.as_str(),
            "已有"
                | "刚才"
                | "登录"
                | "登录界面"
                | "那个"
                | "网站"
                | "当前"
                | "现在"
                | "打过"
                | "tab"
                | "page"
                | "login"
                | "sign in"
                | "log in"
                | "official website"
                | "official site"
        ))
    .then_some(value)
}

#[derive(Clone, Default)]
pub(super) struct Intent {
    pub(super) tabs: bool,
    pub(super) search: bool,
    login: bool,
    official: bool,
    plan: bool,
    help: bool,
    entity: Option<usize>,
    topic: Option<usize>,
    literal: Option<String>,
}

impl Intent {
    pub(super) fn parse(words: &str, text: &str) -> Self {
        let login = has(text, LOGIN);
        let official = has(text, OFFICIAL);
        let search = official
            || has(
                text,
                &[
                    "搜索",
                    "搜一下",
                    "检索",
                    "查询框",
                    "查找框",
                    "查找栏",
                    "站内查",
                    "查找",
                    "search",
                    "find box",
                    "find in page",
                    "ctrl f",
                ],
            );
        let prior = has(
            text,
            &[
                "刚才",
                "刚刚",
                "原先",
                "原来",
                "上次",
                "刚打开",
                "开着",
                "已有",
                "切到",
                "之前",
                "那个",
                "前面",
                "返回",
                "回到",
                "切回",
                "切换到",
                "找回",
                "previous",
                "earlier",
                "switch to",
                "switch back",
                "return to",
                "go back",
            ],
        );
        let page = has(
            text,
            &[
                "页面",
                "界面",
                "页签",
                "选项卡",
                "标签",
                "设置页",
                "文档",
                "文件",
                "网页",
                "登录页",
                "登陆页",
                "登入页",
                "窗口",
                "tab",
                "page",
                "document",
                "window",
            ],
        );
        let tabs = prior
            && (page
                || login
                || has(
                    text,
                    &["设置", "控制台", "settings", "preferences", "console"],
                ))
            || page
                && has(
                    text,
                    &[
                        "找一下",
                        "定位",
                        "找到",
                        "切换",
                        "locate",
                        "find the tab",
                        "open the tab",
                    ],
                );
        // Use the named destination, not the name of a search engine or a
        // second product in a later "search that site for ..." instruction.
        let initial = official
            .then(|| crate::nexa_mode::browser_search_terms(words))
            .flatten()
            .map(|terms| terms.destination.map(normalize).unwrap_or_default());
        let destination = initial.as_deref().unwrap_or(text);
        let mut entity = ENTITIES
            .iter()
            .position(|aliases| has(destination, aliases));
        let mut topic = TOPICS.iter().position(|aliases| has(destination, aliases));
        let quoted = (tabs && words.contains(['“', '「', '"', '‘']))
            .then(|| subject(words, tabs, official))
            .flatten()
            .filter(|title| {
                !ENTITIES
                    .iter()
                    .chain(TOPICS)
                    .any(|aliases| aliases.contains(&title.as_str()))
            });
        let literal = if let Some(title) = quoted {
            // A quoted title with a product in it is more specific than the
            // product alias alone. Do not choose another document in that app.
            entity = None;
            topic = None;
            Some(title)
        } else if entity.is_none() && topic.is_none() {
            if let Some(term) = initial {
                (term.chars().count() >= 2 && term.chars().any(char::is_alphabetic)).then_some(term)
            } else {
                subject(words, tabs, official)
            }
        } else {
            None
        };
        Self {
            tabs,
            search,
            login,
            official,
            plan: has(text, PLAN),
            help: has(text, HELP),
            entity,
            topic,
            literal,
        }
    }

    fn subject_match(&self, name: &str) -> bool {
        if let Some(index) = self.entity {
            return has(name, ENTITIES[index]);
        }
        if let Some(literal) = &self.literal {
            return contains_term(name, literal);
        }
        self.topic.is_some_and(|i| has(name, TOPICS[i]))
    }

    // Windows' Chinese OCR model can confuse lower-case l with an upper-case
    // I. Only a visible "official site" marker AND a known, multi-word brand
    // can use this comparison. Never apply it to login tabs, arbitrary user
    // text, a URL or any native control. No hint verifies a site's identity.
    fn visual_brand(&self, name: &str) -> bool {
        let Some(index) = self.entity else {
            return false;
        };
        let folded = name.replace('i', "l");
        ENTITIES[index].iter().any(|alias| {
            alias.is_ascii()
                && alias.contains(' ')
                && contains_term(&folded, &alias.replace('i', "l"))
        })
    }

    pub(super) fn reject(&self, name: &str) -> bool {
        (self.tabs || self.search || self.plan)
            && (has(name, DECOYS) || (!self.help && has(name, HELP)))
    }

    pub(super) fn reject_line(&self, text: &str) -> bool {
        if !self.official && !self.plan {
            return false;
        }
        let line = normalize(text);
        has(&line, DECOYS) || (!self.tabs && !self.help && has(&line, HELP))
    }

    pub(super) fn route(&self, role: &str, name: &str) -> Option<&'static str> {
        let visual = role == "visual_text";
        if self.tabs && (role == "tab_item" || visual) {
            let named = self.entity.is_some() || self.literal.is_some() || self.topic.is_some();
            if self.login {
                if has(name, LOGIN) && (!named || self.subject_match(name)) {
                    return Some("tab_login");
                }
                return None;
            }
            if self.subject_match(name)
                && self.topic.is_none_or(|t| has(name, TOPICS[t]))
                && !has(name, LOGIN)
            {
                return Some("tab_target");
            }
        }
        if self.search {
            if role == "search_box" {
                return Some("search_control");
            }
            if role == "button"
                && matches!(
                    name,
                    "搜索"
                        | "搜尋"
                        | "搜索search"
                        | "search搜索"
                        | "search"
                        | "bing search"
                        | "google search"
                        | "必应搜索"
                        | "submit search"
                        | "搜索按钮"
                        | "执行搜索"
                        | "站内搜索"
                        | "查找"
                        | "find"
                )
            {
                return Some("search_submit");
            }
            if visual
                && matches!(
                    name,
                    "搜索" | "搜尋" | "search" | "站内搜索" | "搜索search" | "查找" | "搜索框"
                )
            {
                return Some("search_control");
            }
        }
        if (role == "link" || visual) && self.official {
            let subject = self.subject_match(name);
            if has(name, OFFICIAL) && (subject || (visual && self.visual_brand(name))) {
                return Some("official_result");
            }
            if subject && role == "link" && !has(name, LOGIN) {
                return Some("result_link");
            }
        }
        None
    }

    pub(super) fn skip_fallback(&self, role: &str, name: &str) -> bool {
        self.tabs && (role == "tab_item" || has(name, LOGIN) || self.subject_match(name))
            || role == "search_box"
    }
}

pub(super) fn known(tag: &str) -> bool {
    ROUTES.contains(&tag) || tag == "query_term" || super::GROUPS.iter().any(|(key, _)| *key == tag)
}

pub(super) fn confidence(row: &platform::Hint, ambiguous: bool) -> &'static str {
    if !ambiguous
        && row.role != "tab_item_partial"
        && matches!(
            (super::public_role(row.role), row.name.as_str()),
            ("tab_item", "tab_target" | "tab_login")
                | ("search_box", "search_control")
                | ("button", "search_submit")
        )
    {
        "strong"
    } else {
        "possible"
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_desktop_hints;
    use serde_json::json;

    #[test]
    fn fast_locator_spoken_login_reference_preserves_named_tabs_and_ties() {
        let labels = [
            json!({"role":"button","name":"登录 - 阿里云","x":180,"y":480}),
            json!({"role":"tab_item","name":"登录 - 阿里云","x":140,"y":42}),
            json!({"role":"tab_item","name":"Sign in - Tencent Cloud","x":480,"y":42}),
        ];
        for words in [
            "打开之前登录那个页",
            "帮我打开之前登录的那个页面",
            "切回刚才登录过的那一页",
            "打开之前那个登录页",
        ] {
            let one = test_desktop_hints(words, &labels[..2]);
            assert_eq!(one.len(), 1, "{words}");
            assert_eq!(one[0]["role"], "tab_item");
            assert_eq!(one[0]["match"], "tab_login");
            assert_eq!(one[0]["ambiguous"], false);
            let tied = test_desktop_hints(words, &labels);
            assert_eq!(tied.len(), 2, "{words}");
            assert!(tied
                .iter()
                .all(|h| h["role"] == "tab_item" && h["ambiguous"] == true));
        }
        let named = test_desktop_hints("打开之前阿里云登录那个页", &labels);
        assert_eq!(named.len(), 1);
        assert_eq!(named[0]["x"], 140);
        for words in [
            "打开之前 GitHub 登录那个页",
            "打开之前北极星登录那个页",
            "打开之前“登录那个页”的标签页",
            "不要打开之前登录那个页",
        ] {
            assert!(test_desktop_hints(words, &labels).is_empty(), "{words}");
        }
        let custom = test_desktop_hints(
            "打开之前北极星登录那个页",
            &[
                json!({"role":"tab_item","name":"北极星 - 登录","x":120,"y":44}),
                labels[1].clone(),
            ],
        );
        assert_eq!(custom.len(), 1);
        assert_eq!(custom[0]["x"], 120);
    }

    #[test]
    fn fast_locator_existing_results_keep_only_an_explicit_official_destination() {
        let links = [
            json!({"role":"link","name":"阿里云百炼官网","x":170,"y":370}),
            json!({"role":"link","name":"百炼官网 - 推广","x":180,"y":210}),
            json!({"role":"link","name":"腾讯云官网","x":140,"y":460}),
        ];
        let named = "已有搜索结果，打开百炼官网并站内搜索 Token Plan";
        let result = test_desktop_hints(named, &links);
        assert_eq!(result.len(), 1);
        assert_eq!(result[0]["match"], "official_result");
        assert_eq!(result[0]["x"], 170);
        assert!(test_desktop_hints("已有搜索结果但没看见官网", &links).is_empty());
    }
}
