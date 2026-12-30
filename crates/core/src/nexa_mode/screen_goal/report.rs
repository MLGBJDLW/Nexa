//! Distinguish intermediate narration from a reported page finding.
//! The checks here are local to the Fast desktop controller. They cannot
//! establish the correctness of a model's interpretation of the pixels.

/// Check the *shape* of the model's report, not the factual accuracy of
/// OCR. Product versions, dates and a numbered navigation step are not
/// readings. Keep only a labelled quantity, a unit or a standalone number.
pub(super) fn reading(text: &str, remaining: bool, credit_units: bool) -> Option<String> {
    static VALUE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        let quantity = r"(?:[¥￥$€£]\s*)?[+-]?[0-9]+(?:[,，][0-9]{3})*(?:\.[0-9]+)?";
        let unit = r"(?:[万亿千百kmb]?\s*(?:个\s*)?(?:tokens?|credits?|requests?|units?|calls?|usd|cny|rmb|gb|mb|tb|元|美元|次|点|个|条|分钟|小时|字节|积分|%|％)|万|亿)";
        let cue = r"(?:余额|余量|还剩下?|剩余|剩下|还能用|可用|额度|配额|用量|金额|balance|remaining|quota|credits?|available|usage)";
        regex::Regex::new(&format!(
            r"(?i)(?:{cue}(?:\s*(?:是|为|还有|约|有|is|of|[:：=*]))*\s*(?P<labelled>{quantity}(?:\s*{unit})?)|(?:^|[^a-z0-9.])(?P<unit>{quantity}\s*(?:{unit}|left|remaining))|^(?P<bare>{quantity})[。.!！]?$|(?P<money>[¥￥$€£]\s*{quantity})|(?P<unlimited>不限量|无限制|已耗尽|没有剩余|unlimited|exhausted))"
        )).unwrap()
    });
    // The nearest clause may count gestures or retries. A host must
    // never turn "I tried twice" into a provisional balance of two.
    static NOT_READING: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(concat!(
            r"(?ix)(?:尝试|重试|试了|刷新|点击|点开|滚动|翻页|跳转|切换|打开|查看了|检查了|查了|找了|等待|操作)(?:过|了|共|大约|约|第|\s)*$",
            r"|(?:^|\s)(?:tried|retried|refreshed|clicked|scrolled|opened|checked|waited|attempt(?:ed)?|retry|step)(?:\s+(?:the|for|number))*\s*\#?\s*$",
            r"|(?:没看到|没有看到|看不到|无法确认|无法核实|无法确定|未能确认|未核实|未确认|假设|举例|例如|如果|可能是|不是|并非|",
            r"\b(?:cannot|couldn't|not\s+sure|unable\s+to|unverified|for\s+example|suppose|assuming)\b)[^，,。；;\n]{0,30}$"
        )).unwrap()
    });
    let mut fallback = None;
    for found in VALUE.captures_iter(text) {
        let Some(amount) = ["labelled", "unit", "bare", "money", "unlimited"]
            .iter()
            .find_map(|key| found.name(key))
        else {
            continue;
        };
        let prefix = &text[..amount.start()];
        if remaining && amount.as_str().contains(['%', '％']) {
            continue;
        }
        let near = prefix
            .rsplit(['，', ',', '。', '\n', ';', '；'])
            .next()
            .unwrap_or_default()
            .to_lowercase();
        if credit_units {
            let lower = amount.as_str().to_ascii_lowercase();
            if lower.contains(['¥', '￥', '$', '€', '£', '元'])
                || ["cny", "rmb", "usd"]
                    .iter()
                    .any(|suffix| lower.ends_with(suffix))
                || ["现金余额", "现金账户", "现金帐户", "cash balance"]
                    .iter()
                    .any(|cue| near.contains(cue))
            {
                continue;
            }
        }
        if NOT_READING.is_match(&near)
            || (amount.as_str().ends_with(['个', '次', '条'])
                && [
                    "页",
                    "窗口",
                    "标签",
                    "按钮",
                    "入口",
                    "点击",
                    "尝试",
                    "重试",
                    "操作",
                    "刷新",
                    "搜索结果",
                ]
                .iter()
                .any(|tail| text[amount.end()..].trim_start().starts_with(tail)))
        {
            continue;
        }
        if [
            "余额",
            "余量",
            "还剩",
            "剩余",
            "剩下",
            "还能用",
            "可用",
            "balance",
            "remaining",
            "available",
        ]
        .iter()
        .any(|key| near.contains(key))
            || amount.as_str().ends_with("left")
        {
            return Some(amount.as_str().trim().to_owned());
        }
        if remaining
            && [
                "已用",
                "已使用",
                "使用量",
                "使用了",
                "已消耗",
                "总数",
                "总量",
                "总额",
                "总配额",
                "总额度",
                "价格",
                "单价",
                "定价",
                "用量",
                "used",
                "spent",
                "consumed",
                "total",
                "price",
                "cost",
            ]
            .iter()
            .any(|key| near.contains(key))
        {
            continue;
        }
        if fallback.is_none() {
            fallback = Some(amount.as_str().trim().to_owned());
        }
    }
    fallback
}

pub(super) fn progress_only(text: &str) -> bool {
    // Include spoken future-tense fillers. Keep real status values
    // ("订单状态为正在处理") distinct from the agent's own activity.
    static PENDING: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(concat!(
                r"(?ix)^(?:[好行][的啊]?\s*)?(?:(?:请)?(?:您|你)?稍(?:等|候)|稍后|等一下|马上|这就|接下来|正在处理$)",
                r"|^(?:现在|接着|接下来|然后|那)?(?:我(?:们)?(?:现在|会|将|先|去|来|就|马上|立刻|给|帮|为|在|这就|再|继续|正|准备|想)|让我|请让我|先|正在|还在|准备|正在为你)",
                r"(?:(?:现在|先|去|来|要|就|会|将|马上|立刻|继续|再|在|帮[你您]|为[你您]|给[你您]|[你您]|正|这就|尝试|\s))*",
                r"(?:查|看|搜|确认|核对|核实|找|读取|打开|进入|检查|浏览|点|切换|获取|处理|访问|定位|滚动|尝试)",
                r"|^(?:要不要|还需要|要我|需要我|是否需要|我可以|可以让我|能否让我).{0,30}(?:查|继续|找|看|打开|核对|点击)",
                r"|^(?:(?:please\s+)?(?:wait|hold\s+on|give\s+me\s+a\s+moment)|(?:let\s+me|i[’']m|i\s+am|i[’']ll|i\s+will|i\s+can|shall\s+i|should\s+i)\s+(?:just\s+|now\s+|currently\s+|first\s+)*(?:keep|continue|check|look|verify|verifying|find|search|inspect|open|click|read|try|navigate|go|going))"
            )).unwrap()
    });
    let progress_phrases = [
        "已打开",
        "打开了",
        "已进入",
        "已点击",
        "已跳转",
        "已到达页面",
        "已切换",
        "已定位到",
        "我来查",
        "我会查",
        "我来找",
        "我来看看",
        "我帮你查",
        "我将查看",
        "我会继续",
        "稍等",
        "开始查询",
        "正在查询",
        "正在查找",
        "继续吗",
        "要我继续",
        "是否继续",
        "let me check",
        "shall i continue",
        "would you like me to",
        "i can check",
        "正在加载",
        "下一步",
        "接下来",
        "正在查看",
        "将继续",
        "已找到页面",
        "还没找到",
        "尚未找到",
        "无法确认",
        "没看到",
        "i opened",
        "page is open",
        "navigated to",
        "clicked",
        "still loading",
        "next step",
        "i will ",
        "i'll ",
        "not yet",
        "could not find",
    ];
    // A progress preamble can precede a real finding. Check clauses
    // independently so "Opened the page. Status: shipped." can finish.
    !text
        .split(['。', '，', ',', ';', '；', '\n', '！', '!', '？', '?'])
        .flat_map(|clause| clause.split(". "))
        .map(|clause| clause.trim().trim_matches(['.', '…', '*', ' ']))
        .any(|clause| {
            !clause.is_empty()
                && !matches!(
                    clause,
                    "ok" | "okay"
                        | "sure"
                        | "done"
                        | "on it"
                        | "好的"
                        | "好"
                        | "可以"
                        | "收到"
                        | "已完成"
                        | "已查到"
                        | "没问题"
                )
                && !(clause.starts_with("已到") && clause.ends_with(['页', '面', '口']))
                && !PENDING.is_match(clause)
                && !progress_phrases
                    .iter()
                    .any(|phrase| clause.contains(phrase))
        })
}
