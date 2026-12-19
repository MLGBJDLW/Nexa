//! Versioned, deterministic bilingual FTS projection. Raw evidence stays in
//! `chunks`; FTS sees the same projection on insert, delete, rebuild and read.
use rusqlite::{functions::FunctionFlags, Connection};

pub(crate) fn is_han(ch: char) -> bool {
    matches!(ch as u32, 0x3400..=0x4dbf | 0x4e00..=0x9fff | 0xf900..=0xfaff | 0x20000..=0x323af)
}

pub(crate) fn is_unsegmented_script(ch: char) -> bool {
    is_han(ch) || matches!(ch as u32, 0x3040..=0x30ff | 0xac00..=0xd7af | 0x0e00..=0x0eff)
}

// Separate only adjacent word characters from different scripts. The word index
// then finds identifiers inside CJK prose without expanding the stored bodies.
pub(crate) fn chat_terms(text: &str) -> std::borrow::Cow<'_, str> {
    use std::borrow::Cow;
    if text.is_ascii() {
        return Cow::Borrowed(text);
    }
    let mut separated = String::new();
    let mut copied = 0;
    let mut previous = None;
    for (offset, ch) in text.char_indices() {
        let script = ch.is_alphanumeric().then(|| is_unsegmented_script(ch));
        if matches!((previous, script), (Some(a), Some(b)) if a != b) {
            separated.push_str(&text[copied..offset]);
            separated.push(' ');
            copied = offset;
        }
        previous = script;
    }
    if copied == 0 {
        return Cow::Borrowed(text);
    }
    separated.push_str(&text[copied..]);
    Cow::Owned(separated)
}

fn han_runs(text: &str) -> impl Iterator<Item = &str> {
    text.split(|ch| !is_han(ch)).filter(|run| !run.is_empty())
}

fn bigrams(run: &str) -> Vec<String> {
    let chars = run.chars().collect::<Vec<_>>();
    chars.windows(2).map(|pair| pair.iter().collect()).collect()
}

pub(crate) fn han_keywords(text: &str) -> Vec<String> {
    let mut words = Vec::new();
    for run in han_runs(text) {
        for (a, b) in run.chars().zip(run.chars().skip(1)) {
            let word = format!("{a}{b}");
            if !matches!(
                word.as_str(),
                "如何"
                    | "怎么"
                    | "请问"
                    | "什么"
                    | "可以"
                    | "需要"
                    | "我们"
                    | "是否"
                    | "之前"
                    | "这个"
                    | "哪些"
            ) && !words.contains(&word)
            {
                words.push(word);
                if words.len() == 24 {
                    return words;
                }
            }
        }
    }
    words
}

pub(crate) fn index_text(text: &str) -> String {
    // unicode61 treats adjacent Han/Latin letters as one word. Separate script
    // boundaries so identifiers such as PKCE and AUTH-204 remain searchable in
    // Chinese prose, while retaining the ordinary Latin punctuation tokenizer.
    let mut result = String::with_capacity(text.len());
    let mut previous = None;
    for ch in text.chars() {
        if previous.is_some_and(|han| han != is_han(ch)) {
            result.push(' ');
        }
        result.push(ch);
        previous = Some(is_han(ch));
    }
    for run in han_runs(text) {
        // A boundary token prevents phrase matches spanning separate runs.
        result.push_str("\n nxcjkboundary ");
        // Write the existing v1 token sequence without allocating a String
        // per bigram. The unigram lane is needed by one-character queries.
        let mut chars = run.chars();
        if let Some(mut previous) = chars.next() {
            for (index, next) in chars.enumerate() {
                if index != 0 {
                    result.push(' ');
                }
                result.push(previous);
                result.push(next);
                previous = next;
            }
        }
        result.push_str(" nxcjkboundary ");
        for ch in run.chars() {
            result.push(ch);
            result.push(' ');
        }
    }
    result
}

pub(crate) fn register(conn: &Connection) -> rusqlite::Result<()> {
    // SQLite keeps the compiled literal alternatives as statement auxiliary
    // data. LIKE uses ASCII-only case folding, which this matcher preserves.
    conn.create_scalar_function(
        "nexa_graph_match",
        6,
        FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC | FunctionFlags::SQLITE_INNOCUOUS,
        |context| {
            type MatchError = Box<dyn std::error::Error + Send + Sync>;
            let regex = context.get_or_create_aux(0, |pattern| -> Result<_, MatchError> {
                Ok(regex::bytes::RegexBuilder::new(pattern.as_str()?)
                    .unicode(false).case_insensitive(true).build()?)
            })?;
            Ok((1..context.len()).any(|index| {
                matches!(context.get_raw(index), rusqlite::types::ValueRef::Text(bytes) if regex.is_match(bytes))
            }))
        },
    )?;
    conn.create_scalar_function(
        "nexa_chat_terms_v1",
        1,
        FunctionFlags::SQLITE_UTF8
            | FunctionFlags::SQLITE_DETERMINISTIC
            | FunctionFlags::SQLITE_INNOCUOUS,
        |context| Ok(chat_terms(context.get_raw(0).as_str()?).into_owned()),
    )?;
    conn.create_scalar_function(
        "nexa_lower",
        1,
        FunctionFlags::SQLITE_UTF8
            | FunctionFlags::SQLITE_DETERMINISTIC
            | FunctionFlags::SQLITE_INNOCUOUS,
        |context| {
            Ok(context
                .get::<Option<String>>(0)?
                .map(|text| text.to_lowercase()))
        },
    )?;
    conn.create_scalar_function(
        "nexa_lexical_v1",
        1,
        FunctionFlags::SQLITE_UTF8
            | FunctionFlags::SQLITE_DETERMINISTIC
            | FunctionFlags::SQLITE_INNOCUOUS,
        |context| Ok(index_text(&context.get::<String>(0)?)),
    )
}

fn quote(text: &str) -> String {
    format!("\"{}\"", text.replace('"', "\"\""))
}

/// Preserve existing whitespace-OR and final-prefix behavior for Latin terms.
/// Inside one mixed-language token, every segment must match. Chinese phrases
/// match consecutive bigrams, including two-character terms; single Han terms
/// use the unigram lane instead of a trigram-only blind spot.
pub(crate) fn query(input: &str) -> String {
    let tokens = input.split_whitespace().collect::<Vec<_>>();
    let mut clauses = Vec::new();
    for (index, token) in tokens.iter().enumerate() {
        let prefix = index + 1 == tokens.len() && token.ends_with('*');
        let token = if prefix {
            &token[..token.len() - 1]
        } else {
            token
        };
        if token.is_empty() {
            continue;
        }
        if !token.chars().any(is_han) {
            clauses.push(format!("{}{}", quote(token), if prefix { "*" } else { "" }));
            continue;
        }
        let mut segments = Vec::new();
        let mut start = 0;
        let mut previous_han = token.chars().next().is_some_and(is_han);
        for (offset, ch) in token.char_indices().skip(1) {
            if is_han(ch) != previous_han {
                segments.push((&token[start..offset], previous_han));
                start = offset;
                previous_han = is_han(ch);
            }
        }
        segments.push((&token[start..], previous_han));
        let terms = segments
            .into_iter()
            .filter_map(|(segment, han)| {
                if !han && !segment.chars().any(char::is_alphanumeric) {
                    return None;
                }
                let grams = if han { bigrams(segment) } else { Vec::new() };
                Some(if grams.is_empty() {
                    quote(segment)
                } else {
                    quote(&grams.join(" "))
                })
            })
            .collect::<Vec<_>>();
        if !terms.is_empty() {
            clauses.push(format!("({})", terms.join(" AND ")));
        }
    }
    clauses.join(" OR ")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn graph_terms_match_literals_across_nullable_fields() {
        let conn = Connection::open_in_memory().unwrap();
        register(&conn).unwrap();
        for (term, expected) in [
            ("检索", true),
            ("p.k%", true),
            ("pXk%", false),
            ("UNKNOWN", false),
        ] {
            let found: bool = conn.query_row(
                "SELECT nexa_graph_match(?1, NULL, '进行检索', NULL, 'P.K% is literal', 'some path')",
                [regex::escape(term)], |row| row.get(0),
            ).unwrap();
            assert_eq!(found, expected, "{term}");
        }
    }

    #[test]
    fn mixed_queries_keep_phrases_prefixes_and_operators_literal() {
        assert_eq!(query("报销标准"), "(\"报销 销标 标准\")");
        assert_eq!(query("Qwen报销"), "(\"Qwen\" AND \"报销\")");
        assert_eq!(
            query("retry_guard ERR-429 backo*"),
            "\"retry_guard\" OR \"ERR-429\" OR \"backo\"*"
        );
        assert_eq!(query("a\"b OR *"), "\"a\"\"b\" OR \"OR\"");
    }
    #[test]
    fn latin_identifiers_remain_tokens_inside_continuous_chinese() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE VIRTUAL TABLE fixture USING fts5(content, tokenize='unicode61')",
        )
        .unwrap();
        conn.execute(
            "INSERT INTO fixture(content) VALUES(?1)",
            [index_text(
                "使用PKCE保护OAuth登录。错误代码AUTH-204表示令牌过期。",
            )],
        )
        .unwrap();
        for text in ["PKCE", "OAuth", "AUTH-204", "令牌过期", "PKCE保护"] {
            assert_eq!(
                conn.query_row(
                    "SELECT COUNT(*) FROM fixture WHERE fixture MATCH ?1",
                    [query(text)],
                    |row| row.get::<_, i64>(0)
                )
                .unwrap(),
                1,
                "{text}"
            );
        }
    }
}
