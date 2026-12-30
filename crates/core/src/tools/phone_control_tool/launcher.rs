//! The native host and the short local step driver must agree on the
//! *caller's* exact launcher name. A model-supplied query cannot grant it.
use std::sync::LazyLock;
use unicode_normalization::UnicodeNormalization;

pub fn launcher_key(name: &str) -> String {
    name.nfkc()
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

pub(super) struct Request {
    pub name: String,
    pub open: bool,
    pub has_tail: bool,
}

pub fn requested_app(words: &str) -> Option<String> {
    request(words)
        .filter(|r| r.open)
        .map(|r| launcher_key(&r.name))
}

pub(super) fn request(words: &str) -> Option<Request> {
    let words = crate::control_history::task::request_body(words).trim();
    if words.is_empty()
        || words.len() > 2048
        || crate::nexa_mode::restrict_gestures(words)
        || crate::nexa_mode::hybrid::forbids_screen(words)
        || words.contains(['\n', '\r', '`'])
    {
        return None;
    }
    let lower = words.to_lowercase();
    if [
        "别打开",
        "不要",
        "别点",
        "先别",
        "不用",
        "禁止",
        "如果",
        "除非",
        "等我",
        "请勿",
        "don't ",
        "do not ",
        "if ",
        "unless ",
        "never ",
        "without ",
    ]
    .iter()
    .any(|term| lower.contains(term))
    {
        return None;
    }
    static COMMAND: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"(?ix)^\s*
            (?:(?:请|請|麻烦|麻煩|帮我|幫我|你|先|please\s+)\s*){0,5}
            (?:
                (?P<open>
                    (?:打开|打開|启动|啟動|进入|進入)(?:一下)?\s*(?:(?:应用|應用|app|软件|軟體)[:：]\s*)?
                    |(?:open|launch|start|ouvrir|ouvre|abrir|abre|abra|öffne|открой)\s+
                )
                |(?P<find>
                    (?:查找|搜索|搜一下|找一下|查一下)\s*(?:已安装的?|已安裝的?)?(?:应用|應用|app|软件|軟體)\s*[:：]?\s*
                    |(?:find|search\s+for)\s+(?:the\s+)?app\s+
                )
            )").unwrap()
    });
    static THEN: LazyLock<regex::Regex> = LazyLock::new(|| {
        // Verbs can be part of a launcher label (微信输入法, 百度搜索).
        // Bare “and” and “Next” are also common in English application names.
        regex::Regex::new(r"(?ix)[，,。！!；;]|\s+(?:and\s+then|then)\s+
            |然后|然後|接着|接著|随后|接下来|再(?:点击|查看|搜索|输入)|并(?:点击|查看|搜索|输入|打开)").unwrap()
    });
    let (target, open) = if let Some(found) = COMMAND.captures(words) {
        (&words[found.get(0)?.end()..], found.name("open").is_some())
    } else {
        (
            words
                .strip_suffix("を開いて")
                .or_else(|| words.strip_suffix(" 열어줘"))?,
            true,
        )
    };
    let target = target
        .trim_end_matches(['。', '！', '!', '.', '?', '？', '；', ';'])
        .trim();
    let quoted = [('「', '」'), ('“', '”'), ('"', '"'), ('\'', '\'')]
        .into_iter()
        .find_map(|(left, right)| target.strip_prefix(left).map(|body| (body, right)));
    let (name, has_tail) = if let Some((body, quote)) = quoted {
        let (name, tail) = body.split_once(quote)?;
        if !tail.trim().is_empty()
            && !THEN
                .find(tail)
                .is_some_and(|m| tail[..m.start()].trim().is_empty())
        {
            return None;
        }
        (name.trim(), !tail.trim().is_empty())
    } else {
        THEN.find(target)
            .map_or((target, false), |m| (target[..m.start()].trim(), true))
    };
    if name.is_empty()
        || name.chars().count() > 80
        || name.chars().any(char::is_control)
        || name.contains(['/', '\\', ':', '：', '?', '？', '「', '」', '“', '”', '"'])
    {
        return None;
    }
    Some(Request {
        name: name.into(),
        open,
        has_tail,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn phone_launcher_name_comes_from_the_first_explicit_clause_only() {
        for (words, name) in [
            ("请你帮我打开一下微信，然后搜索小明", "微信"),
            ("帮我打开时钟，然后点击闹钟", "时钟"),
            ("打开时钟点击助手", "时钟点击助手"),
            ("打开微信输入法", "微信输入法"),
            ("打开百度输入法", "百度输入法"),
            ("打开百度搜索", "百度搜索"),
            ("打开下厨房", "下厨房"),
            ("打开图片查看器", "图片查看器"),
            ("請先打開「時鐘」然後點擊鬧鐘", "時鐘"),
            (
                "Please open Google  Maps and then find the route",
                "google maps",
            ),
            ("Open Clock Next Generation", "clock next generation"),
            ("Open Books and Read Stories", "books and read stories"),
            ("Open \"Now, Then\" then tap Start", "now, then"),
            ("Open com.android.settings.", "com.android.settings"),
            ("打开 Ｃｌｏｃｋ", "clock"),
            ("打开应用：支付宝", "支付宝"),
            ("启动应用商店", "应用商店"),
        ] {
            assert_eq!(requested_app(words).as_deref(), Some(name), "{words}");
        }
        for words in [
            "如果可以打开微信",
            "不要打开微信",
            "怎么打开微信",
            "打开微信，等我确认",
            "搜索应用 微信",
            "打开 https://example.org",
            "open Clock only if installed",
            "你好\n\nComputer Use preferences from the user\n打开微信",
        ] {
            assert!(requested_app(words).is_none(), "{words}");
        }
        assert!(!request("查找已安装的应用 微信").unwrap().open);
    }
}
