//! User preference profile — builds personalization context from feedback history.

use crate::conversation::memory::estimate_tokens;
use crate::db::Database;
use crate::error::CoreError;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
mod extraction;
pub use extraction::{auto_extract_and_save, ExtractionReport};
use uuid::Uuid;

/// How a memory was created.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MemorySource {
    Manual,
    AutoExtracted,
    AgentTool,
    Dream,
    Imported,
}

impl std::fmt::Display for MemorySource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MemorySource::Manual => write!(f, "manual"),
            MemorySource::AgentTool => write!(f, "agent_tool"),
            MemorySource::AutoExtracted => write!(f, "auto_extracted"),
            MemorySource::Dream => write!(f, "dream"),
            MemorySource::Imported => write!(f, "imported"),
        }
    }
}

fn parse_memory_source(s: &str) -> MemorySource {
    match s {
        "agent_tool" => MemorySource::AgentTool,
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
    #[serde(default)]
    pub pinned: bool,
    pub id: String,
    pub content: String,
    pub source: MemorySource,
    pub created_at: String,
    pub updated_at: String,
    pub valid_until: Option<String>,
    pub origin_message_id: Option<String>,
    pub origin_conversation_id: Option<String>,
    pub source_project_id: Option<String>,
}

const USER_MEMORY_MAX_CHARS: usize = 240;
const USER_MEMORY_MAX_ITEMS: usize = 200;

const MEMORY_PROMPT_MAX_ITEMS: usize = 6;
const MEMORY_PROMPT_TOKEN_BUDGET: u32 = 200;
const MEMORY_PROMPT_ITEM_MAX_CHARS: usize = 140;

const PREFERENCE_PROMPT_TOKEN_BUDGET: u32 = 160;

/// Feedback changes search ranking by stable source identity. Only explicitly
/// scoped, relevant source/type hints belong in the model prompt. Historical
/// query text may contain personal data, so it never becomes an instruction.
pub fn build_preference_summary_for_query(
    db: &Database,
    source_scope: &[String],
    user_query: &str,
) -> Result<String, CoreError> {
    let terms = extract_query_terms(user_query);
    if terms.is_empty() || source_scope.is_empty() {
        return Ok(String::new());
    }
    let conn = db.conn();
    let mut stmt = conn.prepare_cached(
        "SELECT s.root_path,d.mime_type,
                SUM(CASE WHEN f.action IN ('upvote','pin') THEN 1 ELSE -1 END) AS score
         FROM sources s JOIN documents d ON d.source_id=s.id
         JOIN chunks c ON c.document_id=d.id JOIN feedback f ON f.chunk_id=c.id
         WHERE s.id IN (SELECT value FROM json_each(?1))
         GROUP BY s.id,d.mime_type HAVING count(*)>=3 AND score<>0
         ORDER BY abs(score) DESC, s.id, d.mime_type LIMIT 12",
    )?;
    let privacy = crate::privacy::ChatPrivacyPolicy::load(&conn)?;
    let rows = stmt.query_map([serde_json::to_string(source_scope)?], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, i64>(2)?,
        ))
    })?;
    let mut hints = Vec::new();
    for row in rows {
        let (path, mime, score) = row?;
        let name = extract_dir_name(&path);
        if text_relevance_score(name, &terms) == 0 && text_relevance_score(&mime, &terms) == 0 {
            continue;
        }
        let strength = if score > 0 {
            "Prefer"
        } else {
            "Lower confidence"
        };
        hints.push(privacy.redact_text(&format!("{strength}: {name} ({mime})")));
    }
    let bullets = budgeted_bullets(hints, PREFERENCE_PROMPT_TOKEN_BUDGET);
    Ok(if bullets.is_empty() {
        String::new()
    } else {
        format!(
            "\n## Source preferences from feedback\n\n{}",
            bullets.join("\n")
        )
    })
}

/// Zero overlap never authorizes disclosure, even for very short queries.
pub fn build_memory_summary_for_project(
    db: &Database,
    project_id: Option<&str>,
    query: &str,
) -> Result<String, CoreError> {
    let query_terms = extract_query_terms(query);
    let memories = db.personal_memories_for_agent(project_id, false)?;
    let mut ranked = memories
        .iter()
        .enumerate()
        .filter_map(|(index, memory)| {
            let score = if memory.pinned {
                i32::MAX
            } else {
                text_relevance_score(&memory.content, &query_terms)
            };
            (score > 0).then_some((score, index))
        })
        .collect::<Vec<_>>();
    ranked.sort_by_key(|&(score, _)| std::cmp::Reverse(score));
    let selected_indices = ranked
        .into_iter()
        .take(MEMORY_PROMPT_MAX_ITEMS)
        .map(|(_, idx)| idx);

    let selected_items: Vec<String> = selected_indices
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

/// Aggregate only the sources competing in the current retrieval scope.
pub(crate) fn preferred_source_ids(
    db: &Database,
    scope: &[Uuid],
    limit: usize,
) -> Result<Vec<Uuid>, CoreError> {
    let conn = db.conn();
    if !crate::learning::permissions(&conn)?.personal_memory_reads {
        return Ok(Vec::new());
    }
    let mut stmt = conn.prepare_cached(
        "SELECT d.source_id FROM feedback f
         JOIN chunks c ON c.id=f.chunk_id JOIN documents d ON c.document_id=d.id
         WHERE f.action IN ('upvote','pin') AND d.source_id IN (SELECT value FROM json_each(?1))
         GROUP BY d.source_id ORDER BY count(*) DESC,d.source_id LIMIT ?2",
    )?;
    let rows = stmt.query_map(
        rusqlite::params![serde_json::to_string(scope)?, limit],
        |row| row.get::<_, String>(0),
    )?;
    let mut ids = Vec::new();
    for row in rows {
        if let Ok(id) = Uuid::parse_str(&row?) {
            ids.push(id);
        }
    }
    Ok(ids)
}

const MEMORY_FIELDS:&str="m.id, nexa_read_history('personal',m.id,'memory.content',m.content), m.source, m.created_at, m.updated_at, m.valid_until,
    m.origin_message_id,(SELECT conversation_id FROM messages WHERE id=m.origin_message_id),m.source_project_id,
    m.pinned=1 AND m.source='manual' AND m.source_project_id IS NULL AND m.valid_until IS NULL";
fn memory_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<UserMemory> {
    Ok(UserMemory {
        pinned: row.get(9)?,
        id: row.get(0)?,
        content: row.get(1)?,
        source: parse_memory_source(&row.get::<_, String>(2)?),
        created_at: row.get(3)?,
        updated_at: row.get(4)?,
        valid_until: row.get(5)?,
        origin_message_id: row.get(6)?,
        origin_conversation_id: row.get(7)?,
        source_project_id: row.get(8)?,
    })
}
fn memory_on(conn: &Connection, id: &str) -> Result<UserMemory, CoreError> {
    conn.query_row(
        &format!("SELECT {MEMORY_FIELDS} FROM user_memories m WHERE m.id=?1"),
        [id],
        memory_from_row,
    )
    .map_err(|e| match e {
        rusqlite::Error::QueryReturnedNoRows => CoreError::NotFound(format!("UserMemory {id}")),
        other => CoreError::Database(other),
    })
}

impl Database {
    /// The owner's settings view includes historical notes for inspection and deletion.
    pub fn list_user_memories(&self) -> Result<Vec<UserMemory>, CoreError> {
        let conn = self.conn();
        let mut stmt = conn.prepare(&format!(
            "SELECT {MEMORY_FIELDS} FROM user_memories m
             ORDER BY m.valid_until IS NOT NULL, m.updated_at DESC,m.rowid DESC"
        ))?;
        let rows = stmt.query_map([], memory_from_row)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub(crate) fn personal_memories_for_agent(
        &self,
        project_id: Option<&str>,
        history: bool,
    ) -> Result<Vec<UserMemory>, CoreError> {
        let conn = self.conn();
        if !crate::learning::permissions(&conn)?.personal_memory_reads {
            return Err(CoreError::InvalidInput(
                "Reading personal memories is disabled in Settings".into(),
            ));
        }
        let privacy = crate::privacy::ChatPrivacyPolicy::load(&conn)?;
        let mut stmt=conn.prepare(&format!(
            "SELECT {MEMORY_FIELDS} FROM user_memories m
             WHERE (m.source_project_id IS ?1 OR (m.source_project_id IS NULL AND m.source<>'auto_extracted'))
             AND (m.valid_until IS NULL OR ?2)
             ORDER BY m.updated_at DESC,m.rowid DESC"
        ))?;
        let mut notes = Vec::new();
        for row in stmt.query_map(params![project_id, history], memory_from_row)? {
            let mut note = row?;
            // Authored notes stay intact on disk. Protect the agent copy.
            if note.source == MemorySource::Manual {
                note.content = privacy.redact_text(&note.content);
            }
            notes.push(note);
        }
        Ok(notes)
    }

    pub(crate) fn agent_memory_change(
        &self,
        conversation_id: Option<&str>,
        turn_id: Option<&str>,
        id: Option<&str>,
        content: Option<&str>,
    ) -> Result<Option<UserMemory>, CoreError> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        if !crate::learning::permissions(&tx)?.personal_memory_writes {
            return Err(CoreError::InvalidInput(
                "Agent changes to personal memories are disabled in Settings".into(),
            ));
        }
        let project = conversation_id
            .map(|conversation| {
                tx.query_row(
                    "SELECT project_id FROM conversations WHERE id=?1 AND archived_at IS NULL",
                    [conversation],
                    |r| r.get::<_, Option<String>>(0),
                )
            })
            .transpose()?
            .flatten();
        if let Some(id) = id {
            let visible: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM user_memories WHERE id=?1 AND pinned=0
                    AND source_project_id IS ?2 AND valid_until IS NULL)",
                params![id, project],
                |r| r.get(0),
            )?;
            if !visible {
                return Err(CoreError::NotFound(format!("UserMemory {id}")));
            }
        }
        let Some(content) = content else {
            Self::delete_user_memory_on(
                &tx,
                id.ok_or_else(|| CoreError::InvalidInput("Missing memory ID".into()))?,
            )?;
            tx.commit()?;
            return Ok(None);
        };
        let origin = if let (Some(conversation), Some(turn)) = (conversation_id, turn_id) {
            let (id,root)=tx.query_row(
                "SELECT m.id,m.content FROM conversation_turns t JOIN messages m ON m.id=t.user_message_id
                 WHERE t.id=?1 AND t.conversation_id=?2 AND m.conversation_id=?2 AND t.launch_project_id IS ?3",
                params![turn,conversation,project],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?)))?;
            if crate::learning::excludes_memory(&root) {
                return Err(CoreError::InvalidInput(
                    "This request excludes memory storage".into(),
                ));
            }
            Some(id)
        } else {
            None
        };
        let id = if let Some(id) = id {
            let normalized = validate_user_memory_content(content)?;
            tx.execute(
                "UPDATE user_memories SET source='agent_tool',content=?2,
                origin_message_id=CASE WHEN source='manual' THEN NULL ELSE ?3 END,
                updated_at=datetime('now'),fact_key=NULL WHERE id=?1",
                params![id, normalized, origin],
            )?;
            id.to_owned()
        } else {
            let id = Self::insert_user_memory(&tx, content, MemorySource::AgentTool)?;
            tx.execute(
                "UPDATE user_memories SET origin_message_id=?2,source_project_id=?3 WHERE id=?1",
                params![id, origin, project],
            )?;
            id
        };
        let memory = memory_on(&tx, &id)?;
        tx.commit()?;
        Ok(Some(memory))
    }

    /// Create a new user memory note (manual source).
    pub fn create_user_memory(&self, content: &str) -> Result<UserMemory, CoreError> {
        self.create_user_memory_with_source(content, MemorySource::Manual)
    }

    /// Only the owner-facing settings path may create a standing preference.
    /// The normal memory permission and redaction policy still govern reads.
    pub fn create_user_preference(&self, content: &str) -> Result<UserMemory, CoreError> {
        let normalized = validate_user_memory_content(content)?;
        let id = Uuid::new_v4().to_string();
        let conn = self.conn();
        conn.execute(
            "INSERT INTO user_memories(id,content,source,pinned) VALUES
            (?1,nexa_seal_history('personal',?1,'memory.content',?2),'manual',1)",
            params![&id, normalized],
        )?;
        memory_on(&conn, &id)
    }

    /// Create a new user memory note with explicit source.
    pub fn create_user_memory_with_source(
        &self,
        content: &str,
        source: MemorySource,
    ) -> Result<UserMemory, CoreError> {
        let conn = self.conn();
        let id = Self::insert_user_memory(&conn, content, source)?;
        memory_on(&conn, &id)
    }

    pub(crate) fn insert_user_memory(
        conn: &rusqlite::Connection,
        content: &str,
        source: MemorySource,
    ) -> Result<String, CoreError> {
        let normalized = validate_user_memory_content(content)?;

        let id = Uuid::new_v4().to_string();

        let count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM user_memories WHERE valid_until IS NULL",
            [],
            |row| row.get(0),
        )?;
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
        // Authenticate the old owner-bound value first. A missing host key
        // must never silently replace a protected preference with plaintext.
        memory_on(&conn, id)?;
        let affected = conn.execute(
            "UPDATE user_memories
             SET content = CASE WHEN pinned THEN nexa_seal_history('personal',id,'memory.content',?2) ELSE ?2 END, updated_at = datetime('now'),source='manual',
                 origin_message_id=NULL,fact_key=NULL
             WHERE id = ?1",
            rusqlite::params![id, &normalized],
        )?;
        if affected == 0 {
            return Err(CoreError::NotFound(format!("UserMemory {id}")));
        }
        memory_on(&conn, id)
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
        .into_iter()
        .filter(|term| {
            !matches!(
                term.as_str(),
                "the"
                    | "of"
                    | "to"
                    | "is"
                    | "for"
                    | "my"
                    | "me"
                    | "it"
                    | "you"
                    | "in"
                    | "on"
                    | "an"
                    | "and"
                    | "or"
                    | "are"
                    | "please"
                    | "this"
                    | "that"
                    | "how"
                    | "what"
                    | "can"
                    | "我的"
                    | "请问"
                    | "帮我"
                    | "如何"
                    | "一下"
                    | "什么"
            )
        })
        .collect()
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
        let matches_term = if term.starts_with(crate::lexical::is_unsegmented_script) {
            term.chars().count() > 1 && haystack.contains(term)
        } else {
            haystack
                .split(|c: char| !c.is_alphanumeric() && c != '_' && c != '-')
                .any(|token| token == term)
        };
        if matches_term {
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
    fn feedback_stays_in_the_selected_source_even_with_identical_directory_names() {
        let db = Database::open_memory().unwrap();
        let a = setup_source_with_chunks(&db, "/a/docs");
        let b = setup_source_with_chunks(&db, "/b/docs");
        let source = |path: &str| {
            let id: String = db
                .conn()
                .query_row("SELECT id FROM sources WHERE root_path=?1", [path], |r| {
                    r.get(0)
                })
                .unwrap();
            Uuid::parse_str(&id).unwrap()
        };
        let (a_id, b_id) = (source("/a/docs"), source("/b/docs"));
        assert!(preferred_source_ids(&db, &[a_id, b_id], 5)
            .unwrap()
            .is_empty());
        for query in ["private A", "private B", "private C"] {
            db.add_feedback(&a[0], query, FeedbackAction::Upvote)
                .unwrap();
        }
        db.add_feedback(&b[0], "private", FeedbackAction::Downvote)
            .unwrap();
        assert_eq!(preferred_source_ids(&db, &[a_id, b_id], 5).unwrap(), [a_id]);
        assert!(preferred_source_ids(&db, &[b_id], 5).unwrap().is_empty());
        let scope = [a_id.to_string()];
        let hints = build_preference_summary_for_query(&db, &scope, "docs").unwrap();
        assert!(hints.contains("docs") && !hints.contains("private"));
        assert!(build_preference_summary_for_query(&db, &scope, "Mars")
            .unwrap()
            .is_empty());
        assert!(
            build_preference_summary_for_query(&db, &[b_id.to_string()], "docs")
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn standing_preference_is_owner_only_and_respects_personal_memory_reads() {
        let db = Database::open_memory().unwrap();
        let pref = db
            .create_user_preference("Answer with metric units")
            .unwrap();
        assert!(pref.pinned);
        assert!(build_memory_summary_for_project(&db, None, "Mercury")
            .unwrap()
            .contains("metric units"));
        assert!(db
            .agent_memory_change(None, None, Some(&pref.id), Some("replace it"))
            .is_err());
        assert!(
            db.update_user_memory(&pref.id, "Use metric units")
                .unwrap()
                .pinned
        );
        db.delete_user_memory(&pref.id).unwrap();
        assert!(db.list_user_memories().unwrap().is_empty());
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
    fn personal_memory_requires_relevance_and_permission() {
        let db = Database::open_memory().unwrap();
        db.create_user_memory("My name is Alex.").unwrap();
        for q in ["", "?", "what is the weather?", "he", "请问天气如何"] {
            assert!(build_memory_summary_for_project(&db, None, q)
                .unwrap()
                .is_empty());
        }
        assert!(build_memory_summary_for_project(&db, None, "my name")
            .unwrap()
            .contains("Alex"));
        let config = crate::app_settings::AppConfig {
            personal_memory_reads: false,
            ..Default::default()
        };
        db.save_app_config(&config).unwrap();
        assert!(build_memory_summary_for_project(&db, None, "my name").is_err());
        assert_eq!(db.list_user_memories().unwrap().len(), 1);
    }

    #[test]
    fn test_build_memory_summary_for_query_is_progressive() {
        let db = Database::open_memory().expect("open_memory");

        db.create_user_memory("Old memory one.").unwrap();
        db.create_user_memory("Another unrelated memory.").unwrap();
        db.create_user_memory("Preferred language is Chinese.")
            .unwrap();

        let summary =
            build_memory_summary_for_project(&db, None, "language preference for this answer")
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
    fn long_term_memory_preserves_matches_near_the_end() {
        let db = Database::open_memory().unwrap();
        db.create_user_memory(&format!(
            "{} My preferred export is Parquet.",
            "a ".repeat(80)
        ))
        .unwrap();
        db.create_user_memory("An unrelated fact.").unwrap();
        let summary = build_memory_summary_for_project(&db, None, "Parquet").unwrap();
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
