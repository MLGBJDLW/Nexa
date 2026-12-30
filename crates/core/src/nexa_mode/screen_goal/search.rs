//! Narrow text input for a user-requested search followed by navigation.
//! Operands can only be slices of the current user's request. OCR, window
//! titles and the model's own suggestions never supply text to type.
use regex::Regex;
use std::sync::LazyLock;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct BrowserSearchTerms<'a> {
    /// The destination may guide matching visible links even when the user
    /// has already searched and has not requested another submission.
    pub(crate) destination: Option<&'a str>,
    pub(crate) initial: Option<&'a str>,
    pub(crate) on_site: Option<&'a str>,
    pub(crate) prefilled: bool,
}

fn operand(text: &str) -> Option<&str> {
    let text = text.trim_matches([
        ' ', '\t', '：', ':', '。', '.', '？', '?', '!', '！', '，', ',', '、',
    ]);
    let text = [
        ("「", "」"),
        ("『", "』"),
        ("“", "”"),
        ("\"", "\""),
        ("'", "'"),
    ]
    .into_iter()
    .find_map(|(a, b)| text.strip_prefix(a)?.strip_suffix(b))
    .unwrap_or(text)
    .trim();
    let lower = text.to_ascii_lowercase();
    if text.is_empty()
        || text.chars().count() > 80
        || text.chars().any(char::is_control)
        || text.contains([
            '\n', '\r', '\u{60}', '“', '”', '「', '」', '"', '；', ';', '，', ',', '@', '\\', '/',
            ':', '：',
        ])
        || matches!(
            lower.as_str(),
            "你" | "我"
                | "它"
                | "这个"
                | "那个"
                | "刚才"
                | "之前"
                | "当前"
                | "这里"
                | "官网"
                | "一下"
                | "结果"
                | "查询"
                | "内容"
                | "关键词"
                | "搜索框"
                | "网站"
                | "百度一下"
                | "another"
                | "it"
                | "this"
                | "that"
                | "the"
                | "the result"
                | "the page"
        )
        || [
            "然后",
            "帮我",
            "打开",
            "搜索框",
            "搜索栏",
            "已经",
            "看到",
            "出来",
            "找到",
            "给我",
            "登录",
            "密码",
            "验证码",
            "并且",
            "接着",
            "这个",
            "那个",
            "和我",
            "接下来",
            "浏览器",
            "当前页",
            "再去",
            "不要",
            "account number",
            "password",
            " and ",
            " then ",
            " the official",
            "search box",
            "look up ",
        ]
        .iter()
        .any(|p| lower.contains(p))
        || crate::live_analysis::control_session::sensitive_words(text)
    {
        return None;
    }
    Some(text)
}

/// Scope a sequence such as "the box already contains X, open its official
/// site and search for Y". Keep a stage even when it lacks a safe operand.
/// Missing input authority cannot fall through to a more permissive parser.
pub(crate) fn browser_search_terms(words: &str) -> Option<BrowserSearchTerms<'_>> {
    let request = crate::control_history::task::request_body(words).trim();
    if request.is_empty() || request.len() > 4096 || request.contains(['\n', '\r', '\u{60}']) {
        return None;
    }
    static SITE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"(?i)官方网站|官方网页|官方站点|官网|\bofficial\s+(?:web\s*)?(?:site|page|portal)\b",
        )
        .unwrap()
    });
    static TYPED: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
        r"(?i)(?:已(?:经)?|刚(?:刚|才)?|早就|之前)(?:在[^，,。；;\n]{0,22})?(?:输入|打上|打了|打好|填入|填了|写了|搜了|输入了)(?:了|过|好|的是|了的)?\s*",
        r"|(?:搜索框|搜索栏|检索框)(?:里|中|内|上)?(?:已(?:经)?)?(?:有(?:了)?|是|输入了?|打了|写着|填了)\s*",
        r"|(?:已经|刚才)?(?:输入了|打好了|打了|填好了)\s*",
        r"|\b(?:(?:already\s+)?(?:typed|entered|searched\s+for)|(?:search\s+)?(?:bar|box|field)\s+(?:(?:already\s+)?(?:contains|has|shows)|reads))\s+"
    )).unwrap()
    });
    static OPEN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)打开|点开|进入|前往|访问|去到|找到|转到|帮我找|搜索(?:一下)?|搜一下|\b(?:open|visit|find|go\s+to|search\s+for)\s+(?:the\s+)?").unwrap()
    });
    static STOP: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)[，,。；;！？!?\r\n]|然后|接着|接下来|随后|再(?:打|进|看|搜|查)|并(?:且)?(?:打|进|看|搜|查)|\s+(?:and|then|in\s+the\s+search|into\s+the\s+search)\s+").unwrap()
    });
    let site = SITE.find(request);
    let before = site.map_or(request, |m| &request[..m.start()]);
    let results = before.rmatch_indices(['搜', '检']).find_map(|(i, _)| {
        if before[..i]
            .trim_end()
            .ends_with(['“', '「', '『', '"', '\'', '‘'])
        {
            return None;
        }
        super::scope::after_result_label(&before[i..])
    });
    let typed = TYPED.find(before);
    let context = request.to_lowercase();
    let search_context = [
        "搜索",
        "检索",
        "搜一下",
        "必应",
        "百度",
        "bing",
        "search",
        "query",
        "lookup",
    ]
    .iter()
    .any(|s| context.contains(s));
    if site.is_none() && !(typed.is_some() && search_context) {
        return None;
    }
    if site.is_some() && !search_context && typed.is_none() {
        return None;
    }
    let declared = typed.and_then(|v| {
        // Mentioning a search later cannot turn the contents of another
        // application (notes, a chat or an editor) into an internet query.
        let clause = before[..v.end()]
            .rsplit(['，', ',', '。', ';', '；', '!', '！', '?', '？'])
            .next()?
            .to_lowercase();
        if ![
            "搜索框",
            "搜索栏",
            "检索框",
            "搜索引擎",
            "搜索页",
            "必应",
            "百度",
            "谷歌",
            "bing",
            "google",
            "search box",
            "search bar",
            "search field",
            "searched for",
        ]
        .iter()
        .any(|term| clause.contains(term))
            || [
                "记事本",
                "聊天",
                "文本框",
                "文档",
                "便签",
                "密码",
                "notepad",
                "chat ",
                "message ",
                "notes ",
            ]
            .iter()
            .any(|term| clause.contains(term))
        {
            return None;
        }
        let tail = &before[v.end()..];
        let value = STOP.find(tail).map_or(tail, |stop| &tail[..stop.start()]);
        operand(value)
    });
    let named = site.and_then(|_| {
        let anchor = OPEN.find_iter(before).last()?;
        if super::scope::after_result_label(&before[anchor.start()..]).is_some() {
            return None;
        }
        let item = before[anchor.end()..]
            .trim()
            .trim_end_matches('的')
            .trim_end_matches("'s")
            .trim_end_matches("’s");
        let item = item.strip_prefix("一下").unwrap_or(item).trim();
        operand(item)
    });
    let explicitly_searched = if typed.is_none() && site.is_some() {
        super::scope::literal_search(before)
            .filter(|s| !s.contains("打开") && !s.contains("进入"))
            .and_then(operand)
    } else {
        None
    };
    let destination = match (typed, declared.or(explicitly_searched), named) {
        (Some(_), Some(old), Some(target)) if !old.eq_ignore_ascii_case(target) => None,
        (None, Some(first), Some(target)) if !first.eq_ignore_ascii_case(target) => None,
        (_, Some(first), _) => Some(first),
        (Some(_), None, _) => None,
        (None, None, named) => named,
    };
    // The presence of a results page is not a fresh instruction to type.
    // Only an explicit new search after that reference can carry text.
    let initial = match results {
        None => destination,
        Some(tail) => destination.filter(|term| {
            explicitly_searched == Some(*term) && super::scope::literal_search(tail) == Some(*term)
        }),
    };
    let on_site = site.and_then(|hit| {
        let tail = &request[hit.end()..];
        let raw = super::scope::literal_search(tail)?;
        operand(raw)
    });
    let prefilled = declared.is_some()
        && declared == initial
        && typed.is_some()
        && ![
            "别",
            "不要",
            "不许",
            "先不",
            "不用",
            "等我",
            "别动",
            "等一下",
            "先停",
            "未输入",
            "没输入",
            "已经搜",
            "搜了",
            "搜过",
            "回车",
            "按过",
            "输入错",
            "验证码",
            "搜索历史",
            "别提交",
            "不要操作",
            "不要点击",
            "搜索结果里",
            "已提交",
            "已发送",
            "already searched",
            "searched for",
            "already submitted",
            "wait for",
            "don't",
            "do not",
            "without ",
            "not yet",
            "if ",
        ]
        .iter()
        .any(|phrase| context.contains(phrase))
        && (site.is_some()
            && [
                "打开", "点开", "进去", "进入", "前往", "访问", "找到", "open ", "visit ", "go to ",
            ]
            .iter()
            .any(|term| context.contains(term))
            || [
                "继续搜",
                "点击搜索",
                "点搜索",
                "执行搜索",
                "开始搜索",
                "搜一下",
                "查一下",
                "search it",
                "run the search",
            ]
            .iter()
            .any(|phrase| context.contains(phrase)));
    Some(BrowserSearchTerms {
        destination,
        initial,
        on_site,
        prefilled,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn screen_goal_results_are_not_search_operands_or_authority_to_resubmit() {
        for words in [
            "已有搜索结果但没看见官网",
            "我已经有搜索结果，但没看见官网",
            "搜索结果里没有官网",
            "已有检索结果但没看见官网",
        ] {
            let terms = browser_search_terms(words).unwrap();
            assert_eq!(terms.initial, None, "{words}");
            assert_eq!(terms.destination, None, "{words}");
            assert!(!terms.prefilled);
        }
        for words in [
            "已有搜索结果，打开百炼官网并站内搜索 Token Plan",
            "搜索框里是百炼，已有搜索结果，打开官网并站内搜索 Token Plan",
        ] {
            let terms = browser_search_terms(words).unwrap();
            assert_eq!(terms.destination, Some("百炼"), "{words}");
            assert_eq!(terms.initial, None, "{words}");
            assert_eq!(terms.on_site, Some("Token Plan"));
            assert!(!terms.prefilled);
        }
        let explicit = browser_search_terms("已有搜索结果，重新搜索百炼，然后打开官网").unwrap();
        assert_eq!(explicit.initial, Some("百炼"));
        let quoted = browser_search_terms("搜索“搜索结果”，然后打开官网").unwrap();
        assert_eq!(quoted.initial, Some("搜索结果"));
        let conflict = browser_search_terms("搜索框里是旧词，已有搜索结果，打开百炼官网").unwrap();
        assert_eq!((conflict.initial, conflict.destination), (None, None));
    }
    #[test]
    fn screen_goal_search_stages_bind_user_operands_only() {
        for (request, initial, on_site) in [
            ("我在 Bing 搜索框已经输入了百炼，帮我打开官网，然后站内搜索 Token Plan",Some("百炼"),Some("Token Plan")),
            ("在当前页搜索百炼，然后打开官网并搜索 Token Plan",Some("百炼"),Some("Token Plan")),
            ("搜索框里是《文档》，打开官网再搜索部署指南", Some("《文档》"),Some("部署指南")),
            ("我刚才打了百炼，打开它的官网并搜索",None,None),
            ("我在记事本已经输入了内部项目代号，帮我打开百炼官网并搜索文档",None,Some("文档")),
            ("搜索框已经输入了旧词，打开北极星官网",None,None),
            ("输入了短信内容，打开官网并搜索公告",None,Some("公告")),
            ("Bing 搜索框已经输入了北极星，打开北极星官网",Some("北极星"),None),
            ("请打开百炼官网并搜索 Token Plan",Some("百炼"),Some("Token Plan")),
            ("在搜索框里我已经输入了北极星，打开官网",Some("北极星"),None),
            ("The search box already contains Aurora, open the official site and search for account limits",Some("Aurora"),Some("account limits")),
            ("在这个页打开官网并搜索",None,None),
            ("打开官网并搜索 Token Plan",None,Some("Token Plan")),
            ("我已经输入了https://example.org，打开官网并搜索登录密码",None,None),
        ] {
            let result=browser_search_terms(request).unwrap_or_else(||panic!("{request}"));
            assert_eq!((result.initial,result.on_site),(initial,on_site),"{request}");
        }
        assert!(browser_search_terms("帮我查一下这张表").is_none());
        assert!(browser_search_terms("在当前页搜索发票").is_none());
    }
}
