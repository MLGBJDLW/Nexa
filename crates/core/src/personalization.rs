//! User preference profile — builds personalization context from feedback history.

use crate::conversation::memory::estimate_tokens;
use crate::db::Database;
use crate::error::CoreError;
use crate::llm::{CompletionRequest, LlmProvider, Message, ProviderType, Role};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use tracing::warn;
use uuid::Uuid;

/// How a memory was created.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MemorySource {
    Manual,
    AutoExtracted,
    Dream,
    Imported,
}

impl std::fmt::Display for MemorySource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MemorySource::Manual => write!(f, "manual"),
            MemorySource::AutoExtracted => write!(f, "auto_extracted"),
            MemorySource::Dream => write!(f, "dream"),
            MemorySource::Imported => write!(f, "imported"),
        }
    }
}

fn parse_memory_source(s: &str) -> MemorySource {
    match s {
        "auto_extracted" => MemorySource::AutoExtracted,
        "dream" => MemorySource::Dream,
        "imported" => MemorySource::Imported,
        _ => MemorySource::Manual,
    }
}

/// A user-authored persistent memory note.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserMemory {
    pub id: String,
    pub content: String,
    pub source: MemorySource,
    pub created_at: String,
    pub updated_at: String,
}

const USER_MEMORY_MAX_CHARS: usize = 240;
const USER_MEMORY_MAX_ITEMS: usize = 200;

const MEMORY_PROMPT_MAX_ITEMS: usize = 6;
const MEMORY_PROMPT_FALLBACK_ITEMS: usize = 2;
const MEMORY_PROMPT_TOKEN_BUDGET: u32 = 200;
const MEMORY_PROMPT_ITEM_MAX_CHARS: usize = 140;

const PREFERENCE_PROMPT_TOKEN_BUDGET: u32 = 160;
const PREFERENCE_TOPIC_MAX_CHARS: usize = 52;

/// Build a concise preference summary from accumulated feedback data.
/// Returns a Markdown section to be appended to the system prompt.
/// If no meaningful feedback exists, returns an empty string.
pub fn build_preference_summary(db: &Database) -> Result<String, CoreError> {
    build_preference_summary_for_query(db, None)
}

/// Query-aware variant of `build_preference_summary`.
/// Applies progressive disclosure so only compact and relevant preference
/// hints are injected into the system prompt.
pub fn build_preference_summary_for_query(
    db: &Database,
    user_query: Option<&str>,
) -> Result<String, CoreError> {
    let (preferred_sources, avoided_sources, preferred_types, top_queries) = {
        let conn = db.conn();
        let total: i64 = conn.query_row("SELECT COUNT(*) FROM feedback", [], |row| row.get(0))?;
        if total < 3 {
            return Ok(String::new());
        }

        let mut stmt = conn.prepare(
            "SELECT s.root_path, COUNT(*) as cnt
             FROM feedback f
             JOIN chunks c ON f.chunk_id = c.id
             JOIN documents d ON c.document_id = d.id
             JOIN sources s ON d.source_id = s.id
             WHERE f.action IN ('upvote', 'pin')
             GROUP BY s.root_path
             ORDER BY cnt DESC
             LIMIT 5",
        )?;
        let preferred_sources: Vec<(String, i64)> = stmt
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .filter_map(|r| r.ok())
            .collect();

        let mut stmt2 = conn.prepare(
            "SELECT s.root_path, COUNT(*) as cnt
             FROM feedback f
             JOIN chunks c ON f.chunk_id = c.id
             JOIN documents d ON c.document_id = d.id
             JOIN sources s ON d.source_id = s.id
             WHERE f.action = 'downvote'
             GROUP BY s.root_path
             ORDER BY cnt DESC
             LIMIT 3",
        )?;
        let avoided_sources: Vec<(String, i64)> = stmt2
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .filter_map(|r| r.ok())
            .collect();

        let mut stmt3 = conn.prepare(
            "SELECT d.mime_type, COUNT(*) as cnt
             FROM feedback f
             JOIN chunks c ON f.chunk_id = c.id
             JOIN documents d ON c.document_id = d.id
             WHERE f.action IN ('upvote', 'pin')
             GROUP BY d.mime_type
             ORDER BY cnt DESC
             LIMIT 5",
        )?;
        let preferred_types: Vec<(String, i64)> = stmt3
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .filter_map(|r| r.ok())
            .collect();

        let mut stmt4 = conn.prepare(
            "SELECT query_text, COUNT(*) as cnt
             FROM feedback
             WHERE action IN ('upvote', 'pin')
             GROUP BY query_text
             ORDER BY cnt DESC
             LIMIT 8",
        )?;
        let top_queries: Vec<(String, i64)> = stmt4
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .filter_map(|r| r.ok())
            .collect();

        (
            preferred_sources,
            avoided_sources,
            preferred_types,
            top_queries,
        )
    };

    let query_terms = extract_query_terms(user_query.unwrap_or(""));
    let mut hints: Vec<String> = Vec::new();

    let preferred_source_names: Vec<String> = preferred_sources
        .iter()
        .take(2)
        .map(|(path, _)| extract_dir_name(path).to_string())
        .collect();
    if !preferred_source_names.is_empty() {
        hints.push(format!(
            "Prefer sources: {}",
            preferred_source_names.join(", ")
        ));
    }

    let avoided_source_names: Vec<String> = avoided_sources
        .iter()
        .take(2)
        .map(|(path, _)| extract_dir_name(path).to_string())
        .collect();
    if !avoided_source_names.is_empty() {
        hints.push(format!(
            "Lower-confidence sources: {}",
            avoided_source_names.join(", ")
        ));
    }

    let preferred_mime_types: Vec<String> = preferred_types
        .iter()
        .take(3)
        .map(|(mime, _)| compact_text(mime, 24))
        .collect();
    if !preferred_mime_types.is_empty() {
        hints.push(format!(
            "Preferred content types: {}",
            preferred_mime_types.join(", ")
        ));
    }

    if !top_queries.is_empty() {
        let mut ranked_topics: Vec<(i32, usize, String)> = top_queries
            .iter()
            .enumerate()
            .map(|(idx, (query, _))| {
                (
                    text_relevance_score(query, &query_terms),
                    idx,
                    compact_text(query, PREFERENCE_TOPIC_MAX_CHARS),
                )
            })
            .collect();

        if !query_terms.is_empty() {
            ranked_topics.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        }

        let mut topics = Vec::new();
        for (score, _idx, topic) in &ranked_topics {
            if !query_terms.is_empty() && *score <= 0 {
                continue;
            }
            topics.push(topic.clone());
            if topics.len() >= 2 {
                break;
            }
        }

        if topics.is_empty() {
            topics.extend(
                ranked_topics
                    .iter()
                    .take(1)
                    .map(|(_, _, topic)| topic.clone()),
            );
        }

        if !topics.is_empty() {
            hints.push(format!("Successful past topics: {}", topics.join("; ")));
        }
    }

    let bullets = budgeted_bullets(hints, PREFERENCE_PROMPT_TOKEN_BUDGET);
    if bullets.is_empty() {
        return Ok(String::new());
    }

    Ok(format!(
        "\n## User Preferences (progressive, from feedback)\n\n{}\n\nUse these only when relevant to the current request.",
        bullets.join("\n")
    ))
}

/// Build a concise summary of user-authored long-term memories.
pub fn build_memory_summary(db: &Database) -> Result<String, CoreError> {
    build_memory_summary_for_query(db, None)
}

/// Query-aware variant of `build_memory_summary`.
/// Selects only a compact relevant subset under a token budget.
pub fn build_memory_summary_for_query(
    db: &Database,
    user_query: Option<&str>,
) -> Result<String, CoreError> {
    let memories = db.list_user_memories()?;
    if memories.is_empty() {
        return Ok(String::new());
    }

    let query_terms = extract_query_terms(user_query.unwrap_or(""));
    let mut selected_indices: Vec<usize> = Vec::new();

    if query_terms.is_empty() {
        selected_indices.extend((0..memories.len()).take(MEMORY_PROMPT_FALLBACK_ITEMS));
    } else {
        let mut ranked: Vec<(i32, usize)> = memories
            .iter()
            .enumerate()
            .map(|(idx, memory)| (text_relevance_score(&memory.content, &query_terms), idx))
            .collect();

        ranked.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));

        for (score, idx) in ranked {
            if score <= 0 {
                continue;
            }
            selected_indices.push(idx);
            if selected_indices.len() >= MEMORY_PROMPT_MAX_ITEMS {
                break;
            }
        }

        if selected_indices.is_empty() {
            selected_indices.push(0);
        }
    }

    let selected_items: Vec<String> = selected_indices
        .into_iter()
        .map(|idx| {
            let content = &memories[idx].content;
            let compact = compact_text(content, MEMORY_PROMPT_ITEM_MAX_CHARS);
            // Don't hide the very preference that matched near the end of a note.
            if compact.len() < content.len()
                && text_relevance_score(&compact, &query_terms)
                    < text_relevance_score(content, &query_terms)
            {
                content.clone()
            } else {
                compact
            }
        })
        .collect();

    let bullets = budgeted_bullets(selected_items, MEMORY_PROMPT_TOKEN_BUDGET);
    if bullets.is_empty() {
        return Ok(String::new());
    }

    Ok(format!(
        "\n## User Long-Term Memory (local, progressive)\n\n{}\n\nUse only memories relevant to the current request. If user instructions conflict, follow the latest instruction.",
        bullets.join("\n")
    ))
}

/// Returns source root_paths that the user has positively engaged with (upvote/pin).
/// Returns up to `limit` source paths ordered by engagement count.
pub fn get_preferred_source_paths(db: &Database, limit: usize) -> Result<Vec<String>, CoreError> {
    let conn = db.conn();
    let mut stmt = conn.prepare(
        "SELECT s.root_path, COUNT(*) as cnt
         FROM feedback f
         JOIN chunks c ON c.id = f.chunk_id
         JOIN documents d ON c.document_id = d.id
         JOIN sources s ON d.source_id = s.id
         WHERE f.action IN ('upvote', 'pin')
         GROUP BY s.root_path
         ORDER BY cnt DESC
         LIMIT ?1",
    )?;
    let rows = stmt.query_map(rusqlite::params![limit as i64], |row| {
        let path: String = row.get(0)?;
        Ok(path)
    })?;
    let mut paths = Vec::new();
    for row in rows {
        paths.push(row?);
    }
    Ok(paths)
}

impl Database {
    /// List user memory notes, newest first.
    pub fn list_user_memories(&self) -> Result<Vec<UserMemory>, CoreError> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT id, content, COALESCE(source, 'manual'), created_at, updated_at
             FROM user_memories
             ORDER BY updated_at DESC, created_at DESC, rowid DESC",
        )?;
        let rows = stmt.query_map([], |row| {
            let source_str: String = row.get(2)?;
            Ok(UserMemory {
                id: row.get(0)?,
                content: row.get(1)?,
                source: parse_memory_source(&source_str),
                created_at: row.get(3)?,
                updated_at: row.get(4)?,
            })
        })?;

        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Create a new user memory note (manual source).
    pub fn create_user_memory(&self, content: &str) -> Result<UserMemory, CoreError> {
        self.create_user_memory_with_source(content, MemorySource::Manual)
    }

    /// Create a new user memory note with explicit source.
    pub fn create_user_memory_with_source(
        &self,
        content: &str,
        source: MemorySource,
    ) -> Result<UserMemory, CoreError> {
        let id = Self::insert_user_memory(&self.conn(), content, source)?;
        self.get_user_memory(&id)
    }

    pub(crate) fn insert_user_memory(
        conn: &rusqlite::Connection,
        content: &str,
        source: MemorySource,
    ) -> Result<String, CoreError> {
        let normalized = validate_user_memory_content(content)?;

        let id = Uuid::new_v4().to_string();

        let count: i64 =
            conn.query_row("SELECT COUNT(*) FROM user_memories", [], |row| row.get(0))?;
        if count >= USER_MEMORY_MAX_ITEMS as i64 {
            return Err(CoreError::InvalidInput(format!(
                "Memory limit reached (max {USER_MEMORY_MAX_ITEMS} entries)"
            )));
        }

        conn.execute(
            "INSERT INTO user_memories (id, content, source)
             VALUES (?1, ?2, ?3)",
            rusqlite::params![&id, &normalized, source.to_string()],
        )?;
        Ok(id)
    }

    /// Update an existing user memory note.
    pub fn update_user_memory(&self, id: &str, content: &str) -> Result<UserMemory, CoreError> {
        let normalized = validate_user_memory_content(content)?;

        let conn = self.conn();
        let affected = conn.execute(
            "UPDATE user_memories
             SET content = ?2, updated_at = datetime('now')
             WHERE id = ?1",
            rusqlite::params![id, &normalized],
        )?;
        if affected == 0 {
            return Err(CoreError::NotFound(format!("UserMemory {id}")));
        }
        drop(conn);
        self.get_user_memory(id)
    }

    /// Delete a user memory note.
    pub fn delete_user_memory(&self, id: &str) -> Result<(), CoreError> {
        Self::delete_user_memory_on(&self.conn(), id)
    }

    pub(crate) fn delete_user_memory_on(
        conn: &rusqlite::Connection,
        id: &str,
    ) -> Result<(), CoreError> {
        let affected = conn.execute(
            "DELETE FROM user_memories WHERE id = ?1",
            rusqlite::params![id],
        )?;
        if affected == 0 {
            return Err(CoreError::NotFound(format!("UserMemory {id}")));
        }
        Ok(())
    }

    fn get_user_memory(&self, id: &str) -> Result<UserMemory, CoreError> {
        let conn = self.conn();
        conn.query_row(
            "SELECT id, content, COALESCE(source, 'manual'), created_at, updated_at
             FROM user_memories
             WHERE id = ?1",
            rusqlite::params![id],
            |row| {
                let source_str: String = row.get(2)?;
                Ok(UserMemory {
                    id: row.get(0)?,
                    content: row.get(1)?,
                    source: parse_memory_source(&source_str),
                    created_at: row.get(3)?,
                    updated_at: row.get(4)?,
                })
            },
        )
        .map_err(|e| match e {
            rusqlite::Error::QueryReturnedNoRows => CoreError::NotFound(format!("UserMemory {id}")),
            other => CoreError::Database(other),
        })
    }
}

/// Extract the last directory component from a path for display.
fn extract_dir_name(path: &str) -> &str {
    path.rsplit(['/', '\\'])
        .find(|s| !s.is_empty())
        .unwrap_or(path)
}

fn normalize_whitespace(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_string();
    }

    let mut out = String::new();
    for ch in text.chars().take(max_chars.saturating_sub(3)) {
        out.push(ch);
    }
    out.push_str("...");
    out
}

fn compact_text(text: &str, max_chars: usize) -> String {
    truncate_chars(&normalize_whitespace(text), max_chars)
}

fn validate_user_memory_content(content: &str) -> Result<String, CoreError> {
    let normalized = normalize_whitespace(content.trim());
    if normalized.is_empty() {
        return Err(CoreError::InvalidInput(
            "Memory content cannot be empty".to_string(),
        ));
    }

    let char_count = normalized.chars().count();
    if char_count > USER_MEMORY_MAX_CHARS {
        return Err(CoreError::InvalidInput(format!(
            "Memory content is too long ({char_count} chars, max {USER_MEMORY_MAX_CHARS})"
        )));
    }

    Ok(normalized)
}

fn budgeted_bullets(items: Vec<String>, token_budget: u32) -> Vec<String> {
    let lines = items
        .iter()
        .map(|item| normalize_whitespace(item))
        .filter(|item| !item.is_empty())
        .map(|item| format!("  - {item}"));
    budgeted_memory_lines(lines, token_budget, items.len())
}

/// Keep the best match even when a single unusually dense note exceeds the
/// budget. Later oversized notes must not displace shorter relevant ones.
pub(crate) fn budgeted_memory_lines(
    items: impl Iterator<Item = String>,
    mut remaining: u32,
    max_items: usize,
) -> Vec<String> {
    let mut lines = Vec::new();
    for mut line in items {
        let mut cost = estimate_tokens(&line);
        if lines.is_empty() && cost > remaining {
            let mut keep = line.chars().count();
            while keep > 4 && cost > remaining {
                keep /= 2;
                line = truncate_chars(&line, keep);
                cost = estimate_tokens(&line);
            }
        }
        if cost > remaining {
            continue;
        }
        lines.push(line);
        remaining -= cost;
        if lines.len() >= max_items {
            break;
        }
    }
    lines
}

/// Shared by project and user memory search. Keep identifiers in mixed-script
/// queries, but never manufacture a CJK phrase across punctuation or words.
pub(crate) fn memory_search_terms(lower: &str) -> Vec<String> {
    const MAX_TERMS: usize = 128;
    let mut terms = Vec::new();
    let mut seen = HashSet::new();
    for token in crate::lexical::chat_terms(lower)
        .split(|c: char| !c.is_alphanumeric() && c != '_' && c != '-')
        .filter(|term| !term.is_empty())
    {
        let unsegmented = token.starts_with(crate::lexical::is_unsegmented_script);
        if token.chars().nth(1).is_some() || unsegmented {
            push_unique_term(&mut terms, &mut seen, token.to_owned());
        }
        if terms.len() == MAX_TERMS {
            break;
        }
        if unsegmented {
            let chars: Vec<_> = token.chars().take(MAX_TERMS).collect();
            for width in [2, 3] {
                for gram in chars.windows(width) {
                    push_unique_term(&mut terms, &mut seen, gram.iter().collect());
                    if terms.len() == MAX_TERMS {
                        return terms;
                    }
                }
            }
        }
    }
    terms
}

fn extract_query_terms(text: &str) -> Vec<String> {
    memory_search_terms(&text.to_lowercase())
}

fn push_unique_term(terms: &mut Vec<String>, seen: &mut HashSet<String>, term: String) {
    if term.is_empty() || !seen.insert(term.clone()) {
        return;
    }
    terms.push(term);
}

fn text_relevance_score(text: &str, query_terms: &[String]) -> i32 {
    if query_terms.is_empty() {
        return 0;
    }

    let haystack = text.to_lowercase();
    let mut matches = 0i32;
    let mut longest = 0usize;

    for term in query_terms {
        if haystack.contains(term) {
            matches += 1;
            longest = longest.max(term.chars().count());
        }
    }

    if matches == 0 {
        return 0;
    }

    let long_match_bonus = if longest >= 4 { 2 } else { 0 };
    matches * 2 + long_match_bonus
}

// ---------------------------------------------------------------------------
// Auto memory extraction
// ---------------------------------------------------------------------------

/// Maximum characters per individual message included in the extraction input.
const EXTRACT_MSG_CAP: usize = 500;

/// Minimum number of user+assistant messages before extraction is worthwhile.
const EXTRACT_MIN_MESSAGES: usize = 5;

/// Read at most five recent turns per extraction, including their replies.
const EXTRACT_MIN_TURN_INTERVAL: usize = 5;

fn memory_transcript<'a>(
    newest_first: impl Iterator<Item = (&'a Role, &'a str)>,
) -> Option<String> {
    let mut lines = Vec::new();
    let mut user_bytes = 0;
    for (role, content) in newest_first {
        let content = content.trim();
        if content.is_empty() {
            continue;
        }
        let label = match role {
            Role::User => "User",
            Role::Assistant => "Assistant",
            _ => continue,
        };
        let excerpt = content.chars().take(EXTRACT_MSG_CAP).collect::<String>();
        if role == &Role::User {
            user_bytes += excerpt.len();
        }
        lines.push(format!("{label}: {excerpt}"));
        if lines.len() == 2 * EXTRACT_MIN_TURN_INTERVAL {
            break;
        }
    }
    if lines.len() < EXTRACT_MIN_MESSAGES || user_bytes < 100 {
        return None;
    }
    lines.reverse();
    Some(lines.join("\n"))
}

fn recent_memory_transcript(
    db: &Database,
    conversation_id: &str,
) -> Result<Option<String>, CoreError> {
    // Count indexed turn roots first. Never hydrate old images, tool calls,
    // reasoning or artifacts for a text-only background extraction.
    let conn = db.conn();
    let mut stmt = conn.prepare_cached(
        "WITH turns AS NOT MATERIALIZED (
             SELECT id, sort_order FROM messages WHERE conversation_id = ?1
             AND role = 'user' AND COALESCE(display_artifact_kind, '')
                 NOT IN ('steering', 'questionResponse', 'checkpointContinuation')
         ), recent AS (
             SELECT id, sort_order FROM turns
             WHERE (SELECT COUNT(*) FROM turns) % ?2 = 0
             ORDER BY sort_order DESC, id DESC LIMIT ?2
         ), replies AS (
             SELECT id FROM messages WHERE conversation_id = ?1 AND role = 'assistant'
             AND sort_order >= (SELECT MIN(sort_order) FROM recent)
             AND COALESCE(display_artifact_kind, '') <> 'replayableRuntimeContext'
             AND content <> '' AND COALESCE(tool_calls_json, '[]') = '[]'
             ORDER BY sort_order DESC, id DESC LIMIT ?2
         )
         SELECT role = 'user', substr(content, 1, ?3) FROM messages
         WHERE id IN (SELECT id FROM recent UNION ALL SELECT id FROM replies)
         ORDER BY sort_order DESC, id DESC",
    )?;
    let rows = stmt
        .query_map(
            rusqlite::params![conversation_id, EXTRACT_MIN_TURN_INTERVAL, EXTRACT_MSG_CAP],
            |row| {
                let role = if row.get::<_, bool>(0)? {
                    Role::User
                } else {
                    Role::Assistant
                };
                Ok((role, row.get::<_, String>(1)?))
            },
        )?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(memory_transcript(
        rows.iter().map(|(role, text)| (role, text.as_str())),
    ))
}

const EXTRACT_SYSTEM_PROMPT: &str = r#"You are a memory extraction assistant. Analyze the conversation and extract key personal facts, preferences, or decisions the user has shared that would be useful to remember in future conversations.

Rules:
- Only extract information explicitly stated by the user, not inferred.
- Each memory should be a single concise sentence (max 200 chars).
- Do NOT duplicate any existing memories listed below.
- Be highly selective — only truly important, reusable facts.
- Return a JSON array of strings. Return [] if nothing worth remembering.
- Output ONLY the JSON array, no other text."#;

/// Extract potential memories from conversation messages using an LLM.
///
/// Returns a list of memory strings ready to be saved. An empty list means
/// nothing worth remembering was found (or the conversation is too short).
pub async fn extract_memories_from_conversation(
    messages: &[crate::conversation::ConversationMessage],
    existing_memories: &[UserMemory],
    llm: &dyn LlmProvider,
    model: &str,
    provider_type: Option<ProviderType>,
) -> Result<Vec<String>, CoreError> {
    let Some(transcript) = memory_transcript(
        messages
            .iter()
            .rev()
            .filter(|message| {
                message.tool_calls.is_empty()
                    && !matches!(
                        message
                            .artifacts
                            .as_ref()
                            .and_then(|a| a.get("kind"))
                            .and_then(|k| k.as_str()),
                        Some(
                            "steering"
                                | "questionResponse"
                                | "checkpointContinuation"
                                | "replayableRuntimeContext"
                        )
                    )
            })
            .map(|message| (&message.role, message.content.as_str())),
    ) else {
        return Ok(vec![]);
    };
    extract_from_transcript(&transcript, existing_memories, llm, model, provider_type).await
}

async fn extract_from_transcript(
    transcript: &str,
    existing_memories: &[UserMemory],
    llm: &dyn LlmProvider,
    model: &str,
    provider_type: Option<ProviderType>,
) -> Result<Vec<String>, CoreError> {
    // Build existing-memories block.
    let existing_block = if existing_memories.is_empty() {
        "(none)".to_string()
    } else {
        existing_memories
            .iter()
            .map(|m| format!("- {}", m.content))
            .collect::<Vec<_>>()
            .join("\n")
    };

    let user_prompt = format!(
        "Existing memories (do not duplicate):\n{existing_block}\n\nConversation:\n{transcript}"
    );

    let request = CompletionRequest {
        model: model.to_string(),
        messages: vec![
            Message::text(Role::System, EXTRACT_SYSTEM_PROMPT),
            Message::text(Role::User, user_prompt),
        ],
        max_tokens: None,
        temperature: Some(0.2),
        tools: None,
        stop: None,
        thinking_budget: None,
        reasoning_enabled: None,
        reasoning_effort: None,
        provider_type,
        service_tier: None,
        routing_session_id: None,
        parallel_tool_calls: true,
    };

    let response = llm.complete(&request).await?;
    let text = response.content.trim();

    parse_memory_json(text)
}

/// Parse the LLM response as a JSON array of strings.
fn parse_memory_json(text: &str) -> Result<Vec<String>, CoreError> {
    // Try to find a JSON array in the response (the LLM may wrap it in markdown).
    let json_text = if let Some(start) = text.find('[') {
        if let Some(end) = text.rfind(']') {
            text.get(start..=end).unwrap_or(text)
        } else {
            text
        }
    } else {
        text
    };

    let parsed: Vec<String> = serde_json::from_str(json_text).unwrap_or_default();

    let mut seen = HashSet::new();
    Ok(parsed
        .into_iter()
        .filter_map(|text| validate_user_memory_content(&text).ok())
        .filter(|text| seen.insert(text.to_lowercase()))
        .collect())
}

/// Run auto memory extraction for a conversation, saving results to DB.
///
/// This is designed to be called from a background task after a successful
/// agent turn. It checks rate-limiting internally.
pub async fn auto_extract_and_save(
    db: &Database,
    conversation_id: &str,
    llm: &dyn LlmProvider,
    model: &str,
    provider_type: Option<ProviderType>,
) -> Result<usize, CoreError> {
    let Some(transcript) = recent_memory_transcript(db, conversation_id)? else {
        return Ok(0);
    };

    let existing = db.list_user_memories()?;
    if existing.len() >= USER_MEMORY_MAX_ITEMS {
        return Ok(0);
    }
    let extracted =
        extract_from_transcript(&transcript, &existing, llm, model, provider_type).await?;

    let mut saved = 0usize;
    let mut known: Vec<_> = existing.iter().map(|m| m.content.to_lowercase()).collect();
    for memory_text in extracted {
        let lower = memory_text.to_lowercase();
        if known
            .iter()
            .any(|text| text.contains(&lower) || lower.contains(text))
        {
            continue;
        }

        match db.create_user_memory_with_source(&memory_text, MemorySource::AutoExtracted) {
            Ok(_) => {
                known.push(lower);
                saved += 1;
            }
            Err(e) => {
                warn!("Failed to save auto-extracted memory: {e}");
                break; // Likely hit the limit.
            }
        }
    }

    Ok(saved)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Database;
    use crate::feedback::FeedbackAction;
    use rusqlite::params;

    fn setup_source_with_chunks(db: &Database, root_path: &str) -> Vec<String> {
        let source_id = uuid::Uuid::new_v4().to_string();
        let doc_id = uuid::Uuid::new_v4().to_string();

        let conn = db.conn();
        conn.execute(
            "INSERT INTO sources (id, kind, root_path, include_globs, exclude_globs, watch_enabled)
             VALUES (?1, 'local_folder', ?2, '[]', '[]', 0)",
            params![&source_id, root_path],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO documents (id, source_id, path, mime_type, file_size, modified_at, content_hash)
             VALUES (?1, ?2, ?3, 'text/plain', 100, datetime('now'), 'hash')",
            params![&doc_id, &source_id, format!("{root_path}/doc.md")],
        )
        .unwrap();

        let mut chunk_ids = Vec::new();
        for i in 0..2 {
            let cid = uuid::Uuid::new_v4().to_string();
            conn.execute(
                "INSERT INTO chunks (id, document_id, chunk_index, kind, content, start_offset, end_offset, line_start, line_end, content_hash)
                 VALUES (?1, ?2, ?3, 'text', 'content', 0, 7, 1, 1, ?4)",
                params![&cid, &doc_id, i, format!("hash{i}")],
            )
            .unwrap();
            chunk_ids.push(cid);
        }
        drop(conn);
        chunk_ids
    }

    #[test]
    fn test_get_preferred_source_paths() {
        let db = Database::open_memory().expect("open_memory");

        let chunks_a = setup_source_with_chunks(&db, "/home/user/notes");
        let chunks_b = setup_source_with_chunks(&db, "/home/user/docs");

        // 3 upvotes on source A, 1 on source B
        for cid in &chunks_a {
            db.add_feedback(cid, "query", FeedbackAction::Upvote)
                .unwrap();
        }
        db.add_feedback(&chunks_a[0], "query2", FeedbackAction::Pin)
            .unwrap();
        db.add_feedback(&chunks_b[0], "query", FeedbackAction::Upvote)
            .unwrap();

        let paths = get_preferred_source_paths(&db, 5).unwrap();
        assert_eq!(paths.len(), 2);
        assert_eq!(
            paths[0], "/home/user/notes",
            "source with most engagement should be first"
        );
        assert_eq!(paths[1], "/home/user/docs");
    }

    #[test]
    fn test_get_preferred_source_paths_empty() {
        let db = Database::open_memory().expect("open_memory");
        let paths = get_preferred_source_paths(&db, 5).unwrap();
        assert!(paths.is_empty());
    }

    #[test]
    fn test_get_preferred_source_paths_excludes_downvotes() {
        let db = Database::open_memory().expect("open_memory");
        let chunks = setup_source_with_chunks(&db, "/home/user/bad");

        // Only downvotes — should NOT appear
        db.add_feedback(&chunks[0], "query", FeedbackAction::Downvote)
            .unwrap();

        let paths = get_preferred_source_paths(&db, 5).unwrap();
        assert!(paths.is_empty());
    }

    #[test]
    fn test_user_memory_crud() {
        let db = Database::open_memory().expect("open_memory");

        let created = db.create_user_memory("I prefer concise answers.").unwrap();
        assert_eq!(created.content, "I prefer concise answers.");

        let listed = db.list_user_memories().unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, created.id);

        let updated = db
            .update_user_memory(&created.id, "I prefer concise, bullet answers.")
            .unwrap();
        assert!(updated.content.contains("bullet"));

        db.delete_user_memory(&created.id).unwrap();
        assert!(db.list_user_memories().unwrap().is_empty());
    }

    #[test]
    fn test_build_memory_summary() {
        let db = Database::open_memory().expect("open_memory");
        assert!(build_memory_summary(&db).unwrap().is_empty());

        db.create_user_memory("My name is Alex.").unwrap();
        db.create_user_memory("Default language should be Chinese.")
            .unwrap();

        let summary = build_memory_summary(&db).unwrap();
        assert!(summary.contains("User Long-Term Memory"));
        assert!(summary.contains("My name is Alex."));
        assert!(summary.contains("Default language should be Chinese."));
    }

    #[test]
    fn test_build_memory_summary_for_query_is_progressive() {
        let db = Database::open_memory().expect("open_memory");

        db.create_user_memory("Old memory one.").unwrap();
        db.create_user_memory("Another unrelated memory.").unwrap();
        db.create_user_memory("Preferred language is Chinese.")
            .unwrap();

        let summary =
            build_memory_summary_for_query(&db, Some("language preference for this answer"))
                .unwrap();

        assert!(summary.contains("Preferred language is Chinese."));
        assert!(
            !summary.contains("Old memory one."),
            "irrelevant older memory should not always be injected"
        );
    }

    #[test]
    fn test_user_memory_rejects_too_long_content() {
        let db = Database::open_memory().expect("open_memory");
        let too_long = "x".repeat(USER_MEMORY_MAX_CHARS + 1);

        let err = db.create_user_memory(&too_long).unwrap_err();
        assert!(
            matches!(err, CoreError::InvalidInput(_)),
            "should reject overlong memory content"
        );
    }

    #[test]
    fn test_extract_query_terms_mixed_language() {
        let terms = extract_query_terms("请用中文回答 and keep concise");
        assert!(terms.contains(&"中文".to_string()));
        assert!(terms.contains(&"concise".to_string()));
    }

    #[test]
    fn extraction_projects_only_recent_turns_at_the_interval() {
        let db = Database::open_memory().unwrap();
        let conversation = db
            .create_conversation(&crate::conversation::CreateConversationInput {
                provider: "local".into(),
                model: "test".into(),
                system_prompt: None,
                collection_context: None,
                project_id: None,
                persona_id: None,
            })
            .unwrap();
        for turn in 1..=10 {
            for (index, (role, text, kind)) in [
                ("user", format!("request-{turn} {}", "记".repeat(600)), None),
                ("tool", "irrelevant".into(), None),
                ("user", "private control".into(), Some("questionResponse")),
                (
                    "user",
                    "private checkpoint".into(),
                    Some("checkpointContinuation"),
                ),
                ("assistant", format!("response-{turn}"), None),
            ]
            .into_iter()
            .enumerate()
            {
                db.conn().execute(
                    "INSERT INTO messages(id,conversation_id,sort_order,role,content,artifacts_json)
                     VALUES (?1,?2,?3,?4,?5,?6)",
                    params![format!("{turn}-{index}"), conversation.id, turn * 10 + index, role, text,
                        kind.map(|kind| serde_json::json!({"kind":kind}).to_string())],
                ).unwrap();
            }
            let transcript = recent_memory_transcript(&db, &conversation.id).unwrap();
            if turn % EXTRACT_MIN_TURN_INTERVAL != 0 {
                assert!(transcript.is_none());
                continue;
            }
            let text = transcript.unwrap();
            assert_eq!(text.lines().count(), 10);
            assert!(text.starts_with(&format!("User: request-{} ", turn - 4)));
            assert!(text.ends_with(&format!("Assistant: response-{turn}")));
            assert_eq!(
                text.lines().next().unwrap().chars().count(),
                "User: ".len() + EXTRACT_MSG_CAP
            );
            assert!(!text.contains("private") && !text.contains("irrelevant"));
        }
    }

    #[test]
    fn extraction_validates_characters_and_deduplicates_normalized_results() {
        let chinese = "偏好".repeat(100);
        let data = serde_json::json!([
            chinese,
            " Keep  it short. ",
            "keep it SHORT.",
            " ",
            "超".repeat(241)
        ]);
        assert_eq!(
            parse_memory_json(&data.to_string()).unwrap(),
            [chinese, "Keep it short.".to_string()]
        );
        assert!(parse_memory_json("bad ] response [").unwrap().is_empty());
    }

    #[test]
    fn long_term_memory_preserves_matches_near_the_end() {
        let db = Database::open_memory().unwrap();
        db.create_user_memory(&format!(
            "{} My preferred export is Parquet.",
            "a ".repeat(80)
        ))
        .unwrap();
        db.create_user_memory("An unrelated fact.").unwrap();
        let summary = build_memory_summary_for_query(&db, Some("Parquet")).unwrap();
        assert!(summary.contains("Parquet"));
        assert!(!summary.contains("unrelated"));
    }

    #[test]
    fn memory_search_respects_script_boundaries() {
        let terms = memory_search_terms("中文SQLite查询，报告");
        assert!(terms.iter().any(|term| term == "SQLite"));
        assert!(terms.iter().any(|term| term == "查询"));
        assert!(!terms.iter().any(|term| term == "询报"));
    }
}
