//! Plain text for the small, click-through reply. Keep this projection
//! separate from the conversation, approval UI and actual tool protocol.
use regex::Regex;
use std::sync::LazyLock;

pub(super) const MAX_SOURCE_CHARS: usize = 8192;

static TAG: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)<\s*(/?)\s*(proposed_plan|think(?:ing)?|analysis|reasoning|tool(?:[_-]?(?:use|calls?|result|response))?|function[_-]?call|invoke)\b[^>]*>?")
        .expect("internal reply tags")
});
static TOOL_LINE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?i)(?:^|[\s。！？])(?:",
        r"\[?tool[ _-]?(?:use|calls?|result|response|output)\]?(?:\s*[:：]|\s*$|\s+computer_use\b)",
        r"|(?:assistant\s+)?to=(?:functions|computer_use)\b|(?:computer_use|nexa_desktop)\s*\(",
        r"|(?:native input receipt|tool arguments|工具调用|工具结果)\s*[:：{])"
    ))
    .expect("tool output labels")
});
static TOOL_JSON: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)\{\s*"(?:action|tool_calls?|tool_use|arguments|pointerDispatch|function_call|tool_result|type|call_id|tool_call_id|function|name)"\s*:"#)
        .expect("structured tool payload")
});
static PROGRESS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:正在(?:核查|检查|验证|确认)(?:执行|操作)?结果|正在(?:调用|使用)工具|(?:checking|verifying)\s+(?:the\s+)?results?)[\s…。.!！]*$")
        .expect("standalone progress captions")
});
static FENCE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?s)\x60{3}.*?(?:\x60{3}|$)|~~~.*?(?:~~~|$)").expect("code fence")
});
static IMPORTANT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)无法|不能|失败|未能|未确认|未发送|未提交|没有权限|需要登录|请确认|\b(?:can['’]t|couldn['’]t|cannot|failed|unable|unconfirmed|denied|not sent|sign in)\b")
        .expect("reply blocker")
});

/// Skip nested blocks, including a provider stream cut off inside a tag.
/// A closing tag can reveal only text after its matching opening tag.
fn outside_tags(source: &str) -> String {
    let mut out = String::new();
    let mut hidden: Vec<&str> = vec![];
    let mut cursor = 0;
    for capture in TAG.captures_iter(source) {
        let marker = capture.get(0).unwrap();
        let name = capture.get(2).unwrap().as_str();
        if hidden.is_empty() {
            out.push_str(&source[cursor..marker.start()]);
            out.push(' ');
        }
        if &capture[1] == "/" {
            if hidden
                .last()
                .is_some_and(|tag| tag.eq_ignore_ascii_case(name))
            {
                hidden.pop();
            }
        } else if !marker.as_str().ends_with("/>") {
            hidden.push(name);
        }
        cursor = marker.end();
    }
    if hidden.is_empty() {
        out.push_str(&source[cursor..]);
    }
    // Withhold a split protocol prefix rather than displaying "<propo".
    if let Some((prior, tail)) = out.rsplit_once('<') {
        let tail = tail.trim_start_matches('/').to_ascii_lowercase();
        if [
            "proposed_plan",
            "tool_call",
            "tool_use",
            "tool_result",
            "tool_response",
            "function_call",
            "invoke",
            "thinking",
            "reasoning",
            "analysis",
        ]
        .iter()
        .any(|name| name.starts_with(&tail))
        {
            out.truncate(prior.len());
        }
    }
    out
}

pub(super) fn visible_text(raw: &str) -> (String, bool) {
    let source = outside_tags(raw.split("%%%").next().unwrap_or_default().trim());
    let raw = source.trim();
    if raw.starts_with("[WAIT]") || "[WAIT]".starts_with(raw) || "[REPLY]".starts_with(raw) {
        return (String::new(), false);
    }
    let marked = raw.starts_with("[REPLY]");
    let raw = raw.strip_prefix("[REPLY]").unwrap_or(raw).trim();
    // A JSON argument may span many lines. Never reveal its continuation
    // while it is incomplete, or lose a useful sentence after a complete one.
    let mut clean = String::new();
    let mut rest = raw;
    while let Some(start) = TOOL_JSON.find(rest) {
        clean.push_str(&rest[..start.start()]);
        let mut object = serde_json::Deserializer::from_str(&rest[start.start()..])
            .into_iter::<serde::de::IgnoredAny>();
        if !matches!(object.next(), Some(Ok(_))) {
            rest = "";
            break;
        }
        clean.push('\n');
        rest = &rest[start.start() + object.byte_offset()..];
    }
    clean.push_str(rest);
    let text = clean
        .lines()
        .filter_map(|line| {
            let line = line.trim();
            let plain = line.trim_start_matches([' ', '\t', '*', '#', '-', '\x60']);
            if TOOL_LINE
                .find(plain)
                .is_some_and(|marker| marker.start() == 0)
                || PROGRESS.is_match(plain)
                || ((3..=14).contains(&plain.len())
                    && [
                        "tool use:",
                        "tool call:",
                        "tool result:",
                        "assistant to=",
                        "computer_use(",
                    ]
                    .iter()
                    .any(|prefix| prefix.starts_with(&plain.to_ascii_lowercase())))
            {
                return None;
            }
            let line = TOOL_LINE
                .find(line)
                .map_or(line, |label| {
                    // Preserve the punctuation that separated the visible answer.
                    let end = label.start();
                    let first = label.as_str().chars().next().unwrap();
                    &line[..end
                        + if matches!(first, '。' | '！' | '？') {
                            first.len_utf8()
                        } else {
                            0
                        }]
                })
                .trim();
            (!line.is_empty()).then_some(line)
        })
        .collect::<Vec<_>>()
        .join("\n");
    (text, marked)
}

/// Project a complete or streaming answer to a non-scrollable bubble. Never
/// throw away a late failure or clarification just to keep the introduction.
pub fn pointer_caption(raw: &str) -> String {
    let source = raw.chars().take(MAX_SOURCE_CHARS).collect::<String>();
    let (clean, _) = visible_text(&source);
    compact(&clean)
}

pub(super) fn compact(clean: &str) -> String {
    let text = FENCE.replace_all(clean, " ");
    let text: String = text
        .chars()
        .filter(|ch| {
            !matches!(ch, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\x60')
                && (!ch.is_control() || ch.is_whitespace())
        })
        .collect();
    let text = text.replace("**", "").replace("__", "");
    let text = text
        .lines()
        .map(|line| line.trim_start_matches('#'))
        .flat_map(str::split_whitespace)
        .collect::<Vec<_>>()
        .join(" ");
    if text.is_empty() || text.starts_with(['{', '[']) {
        return String::new();
    }
    let cjk = text.chars().any(|ch| {
        matches!(ch as u32,
            0x3040..=0x30ff | 0x3400..=0x9fff | 0xac00..=0xd7af | 0x20000..=0x323af
        )
    });
    let limit = if cjk { 80 } else { 160 };
    let mut start = 0;
    let mut sentences = Vec::new();
    for (at, ch) in text.char_indices() {
        let end = at + ch.len_utf8();
        if matches!(ch, '。' | '！' | '？')
            || (matches!(ch, '.' | '!' | '?') && text[end..].starts_with(char::is_whitespace))
            || end == text.len()
        {
            let sentence = text[start..end].trim();
            if !sentence.is_empty() {
                sentences.push(sentence);
            }
            start = end;
        }
    }
    if sentences.len() <= 2 && text.chars().count() <= limit {
        return text;
    }
    let first = sentences[0];
    let important = sentences
        .iter()
        .copied()
        .find(|s| IMPORTANT.is_match(s))
        .or_else(|| sentences.iter().copied().find(|s| s.ends_with(['?', '？'])));
    let next = important
        .filter(|s| *s != first)
        .or_else(|| sentences.get(1).copied());
    if let Some(next) = next {
        let space = if first.ends_with(['。', '！', '？']) {
            ""
        } else {
            " "
        };
        let pair = format!("{first}{space}{next}");
        if pair.chars().count() <= limit {
            return pair;
        }
    }
    let chosen = important.unwrap_or(first);
    if chosen.chars().count() <= limit {
        return chosen.to_owned();
    }
    let prefix = chosen.chars().take(limit - 1).collect::<String>();
    let prefix = prefix
        .rsplit_once(' ')
        .filter(|(_, word)| !cjk && word.chars().count() <= 12)
        .map_or(prefix.as_str(), |(phrase, _)| phrase);
    format!("{}…", prefix.trim_end())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caption_hides_plans_tools_and_partial_protocol_fragments() {
        for raw in [
            "<proposed_plan>\n# 操作方案\n1. 找到窗口。\n</proposed_plan>",
            "[REPLY] <proposed_plan>执行前的计划",
            "<propo",
            "<tool_ca",
            "<thinking>private",
            "Tool use: computer_use",
            "Tool call",
            "assistant to=functions.computer_use",
            "Native input receipt: accepted",
            "正在核查结果…",
            "[WAIT] Checking.",
            "%%% details",
            "~~~json\n{\"action\":\"click\"}\n~~~",
            "{\"tool_use\": {\n\"arguments\": {\"x\": 0.3}}}",
        ] {
            assert_eq!(pointer_caption(raw), "", "{raw}");
        }
        for (input, expected) in [
            (
                "<tool_call><tool_use>hidden</tool_use></tool_call>需要先登录。",
                "需要先登录。",
            ),
            (
                "[REPLY] 已填写。<proposed_plan>长计划</proposed_plan>未发送。",
                "已填写。 未发送。",
            ),
            (
                "右上角。\n**Tool use:** computer_use\n需要先解锁。",
                "右上角。 需要先解锁。",
            ),
            (
                "Tool use: {\"action\":\"click\",\"arg\":{\"name\":\"secret\"}}\nNo permission.",
                "No permission.",
            ),
            ("Plain answer. <tool_result>debug", "Plain answer."),
            ("<think>hidden</think>[REPLY] 无法完成。", "无法完成。"),
            ("-5 °C", "-5 °C"),
            (
                "Tool use is a model capability.",
                "Tool use is a model capability.",
            ),
        ] {
            let caption = pointer_caption(input);
            assert_eq!(caption, expected, "{input}");
            assert_eq!(pointer_caption(&caption), caption);
        }
    }

    #[test]
    fn caption_keeps_errors_and_questions_when_condensing_whole_sentences() {
        assert_eq!(
            pointer_caption("版本 3.14。细节略。尚未发送。"),
            "版本 3.14。尚未发送。"
        );
        assert_eq!(
            pointer_caption("已打开。是否继续？但提交失败。"),
            "已打开。但提交失败。"
        );
        assert_eq!(
            pointer_caption("Price is $3.14. More detail. Which account?"),
            "Price is $3.14. Which account?"
        );
        assert_eq!(
            pointer_caption(&format!("{}。无法登录。", "介绍".repeat(120))),
            "无法登录。"
        );
        assert_eq!(pointer_caption(&"示".repeat(180)).chars().count(), 80);
        assert_eq!(pointer_caption(&"x".repeat(310)).chars().count(), 160);
    }
}
