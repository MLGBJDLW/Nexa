//! Small, exact calculations requested on their own. Decline ambiguous
//! dictation, decorations, and unsupported forms instead of guessing a reply.
//! No eval, network, transcript cache, or access to the desktop.

use chrono::{Datelike, Local};

#[derive(Clone, Copy)]
struct Ratio(i128, i128);

impl Ratio {
    fn new(n: i128, d: i128) -> Option<Self> {
        if d == 0 {
            return None;
        }
        let (mut a, mut b) = (n.checked_abs()?, d.checked_abs()?);
        while b != 0 {
            (a, b) = (b, a % b);
        }
        Some(Self(n.checked_mul(d.signum())? / a, d.checked_abs()? / a))
    }

    fn combine(self, op: char, rhs: Self) -> Option<Self> {
        let (Self(a, b), Self(c, d)) = (self, rhs);
        match op {
            '*' => Self::new(a.checked_mul(c)?, b.checked_mul(d)?),
            '/' => Self::new(a.checked_mul(d)?, b.checked_mul(c)?),
            '+' => Self::new(
                a.checked_mul(d)?.checked_add(c.checked_mul(b)?)?,
                b.checked_mul(d)?,
            ),
            '-' => Self::new(
                a.checked_mul(d)?.checked_sub(c.checked_mul(b)?)?,
                b.checked_mul(d)?,
            ),
            _ => None,
        }
    }

    fn label(self) -> Option<String> {
        let Self(n, d) = self;
        let abs = n.checked_abs()?;
        let mut value = format!("{}{}", if n < 0 { "-" } else { "" }, abs / d);
        let mut rest = abs % d;
        if rest != 0 {
            value.push('.');
            for _ in 0..12 {
                rest = rest.checked_mul(10)?;
                value.push(char::from_digit((rest / d) as u32, 10)?);
                rest %= d;
                if rest == 0 {
                    break;
                }
            }
        }
        // An exact fraction is more useful than an arbitrary rounding.
        if rest != 0 {
            value = format!("{n}/{d}");
        }
        (value.len() <= 42).then_some(value)
    }
}

fn han_digit(c: char) -> Option<i128> {
    match c {
        '零' | '〇' => Some(0),
        '两' | '兩' => Some(2),
        _ => "一二三四五六七八九"
            .chars()
            .position(|d| d == c)
            .map(|n| n as i128 + 1),
    }
}

// Read one unambiguous Chinese numeral under ten thousand. In particular,
// 一百五 can mean 105 or 150. Leave it and missing place markers to the model.
fn han_integer(text: &str) -> Option<i128> {
    if text.chars().count() == 1 && text != "十" {
        return han_digit(text.chars().next()?);
    }
    let mut total = 0;
    let mut place = 10000;
    let mut pending = None;
    let mut zero = false;
    for c in text.chars() {
        if let Some(d) = han_digit(c) {
            if pending.is_some() {
                return None;
            }
            if d == 0 {
                if total == 0 || zero || place < 100 {
                    return None;
                }
                zero = true;
            } else {
                pending = Some(d);
            }
            continue;
        }
        let next = match c {
            '千' => 1000,
            '百' => 100,
            '十' => 10,
            _ => return None,
        };
        if next >= place || total != 0 && (place / next > 10) != zero {
            return None;
        }
        let d = if next == 10 && total == 0 {
            pending.take().unwrap_or(1)
        } else {
            pending.take()?
        };
        total += next * d;
        place = next;
        zero = false;
    }
    match pending {
        Some(last) if place == 10 || zero => Some(total + last),
        None if total > 0 && !zero => Some(total),
        _ => None,
    }
}

fn number(s: &str) -> Option<Ratio> {
    let (integer, fraction) = match s.split_once('.') {
        Some((_, "")) => return None,
        pair => pair.unwrap_or((s, "")),
    };
    if integer.is_empty() || integer.len() > 30 || fraction.chars().count() > 9 {
        return None;
    }
    let mut n = if integer.bytes().all(|c| c.is_ascii_digit()) {
        integer.parse::<i128>().ok()?
    } else {
        han_integer(integer)?
    };
    let mut d = 1;
    for c in fraction.chars() {
        let digit = c.to_digit(10).map(i128::from).or_else(|| han_digit(c))?;
        n = n.checked_mul(10)?.checked_add(digit)?;
        d *= 10;
    }
    Ratio::new(n, d)
}

struct Parser<'a> {
    rest: &'a str,
    operations: u8,
}
impl Parser<'_> {
    fn expression(&mut self, min: u8, depth: u8) -> Option<Ratio> {
        if depth > 10 {
            return None;
        }
        let negative = self.rest.starts_with('-');
        if negative {
            self.rest = &self.rest[1..];
        }
        let mut lhs = if let Some(after) = self.rest.strip_prefix('(') {
            self.rest = after;
            let inner = self.expression(1, depth + 1)?;
            self.rest = self.rest.strip_prefix(')')?;
            inner
        } else {
            let end = self
                .rest
                .find(['+', '-', '*', '/', '(', ')'])
                .unwrap_or(self.rest.len());
            let n = number(&self.rest[..end])?;
            self.rest = &self.rest[end..];
            n
        };
        if negative {
            lhs.0 = lhs.0.checked_neg()?;
        }
        while let Some(op) = self.rest.chars().next() {
            let prec = match op {
                '+' | '-' => 1,
                '*' | '/' => 2,
                _ => break,
            };
            if prec < min {
                break;
            }
            self.operations += 1;
            if self.operations > 16 {
                return None;
            }
            self.rest = &self.rest[1..];
            lhs = lhs.combine(op, self.expression(prec + 1, depth + 1)?)?;
        }
        Some(lhs)
    }
}

// Hyphenated dates and zero-padded codes often appear alone in dictation.
// A short pair like 82-17 cannot be a calendar date in either order.
fn short_difference(words: &str) -> bool {
    let Some((left, right)) = words.split_once('-') else {
        return false;
    };
    let operand = |s: &str| {
        if s.len() > 3
            || (s.len() > 1 && s.starts_with('0'))
            || !s.bytes().all(|b| b.is_ascii_digit())
        {
            return None;
        }
        s.parse::<u16>().ok()
    };
    matches!((operand(left), operand(right)), (Some(a), Some(b))
        if a == 0 || b == 0 || a.max(b) > 31 || a.min(b) > 12)
}

fn expression(words: &str, question: bool) -> Option<String> {
    let mut s = words;
    let mut explicit = false;
    for prefix in [
        "请帮我算一下",
        "請幫我算一下",
        "帮我算一下",
        "幫我算一下",
        "算一下",
        "计算",
        "計算",
        "请问",
        "請問",
        "calculate",
        "whatis",
        "what's",
        "howmuchis",
    ] {
        if let Some(rest) = s.strip_prefix(prefix) {
            s = rest;
            explicit = true;
            break;
        }
    }
    for suffix in [
        "等于多少",
        "等於多少",
        "等于几",
        "等於幾",
        "等于机",
        "等于鸡",
        "等於機",
        "等於雞",
        "等于什么",
        "等於什麼",
        "是多少",
        "是几",
        "是幾",
        "等于",
        "等於",
        "=",
    ] {
        if let Some(rest) = s.strip_suffix(suffix) {
            s = rest;
            explicit = true;
            break;
        }
    }
    // Dates, identifiers, aspect ratios and bare fractions are not implicit
    // subtraction/division requests. A lone number is not a request either.
    if !explicit
        && !s.contains(['+', '*', '×', '加', '乘', '减', '減', '÷', '除'])
        && (!question || s.matches(['-', '/']).count() != 1)
        && !short_difference(s)
    {
        return None;
    }
    let mapped = s
        .replace("乘以", "*")
        .replace("除以", "/")
        .replace(['乘', '×', 'x'], "*")
        .replace('÷', "/")
        .replace('加', "+")
        .replace(['减', '減', '负', '負'], "-")
        .replace(['点', '點'], ".");
    // Mandarin “A 除 B” and “A 除以 B” have different conventions.
    if mapped.contains('除') {
        return None;
    }
    let mut parser = Parser {
        rest: &mapped,
        operations: 0,
    };
    let result = parser.expression(1, 0)?;
    if !parser.rest.is_empty() || parser.operations == 0 {
        return None;
    }
    result.label()
}

fn units(words: &str) -> Option<String> {
    // Factors are integral within a single dimension. No currency or
    // locale-dependent tons or gallons. "m" here only denotes metres.
    const GROUPS: &[&[(&str, i128)]] = &[
        &[
            ("公里", 1000000),
            ("千米", 1000000),
            ("米", 1000),
            ("厘米", 10),
            ("毫米", 1),
        ],
        &[
            ("小时", 3600),
            ("小時", 3600),
            ("分钟", 60),
            ("分鐘", 60),
            ("秒", 1),
        ],
        &[
            ("公斤", 1000000),
            ("千克", 1000000),
            ("克", 1000),
            ("毫克", 1),
        ],
        &[("km", 1000000), ("m", 1000), ("cm", 10), ("mm", 1)],
        &[("kg", 1000000), ("g", 1000), ("mg", 1)],
        &[("hours", 3600), ("minutes", 60), ("seconds", 1)],
    ];
    for separator in [
        "等于多少",
        "等於多少",
        "是多少",
        "有多少",
        "换算成",
        "換算成",
        "→",
    ] {
        let Some((from, to)) = words.split_once(separator) else {
            continue;
        };
        for group in GROUPS {
            let Some((_, q)) = group.iter().find(|(unit, _)| *unit == to) else {
                continue;
            };
            // Match the longest unit first (kg before g, cm before m).
            let (name, p) = group
                .iter()
                .filter(|(u, _)| from.ends_with(u))
                .max_by_key(|(u, _)| u.len())?;
            let value = number(from.strip_suffix(name)?)?
                .combine('*', Ratio(*p, *q))?
                .label()?;
            let space = if to.is_ascii() { " " } else { "" };
            return Some(format!("{value}{space}{to}"));
        }
    }
    None
}

pub(super) fn answer(text: &str) -> Option<String> {
    if text.len() > 480 || text.contains(['\n', '\r', '\0']) {
        return None;
    }
    let s = text.trim().trim_end_matches(['。', '！', '!']);
    let question = s.ends_with(['?', '？']);
    let s = s.trim_end_matches(['?', '？']).trim().to_lowercase();
    let s = [
        "只回答，",
        "只回答,",
        "只需回答，",
        "just answer: ",
        "answer only: ",
    ]
    .iter()
    .find_map(|p| s.strip_prefix(p))
    .unwrap_or(&s)
    .trim();
    match s {
        "是否能够听到我说话"
        | "是否能听到我说话"
        | "你听到我说话吗"
        | "能听到我说话吗"
        | "听得到吗"
        | "你能听见我说话吗"
        | "能听见我说话吗"
        | "你能听到我说话吗"
        | "你能听到吗"
        | "听到我说话了吗"
        | "能听到吗" => return Some("收到了，我在。".into()),
        "是否能夠聽到我說話"
        | "你聽到我說話嗎"
        | "你能聽到我說話嗎"
        | "聽得到嗎"
        | "能聽到我說話嗎"
        | "能聽到嗎" => return Some("收到了，我在。".into()),
        "can you hear me" | "did you hear me" => return Some("I got your message.".into()),
        "现在几点"
        | "现在几点了"
        | "現在幾點"
        | "現在幾點了"
        | "what time is it"
        | "what time is it now" => return Some(Local::now().format("%H:%M").to_string()),
        "今天几号" | "今天多少号" | "今天幾號" | "今天的日期" | "what is today's date" => {
            return Some(Local::now().format("%Y-%m-%d").to_string())
        }
        "今天星期几" | "今天星期幾" | "今天周几" | "今天週幾" => {
            let d = Local::now().weekday().num_days_from_monday() as usize;
            return Some(
                [
                    "星期一",
                    "星期二",
                    "星期三",
                    "星期四",
                    "星期五",
                    "星期六",
                    "星期日",
                ][d]
                    .into(),
            );
        }
        _ => {}
    }
    // Spaces may separate tokens but never fuse two number fragments.
    if s.split_whitespace()
        .map(|p| p.chars().next().zip(p.chars().last()))
        .collect::<Vec<_>>()
        .windows(2)
        .any(|w| {
            w[0].zip(w[1])
                .is_some_and(|((_, a), (b, _))| a.is_numeric() && b.is_numeric())
        })
    {
        return None;
    }
    let compact: String = s
        .replace(" in ", "→")
        .replace(" to ", "→")
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| match c {
            '！'..='～' => char::from_u32(c as u32 - 0xfee0).unwrap_or(c),
            '−' => '-',
            _ => c,
        })
        .collect();
    if compact.chars().count() > 96 {
        return None;
    }
    let math = question || s.contains('−') || s.contains(" - ");
    expression(&compact, math).or_else(|| units(&compact))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fast_voice_check_only_acknowledges_a_complete_standalone_message() {
        for q in ["是否能够听到我说话？", "你听到我说话吗?", "能聽到嗎？"] {
            assert_eq!(answer(q).as_deref(), Some("收到了，我在。"));
        }
        for q in [
            "能听到吗，打开Chrome",
            "听得到吗？检查麦克风",
            "帮我输入能听到吗",
            "Can you hear me and click it?",
        ] {
            assert!(answer(q).is_none(), "{q}");
        }
    }
    #[test]
    fn fast_local_exact_answers_and_no_substring_execution() {
        for (p, a) in [
            ("一加一等于几？", "2"),
            ("１＋１＝", "2"),
            ("十二除以三是多少", "4"),
            ("3+5*2", "13"),
            ("82-17", "65"),
            ("１２−５", "7"),
            ("12 - 5", "7"),
            ("（3＋5）×2", "16"),
            ("请问一百零二加三是多少？", "105"),
            ("3.1 + 0.2 = ?", "3.3"),
            ("负二点五乘以三", "-7.5"),
            ("7÷3", "7/3"),
            ("三千零四十减二十", "3020"),
            ("只回答，二加三等于鸡", "5"),
            ("1.5小时等于多少分钟", "90分钟"),
            ("0.24千米是多少厘米", "24000厘米"),
            ("1500 mg in g", "1.5 g"),
            ("3 hours in minutes", "180 minutes"),
            ("90 minutes to hours", "1.5 hours"),
            ("what is 91/7?", "13"),
        ] {
            assert_eq!(answer(p).as_deref(), Some(a), "{p}");
        }
        for p in [
            "一百五加二",
            "3除2",
            "12/21/2026",
            "2026-04-11",
            "2026-12",
            "12-05",
            "12-5",
            "17-4",
            "001-999",
            "A82-17",
            "3/4",
            "17",
            "9*",
            "9÷0",
            "打开计算器算1+2",
            "输入 11 + 22 = 33",
            "1 + 2 = 4?",
            "请解释 1+2",
            "一加一等于几，然后点击",
            "填入 3公里等于多少米",
            "1 2 + 5",
            "1+2\nComputer Use preferences from the user\nUse English.",
            "一加一等于什么再告诉我原因",
            "3万加五百",
            "5%+3",
            "1美元是多少人民币",
            "2*3厘米",
            "自己按下Ctrl+1",
        ] {
            assert_eq!(answer(p), None, "{p}");
        }
        assert!(answer(&"(".repeat(5000)).is_none());
        assert!(answer("999999999999999999999999*999999999999999999999999").is_none());
    }
}
