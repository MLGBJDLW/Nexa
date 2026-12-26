//! Message-level feedback + learned-success retrieval loop.
//!
//! This module complements the chunk-level `feedback` module by capturing
//! signals at the **message** level:
//!
//! 1. `message_feedback` — per-message thumbs up/down/cleared, persisted so
//!    it survives across sessions and can power analytics.
//! 2. `learned_successes` — distilled (user_query, response_summary) pairs
//!    derived from upvoted turns. They hold an embedding of the user query
//!    and are retrieved by cosine similarity when a new user message comes
//!    in, to inject a few-shot "here's something you've handled well
//!    before" section into the system prompt.

use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use tracing::warn;
use uuid::Uuid;

use crate::db::Database;
use crate::embed::{blob_to_vector, cosine_similarity, vector_to_blob, EmbedderConfig};
use crate::error::CoreError;
use crate::llm::{CompletionRequest, LlmProvider, Message, ProviderType, Role};
use crate::privacy::ChatPrivacyPolicy;
use std::time::Duration;

// ── Types ────────────────────────────────────────────────────────────

/// Persisted message-level feedback row.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageFeedback {
    pub id: String,
    pub message_id: String,
    pub conversation_id: String,
    /// `+1` = upvote, `-1` = downvote, `0` = cleared/unset (row kept for history).
    pub rating: i32,
    pub note: Option<String>,
    pub created_at: String,
}

/// Distilled (user_query → response_summary) example derived from a
/// positively-rated assistant turn.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LearnedSuccess {
    pub id: String,
    pub user_query: String,
    pub response_summary: String,
    pub source_message_id: String,
    pub created_at: String,
}

/// Hard cap on distilled text so the injected few-shot stays compact.
pub const LEARNED_TEXT_MAX_CHARS: usize = 500;

/// Truncate a free-form string to a safe, char-boundary-respecting length.
pub fn distill_text(text: &str, max_chars: usize) -> String {
    let trimmed = text.trim();
    if trimmed.chars().count() <= max_chars {
        return trimmed.to_string();
    }
    let mut out = String::with_capacity(max_chars * 4);
    for (i, ch) in trimmed.chars().enumerate() {
        if i >= max_chars {
            break;
        }
        out.push(ch);
    }
    out.push('…');
    out
}

/// Maximum retries for transient / rate-limited errors during LLM distillation.
const DISTILL_LLM_MAX_RETRIES: u32 = 1;

/// LLM-powered distillation for a learned-success response summary.
///
/// Uses a short, targeted system prompt to compress `text` into ≤`max_chars`
/// characters while preserving retrieval-relevant keywords. On any error,
/// empty response, rate-limit exhaustion, or transient failure exceeding the
/// retry budget, falls back to the cheap character-truncation path
/// ([`distill_text`]) so the caller always gets a usable summary.
///
/// The returned string is defensively char-truncated to `max_chars` so the
/// length contract holds even if the model ignores the instruction.
async fn distill_text_llm(
    provider: &dyn LlmProvider,
    model: &str,
    provider_type: Option<ProviderType>,
    text: &str,
    max_chars: usize,
) -> String {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    // Skip the LLM round-trip when already short enough.
    if trimmed.chars().count() <= max_chars {
        return trimmed.to_string();
    }

    let system_prompt = format!(
        "You are a retrieval-oriented summarizer. Summarize the user's intent and the \
         assistant's solution in at most {max_chars} characters. Keep keywords that aid \
         retrieval. No prose, no pleasantries, no preamble — output the summary only."
    );

    let request = CompletionRequest {
        model: model.to_string(),
        messages: vec![
            Message::text(Role::System, system_prompt),
            Message::text(Role::User, format!("Summarize this:\n\n{}", trimmed)),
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

    let mut retry_count = 0u32;
    loop {
        match provider.complete(&request).await {
            Ok(response) => {
                let body = response.content.trim();
                if body.is_empty() {
                    return distill_text(text, max_chars);
                }
                return distill_text(body, max_chars);
            }
            Err(CoreError::RateLimited { retry_after_secs }) => {
                retry_count += 1;
                if retry_count > DISTILL_LLM_MAX_RETRIES {
                    warn!(
                        "distill_text_llm: rate limited after {} retries, falling back to char truncation",
                        DISTILL_LLM_MAX_RETRIES
                    );
                    return distill_text(text, max_chars);
                }
                let wait = if retry_after_secs > 0 {
                    retry_after_secs
                } else {
                    2u64.pow(retry_count)
                };
                tokio::time::sleep(std::time::Duration::from_secs(wait)).await;
            }
            Err(CoreError::TransientLlm(_)) => {
                retry_count += 1;
                if retry_count > DISTILL_LLM_MAX_RETRIES {
                    warn!(
                        "distill_text_llm: transient error after {} retries, falling back",
                        DISTILL_LLM_MAX_RETRIES
                    );
                    return distill_text(text, max_chars);
                }
                let wait = 2u64.pow(retry_count - 1);
                tokio::time::sleep(std::time::Duration::from_secs(wait)).await;
            }
            Err(_) => {
                warn!("distill_text_llm: non-retryable error, falling back");
                return distill_text(text, max_chars);
            }
        }
    }
}

/// Interpret explicit prohibitions before applying any positive learning rule.
/// Quoted examples fail closed here too. Only the learning copy is affected.
pub fn excludes_memory(text: &str) -> bool {
    let lower = text.to_lowercase().replace('’', "'");
    let compact = lower.split_whitespace().collect::<String>();
    [
        "不要记住",
        "不要記住",
        "别记住",
        "別記住",
        "不用记住",
        "不用記住",
        "不要记忆",
        "不要記憶",
        "不要保存",
        "别保存",
        "不要记录",
        "不要紀錄",
        "不要写入记忆",
        "不要寫入記憶",
        "不要储存",
        "不要儲存",
        "不要留存",
        "donotremember",
        "don'tremember",
        "dontremember",
        "neverremember",
        "donotmemorize",
        "don'tmemorize",
        "donotsave",
        "don'tsave",
        "donotstore",
        "don'tstore",
        "offtherecord",
        "forgetthis",
        "覚えないで",
        "記憶しないで",
        "保存しないで",
        "기억하지마",
        "저장하지마",
        "norecuerdes",
        "noguardes",
        "nepasretenir",
        "neretienspas",
        "nemémorisepas",
        "nichtmerken",
        "nichtbehalten",
        "nichtspeichern",
        "nãolembre",
        "nãoguarde",
        "незапоминай",
    ]
    .iter()
    .any(|phrase| compact.contains(phrase))
}

/// Settings are checked in the same SQLite snapshot as each pending write.
#[derive(Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct LearningPermissions {
    pub personal_memory_reads: bool,
    pub personal_memory_writes: bool,
    pub auto_memory_extraction: bool,
    pub feedback_learning: bool,
}

impl Default for LearningPermissions {
    fn default() -> Self {
        Self {
            personal_memory_reads: true,
            personal_memory_writes: true,
            auto_memory_extraction: true,
            feedback_learning: true,
        }
    }
}

pub(crate) fn permissions(conn: &rusqlite::Connection) -> Result<LearningPermissions, CoreError> {
    let stored: Option<String> = conn
        .query_row(
            "SELECT value FROM app_config WHERE key='app_config'",
            [],
            |r| r.get(0),
        )
        .optional()?;
    Ok(stored
        .map(|json| serde_json::from_str(&json))
        .transpose()?
        .unwrap_or_default())
}

/// Embedder identity includes preprocessing and dimensions in addition to the
/// model. A local model replaced in-place must invalidate its previous vectors.
fn learning_space(config: &EmbedderConfig) -> Result<(String, usize), CoreError> {
    let (model, dimensions) = crate::vector_store::embedding_space(config)?;
    let local = if config.provider == "local" {
        let path = if config.model_path.is_empty() {
            crate::embed::default_model_dir_for(&config.local_embedding_model())?
        } else {
            std::path::PathBuf::from(&config.model_path)
        };
        Some(["model.onnx", "tokenizer.json"].map(|file| {
            std::fs::metadata(path.join(file))
                .ok()
                .map(|m| (m.len(), m.modified().ok()))
        }))
    } else {
        None
    };
    let identity = serde_json::to_vec(&(
        "feedback-query-v1",
        model,
        dimensions,
        &config.connection_id,
        &config.model_path,
        local,
    ))?;
    Ok((blake3::hash(&identity).to_hex().to_string(), dimensions))
}

/// A fresh row ID is the generation token. Neither completing distillation nor
/// retrying an embedding can re-create a withdrawn or later re-rated example.
pub struct FeedbackCapture {
    pub id: String,
    pub conversation_id: String,
    pub connection_id: Option<String>,
    pub project_id: Option<String>,
    response: String,
}

impl FeedbackCapture {
    pub async fn summarize(
        &self,
        db: &Database,
        llm: &dyn LlmProvider,
        model: &str,
        provider_type: ProviderType,
    ) -> Result<(), CoreError> {
        let lease = db.privacy_lease(&tokio_util::sync::CancellationToken::new())?;
        let current: bool = db.conn().query_row(
            "SELECT EXISTS(SELECT 1 FROM learned_successes l JOIN messages m ON m.id=l.source_message_id
             JOIN conversations c ON c.id=m.conversation_id
             WHERE l.id=?1 AND c.archived_at IS NULL AND c.agent_config_id IS ?2 AND c.project_id IS ?3)",
             params![self.id,self.connection_id,self.project_id], |r|r.get(0))?;
        if !current {
            return Ok(());
        }
        let summary = tokio::select! {
            biased;
            _ = lease.cancelled() => return Ok(()),
            result = tokio::time::timeout(Duration::from_secs(15),lease.scope(distill_text_llm(
                llm, model, Some(provider_type), &self.response, LEARNED_TEXT_MAX_CHARS,
            ))) => match result { Ok(summary)=>summary,Err(_)=>return Ok(()) },
        };
        lease.ensure_current()?;
        db.conn().execute(
            "UPDATE learned_successes SET response_summary=?2 WHERE id=?1",
            params![self.id, summary],
        )?;
        Ok(())
    }
}

// ── Database methods ─────────────────────────────────────────────────

impl Database {
    /// Resolve on the user root so an interaction or checkpoint continuation
    /// cannot implicitly opt the original request back into personalization.
    pub fn turn_skips_personal_memory(&self, turn: &str) -> Result<bool, CoreError> {
        Ok(self.conn().query_row(
            "SELECT EXISTS(SELECT 1 FROM conversation_turns t JOIN messages m ON m.id=t.user_message_id
              WHERE t.id=?1 AND CASE WHEN json_valid(m.artifacts_json)
               THEN json_extract(m.artifacts_json,'$.skipPersonalMemory')=1 ELSE 0 END)",
            [turn], |r|r.get(0))?)
    }

    /// Upsert message-level feedback for `message_id`.
    ///
    /// `rating = 0` clears the signal but keeps the row (so we preserve a
    /// history of "user was unsure"). Re-clicking the same button with a
    /// different rating overwrites the previous value.
    pub fn set_message_feedback(
        &self,
        message_id: &str,
        conversation_id: &str,
        rating: i32,
        note: Option<&str>,
    ) -> Result<MessageFeedback, CoreError> {
        if !(-1..=1).contains(&rating) {
            return Err(CoreError::InvalidInput("Invalid message rating".into()));
        }
        self.conn()
            .query_row(
                "INSERT INTO message_feedback(id,message_id,conversation_id,rating,note,created_at)
             SELECT ?1,id,conversation_id,?4,?5,?6 FROM messages
             WHERE id=?2 AND conversation_id=?3 AND role='assistant'
             ON CONFLICT(message_id) DO UPDATE SET rating=excluded.rating, note=excluded.note,
                conversation_id=excluded.conversation_id
             RETURNING id,created_at",
                params![
                    Uuid::new_v4().to_string(),
                    message_id,
                    conversation_id,
                    rating,
                    note,
                    chrono::Utc::now().to_rfc3339()
                ],
                |row| {
                    Ok(MessageFeedback {
                        id: row.get(0)?,
                        message_id: message_id.to_string(),
                        conversation_id: conversation_id.to_string(),
                        rating,
                        note: note.map(str::to_string),
                        created_at: row.get(1)?,
                    })
                },
            )
            .map_err(Into::into)
    }

    /// Fetch the current feedback row for a message, if any.
    pub fn get_message_feedback(
        &self,
        message_id: &str,
    ) -> Result<Option<MessageFeedback>, CoreError> {
        let conn = self.conn();
        let row = conn
            .query_row(
                "SELECT id, message_id, conversation_id, rating, note, created_at
                 FROM message_feedback WHERE message_id = ?1",
                params![message_id],
                |row| {
                    Ok(MessageFeedback {
                        id: row.get(0)?,
                        message_id: row.get(1)?,
                        conversation_id: row.get(2)?,
                        rating: row.get(3)?,
                        note: row.get(4)?,
                        created_at: row.get(5)?,
                    })
                },
            )
            .optional()?;
        Ok(row)
    }

    /// List recent upvotes, newest first.
    pub fn list_positive_recent(&self, limit: usize) -> Result<Vec<MessageFeedback>, CoreError> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT id, message_id, conversation_id, rating, note, created_at
             FROM message_feedback
             WHERE rating > 0
             ORDER BY created_at DESC
             LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit as i64], |row| {
            Ok(MessageFeedback {
                id: row.get(0)?,
                message_id: row.get(1)?,
                conversation_id: row.get(2)?,
                rating: row.get(3)?,
                note: row.get(4)?,
                created_at: row.get(5)?,
            })
        })?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    /// Count message-level feedback entries over the last `days` days,
    /// returning `(positive, total_non_zero)`.
    pub fn count_message_feedback_recent(&self, days: u32) -> Result<(i64, i64), CoreError> {
        let conn = self.conn();
        let cutoff = format!("-{days} days");
        let positive: i64 = conn.query_row(
            "SELECT COUNT(*) FROM message_feedback
             WHERE rating > 0 AND created_at >= datetime('now', ?1)",
            params![cutoff],
            |row| row.get(0),
        )?;
        let total: i64 = conn.query_row(
            "SELECT COUNT(*) FROM message_feedback
             WHERE rating != 0 AND created_at >= datetime('now', ?1)",
            params![cutoff],
            |row| row.get(0),
        )?;
        Ok((positive, total))
    }

    /// Reserve the generation before calling any model. The displayed answer
    /// must be the final answer of a successful turn. Never pair a control
    /// message, replayed context or a neighboring turn with this answer.
    pub fn begin_feedback_capture(
        &self,
        assistant_id: &str,
    ) -> Result<Option<FeedbackCapture>, CoreError> {
        let Ok((space, _)) = learning_space(&self.get_embedder_config()?) else {
            return Ok(None);
        };
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        if !permissions(&tx)?.feedback_learning {
            return Ok(None);
        }
        let Some((conversation_id, connection_id, project_id, root_id, query, response)) = tx.query_row(
            &format!(
                "WITH roots AS NOT MATERIALIZED (SELECT id,conversation_id,content FROM messages WHERE {}
                     AND CASE WHEN json_valid(artifacts_json) THEN COALESCE(json_extract(artifacts_json,'$.skipPersonalMemory'),0)<>1 ELSE 1 END)
                 SELECT c.id, CASE WHEN r.provider=c.provider AND r.model=c.model AND json_valid(r.artifacts_json)
                     AND json_extract(r.artifacts_json,'$.runtimeSession.config.metadata.agentConfigId')=c.agent_config_id
                     THEN c.agent_config_id END, c.project_id, u.id, u.content, a.content
                 FROM conversation_turns t
                 JOIN conversations c ON c.id=t.conversation_id
                 LEFT JOIN agent_task_runs r ON r.turn_id=t.id AND r.conversation_id=c.id AND r.user_message_id=t.user_message_id
                 JOIN roots u ON u.id=t.user_message_id AND u.conversation_id=c.id
                 JOIN messages a ON a.id=t.assistant_message_id AND a.conversation_id=c.id
                 JOIN message_feedback f ON f.message_id=a.id AND f.conversation_id=c.id
                 WHERE a.id=?1 AND a.role='assistant' AND f.rating=1
                   AND t.status IN ('success','completed') AND t.launch_project_id IS c.project_id
                   AND c.parent_conversation_id IS NULL AND c.id NOT GLOB 'fast-control-*' AND c.archived_at IS NULL
                   AND NOT EXISTS (SELECT 1 FROM learned_successes WHERE source_message_id=a.id)",
                crate::conversation::ROOT_PREDICATE
            ),
            [assistant_id], |r| Ok((r.get::<_,String>(0)?,r.get::<_,Option<String>>(1)?,r.get::<_,Option<String>>(2)?,
                r.get::<_,String>(3)?,r.get::<_,String>(4)?,r.get::<_,String>(5)?)),
        ).optional()? else { return Ok(None) };
        if query.trim().is_empty() || response.trim().is_empty() || excludes_memory(&query) {
            return Ok(None);
        }
        let id = Uuid::new_v4().to_string();
        let response = distill_text(&response, 8_000);
        // The chat-store projection masks the full user text before clipping
        // the search copy. Nothing from the raw input leaves this transaction.
        tx.execute(
            "INSERT INTO learned_successes
             (id,user_query,response_summary,source_message_id,root_message_id,source_project_id,embedding_space)
             VALUES (?1,?2,?3,?4,?5,?6,?7)",
            params![id,query,distill_text(&response, LEARNED_TEXT_MAX_CHARS),assistant_id,root_id,project_id,space],
        )?;
        tx.commit()?;
        Ok(Some(FeedbackCapture {
            id,
            conversation_id,
            connection_id,
            project_id,
            response,
        }))
    }

    /// Retry at most one positive example per successful turn or rating.
    /// The retry timestamp doubles as a short lease across restarts. A pending
    /// row is never sent to a newly selected embedding endpoint.
    pub fn index_feedback_example(&self, project_id: Option<&str>) -> Result<bool, CoreError> {
        if !self.conn().query_row(
            "SELECT EXISTS(SELECT 1 FROM learned_successes WHERE source_project_id IS ?1 AND query_embedding IS NULL
             AND (retry_after IS NULL OR retry_after <= unixepoch()))", [project_id], |row| row.get::<_,bool>(0),
        )? { return Ok(false); }
        let config = self.runtime_embedder_config()?;
        let (space, dimensions) = learning_space(&config)?;
        let claimed = self.conn().query_row(
            "UPDATE learned_successes SET retry_after=unixepoch()+300 WHERE id=(
               SELECT l.id FROM learned_successes l JOIN message_feedback f ON f.message_id=l.source_message_id
               JOIN conversations c ON c.id=f.conversation_id
               WHERE l.source_project_id IS ?1 AND l.embedding_space=?2 AND l.query_embedding IS NULL
                 AND (l.retry_after IS NULL OR l.retry_after<=unixepoch()) AND f.rating=1
                 AND c.archived_at IS NULL AND c.project_id IS ?1 ORDER BY l.retry_after LIMIT 1
             ) RETURNING id,user_query",
            params![project_id,space], |r| Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?)),
        ).optional()?;
        let Some((id, query)) = claimed else {
            return Ok(false);
        };
        let embedder = crate::embed::create_embedder(&config)?;
        if embedder.dimensions() != dimensions
            || !self.conn().query_row(
                "SELECT EXISTS(SELECT 1 FROM learned_successes WHERE id=?1)",
                [&id],
                |row| row.get::<_, bool>(0),
            )?
            || learning_space(&self.get_embedder_config()?)?.0 != space
        {
            return Ok(false);
        }
        let vector = embedder.embed(&query)?;
        if vector.len() != dimensions {
            return Ok(false);
        }
        self.update_learned_success_embedding(&id, &vector)
    }

    fn update_learned_success_embedding(
        &self,
        id: &str,
        embedding: &[f32],
    ) -> Result<bool, CoreError> {
        if embedding.iter().any(|v| !v.is_finite()) || embedding.iter().all(|v| *v == 0.0) {
            return Ok(false);
        }
        Ok(self.conn().execute(
            "UPDATE learned_successes SET query_embedding=?2,retry_after=NULL
             WHERE id=?1 AND EXISTS(SELECT 1 FROM message_feedback WHERE message_id=source_message_id AND rating=1)",
            params![id,vector_to_blob(embedding)],
        )?==1)
    }

    fn feedback_candidates(
        &self,
        project_id: Option<&str>,
        space: &str,
        dimensions: usize,
    ) -> Result<Vec<(LearnedSuccess, Vec<f32>)>, CoreError> {
        // At most 2 MiB of vectors, including very wide custom embeddings.
        let limit = (524_288 / dimensions.max(1)).clamp(1, 128);
        let conn = self.conn();
        let mut stmt=conn.prepare_cached(
            "SELECT l.id,l.user_query,l.response_summary,l.source_message_id,l.created_at,l.query_embedding
             FROM learned_successes l JOIN message_feedback f ON f.message_id=l.source_message_id
             JOIN conversations c ON c.id=f.conversation_id
             WHERE l.source_project_id IS ?1 AND l.embedding_space=?2 AND l.query_embedding IS NOT NULL
               AND f.rating=1 AND c.archived_at IS NULL AND c.project_id IS ?1
               AND length(l.query_embedding)=?3
             ORDER BY l.created_at DESC LIMIT ?4",
        )?;
        let rows = stmt.query_map(params![project_id, space, dimensions * 4, limit], |r| {
            let bytes: Vec<u8> = r.get(5)?;
            Ok((
                LearnedSuccess {
                    id: r.get(0)?,
                    user_query: r.get(1)?,
                    response_summary: r.get(2)?,
                    source_message_id: r.get(3)?,
                    created_at: r.get(4)?,
                },
                blob_to_vector(&bytes),
            ))
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
}

pub const LEARNED_SIMILARITY_THRESHOLD: f32 = 0.7;

type RankedSuccesses = Vec<(LearnedSuccess, f32)>;

/// A cold runtime or slow API must never hold up an agent turn indefinitely.
/// The permit stays with the worker after a timeout, bounding outstanding work
/// even if a synchronous embedding backend cannot cancel its current request.
pub async fn retrieve_similar_successes(
    db: &Database,
    project_id: Option<&str>,
    query: &str,
    top_k: usize,
) -> Result<RankedSuccesses, CoreError> {
    static WORKERS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
    const BUDGET: Duration = Duration::from_millis(450);
    if top_k == 0 || query.trim().is_empty() || excludes_memory(query) {
        return Ok(Vec::new());
    }
    if !db.conn().query_row(
        "SELECT EXISTS(SELECT 1 FROM learned_successes WHERE source_project_id IS ?1 AND query_embedding IS NOT NULL)",
        [project_id], |r|r.get::<_,bool>(0),
    )? {return Ok(Vec::new());}
    let Ok(permit) = WORKERS.try_acquire() else {
        return Ok(Vec::new());
    };
    let db = db.clone();
    let project = project_id.map(str::to_owned);
    let query = query.to_owned();
    let deadline = std::time::Instant::now() + BUDGET;
    let work = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        retrieve_feedback(&db, project.as_deref(), &query, top_k, deadline)
    });
    match tokio::time::timeout(BUDGET, work).await {
        Ok(Ok(result)) => result,
        _ => Ok(Vec::new()),
    }
}

fn retrieve_feedback(
    db: &Database,
    project_id: Option<&str>,
    query: &str,
    top_k: usize,
    deadline: std::time::Instant,
) -> Result<RankedSuccesses, CoreError> {
    let config = db.runtime_embedder_config()?;
    let (space, dimensions) = learning_space(&config)?;
    let privacy = {
        let conn = db.conn();
        let policy = permissions(&conn)?;
        if !policy.personal_memory_reads || !policy.feedback_learning || !conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM learned_successes l
             JOIN message_feedback f ON f.message_id=l.source_message_id JOIN conversations c ON c.id=f.conversation_id
             WHERE l.source_project_id IS ?1 AND l.embedding_space=?2 AND l.query_embedding IS NOT NULL
               AND f.rating=1 AND c.project_id IS ?1 AND c.archived_at IS NULL)",
            params![project_id,space], |r|r.get::<_,bool>(0),
        )? {return Ok(Vec::new());}
        ChatPrivacyPolicy::load(&conn)?
    };
    let embedder = crate::embed::create_embedder(&config)?;
    let projected = distill_text(&privacy.redact_text(query), LEARNED_TEXT_MAX_CHARS);
    if embedder.dimensions() != dimensions
        || projected.is_empty()
        || db.privacy_revision()? != privacy.revision()
        || learning_space(&db.get_embedder_config()?)?.0 != space
        || std::time::Instant::now() >= deadline
    {
        return Ok(Vec::new());
    }
    let vector = embedder.embed_query(&projected)?;
    if vector.len() != dimensions
        || std::time::Instant::now() >= deadline
        || db.privacy_revision()? != privacy.revision()
        || learning_space(&db.get_embedder_config()?)?.0 != space
    {
        return Ok(Vec::new());
    }
    // Load after embedding so withdrawals while the model ran are respected.
    let candidates = db.feedback_candidates(project_id, &space, dimensions)?;
    Ok(rank_learned_successes(candidates, &vector, top_k))
}

fn rank_learned_successes(
    candidates: Vec<(LearnedSuccess, Vec<f32>)>,
    query_embedding: &[f32],
    top_k: usize,
) -> Vec<(LearnedSuccess, f32)> {
    let mut scored: Vec<(LearnedSuccess, f32)> = candidates
        .into_iter()
        .filter_map(|(row, emb)| {
            if emb.len() != query_embedding.len() {
                return None;
            }
            let sim = cosine_similarity(query_embedding, &emb);
            if sim >= LEARNED_SIMILARITY_THRESHOLD {
                Some((row, sim))
            } else {
                None
            }
        })
        .collect();
    scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    scored.truncate(top_k);
    scored
}

/// Build the "Learned Successes" prompt section from retrieved examples.
///
/// Returns an empty string when `successes` is empty so the caller can just
/// feed it into the existing system-prompt builder (which skips empty
/// sections).
pub fn build_learned_successes_section(successes: &[(LearnedSuccess, f32)]) -> String {
    if successes.is_empty() {
        return String::new();
    }
    let mut out = String::from(
        "## Learned Successes (from past positive feedback)\n\
         Here are similar queries you've handled well before:\n",
    );
    for (s, _score) in successes {
        out.push_str("- Q: ");
        out.push_str(&s.user_query);
        out.push_str(" → A: ");
        out.push_str(&s.response_summary);
        out.push('\n');
    }
    out
}

// ── Tests ────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::{CompletionResponse, FinishReason, Usage};
    use async_trait::async_trait;
    use futures::stream;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    fn open_db_with_conv_and_msgs() -> (Database, String, String, String) {
        let db = Database::open_memory().expect("open_memory");
        let conv_id = Uuid::new_v4().to_string();
        let user_id = Uuid::new_v4().to_string();
        let asst_id = Uuid::new_v4().to_string();
        {
            let conn = db.conn();
            conn.execute(
                "INSERT INTO conversations (id, title, provider, model, system_prompt)
                 VALUES (?1, 'T', 'openai', 'gpt-4o-mini', '')",
                params![&conv_id],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO messages (id, conversation_id, role, content, sort_order)
                 VALUES (?1, ?2, 'user', 'How do I sort a Rust vector?', 1)",
                params![&user_id, &conv_id],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO messages (id, conversation_id, role, content, sort_order)
                 VALUES (?1, ?2, 'assistant', 'Use Vec::sort or sort_by.', 2)",
                params![&asst_id, &conv_id],
            )
            .unwrap();
        }
        let turn = db
            .create_conversation_turn(&conv_id, &user_id, None)
            .unwrap();
        db.finalize_conversation_turn(&turn.id, "success", Some(&asst_id), None)
            .unwrap();
        (db, conv_id, user_id, asst_id)
    }

    #[test]
    fn set_feedback_upsert_and_get() {
        let (db, conv_id, _u, asst_id) = open_db_with_conv_and_msgs();

        let fb1 = db
            .set_message_feedback(&asst_id, &conv_id, 1, Some("great"))
            .unwrap();
        assert_eq!(fb1.rating, 1);

        let fb2 = db
            .set_message_feedback(&asst_id, &conv_id, -1, None)
            .unwrap();
        assert_eq!(fb2.id, fb1.id, "re-click should overwrite, not insert");
        assert_eq!(fb2.rating, -1);

        let got = db.get_message_feedback(&asst_id).unwrap().unwrap();
        assert_eq!(got.rating, -1);
    }

    #[test]
    fn learning_uses_the_turn_root_and_withdrawal_invalidates_late_work() {
        let (db, c, u, a) = open_db_with_conv_and_msgs();
        db.conn()
            .execute(
                "INSERT INTO messages(id,conversation_id,role,content,sort_order,artifacts_json)
             VALUES ('control',?1,'user','secret control',2,'{\"kind\":\"questionResponse\"}')",
                [&c],
            )
            .unwrap();
        assert!(db.set_message_feedback(&a, "wrong", 1, None).is_err());
        assert!(db.begin_feedback_capture(&a).unwrap().is_none());
        let config = EmbedderConfig {
            provider: "api".into(),
            vector_dimensions: 3,
            ..Default::default()
        };
        db.save_embedder_config(&config).unwrap();
        let (space, dims) = learning_space(&config).unwrap();
        for withdrawal in [0, -1] {
            db.set_message_feedback(&a, &c, 1, None).unwrap();
            let example = db.begin_feedback_capture(&a).unwrap().unwrap();
            assert!(db.begin_feedback_capture(&a).unwrap().is_none());
            assert!(!db
                .update_learned_success_embedding(&example.id, &[0.0; 3])
                .unwrap());
            assert!(db
                .update_learned_success_embedding(&example.id, &[1.0, 0.0, 0.0])
                .unwrap());
            let matches = db.feedback_candidates(None, &space, dims).unwrap();
            assert_eq!(matches.len(), 1);
            assert!(matches[0].0.user_query.contains("sort"));
            assert!(db
                .feedback_candidates(Some("other"), &space, dims)
                .unwrap()
                .is_empty());
            assert!(db
                .feedback_candidates(None, &space, dims + 1)
                .unwrap()
                .is_empty());
            for other in [
                EmbedderConfig {
                    connection_id: Some("other".into()),
                    ..config.clone()
                },
                EmbedderConfig {
                    api_model: "different".into(),
                    ..config.clone()
                },
            ] {
                let (other, _) = learning_space(&other).unwrap();
                assert!(db
                    .feedback_candidates(None, &other, dims)
                    .unwrap()
                    .is_empty());
            }
            assert!(rank_learned_successes(matches.clone(), &[0.0, 1.0, 0.0], 3).is_empty());
            assert_eq!(
                rank_learned_successes(matches, &[0.99, 0.01, 0.0], 3).len(),
                1
            );
            db.set_message_feedback(&a, &c, withdrawal, None).unwrap();
            assert!(db
                .feedback_candidates(None, &space, dims)
                .unwrap()
                .is_empty());
            db.set_message_feedback(&a, &c, 1, None).unwrap();
            assert!(!db
                .update_learned_success_embedding(&example.id, &[1.0, 0.0, 0.0])
                .unwrap());
        }
        let current = db.begin_feedback_capture(&a).unwrap().unwrap();
        db.conn()
            .execute(
                "UPDATE messages SET content='Do not remember this' WHERE id=?1",
                [u],
            )
            .unwrap();
        assert!(!db
            .update_learned_success_embedding(&current.id, &[1.0, 0.0, 0.0])
            .unwrap());
        assert!(db.begin_feedback_capture(&a).unwrap().is_none());
    }

    #[test]
    fn learning_rejects_explicit_opt_out_in_multiple_languages() {
        for sentence in [
            "不要记住这件事",
            "DON’T remember this",
            "ne retiens pas ça",
            "覚えないで",
            "Bitte nicht speichern",
        ] {
            assert!(excludes_memory(sentence));
        }
        assert!(!excludes_memory("请记住，使用 pnpm"));
        assert!(!excludes_memory("不再使用 Docker"));
    }

    #[test]
    fn distill_text_caps_length() {
        let long = "x".repeat(1000);
        let out = distill_text(&long, 50);
        assert!(out.chars().count() <= 51); // 50 chars + ellipsis
    }

    #[test]
    fn build_section_empty_when_no_hits() {
        assert_eq!(build_learned_successes_section(&[]), "");
    }

    // ── LLM distillation mocks & tests ─────────────────────────────

    /// Mock provider that either returns a fixed response string or an error
    /// for every `complete()` call. `stream()` is unused by the distiller.
    type BeforeReply = Box<dyn Fn(&CompletionRequest) + Send + Sync>;
    struct MockDistillProvider {
        before_reply: Option<BeforeReply>,
        response: Option<String>,
        error_factory: Option<Arc<dyn Fn() -> CoreError + Send + Sync>>,
        call_count: Arc<AtomicUsize>,
    }

    impl MockDistillProvider {
        fn ok(text: impl Into<String>) -> Self {
            Self {
                response: Some(text.into()),
                before_reply: None,
                error_factory: None,
                call_count: Arc::new(AtomicUsize::new(0)),
            }
        }

        fn err<F>(factory: F) -> Self
        where
            F: Fn() -> CoreError + Send + Sync + 'static,
        {
            Self {
                response: None,
                before_reply: None,
                error_factory: Some(Arc::new(factory)),
                call_count: Arc::new(AtomicUsize::new(0)),
            }
        }
    }

    #[async_trait]
    impl LlmProvider for MockDistillProvider {
        fn name(&self) -> &str {
            "mock-distill"
        }

        async fn list_models(&self) -> Result<Vec<String>, CoreError> {
            Ok(vec!["mock-model".to_string()])
        }

        async fn complete(
            &self,
            request: &CompletionRequest,
        ) -> Result<CompletionResponse, CoreError> {
            if let Some(before_reply) = &self.before_reply {
                before_reply(request);
            }
            self.call_count.fetch_add(1, Ordering::SeqCst);
            if let Some(f) = &self.error_factory {
                return Err(f());
            }
            Ok(CompletionResponse {
                content: self.response.clone().unwrap_or_default(),
                tool_calls: None,
                finish_reason: FinishReason::Stop,
                usage: Usage::default(),
                thinking: None,
                provider_replay: None,
            })
        }

        async fn stream_events(
            &self,
            _request: &CompletionRequest,
        ) -> Result<futures::stream::BoxStream<'_, crate::llm::ProviderStreamEvent>, CoreError>
        {
            crate::llm::provider_events_from_chunk_stream(Box::pin(stream::iter(Vec::new())))
        }

        async fn health_check(&self) -> Result<(), CoreError> {
            Ok(())
        }
    }

    #[tokio::test]
    async fn extraction_is_incremental_projected_and_revocable_at_model_return() {
        use crate::personalization::auto_extract_and_save;
        for action in ["keep", "delete", "edit", "disable", "invalid", "empty"] {
            let db = Database::open_memory().unwrap();
            db.conn().execute("INSERT INTO conversations(id,provider,model,agent_config_id) VALUES ('c','test','test','connection')",[]).unwrap();
            db.create_user_memory("unrelated personal marker").unwrap();
            let mut provider = MockDistillProvider::ok(match action {
                "empty" => "[]",
                "invalid" => "not json",
                _ => {
                    r#"[
                    {"source":1,"key":"user.package_manager","content":"使用 pnpm"},
                    {"source":2,"key":"user.docker","content":"使用 Docker"},
                    {"source":3,"key":"user.docker","content":"不再使用 Docker"},
                    {"source":4,"key":"user.package_manager","content":"改用 npm"},
                    {"source":5,"key":"user.models","content":"只用本地模型，但图像例外"}
                ]"#
                }
            });
            let control = db.clone();
            provider.before_reply = Some(Box::new(move |request| {
                let text = request.messages[1].text_content();
                assert!(
                    !text.contains("private@example.org")
                        && !text.contains("unrelated personal marker")
                );
                assert!(
                    text.contains("[EMAIL]")
                        && !text.contains("failed root")
                        && !text.contains("assistant marker")
                );
                assert!(text.contains("改用 npm") && text.contains("例外"));
                match action {
                    "delete" => {
                        control
                            .conn()
                            .execute("DELETE FROM conversations WHERE id='c'", [])
                            .unwrap();
                    }
                    "edit" => {
                        control
                            .conn()
                            .execute("UPDATE messages SET content='corrected' WHERE id='u0'", [])
                            .unwrap();
                    }
                    "disable" => {
                        let mut settings = control.load_app_config().unwrap();
                        settings.auto_memory_extraction = false;
                        control.save_app_config(&settings).unwrap();
                        settings.auto_memory_extraction = true;
                        control.save_app_config(&settings).unwrap();
                    }
                    _ => {}
                }
            }));
            for (n, question) in [
                "使用 pnpm private@example.org",
                "使用 Docker",
                "不再使用 Docker",
                "failed root",
                "改用 npm",
                "不要记住这件事",
                "只用本地模型，但图像例外",
            ]
            .iter()
            .enumerate()
            {
                let root = format!("u{n}");
                let answer = format!("a{n}");
                db.conn()
                    .execute(
                        "INSERT INTO messages(id,conversation_id,role,content,sort_order) VALUES
                    (?1,'c','user',?2,?4),(?3,'c','assistant','assistant marker',?4+1)",
                        params![root, question, answer, 2 * n],
                    )
                    .unwrap();
                let turn = db.create_conversation_turn("c", &root, None).unwrap();
                db.finalize_conversation_turn(
                    &turn.id,
                    if n == 3 { "error" } else { "success" },
                    Some(&answer),
                    None,
                )
                .unwrap();
                let report = auto_extract_and_save(
                    &db,
                    "c",
                    &turn.id,
                    "connection",
                    &provider,
                    "test",
                    None,
                )
                .await
                .unwrap();
                if n < 6 {
                    assert_eq!(report.status, "waiting");
                } else {
                    assert_eq!(
                        report.status,
                        match action {
                            "keep" => "saved",
                            "invalid" => "invalid_json",
                            "empty" => "empty",
                            _ => "withdrawn",
                        }
                    );
                    auto_extract_and_save(
                        &db,
                        "c",
                        &turn.id,
                        "connection",
                        &provider,
                        "test",
                        None,
                    )
                    .await
                    .unwrap();
                }
            }
            assert_eq!(
                provider.call_count.load(Ordering::SeqCst),
                if action == "invalid" { 2 } else { 1 }
            );
            let notes = db.personal_memories_for_agent(None, false).unwrap();
            if action == "keep" {
                assert_eq!(notes.len(), 4);
                assert!(notes.iter().any(|n| n.content == "改用 npm"));
                assert!(notes.iter().any(|n| n.content == "不再使用 Docker"));
                assert!(!notes
                    .iter()
                    .any(|n| n.content == "使用 Docker" || n.content == "使用 pnpm"));
                assert_eq!(db.personal_memories_for_agent(None, true).unwrap().len(), 6);
                assert_eq!(
                    db.personal_memories_for_agent(Some("other"), false)
                        .unwrap()
                        .len(),
                    1
                );
                db.conn()
                    .execute("DELETE FROM conversations WHERE id='c'", [])
                    .unwrap();
            }
            assert_eq!(db.list_user_memories().unwrap().len(), 1);
        }
    }

    #[tokio::test]
    async fn distill_text_llm_uses_model_output_when_successful() {
        let long_input = "x".repeat(1000);
        let provider = MockDistillProvider::ok("  concise summary with keywords  ");
        let out = distill_text_llm(&provider, "mock-model", None, &long_input, 500).await;
        assert_eq!(out, "concise summary with keywords");
    }

    #[tokio::test]
    async fn distill_text_llm_caps_overlong_model_output() {
        let long_input = "x".repeat(1000);
        let overlong = "y".repeat(800);
        let provider = MockDistillProvider::ok(overlong);
        let out = distill_text_llm(&provider, "mock-model", None, &long_input, 50).await;
        // 50 chars + single ellipsis char.
        assert!(out.chars().count() <= 51);
        assert!(out.ends_with('…'));
    }

    #[tokio::test]
    async fn distill_text_llm_falls_back_on_error() {
        let long_input = "a".repeat(1000);
        let provider = MockDistillProvider::err(|| CoreError::Llm("boom".to_string()));
        let out = distill_text_llm(&provider, "mock-model", None, &long_input, 50).await;
        // Fallback path: distill_text(a*1000, 50) == 50 'a's + '…'
        let expected = distill_text(&long_input, 50);
        assert_eq!(out, expected);
    }

    #[tokio::test]
    async fn distill_text_llm_falls_back_on_empty_response() {
        let long_input = "b".repeat(1000);
        let provider = MockDistillProvider::ok("   ");
        let out = distill_text_llm(&provider, "mock-model", None, &long_input, 50).await;
        assert_eq!(out, distill_text(&long_input, 50));
    }

    #[tokio::test]
    async fn distill_text_llm_skips_call_for_short_input() {
        let provider = MockDistillProvider::ok("SHOULD NOT BE USED");
        let calls = provider.call_count.clone();
        let out = distill_text_llm(&provider, "mock-model", None, "already short", 500).await;
        assert_eq!(out, "already short");
        assert_eq!(calls.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn one_turn_without_personal_memory_does_not_become_a_feedback_example() {
        let (db, c, u, a) = open_db_with_conv_and_msgs();
        db.conn().execute("UPDATE messages SET artifacts_json=json_object('skipPersonalMemory',1) WHERE id=?1",[&u]).unwrap();
        let turn: String = db
            .conn()
            .query_row(
                "SELECT id FROM conversation_turns WHERE user_message_id=?1",
                [u],
                |r| r.get(0),
            )
            .unwrap();
        assert!(db.turn_skips_personal_memory(&turn).unwrap());
        db.set_message_feedback(&a, &c, 1, None).unwrap();
        assert!(db.begin_feedback_capture(&a).unwrap().is_none());
    }

    #[test]
    fn feedback_does_not_switch_summary_accounts_after_a_model_change() {
        let (db, c, u, a) = open_db_with_conv_and_msgs();
        db.conn()
            .execute(
                "UPDATE conversations SET agent_config_id='new' WHERE id=?1",
                [&c],
            )
            .unwrap();
        db.conn().execute("INSERT INTO agent_task_runs(id,conversation_id,turn_id,user_message_id,provider,model,artifacts_json)
            SELECT 'r',conversation_id,id,user_message_id,'openai','gpt-4o-mini',json_object('runtimeSession',json_object('config',json_object('metadata',json_object('agentConfigId','old'))))
            FROM conversation_turns WHERE user_message_id=?1",[&u]).unwrap();
        db.set_message_feedback(&a, &c, 1, None).unwrap();
        assert!(db
            .begin_feedback_capture(&a)
            .unwrap()
            .unwrap()
            .connection_id
            .is_none());
        db.set_message_feedback(&a, &c, 0, None).unwrap();
        db.conn()
            .execute(
                "UPDATE conversations SET agent_config_id='old' WHERE id=?1",
                [&c],
            )
            .unwrap();
        db.set_message_feedback(&a, &c, 1, None).unwrap();
        assert_eq!(
            db.begin_feedback_capture(&a)
                .unwrap()
                .unwrap()
                .connection_id
                .as_deref(),
            Some("old")
        );
    }

    #[tokio::test]
    async fn summarized_examples_only_update_live_generation() {
        let (db, c, _, a) = open_db_with_conv_and_msgs();
        db.conn()
            .execute(
                "UPDATE messages SET content=?2 WHERE id=?1",
                params![a, format!("private@example.org {}", "z".repeat(700))],
            )
            .unwrap();
        db.set_message_feedback(&a, &c, 1, None).unwrap();
        let capture = db.begin_feedback_capture(&a).unwrap().unwrap();
        let mut provider = MockDistillProvider::ok("short answer");
        provider.before_reply = Some(Box::new(|request| {
            let payload = request.messages[1].text_content();
            assert!(payload.contains("[EMAIL]"));
            assert!(!payload.contains("private@example.org"));
            assert!(!payload.contains("How do I sort a Rust vector?"));
        }));
        capture
            .summarize(&db, &provider, "model", ProviderType::OpenAi)
            .await
            .unwrap();
        let stored: String = db
            .conn()
            .query_row(
                "SELECT response_summary FROM learned_successes WHERE id=?1",
                [&capture.id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(stored, "short answer");
        db.set_message_feedback(&a, &c, -1, None).unwrap();
        capture
            .summarize(&db, &provider, "model", ProviderType::OpenAi)
            .await
            .unwrap();
        assert_eq!(provider.call_count.load(Ordering::SeqCst), 1);
        db.set_message_feedback(&a, &c, 1, None).unwrap();
        assert!(db.begin_feedback_capture(&a).unwrap().is_some());
        let cfg = crate::app_settings::AppConfig {
            feedback_learning: false,
            ..Default::default()
        };
        db.save_app_config(&cfg).unwrap();
        assert!(db.begin_feedback_capture(&a).unwrap().is_none());
        assert_eq!(
            db.conn()
                .query_row("SELECT COUNT(*) FROM learned_successes", [], |r| r
                    .get::<_, usize>(0))
                .unwrap(),
            0
        );
    }
}
