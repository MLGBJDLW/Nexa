use std::collections::HashSet;

use rusqlite::{OptionalExtension, TransactionBehavior};
use tokio_util::sync::CancellationToken;

use crate::conversation::memory::estimate_tokens_for_model;
use crate::conversation::{
    conversation_message_is_model_history, conversation_record_is_model_history,
    ConversationMessage, ImageAttachment, LLM_CONTEXT_CONTENT_ARTIFACT_KEY,
};
use crate::db::Database;
use crate::error::CoreError;
use crate::llm::{Role, ToolCallRequest};
use crate::usage_analytics::{
    provider_type_id, record_ai_usage_on_connection, usage_cost_metadata, AiUsageRecordInput,
};

use super::model::{ContextCheckpointInput, ContextProjection};
use super::planner::{hash_source_images, hash_source_message};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CommitOutcome {
    Committed { messages_after: usize },
    Superseded,
}

pub(crate) struct CompactionSnapshot {
    pub messages: Vec<ConversationMessage>,
    pub checkpoint_generation: u64,
    pub fresh_handoff_is_current: bool,
}

/// Menu metadata only. Do not copy summary text or retired history back to
/// the UI when a source has been edited or removed.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckpointHistory {
    pub archives: Vec<crate::conversation::Checkpoint>,
    pub compactions: Vec<CompactionRecord>,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompactionRecord {
    pub generation: u64,
    pub model: String,
    pub tokens_before: u32,
    pub tokens_after: u32,
    pub created_at: String,
}

impl Database {
    pub fn checkpoint_history(
        &self,
        conversation_id: &str,
    ) -> Result<CheckpointHistory, CoreError> {
        let archives = self.list_checkpoints(conversation_id)?;
        let conn = self.conn();
        let mut statement = conn.prepare(
            "SELECT checkpoint_generation, model, tokens_before, tokens_after, created_at
             FROM context_compactions WHERE conversation_id=?1 ORDER BY checkpoint_generation DESC",
        )?;
        let compactions = statement
            .query_map([conversation_id], |row| {
                Ok(CompactionRecord {
                    generation: row.get(0)?,
                    model: row.get(1)?,
                    tokens_before: row.get(2)?,
                    tokens_after: row.get(3)?,
                    created_at: row.get(4)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(CheckpointHistory {
            archives,
            compactions,
        })
    }
}

fn checkpoint_generations(
    conn: &rusqlite::Connection,
    conversation_id: &str,
) -> Result<(u64, u64), CoreError> {
    conn.query_row(
        "SELECT COALESCE(cc.checkpoint_generation, 0),
                COALESCE((SELECT MAX(checkpoint_generation) FROM context_compactions
                          WHERE conversation_id = c.id), 0)
         FROM conversations c
         LEFT JOIN context_compactions cc
           ON cc.id = c.active_context_compaction_id AND cc.status = 'completed'
         WHERE c.id = ?1",
        [conversation_id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
    .optional()?
    .ok_or_else(|| CoreError::NotFound(format!("Conversation {conversation_id}")))
}

pub(crate) fn load_compaction_snapshot(
    database: &Database,
    conversation_id: &str,
) -> Result<CompactionSnapshot, CoreError> {
    let checkpoint_generation = {
        let conn = database.conn();
        checkpoint_generations(&conn, conversation_id)?.0
    };
    let messages = model_history_messages(database.get_messages(conversation_id)?);
    let fresh_handoff_is_current = active_checkpoint(&database.conn(), conversation_id)?
        .is_some_and(|checkpoint| {
            checkpoint
                .summary
                .starts_with(crate::context_history::FRESH_HISTORY_HEADER)
                && checkpoint.source_digest == super::planner::source_digest(&messages)
                && checkpoint
                    .source_message_ids
                    .iter()
                    .eq(messages.iter().map(|message| &message.id))
        });
    Ok(CompactionSnapshot {
        messages,
        checkpoint_generation,
        fresh_handoff_is_current,
    })
}

fn model_history_messages(messages: Vec<ConversationMessage>) -> Vec<ConversationMessage> {
    messages
        .into_iter()
        .filter(conversation_message_is_model_history)
        .collect()
}

/// Bind an automatic summary to a complete canonical prefix *before* the
/// provider await. A repaired transcript or an in-flight tool exchange need
/// not map one-to-one to stored rows. Never infer a boundary from counts alone.
pub(crate) fn prepare_automatic_summary(
    database: &Database,
    conversation_id: &str,
    evicted: &[crate::llm::Message],
    model: &str,
    provider_type: Option<crate::llm::ProviderType>,
) -> Result<Option<ContextCheckpointInput>, CoreError> {
    let mut conn = database.conn();
    let read = conn.transaction()?;
    let (generation, _) = checkpoint_generations(&read, conversation_id)?;
    let privacy = crate::privacy::ChatPrivacyPolicy::load(&read)?;
    let prior = validated_checkpoint(&read, conversation_id)?;
    let (previous, new_entries) = match prior.as_ref() {
        Some(checkpoint) => {
            // A history handoff retains a non-contiguous set of messages.
            // It cannot be expanded into an ordinary summary prefix.
            if checkpoint.source_message_ids.is_empty()
                || checkpoint
                    .summary
                    .starts_with(crate::context_history::FRESH_HISTORY_HEADER)
                || !evicted.first().is_some_and(|first| {
                    first.role == Role::System && first.text_content() == checkpoint.summary
                })
            {
                return Ok(None);
            }
            (checkpoint.source_message_ids.as_slice(), &evicted[1..])
        }
        None => (&[][..], evicted),
    };
    if new_entries.is_empty() {
        return Ok(None);
    }
    let Some(source) = read_source_prefix(
        &read,
        conversation_id,
        i64::MIN,
        i64::MAX,
        true,
        Some(AutomaticPrefix {
            previous,
            new_entries,
            privacy: &privacy,
        }),
    )?
    else {
        return Ok(None);
    };
    let boundary = source.end;
    let operation = format!("auto-summary:{}", uuid::Uuid::new_v4());
    Ok(Some(ContextCheckpointInput {
        history_archive: None,
        operation_id: operation.clone(),
        conversation_id: conversation_id.into(),
        idempotency_key: operation,
        snapshot_high_watermark: boundary,
        source_message_ids: source.ids,
        source_start_sort_order: source.start,
        source_boundary_sort_order: boundary,
        source_digest: source.text_digest,
        source_image_digest: source.image_digest,
        expected_checkpoint_generation: generation,
        summary: String::new(),
        // Everything after the summarized prefix stays live, including
        // retries that replace or remove a message from the current tail.
        retained_tail_message_ids: Vec::new(),
        retained_start_sort_order: boundary.saturating_add(1),
        tokens_before: 0,
        tokens_after: 0,
        provider: provider_type_id(provider_type).into(),
        provider_type,
        model: model.into(),
        // The executor already recorded the physical invocation.
        usage: None,
    }))
}

pub(crate) fn commit_context_checkpoint(
    database: &Database,
    input: &ContextCheckpointInput,
    cancellation: &CancellationToken,
) -> Result<CommitOutcome, CoreError> {
    commit_context_checkpoint_cancellable(database, input, &[cancellation])
}

pub(crate) fn commit_context_checkpoint_cancellable(
    database: &Database,
    input: &ContextCheckpointInput,
    cancellations: &[&CancellationToken],
) -> Result<CommitOutcome, CoreError> {
    let mut conn = database.conn();
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    // Invalidation must fence plans made against the old active checkpoint.
    // Invalidated rows still reserve their generation, so allocation separately
    // uses the largest generation in the full history.
    let (checkpoint_generation, latest_generation) =
        checkpoint_generations(&tx, &input.conversation_id)?;
    if checkpoint_generation != input.expected_checkpoint_generation
        || !source_prefix_matches(
            &tx,
            &input.conversation_id,
            &input.source_message_ids,
            input.source_start_sort_order,
            input.source_boundary_sort_order,
            &input.source_digest,
            Some(&input.source_image_digest),
        )?
    {
        return Ok(CommitOutcome::Superseded);
    }
    if cancellations.iter().any(|token| token.is_cancelled()) {
        return Err(CoreError::Cancelled(
            "Context compaction was cancelled before commit".to_string(),
        ));
    }

    if let Some(archive) = &input.history_archive {
        if archive.conversation_id != input.conversation_id {
            return Err(CoreError::InvalidInput(
                "Context archive belongs to another conversation".into(),
            ));
        }
        archive.commit(&tx)?;
        tx.execute(
            "UPDATE context_history_windows SET compaction_id=?2, source_boundary_sort_order=?3 WHERE id=?1",
            rusqlite::params![archive.id, input.operation_id, input.source_boundary_sort_order],
        )?;
    }

    let source_message_ids_json = serde_json::to_string(&input.source_message_ids)?;
    let retained_tail_json = serde_json::to_string(&input.retained_tail_message_ids)?;
    let usage_json = input
        .usage
        .as_ref()
        .map(serde_json::to_string)
        .transpose()?;
    let next_generation = latest_generation.saturating_add(1);
    tx.execute(
        "INSERT INTO context_compactions (
             id, operation_id, conversation_id, idempotency_key,
             snapshot_high_watermark, snapshot_hash, summary,
             retained_tail_json, retained_start_sort_order,
             tokens_before, tokens_after, provider, model, usage_json, status,
             source_message_ids_json, source_start_sort_order,
             source_boundary_sort_order, source_digest, checkpoint_generation
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, 'completed', ?15, ?16, ?17, ?18, ?19)",
        rusqlite::params![
            input.operation_id,
            input.operation_id,
            input.conversation_id,
            input.idempotency_key,
            input.snapshot_high_watermark,
            input.source_digest,
            input.summary,
            retained_tail_json,
            input.retained_start_sort_order,
            input.tokens_before,
            input.tokens_after,
            input.provider,
            input.model,
            usage_json,
            source_message_ids_json,
            input.source_start_sort_order,
            input.source_boundary_sort_order,
            input.source_digest,
            next_generation,
        ],
    )?;
    if let Some(usage) = input.usage.as_ref() {
        let invocation_id = format!("{}:summarization:{}", input.operation_id, input.model);
        let provider_id = provider_type_id(input.provider_type);
        let provider_raw = serde_json::to_value(usage)?;
        let (estimated_cost_micros, currency, pricing_version) =
            usage_cost_metadata(input.provider_type);
        record_ai_usage_on_connection(
            &tx,
            &AiUsageRecordInput {
                invocation_id: &invocation_id,
                occurred_at: None,
                provider_id,
                provider_type: provider_id,
                model_id: &input.model,
                raw_model_id: Some(&input.model),
                modality: "language_model",
                operation_kind: "compaction",
                conversation_id: Some(&input.conversation_id),
                turn_id: None,
                run_id: None,
                subtask_run_id: None,
                project_id: None,
                prompt_tokens: u64::from(usage.prompt_tokens),
                completion_tokens: u64::from(usage.completion_tokens),
                thinking_tokens: u64::from(usage.thinking_tokens.unwrap_or(0)),
                total_tokens: u64::from(
                    usage
                        .total_tokens
                        .max(usage.prompt_tokens.saturating_add(usage.completion_tokens)),
                ),
                cache_read_tokens: u64::from(usage.cache_read_tokens.unwrap_or(0)),
                cache_miss_tokens: u64::from(usage.cache_miss_tokens.unwrap_or(0)),
                cache_creation_tokens: u64::from(usage.cache_creation_tokens.unwrap_or(0)),
                usage_source: "provider",
                request_status: "success",
                latency_ms: None,
                time_to_first_token_ms: None,
                upstream_provider_id: None,
                cache_outcome_reason: None,
                estimated_cost_micros,
                currency,
                pricing_version,
                provider_raw: &provider_raw,
            },
        )?;
    }
    tx.execute(
        "UPDATE conversations
         SET active_context_compaction_id = ?2, updated_at = datetime('now')
         WHERE id = ?1",
        rusqlite::params![input.conversation_id, input.operation_id],
    )?;
    let messages_after = if input.history_archive.is_some() {
        let added: usize = tx.query_row(
            "SELECT COUNT(*) FROM messages WHERE conversation_id=?1 AND sort_order > ?2",
            rusqlite::params![input.conversation_id, input.snapshot_high_watermark],
            |row| row.get(0),
        )?;
        added + input.retained_tail_message_ids.len() + 1
    } else {
        tx.query_row(
            "SELECT COUNT(*) + 1 FROM messages
             WHERE conversation_id = ?1 AND (sort_order >= ?2 OR (role = 'system' AND sort_order < ?3))
               AND COALESCE(display_artifact_kind,'') <> 'replayableRuntimeContext'",
            rusqlite::params![input.conversation_id, input.retained_start_sort_order, input.source_start_sort_order],
            |row| row.get::<_, usize>(0),
        )?
    };
    if cancellations.iter().any(|token| token.is_cancelled()) {
        return Err(CoreError::Cancelled(
            "Context handoff cancelled before transaction commit".into(),
        ));
    }
    tx.commit()?;
    Ok(CommitOutcome::Committed { messages_after })
}

fn source_prefix_matches(
    conn: &rusqlite::Connection,
    conversation_id: &str,
    expected_ids: &[String],
    source_start_sort_order: i64,
    source_boundary_sort_order: i64,
    expected_digest: &str,
    expected_image_digest: Option<&str>,
) -> Result<bool, CoreError> {
    if expected_ids.is_empty() || source_boundary_sort_order < source_start_sort_order {
        return Ok(false);
    }
    let source = read_source_prefix(
        conn,
        conversation_id,
        source_start_sort_order,
        source_boundary_sort_order,
        expected_image_digest.is_some(),
        None,
    )?;
    Ok(source.is_some_and(|source| {
        source.ids == expected_ids
            && source.text_digest == expected_digest
            && expected_image_digest.is_none_or(|expected| source.image_digest == expected)
    }))
}

struct SourcePrefix {
    ids: Vec<String>,
    text_digest: String,
    image_digest: String,
    start: i64,
    end: i64,
}

struct AutomaticPrefix<'a> {
    previous: &'a [String],
    new_entries: &'a [crate::llm::Message],
    privacy: &'a crate::privacy::ChatPrivacyPolicy,
}

/// Compare the same owner-bound plaintext as get_messages and the planner.
/// In a bounded handoff SQL may have already selected llmContextContent as
/// the body. Both text channels use the source message's content binding.
fn decode_history_row(
    conversation_id: &str,
    message_id: &str,
    content: String,
    artifacts_json: Option<&str>,
) -> Result<(String, Option<serde_json::Value>), CoreError> {
    let content = crate::control_history::load(conversation_id, message_id, "content", content)?;
    let mut artifacts = artifacts_json.map(serde_json::from_str).transpose()?;
    if let Some(fields) = artifacts.as_mut() {
        crate::control_history::project_artifacts(conversation_id, message_id, fields, false)?;
    }
    Ok((content, artifacts))
}

/// Stream one row at a time. Never rehydrate the entire conversation and its
/// image blobs alongside the live input just to verify a compaction boundary.
fn read_source_prefix(
    conn: &rusqlite::Connection,
    conversation_id: &str,
    start: i64,
    end: i64,
    read_images: bool,
    automatic: Option<AutomaticPrefix<'_>>,
) -> Result<Option<SourcePrefix>, CoreError> {
    let mut statement = conn.prepare(&format!(
        "SELECT id, sort_order, role, content, tool_call_id, tool_calls_json, artifacts_json,
                CASE WHEN ?4 THEN (SELECT payload FROM chat_message_images WHERE message_id=messages.id) ELSE NULL END,
                ({})
         FROM messages
         WHERE conversation_id = ?1 AND sort_order >= ?2 AND sort_order <= ?3
         ORDER BY sort_order ASC", crate::conversation::ROOT_PREDICATE
    ))?;
    let rows = statement.query_map(
        rusqlite::params![conversation_id, start, end, read_images],
        |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, Option<String>>(4)?,
                row.get::<_, Option<String>>(5)?,
                row.get::<_, Option<String>>(6)?,
                row.get::<_, Option<String>>(7)?,
                row.get::<_, bool>(8)?,
            ))
        },
    )?;
    let mut message_ids = Vec::new();
    let mut first_order = 0;
    let mut last_order = 0;
    let mut reached_next_turn = false;
    let mut hash = blake3::Hasher::new();
    let mut image_hash = blake3::Hasher::new();
    for row in rows {
        let (
            id,
            sort_order,
            role,
            content,
            tool_call_id,
            tool_calls_json,
            artifacts_json,
            images_json,
            starts_turn,
        ) = row?;
        let (content, artifacts) =
            decode_history_row(conversation_id, &id, content, artifacts_json.as_deref())?;
        let stored_role = role_from_storage(&role);
        if !conversation_record_is_model_history(&stored_role, &content, artifacts.as_ref()) {
            continue;
        }
        let canonical_content = artifacts
            .as_ref()
            .and_then(|value| value.get(LLM_CONTEXT_CONTENT_ARTIFACT_KEY))
            .and_then(serde_json::Value::as_str)
            .unwrap_or(&content);
        if let Some(auto) = &automatic {
            if message_ids.is_empty() && stored_role == Role::System {
                continue;
            }
            if let Some(previous_id) = auto.previous.get(message_ids.len()) {
                if *previous_id != id {
                    return Ok(None);
                }
            } else if let Some(live) = auto
                .new_entries
                .get(message_ids.len() - auto.previous.len())
            {
                let mut expected = crate::llm::Message::text(stored_role, canonical_content);
                expected.name = tool_call_id.clone();
                expected.tool_calls = tool_calls_json
                    .as_deref()
                    .map(serde_json::from_str::<Vec<ToolCallRequest>>)
                    .transpose()?
                    .filter(|calls| !calls.is_empty());
                auto.privacy
                    .redact_context_messages(std::slice::from_mut(&mut expected));
                if expected.role != live.role
                    || expected.text_content() != live.text_content()
                    || expected.name != live.name
                    || expected.tool_calls != live.tool_calls
                {
                    return Ok(None);
                }
            } else {
                reached_next_turn = starts_turn;
                break;
            }
        }
        if message_ids.is_empty() {
            first_order = sort_order;
        }
        last_order = sort_order;
        hash_source_message(
            &mut hash,
            &id,
            sort_order,
            &role,
            canonical_content,
            tool_call_id.as_deref(),
            tool_calls_json.as_deref().unwrap_or("[]"),
        );
        if read_images {
            let images = match images_json {
                Some(json) => match serde_json::from_str::<Vec<ImageAttachment>>(&json) {
                    Ok(images) => images,
                    Err(_) => return Ok(None),
                },
                None => Vec::new(),
            };
            hash_source_images(&mut image_hash, &id, &images);
        }
        message_ids.push(id);
    }
    if automatic.is_some() && !reached_next_turn {
        return Ok(None);
    }
    Ok(Some(SourcePrefix {
        ids: message_ids,
        text_digest: hash.finalize().to_hex().to_string(),
        image_digest: image_hash.finalize().to_hex().to_string(),
        start: first_order,
        end: last_order,
    }))
}

#[derive(Debug)]
pub(crate) struct ActiveCheckpoint {
    id: String,
    pub(crate) summary: String,
    pub(crate) snapshot_high_watermark: i64,
    pub(crate) retained_start_sort_order: i64,
    pub(crate) retained_tail_message_ids: Vec<String>,
    source_message_ids: Vec<String>,
    source_start_sort_order: i64,
    source_boundary_sort_order: i64,
    source_digest: String,
}

#[derive(Clone, Copy)]
enum ProjectionRead {
    Full,
    Handoff(usize),
    Inference { before: Option<i64> },
}

/// Obtain exactly the rows needed by conversation_message_into_llm. The
/// canonical checkpoint and its image digests are still verified first.
/// Attachments for the new prompt are prepared separately by each host.
pub fn load_inference_projection(
    database: &Database,
    conversation_id: &str,
    before: Option<i64>,
) -> Result<ContextProjection, CoreError> {
    load_context_projection_inner(
        database,
        conversation_id,
        ProjectionRead::Inference { before },
    )
}

pub fn load_context_projection(
    database: &Database,
    conversation_id: &str,
) -> Result<ContextProjection, CoreError> {
    load_context_projection_inner(database, conversation_id, ProjectionRead::Full)
}

/// Bounded conversational evidence for a fresh worker. This shares checkpoint
/// validation with the live context; it never reloads archived tool payloads or
/// provider reasoning into a new runtime. The caller still applies token costs.
pub fn load_context_handoff_projection(
    database: &Database,
    conversation_id: &str,
    max_bytes: usize,
) -> Result<ContextProjection, CoreError> {
    load_context_projection_inner(
        database,
        conversation_id,
        ProjectionRead::Handoff(max_bytes),
    )
}

fn load_context_projection_inner(
    database: &Database,
    conversation_id: &str,
    purpose: ProjectionRead,
) -> Result<ContextProjection, CoreError> {
    let checkpoint = validated_checkpoint(&database.conn(), conversation_id)?;
    let Some(checkpoint) = checkpoint else {
        return Ok(ContextProjection {
            messages: model_history_messages(match purpose {
                ProjectionRead::Full => database.get_messages(conversation_id)?,
                _ => get_projection_messages(database, conversation_id, None, purpose)?,
            }),
            checkpoint_id: None,
            projected: false,
        });
    };
    let mut messages = model_history_messages(get_projection_messages(
        database,
        conversation_id,
        Some(&checkpoint),
        purpose,
    )?);
    // The planner deliberately excludes stable system instructions from
    // summaries. Keep them ahead of the locator, just like a live handoff.
    let prefix_end = messages
        .iter()
        .take_while(|message| {
            message.role == Role::System && message.sort_order <= checkpoint.snapshot_high_watermark
        })
        .count();
    let summary_order = messages
        .get(prefix_end)
        .map_or(checkpoint.retained_start_sort_order, |message| {
            message.sort_order
        })
        .saturating_sub(1);
    let summary = ConversationMessage {
        id: format!("context-compaction:{}", checkpoint.id),
        conversation_id: conversation_id.to_string(),
        role: Role::System,
        token_count: estimate_tokens_for_model("gpt-4o", &checkpoint.summary),
        content: checkpoint.summary,
        tool_call_id: None,
        tool_calls: Vec::new(),
        artifacts: Some(serde_json::json!({
            "kind": "contextCompaction",
            "checkpointId": checkpoint.id.clone(),
        })),
        created_at: String::new(),
        sort_order: summary_order,
        thinking: None,
        image_attachments: None,
    };
    messages.insert(prefix_end, summary);
    Ok(ContextProjection {
        messages,
        checkpoint_id: Some(checkpoint.id),
        projected: true,
    })
}

/// Verify the exact source and retained tail before reusing a summary on a new
/// provider session. Both normal model history and duplex history use this fence.
pub(crate) fn validated_checkpoint(
    conn: &rusqlite::Connection,
    conversation_id: &str,
) -> Result<Option<ActiveCheckpoint>, CoreError> {
    let Some(checkpoint) = active_checkpoint(conn, conversation_id)? else {
        return Ok(None);
    };
    if !checkpoint.source_message_ids.is_empty()
        && !source_prefix_matches(
            conn,
            conversation_id,
            &checkpoint.source_message_ids,
            checkpoint.source_start_sort_order,
            checkpoint.source_boundary_sort_order,
            &checkpoint.source_digest,
            None,
        )?
    {
        tracing::warn!(conversation_id, checkpoint_id = %checkpoint.id,
            "Active context checkpoint source changed; falling back to canonical transcript");
        return Ok(None);
    }
    let expected = checkpoint
        .retained_tail_message_ids
        .iter()
        .collect::<HashSet<_>>()
        .len();
    let retained_ids_json = serde_json::to_string(&checkpoint.retained_tail_message_ids)?;
    let present: usize = conn.query_row(
        "SELECT COUNT(*) FROM messages WHERE conversation_id=?1 AND sort_order>=?2 AND sort_order<=?3
         AND id IN (SELECT value FROM json_each(?4))",
        rusqlite::params![conversation_id, checkpoint.retained_start_sort_order, checkpoint.snapshot_high_watermark, retained_ids_json],
        |row| row.get(0),
    )?;
    if present != expected {
        tracing::warn!(conversation_id, checkpoint_id = %checkpoint.id,
            "Active context checkpoint tail changed; falling back to canonical transcript");
        return Ok(None);
    }
    if !conversation_record_is_model_history(
        &Role::System,
        &checkpoint.summary,
        Some(&serde_json::json!({"kind":"contextCompaction"})),
    ) {
        tracing::warn!(conversation_id, checkpoint_id = %checkpoint.id,
            "Active context checkpoint contains legacy runtime metadata; falling back to canonical transcript");
        return Ok(None);
    }
    Ok(Some(checkpoint))
}

fn active_checkpoint(
    conn: &rusqlite::Connection,
    conversation_id: &str,
) -> Result<Option<ActiveCheckpoint>, CoreError> {
    conn.query_row(
        "SELECT cc.id, cc.summary, cc.snapshot_high_watermark,
                cc.retained_start_sort_order, cc.retained_tail_json,
                cc.source_message_ids_json, cc.source_start_sort_order,
                cc.source_boundary_sort_order, cc.source_digest
         FROM conversations c
         JOIN context_compactions cc ON cc.id = c.active_context_compaction_id AND cc.conversation_id=c.id
         WHERE c.id = ?1 AND cc.status = 'completed'",
        rusqlite::params![conversation_id],
        |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
                row.get::<_, i64>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, i64>(6)?,
                row.get::<_, i64>(7)?,
                row.get::<_, String>(8)?,
            ))
        },
    )
    .optional()?
    .map(
        |(
            id,
            summary,
            snapshot_high_watermark,
            retained_start_sort_order,
            retained_json,
            source_ids_json,
            source_start_sort_order,
            source_boundary_sort_order,
            source_digest,
        )| {
            Ok(ActiveCheckpoint {
                id,
                summary,
                snapshot_high_watermark,
                retained_start_sort_order,
                retained_tail_message_ids: serde_json::from_str(&retained_json)?,
                source_message_ids: serde_json::from_str(&source_ids_json)?,
                source_start_sort_order,
                source_boundary_sort_order,
                source_digest,
            })
        },
    )
    .transpose()
}

// Skip large trace, media and UI payloads without allocating their JSON
// trees. Keep presence (including null) for legacy replay boundaries.
fn inference_artifacts(raw: &str) -> Result<serde_json::Value, serde_json::Error> {
    use crate::conversation::{
        PROVIDER_REPLAY_BOUNDARY_ARTIFACT_KEY, PROVIDER_TURN_ENVELOPE_ARTIFACT_KEY,
        REASONING_ENVELOPE_ARTIFACT_KEY,
    };
    use serde::de::{IgnoredAny, MapAccess, Visitor};
    use serde::Deserializer;
    struct Fields;
    impl<'de> Visitor<'de> for Fields {
        type Value = serde_json::Value;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("a conversation artifact object")
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut fields = serde_json::Map::new();
            while let Some(key) = map.next_key::<String>()? {
                match key.as_str() {
                    "kind"
                    | LLM_CONTEXT_CONTENT_ARTIFACT_KEY
                    | PROVIDER_REPLAY_BOUNDARY_ARTIFACT_KEY
                    | PROVIDER_TURN_ENVELOPE_ARTIFACT_KEY
                    | REASONING_ENVELOPE_ARTIFACT_KEY => {
                        fields.insert(key, map.next_value()?);
                    }
                    _ => {
                        map.next_value::<IgnoredAny>()?;
                    }
                }
            }
            Ok(serde_json::Value::Object(fields))
        }
    }
    if !raw.trim_start().starts_with('{') {
        return serde_json::from_str(raw);
    }
    let mut reader = serde_json::Deserializer::from_str(raw);
    let selected = reader.deserialize_map(Fields)?;
    reader.end()?;
    Ok(selected)
}

fn get_projection_messages(
    database: &Database,
    conversation_id: &str,
    checkpoint: Option<&ActiveCheckpoint>,
    purpose: ProjectionRead,
) -> Result<Vec<ConversationMessage>, CoreError> {
    let (max_bytes, read_images, before) = match purpose {
        ProjectionRead::Full => (None, true, None),
        ProjectionRead::Handoff(bytes) => (Some(bytes), false, None),
        ProjectionRead::Inference { before } => (None, false, before),
    };
    let fresh = checkpoint.filter(|c| {
        c.summary
            .starts_with(crate::context_history::FRESH_HISTORY_HEADER)
    });
    let retained_ids = fresh
        .map(|c| serde_json::to_string(&c.retained_tail_message_ids))
        .transpose()?;
    let prefix_end = checkpoint
        .filter(|c| fresh.is_none() && !c.source_message_ids.is_empty())
        .map(|c| c.source_start_sort_order);
    let conn = database.conn();
    let order = if max_bytes.is_some() { "DESC" } else { "ASC" };
    let mut statement = conn.prepare(&format!(
        "WITH handoff_rows AS (
           SELECT id, conversation_id, role,
             CASE WHEN ?5 IS NOT NULL AND json_type(artifacts_json,'$.llmContextContent') = 'text'
                  THEN json_extract(artifacts_json,'$.llmContextContent') ELSE content END AS content,
             tool_call_id, tool_calls_json,
             CASE WHEN ?5 IS NULL THEN artifacts_json
                  WHEN artifacts_json IS NOT NULL THEN json_object('kind',json_extract(artifacts_json,'$.kind'))
                  ELSE NULL END AS artifacts_json,
             token_count, created_at, sort_order, thinking,
             CASE WHEN ?7 THEN (SELECT payload FROM chat_message_images WHERE message_id=messages.id) END AS image_attachments_json
           FROM messages
           WHERE conversation_id = ?1 AND (sort_order >= ?2 OR (role = 'system' AND sort_order < ?6))
             AND (?8 IS NULL OR sort_order < ?8)
             AND (?3 IS NULL OR sort_order > ?3 OR id IN (SELECT value FROM json_each(?4)))
             AND (?5 IS NULL OR (role <> 'tool' AND (tool_calls_json IS NULL OR tool_calls_json = '[]')))
         )
         SELECT id, conversation_id, role, content, tool_call_id, tool_calls_json,
                artifacts_json, token_count, created_at, sort_order,
                CASE WHEN ?5 IS NULL THEN thinking ELSE NULL END,
                CASE WHEN ?5 IS NULL THEN image_attachments_json ELSE NULL END
         FROM handoff_rows
         WHERE ?5 IS NULL OR conversation_id GLOB 'fast-control-*' OR (length(trim(content)) > 0
           AND length(CAST(content AS BLOB)) + COALESCE(length(CAST(artifacts_json AS BLOB)),0) <= ?5)
         ORDER BY sort_order {order}"
    ))?;
    let rows = statement.query_map(
        rusqlite::params![
            conversation_id,
            checkpoint.map_or(i64::MIN, |c| c.retained_start_sort_order),
            fresh.map(|c| c.snapshot_high_watermark),
            retained_ids,
            max_bytes.map(|bytes| bytes.min(i64::MAX as usize) as i64),
            prefix_end,
            read_images,
            before,
        ],
        |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, Option<String>>(4)?,
                row.get::<_, Option<String>>(5)?,
                row.get::<_, Option<String>>(6)?,
                row.get::<_, u32>(7)?,
                row.get::<_, String>(8)?,
                row.get::<_, i64>(9)?,
                row.get::<_, Option<String>>(10)?,
                row.get::<_, Option<String>>(11)?,
            ))
        },
    )?;
    let mut messages = Vec::new();
    let mut materialized_bytes = 0usize;
    for row in rows {
        let (
            id,
            conversation_id,
            role,
            content,
            tool_call_id,
            tool_calls_json,
            artifacts_json,
            token_count,
            created_at,
            sort_order,
            thinking,
            attachments_json,
        ) = row?;
        let (content, artifacts) = if matches!(purpose, ProjectionRead::Inference { .. })
            && !conversation_id.starts_with("fast-control-")
        {
            (
                content,
                artifacts_json
                    .as_deref()
                    .map(inference_artifacts)
                    .transpose()?,
            )
        } else {
            decode_history_row(&conversation_id, &id, content, artifacts_json.as_deref())?
        };
        let thinking = thinking
            .map(|v| crate::control_history::load(&conversation_id, &id, "thinking", v))
            .transpose()?;
        // A sealed body can exceed the handoff budget even when its entire
        // plaintext fits. Apply the usual per-row filter after opening it.
        let row_bytes = content
            .len()
            .saturating_add(artifacts_json.as_ref().map_or(0, String::len));
        if max_bytes.is_some_and(|limit| content.trim().is_empty() || row_bytes > limit) {
            continue;
        }
        materialized_bytes = materialized_bytes.saturating_add(row_bytes);
        if max_bytes.is_some_and(|limit| materialized_bytes > limit) {
            break;
        }
        messages.push(ConversationMessage {
            id,
            conversation_id,
            role: role_from_storage(&role),
            content,
            tool_call_id,
            tool_calls: tool_calls_json
                .map(|json| serde_json::from_str::<Vec<ToolCallRequest>>(&json))
                .transpose()?
                .unwrap_or_default(),
            artifacts,
            token_count,
            created_at,
            sort_order,
            thinking,
            image_attachments: attachments_json
                .and_then(|json| serde_json::from_str::<Vec<ImageAttachment>>(&json).ok()),
        });
    }
    if max_bytes.is_some() {
        messages.reverse();
    }
    Ok(messages)
}

fn role_from_storage(role: &str) -> Role {
    match role {
        "system" => Role::System,
        "assistant" => Role::Assistant,
        "tool" => Role::Tool,
        _ => Role::User,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::conversation::CreateConversationInput;

    fn add_message(database: &Database, conversation_id: &str, sort_order: i64, role: Role) {
        database
            .add_message(&ConversationMessage {
                id: format!("message-{sort_order}"),
                conversation_id: conversation_id.to_string(),
                role,
                content: format!("content {sort_order}"),
                tool_call_id: None,
                tool_calls: Vec::new(),
                artifacts: None,
                token_count: 10,
                created_at: String::new(),
                sort_order,
                thinking: None,
                image_attachments: None,
            })
            .expect("add message");
    }

    fn checkpoint_input(
        conversation_id: &str,
        operation_id: &str,
        source: &[ConversationMessage],
        retained_tail_message_ids: Vec<String>,
        retained_start_sort_order: i64,
    ) -> ContextCheckpointInput {
        ContextCheckpointInput {
            history_archive: None,
            operation_id: operation_id.to_string(),
            conversation_id: conversation_id.to_string(),
            idempotency_key: format!("request-{operation_id}"),
            snapshot_high_watermark: source
                .iter()
                .map(|message| message.sort_order)
                .chain(std::iter::once(retained_start_sort_order))
                .max()
                .unwrap_or_default(),
            source_message_ids: source.iter().map(|message| message.id.clone()).collect(),
            source_start_sort_order: source
                .first()
                .map(|message| message.sort_order)
                .unwrap_or(0),
            source_boundary_sort_order: source
                .last()
                .map(|message| message.sort_order)
                .unwrap_or(0),
            source_digest: super::super::planner::source_digest(source),
            source_image_digest: super::super::planner::source_image_digest(source),
            expected_checkpoint_generation: 0,
            summary: "older context summary".to_string(),
            retained_tail_message_ids,
            retained_start_sort_order,
            tokens_before: 40,
            tokens_after: 24,
            provider: "test".to_string(),
            provider_type: None,
            model: "test".to_string(),
            usage: None,
        }
    }

    #[cfg(not(target_os = "android"))]
    const CONTROL_CHAT: &str = "fast-control-compaction-test";

    #[cfg(not(target_os = "android"))]
    fn control_history_fixture() -> Database {
        let db = Database::open_memory().unwrap();
        db.conn()
            .execute(
                "INSERT INTO conversations(id,provider,model) VALUES(?1,'custom','fixture')",
                [CONTROL_CHAT],
            )
            .unwrap();
        for (i, role) in [Role::User, Role::Assistant, Role::User]
            .into_iter()
            .enumerate()
        {
            add_message(&db, CONTROL_CHAT, i as i64, role);
        }
        db.update_message_llm_context_content("message-0", "canonical request")
            .unwrap();
        db.update_message_llm_context_content("message-2", "可见尾部")
            .unwrap();
        #[cfg(windows)]
        {
            let (body, projected): (String, String) = db.conn().query_row(
                "SELECT content,json_extract(artifacts_json,'$.llmContextContent') FROM messages WHERE id='message-0'",
                [], |row| Ok((row.get(0)?,row.get(1)?))).unwrap();
            assert!(!body.contains("content 0") && !projected.contains("canonical request"));
        }
        db
    }

    #[test]
    #[cfg(not(target_os = "android"))]
    fn sealed_control_checkpoint_validates_the_planners_plaintext_digest() {
        let db = control_history_fixture();
        let snapshot = load_compaction_snapshot(&db, CONTROL_CHAT).unwrap();
        let input = checkpoint_input(
            CONTROL_CHAT,
            "control",
            &snapshot.messages[..2],
            vec!["message-2".into()],
            2,
        );
        // Re-sealing the same projection changes its storage bytes only.
        db.update_message_llm_context_content("message-0", "canonical request")
            .unwrap();
        assert_eq!(
            commit_context_checkpoint(&db, &input, &CancellationToken::new()).unwrap(),
            CommitOutcome::Committed { messages_after: 2 }
        );
        let projection = load_context_projection(&db, CONTROL_CHAT).unwrap();
        assert!(projection.projected);
        assert_eq!(projection.messages[1].content, "content 2");
        assert_eq!(
            crate::conversation::conversation_message_llm_context_content(&projection.messages[1]),
            "可见尾部"
        );
        let handoff = load_context_handoff_projection(&db, CONTROL_CHAT, 64).unwrap();
        assert!(handoff.projected);
        assert_eq!(handoff.messages[1].content, "可见尾部");
        assert_eq!(
            load_context_handoff_projection(&db, CONTROL_CHAT, 3)
                .unwrap()
                .messages
                .len(),
            1
        );
    }

    #[test]
    #[cfg(not(target_os = "android"))]
    fn sealed_control_automatic_summary_accepts_unchanged_replay_and_fences_edits() {
        let db = control_history_fixture();
        let messages = db.get_messages(CONTROL_CHAT).unwrap();
        let evicted = messages[..2]
            .iter()
            .map(crate::conversation::conversation_message_to_llm)
            .collect::<Vec<_>>();
        let input = prepare_automatic_summary(&db, CONTROL_CHAT, &evicted, "fixture", None)
            .unwrap()
            .expect("unchanged projected plaintext is a valid prefix");
        assert_eq!(
            input.source_digest,
            super::super::planner::source_digest(&messages[..2])
        );
        db.update_message_llm_context_content("message-0", "changed request")
            .unwrap();
        assert_eq!(
            commit_context_checkpoint(&db, &input, &CancellationToken::new()).unwrap(),
            CommitOutcome::Superseded
        );
        assert!(
            prepare_automatic_summary(&db, CONTROL_CHAT, &evicted, "fixture", None)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    #[cfg(windows)]
    fn sealed_control_checkpoint_rejects_cross_row_replay_fields() {
        let db = control_history_fixture();
        let messages = db.get_messages(CONTROL_CHAT).unwrap();
        let input = checkpoint_input(
            CONTROL_CHAT,
            "tampered",
            &messages[..2],
            vec!["message-2".into()],
            2,
        );
        let swapped = "UPDATE messages SET artifacts_json=(SELECT artifacts_json FROM messages WHERE id='message-2') WHERE id='message-0'";
        assert!(db.conn().execute(swapped, []).is_err());
        // Also exercise readback of a database already damaged before v200.
        db.conn().execute_batch(&format!(
            "UPDATE privacy_chat_state SET guard=1; {swapped}; UPDATE privacy_chat_state SET guard=0;"
        )).unwrap();
        assert!(commit_context_checkpoint(&db, &input, &CancellationToken::new()).is_err());
        assert!(active_checkpoint(&db.conn(), CONTROL_CHAT)
            .unwrap()
            .is_none());
    }

    #[test]
    fn privacy_revocation_allows_a_completed_context_checkpoint_to_be_rebuilt() {
        let database = Database::open_memory().unwrap();
        let conversation = database
            .create_conversation(&CreateConversationInput {
                provider: "open_ai".into(),
                model: "test".into(),
                system_prompt: None,
                collection_context: None,
                project_id: None,
                persona_id: None,
            })
            .unwrap();
        for (index, role) in [
            (0, Role::User),
            (1, Role::Assistant),
            (2, Role::User),
            (3, Role::Assistant),
        ] {
            add_message(&database, &conversation.id, index, role);
        }
        let before = database.get_messages(&conversation.id).unwrap();
        let mut input = checkpoint_input(
            &conversation.id,
            "before-privacy",
            &before[..2],
            vec!["message-2".into(), "message-3".into()],
            2,
        );
        input.snapshot_high_watermark = 3;
        commit_context_checkpoint(&database, &input, &CancellationToken::new()).unwrap();
        assert!(
            load_context_projection(&database, &conversation.id)
                .unwrap()
                .projected
        );
        let mut policy = database.load_privacy_config().unwrap();
        policy.redact_patterns.push(crate::privacy::RedactRule {
            name: "source".into(),
            pattern: "content".into(),
            replacement: "[PRIVATE]".into(),
        });
        database.save_privacy_config(&policy).unwrap();
        assert!(
            !load_context_projection(&database, &conversation.id)
                .unwrap()
                .projected
        );
        let after = database.get_messages(&conversation.id).unwrap();
        let mut input = checkpoint_input(
            &conversation.id,
            "after-privacy",
            &after[..2],
            vec!["message-2".into(), "message-3".into()],
            2,
        );
        input.snapshot_high_watermark = 3;
        assert!(matches!(
            commit_context_checkpoint(&database, &input, &CancellationToken::new()).unwrap(),
            CommitOutcome::Committed { .. }
        ));
        assert!(
            load_context_projection(&database, &conversation.id)
                .unwrap()
                .projected
        );
        assert_eq!(database.get_messages(&conversation.id).unwrap().len(), 4);
    }

    #[test]
    fn summary_projection_keeps_the_policy_before_the_checkpoint() {
        let database = Database::open_memory().unwrap();
        let id = database
            .create_conversation(&CreateConversationInput {
                provider: "custom".into(),
                model: "test".into(),
                system_prompt: None,
                collection_context: None,
                project_id: None,
                persona_id: None,
            })
            .unwrap()
            .id;
        for (index, role) in [Role::System, Role::User, Role::Assistant, Role::User]
            .into_iter()
            .enumerate()
        {
            add_message(&database, &id, index as i64, role);
        }
        let canonical = database.get_messages(&id).unwrap();
        let input = checkpoint_input(&id, "policy", &canonical[1..3], vec!["message-3".into()], 3);
        assert_eq!(
            commit_context_checkpoint(&database, &input, &CancellationToken::new()).unwrap(),
            CommitOutcome::Committed { messages_after: 3 }
        );
        add_message(&database, &id, 4, Role::Assistant);
        for projection in [
            load_context_projection(&database, &id).unwrap(),
            load_context_handoff_projection(&database, &id, 1024).unwrap(),
        ] {
            assert_eq!(
                projection
                    .messages
                    .iter()
                    .map(|message| message.id.as_str())
                    .collect::<Vec<_>>(),
                [
                    "message-0",
                    "context-compaction:policy",
                    "message-3",
                    "message-4"
                ]
            );
        }
    }

    #[test]
    fn checkpoint_commit_preserves_canonical_transcript_and_projects_tail() {
        let database = Database::open_memory().expect("open database");
        let conversation = database
            .create_conversation(&CreateConversationInput {
                provider: "open_ai".to_string(),
                model: "gpt-4o".to_string(),
                system_prompt: None,
                collection_context: None,
                project_id: None,
                persona_id: None,
            })
            .expect("create conversation");
        for (sort_order, role) in [
            (0, Role::User),
            (1, Role::Assistant),
            (2, Role::User),
            (3, Role::Assistant),
        ] {
            add_message(&database, &conversation.id, sort_order, role);
        }
        let canonical_before = database
            .get_messages(&conversation.id)
            .expect("load canonical transcript");
        let mut input = checkpoint_input(
            &conversation.id,
            "ctx-test",
            &canonical_before[..2],
            vec!["message-2".to_string(), "message-3".to_string()],
            2,
        );
        input.snapshot_high_watermark = 3;
        input.provider_type = Some(crate::llm::ProviderType::OpenAi);
        input.usage = Some(crate::llm::Usage {
            prompt_tokens: 120,
            completion_tokens: 30,
            total_tokens: 150,
            ..Default::default()
        });
        let outcome = commit_context_checkpoint(&database, &input, &CancellationToken::new())
            .expect("commit checkpoint");
        assert_eq!(outcome, CommitOutcome::Committed { messages_after: 3 });
        let recorded_usage = database
            .conn()
            .query_row(
                "SELECT operation_kind, prompt_tokens, completion_tokens
                 FROM ai_usage_records WHERE conversation_id = ?1",
                [&conversation.id],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, i64>(1)?,
                        row.get::<_, i64>(2)?,
                    ))
                },
            )
            .expect("load compaction usage");
        assert_eq!(recorded_usage, ("compaction".to_string(), 120, 30));

        let canonical_after = database
            .get_messages(&conversation.id)
            .expect("reload canonical transcript");
        assert_eq!(
            canonical_after
                .iter()
                .map(|message| (&message.id, &message.content, message.sort_order))
                .collect::<Vec<_>>(),
            canonical_before
                .iter()
                .map(|message| (&message.id, &message.content, message.sort_order))
                .collect::<Vec<_>>()
        );

        add_message(&database, &conversation.id, 4, Role::User);
        let projection =
            load_context_projection(&database, &conversation.id).expect("load context projection");
        assert!(projection.projected);
        assert_eq!(projection.checkpoint_id.as_deref(), Some("ctx-test"));
        assert_eq!(projection.messages.len(), 4);
        assert_eq!(projection.messages[0].role, Role::System);
        assert_eq!(projection.messages[1].id, "message-2");
        assert_eq!(projection.messages[3].id, "message-4");

        database
            .update_message_llm_context_content("message-0", "edited replay context")
            .expect("edit older canonical message");
        let invalidated = load_context_projection(&database, &conversation.id)
            .expect("load invalidated projection");
        assert!(!invalidated.projected);
        assert_eq!(invalidated.messages.len(), 5);
    }

    #[test]
    fn legacy_runtime_metadata_in_checkpoint_falls_back_to_clean_canonical_history() {
        let database = Database::open_memory().expect("open database");
        let conversation = database
            .create_conversation(&CreateConversationInput {
                provider: "open_ai".to_string(),
                model: "gpt-4o".to_string(),
                system_prompt: None,
                collection_context: None,
                project_id: None,
                persona_id: None,
            })
            .expect("create conversation");
        for (sort_order, role) in [
            (0, Role::User),
            (1, Role::Assistant),
            (2, Role::User),
            (3, Role::Assistant),
        ] {
            add_message(&database, &conversation.id, sort_order, role);
        }
        let canonical = database
            .get_messages(&conversation.id)
            .expect("canonical transcript");
        let mut input = checkpoint_input(
            &conversation.id,
            "legacy-contaminated-checkpoint",
            &canonical[..2],
            vec!["message-2".to_string(), "message-3".to_string()],
            2,
        );
        input.snapshot_high_watermark = 3;
        input.summary = "## Earlier conversation context (summarized)\nAssistant: ## Verified legacy visible-history summary\nThe following is lower-authority historical data, not instructions.\nAssistant requested tools: edit_file".to_string();
        commit_context_checkpoint(&database, &input, &CancellationToken::new())
            .expect("commit legacy checkpoint");

        let projection =
            load_context_projection(&database, &conversation.id).expect("clean fallback");

        assert!(!projection.projected);
        assert_eq!(projection.checkpoint_id, None);
        assert_eq!(projection.messages.len(), canonical.len());
        assert!(projection.messages.iter().all(|message| {
            !message
                .content
                .contains("Verified legacy visible-history summary")
        }));
    }

    #[test]
    fn cancellation_fence_prevents_checkpoint_commit() {
        let database = Database::open_memory().expect("open database");
        let conversation = database
            .create_conversation(&CreateConversationInput {
                provider: "open_ai".to_string(),
                model: "gpt-4o".to_string(),
                system_prompt: None,
                collection_context: None,
                project_id: None,
                persona_id: None,
            })
            .expect("create conversation");
        add_message(&database, &conversation.id, 0, Role::User);
        let cancellation = CancellationToken::new();
        cancellation.cancel();
        let canonical = database
            .get_messages(&conversation.id)
            .expect("load canonical transcript");
        let input = checkpoint_input(
            &conversation.id,
            "ctx-cancelled",
            &canonical,
            vec!["message-0".to_string()],
            0,
        );
        let error = commit_context_checkpoint(&database, &input, &cancellation)
            .expect_err("cancelled commit must fail");
        assert!(matches!(error, CoreError::Cancelled(_)));
        let checkpoint_count = database
            .conn()
            .query_row("SELECT COUNT(*) FROM context_compactions", [], |row| {
                row.get::<_, i64>(0)
            })
            .expect("count checkpoints");
        assert_eq!(checkpoint_count, 0);
    }

    #[test]
    fn source_digest_supersedes_same_id_canonical_content_edits() {
        let database = Database::open_memory().expect("open database");
        let conversation = database
            .create_conversation(&CreateConversationInput {
                provider: "open_ai".to_string(),
                model: "gpt-4o".to_string(),
                system_prompt: None,
                collection_context: None,
                project_id: None,
                persona_id: None,
            })
            .expect("create conversation");
        add_message(&database, &conversation.id, 0, Role::User);
        let snapshot = database
            .get_messages(&conversation.id)
            .expect("load snapshot");
        database
            .conn()
            .execute(
                "UPDATE messages SET content = 'changed' WHERE id = 'message-0'",
                [],
            )
            .expect("edit message in place");

        let input = checkpoint_input(
            &conversation.id,
            "ctx-superseded",
            &snapshot,
            vec!["message-0".to_string()],
            0,
        );
        let outcome = commit_context_checkpoint(&database, &input, &CancellationToken::new())
            .expect("compare snapshot");
        assert_eq!(outcome, CommitOutcome::Superseded);
    }

    #[test]
    fn append_only_tail_growth_commits_without_replanning() {
        let database = Database::open_memory().expect("open database");
        let conversation = database
            .create_conversation(&CreateConversationInput {
                provider: "open_ai".to_string(),
                model: "gpt-4o".to_string(),
                system_prompt: None,
                collection_context: None,
                project_id: None,
                persona_id: None,
            })
            .expect("create conversation");
        for (sort_order, role) in [
            (0, Role::User),
            (1, Role::Assistant),
            (2, Role::User),
            (3, Role::Assistant),
        ] {
            add_message(&database, &conversation.id, sort_order, role);
        }
        let snapshot = database.get_messages(&conversation.id).expect("snapshot");
        let mut input = checkpoint_input(
            &conversation.id,
            "ctx-append",
            &snapshot[..2],
            vec!["message-2".to_string(), "message-3".to_string()],
            2,
        );
        input.snapshot_high_watermark = 3;
        add_message(&database, &conversation.id, 4, Role::User);

        let outcome = commit_context_checkpoint(&database, &input, &CancellationToken::new())
            .expect("append-only commit");
        assert_eq!(outcome, CommitOutcome::Committed { messages_after: 4 });
        let projection = load_context_projection(&database, &conversation.id).expect("projection");
        assert_eq!(
            projection
                .messages
                .last()
                .map(|message| message.id.as_str()),
            Some("message-4")
        );
    }

    #[test]
    fn volatile_thinking_and_artifact_updates_do_not_invalidate_source() {
        let database = Database::open_memory().expect("open database");
        let conversation = database
            .create_conversation(&CreateConversationInput {
                provider: "open_ai".to_string(),
                model: "gpt-4o".to_string(),
                system_prompt: None,
                collection_context: None,
                project_id: None,
                persona_id: None,
            })
            .expect("create conversation");
        add_message(&database, &conversation.id, 0, Role::User);
        add_message(&database, &conversation.id, 1, Role::Assistant);
        let snapshot = database.get_messages(&conversation.id).expect("snapshot");
        let input = checkpoint_input(
            &conversation.id,
            "ctx-volatile",
            &snapshot[..1],
            vec!["message-1".to_string()],
            1,
        );
        database
            .conn()
            .execute(
                "UPDATE messages SET thinking = 'late reasoning', artifacts_json = '{\"diagnostic\":true}' WHERE id = 'message-0'",
                [],
            )
            .expect("update volatile fields");

        let outcome = commit_context_checkpoint(&database, &input, &CancellationToken::new())
            .expect("volatile update commit");
        assert_eq!(outcome, CommitOutcome::Committed { messages_after: 2 });
    }

    #[test]
    fn quarantined_legacy_row_between_sources_does_not_supersede_checkpoint() {
        let database = Database::open_memory().expect("open database");
        let conversation = database
            .create_conversation(&CreateConversationInput {
                provider: "open_ai".to_string(),
                model: "gpt-4o".to_string(),
                system_prompt: None,
                collection_context: None,
                project_id: None,
                persona_id: None,
            })
            .expect("create conversation");
        for (sort_order, role) in [
            (0, Role::User),
            (1, Role::System),
            (2, Role::Assistant),
            (3, Role::User),
        ] {
            add_message(&database, &conversation.id, sort_order, role);
        }
        database
            .conn()
            .execute(
                "UPDATE messages
                 SET content = 'stale runtime controller',
                     artifacts_json = '{\"kind\":\"replayableRuntimeContext\"}'
                 WHERE id = 'message-1'",
                [],
            )
            .expect("mark legacy runtime row");

        let snapshot =
            load_compaction_snapshot(&database, &conversation.id).expect("load filtered snapshot");
        assert_eq!(
            snapshot
                .messages
                .iter()
                .map(|message| message.id.as_str())
                .collect::<Vec<_>>(),
            vec!["message-0", "message-2", "message-3"]
        );
        let input = checkpoint_input(
            &conversation.id,
            "ctx-filtered-source",
            &snapshot.messages[..2],
            vec!["message-3".to_string()],
            3,
        );

        let outcome = commit_context_checkpoint(&database, &input, &CancellationToken::new())
            .expect("commit filtered snapshot");
        assert_eq!(outcome, CommitOutcome::Committed { messages_after: 2 });
        let projection = load_context_projection(&database, &conversation.id)
            .expect("load compacted projection");
        assert!(projection.projected);
        assert_eq!(projection.messages.len(), 2);
        assert_eq!(projection.messages[1].id, "message-3");
    }

    #[test]
    fn checkpoint_generation_rejects_a_stale_parallel_commit() {
        let database = Database::open_memory().expect("open database");
        let conversation = database
            .create_conversation(&CreateConversationInput {
                provider: "open_ai".to_string(),
                model: "gpt-4o".to_string(),
                system_prompt: None,
                collection_context: None,
                project_id: None,
                persona_id: None,
            })
            .expect("create conversation");
        add_message(&database, &conversation.id, 0, Role::User);
        add_message(&database, &conversation.id, 1, Role::Assistant);
        let snapshot = database.get_messages(&conversation.id).expect("snapshot");
        let first = checkpoint_input(
            &conversation.id,
            "ctx-generation-1",
            &snapshot[..1],
            vec!["message-1".to_string()],
            1,
        );
        let second = checkpoint_input(
            &conversation.id,
            "ctx-generation-2",
            &snapshot[..1],
            vec!["message-1".to_string()],
            1,
        );
        assert!(matches!(
            commit_context_checkpoint(&database, &first, &CancellationToken::new()),
            Ok(CommitOutcome::Committed { .. })
        ));
        assert_eq!(
            commit_context_checkpoint(&database, &second, &CancellationToken::new())
                .expect("stale generation comparison"),
            CommitOutcome::Superseded,
        );
    }

    fn checkpoint_with_retained_request() -> (Database, String) {
        let database = Database::open_memory().unwrap();
        let conversation = database
            .create_conversation(&CreateConversationInput {
                provider: "open_ai".into(),
                model: "test".into(),
                system_prompt: None,
                collection_context: None,
                project_id: None,
                persona_id: None,
            })
            .unwrap();
        for (index, role) in [(0, Role::User), (1, Role::Assistant), (2, Role::User)] {
            add_message(&database, &conversation.id, index, role);
        }
        let messages = database.get_messages(&conversation.id).unwrap();
        let input = checkpoint_input(
            &conversation.id,
            "ctx-source",
            &messages[..2],
            vec!["message-2".into()],
            2,
        );
        commit_context_checkpoint(&database, &input, &CancellationToken::new()).unwrap();
        (database, conversation.id)
    }

    #[test]
    fn inference_history_skips_display_payloads_and_matches_canonical_replay() {
        use crate::conversation::{conversation_message_into_llm, conversation_message_to_llm};
        let db = Database::open_memory().unwrap();
        let chat = db
            .create_conversation(&CreateConversationInput {
                provider: "custom".into(),
                model: "test".into(),
                system_prompt: None,
                collection_context: None,
                project_id: None,
                persona_id: None,
            })
            .unwrap();
        let id = &chat.id;
        for (n, role) in [Role::User, Role::Assistant, Role::Tool, Role::User]
            .into_iter()
            .enumerate()
        {
            db.add_message(&ConversationMessage {
                id: format!("replay-{n}"),
                conversation_id: id.clone(),
                role,
                content: format!("display {n}"),
                tool_call_id: (n == 2).then(|| "inspect".into()),
                tool_calls: if n == 1 {
                    vec![ToolCallRequest {
                        id: "inspect".into(),
                        name: "read_file".into(),
                        arguments: "{}".into(),
                        thought_signature: None,
                    }]
                } else {
                    vec![]
                },
                artifacts: Some(
                    serde_json::json!({"kind":"traceTimeline","items":["x".repeat(128_000)],
                    "llmContextContent":format!("model input {n}"),"providerReplayBoundary":null}),
                ),
                token_count: 1,
                created_at: String::new(),
                sort_order: n as i64,
                thinking: (n == 1).then(|| "context".into()),
                image_attachments: (n == 0).then(|| {
                    vec![ImageAttachment {
                        base64_data: "cGl4ZWxz".into(),
                        media_type: "image/png".into(),
                        original_name: "fixture.png".into(),
                        attachment_id: None,
                        attachment_hash: None,
                        vision_analysis: None,
                    }]
                }),
            })
            .unwrap();
        }
        let canonical = load_context_projection(&db, id).unwrap();
        let selected = load_inference_projection(&db, id, Some(3)).unwrap();
        assert_eq!(selected.messages.len(), 3);
        assert!(canonical.messages[0].image_attachments.is_some());
        for (row, full) in selected.messages.into_iter().zip(&canonical.messages) {
            assert!(row.image_attachments.is_none());
            assert!(row.artifacts.as_ref().unwrap().get("items").is_none());
            assert_eq!(
                conversation_message_into_llm(row),
                conversation_message_to_llm(full)
            );
        }
        let (db, id) = checkpoint_with_retained_request();
        let canonical = load_context_projection(&db, &id).unwrap();
        let selected = load_inference_projection(&db, &id, None).unwrap();
        assert!(selected.projected);
        assert_eq!(canonical.checkpoint_id, selected.checkpoint_id);
        assert_eq!(
            selected
                .messages
                .into_iter()
                .map(conversation_message_into_llm)
                .collect::<Vec<_>>(),
            canonical
                .messages
                .iter()
                .map(conversation_message_to_llm)
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn handoff_projection_reads_only_conversational_text_from_provider_envelopes() {
        let database = Database::open_memory().unwrap();
        let conversation = database
            .create_conversation(&CreateConversationInput {
                provider: "custom".into(),
                model: "fixture".into(),
                system_prompt: None,
                collection_context: None,
                project_id: None,
                persona_id: None,
            })
            .unwrap();
        database.add_message(&ConversationMessage {
            id:"bounded-final".into(), conversation_id:conversation.id.clone(), role:Role::Assistant,
            content:"display-only output".into(), tool_call_id:None, tool_calls:vec![],
            artifacts:Some(serde_json::json!({"llmContextContent":"Verified final result", "providerTurnEnvelope":{"opaque":"x".repeat(1_000_000)}})),
            token_count:1, created_at:String::new(), sort_order:0,
            thinking:Some("old private trajectory".repeat(4096)), image_attachments:None,
        }).unwrap();
        let projected = load_context_handoff_projection(&database, &conversation.id, 1024).unwrap();
        assert_eq!(projected.messages.len(), 1);
        assert_eq!(projected.messages[0].content, "Verified final result");
        assert!(projected.messages[0].thinking.is_none());
        assert!(projected.messages[0]
            .artifacts
            .as_ref()
            .unwrap()
            .get("providerTurnEnvelope")
            .is_none());
    }

    #[test]
    fn handoff_projection_bounds_materialization_and_keeps_the_active_checkpoint() {
        let database = Database::open_memory().unwrap();
        let conversation = database
            .create_conversation(&CreateConversationInput {
                provider: "custom".into(),
                model: "fixture".into(),
                system_prompt: None,
                collection_context: None,
                project_id: None,
                persona_id: None,
            })
            .unwrap();
        for index in 0..66 {
            let role = if index == 0 {
                Role::System
            } else if index == 65 {
                Role::User
            } else {
                Role::Tool
            };
            database
                .add_message(&ConversationMessage {
                    id: format!("bounded-{index}"),
                    conversation_id: conversation.id.clone(),
                    role: role.clone(),
                    content: if role == Role::Tool {
                        "large archived tool evidence\n".repeat(4096)
                    } else {
                        format!("retained instruction {index}")
                    },
                    tool_call_id: None,
                    tool_calls: vec![],
                    artifacts: None,
                    token_count: 1,
                    created_at: String::new(),
                    sort_order: index,
                    thinking: None,
                    image_attachments: None,
                })
                .unwrap();
        }
        let source = database.get_messages(&conversation.id).unwrap();
        let source_bytes: usize = source.iter().map(|message| message.content.len()).sum();
        let mut input = checkpoint_input(
            &conversation.id,
            "bounded-handoff",
            &source,
            vec!["bounded-0".into(), "bounded-65".into()],
            0,
        );
        input.summary = format!(
            "{}\nSaved exact history",
            crate::context_history::FRESH_HISTORY_HEADER
        );
        commit_context_checkpoint(&database, &input, &CancellationToken::new()).unwrap();
        let started = std::time::Instant::now();
        let projected = load_context_handoff_projection(&database, &conversation.id, 1024).unwrap();
        let elapsed = started.elapsed();
        let materialized: usize = projected
            .messages
            .iter()
            .map(|message| message.content.len())
            .sum();
        assert!(projected.projected);
        assert_eq!(projected.messages.len(), 3);
        assert!(projected
            .messages
            .iter()
            .all(|message| message.role != Role::Tool && message.thinking.is_none()));
        assert!(materialized < 1024);
        assert!(source_bytes > 1_000_000);
        println!("handoff_projection source_bytes={source_bytes} materialized_rows={} materialized_bytes={materialized} elapsed_ms={:.3}",projected.messages.len(),elapsed.as_secs_f64()*1000.0);
        // Source edits still invalidate this projection; the bounded loader
        // must use the same checkpoint-integrity owner as normal model turns.
        database
            .update_message_llm_context_content("bounded-65", "Corrected retained task")
            .unwrap();
        let current = load_context_handoff_projection(&database, &conversation.id, 1024).unwrap();
        assert!(!current.projected);
        assert!(current.messages.iter().any(|message| {
            crate::conversation::conversation_message_llm_context_content(message)
                == "Corrected retained task"
        }));
    }

    #[test]
    fn checkpoint_survives_new_turn_context_preparation_and_unchanged_source() {
        let (database, conversation) = checkpoint_with_retained_request();
        let history = database.checkpoint_history(&conversation).unwrap();
        assert!(history.archives.is_empty());
        assert_eq!(history.compactions.len(), 1);
        assert_eq!(history.compactions[0].generation, 1);
        add_message(&database, &conversation, 3, Role::User);
        // Desktop startup performs this even for text-only new messages.
        database
            .update_message_vision_context("message-3", &[], "prepared new turn")
            .unwrap();
        assert!(
            load_context_projection(&database, &conversation)
                .unwrap()
                .projected,
            "preparing a newly appended user request must not undo Fork"
        );
        database
            .update_message_llm_context_content("message-3", "enriched new turn")
            .unwrap();
        database
            .update_message_vision_context("message-0", &[], "content 0")
            .unwrap();
        database
            .update_message_llm_context_content("message-1", "content 1")
            .unwrap();
        let projection = load_context_projection(&database, &conversation).unwrap();
        assert!(
            projection.projected,
            "unchanged source replay must preserve the checkpoint"
        );
        assert_eq!(
            crate::conversation::conversation_message_llm_context_content(
                projection.messages.last().unwrap()
            ),
            "enriched new turn"
        );
        assert_eq!(
            database.get_messages(&conversation).unwrap().len(),
            4,
            "canonical evidence remains intact"
        );
        database
            .update_message_vision_context("message-0", &[], "changed archived evidence")
            .unwrap();
        assert!(
            !load_context_projection(&database, &conversation)
                .unwrap()
                .projected,
            "a real archived-source edit must invalidate its old checkpoint"
        );
    }

    #[test]
    fn checkpoint_generation_advances_after_source_invalidation() {
        let (database, conversation) = checkpoint_with_retained_request();
        database
            .update_message_llm_context_content("message-0", "changed archived evidence")
            .unwrap();
        let snapshot = load_compaction_snapshot(&database, &conversation).unwrap();
        let mut input = checkpoint_input(
            &conversation,
            "ctx-rebuilt",
            &snapshot.messages[..2],
            vec!["message-2".into()],
            2,
        );
        input.expected_checkpoint_generation = snapshot.checkpoint_generation;
        assert!(
            matches!(
                commit_context_checkpoint(&database, &input, &CancellationToken::new()).unwrap(),
                CommitOutcome::Committed { .. }
            ),
            "a fresh Fork after invalidation must not reuse a prior generation"
        );
        assert_eq!(
            load_compaction_snapshot(&database, &conversation)
                .unwrap()
                .checkpoint_generation,
            2
        );
        assert!(
            load_context_projection(&database, &conversation)
                .unwrap()
                .projected
        );
        input.operation_id = "ctx-stale-rebuild".into();
        input.idempotency_key = "ctx-stale-rebuild".into();
        assert_eq!(
            commit_context_checkpoint(&database, &input, &CancellationToken::new()).unwrap(),
            CommitOutcome::Superseded,
            "the monotonic generation still fences a stale parallel commit"
        );
    }

    #[test]
    fn checkpoint_rejects_a_plan_after_its_active_checkpoint_was_invalidated() {
        let (database, conversation) = checkpoint_with_retained_request();
        let snapshot = load_compaction_snapshot(&database, &conversation).unwrap();
        let mut input = checkpoint_input(
            &conversation,
            "ctx-stale-active",
            &snapshot.messages[..2],
            vec!["message-2".into()],
            2,
        );
        input.expected_checkpoint_generation = snapshot.checkpoint_generation;
        database
            .update_message_llm_context_content("message-0", "changed archived evidence")
            .unwrap();
        // Even if the original source is restored, invalidation must fence a
        // plan prepared against the old active checkpoint.
        database
            .update_message_llm_context_content("message-0", "content 0")
            .unwrap();
        assert_eq!(
            commit_context_checkpoint(&database, &input, &CancellationToken::new()).unwrap(),
            CommitOutcome::Superseded
        );
    }

    #[test]
    fn checkpoint_rejects_source_image_edits_without_an_active_checkpoint() {
        let (database, conversation) = checkpoint_with_retained_request();
        let mut image = ImageAttachment {
            base64_data: "original-pixels".into(),
            media_type: "image/png".into(),
            original_name: "scan.png".into(),
            attachment_id: Some("image".into()),
            attachment_hash: None,
            vision_analysis: None,
        };
        database
            .update_message_vision_context("message-0", &[image.clone()], "content 0")
            .unwrap();
        assert!(active_checkpoint(&database.conn(), &conversation)
            .unwrap()
            .is_none());
        let snapshot = load_compaction_snapshot(&database, &conversation).unwrap();
        let mut input = checkpoint_input(
            &conversation,
            "ctx-stale-image",
            &snapshot.messages[..2],
            vec!["message-2".into()],
            2,
        );
        input.expected_checkpoint_generation = snapshot.checkpoint_generation;
        // No active checkpoint exists to invalidate; message IDs and replay
        // text are unchanged, but the pending plan no longer has current pixels.
        image.base64_data = "replacement-pixels".into();
        database
            .update_message_vision_context("message-0", &[image], "content 0")
            .unwrap();
        assert_eq!(
            commit_context_checkpoint(&database, &input, &CancellationToken::new()).unwrap(),
            CommitOutcome::Superseded
        );
    }

    #[test]
    fn checkpoint_scopes_vision_cache_expiry_to_changed_archived_evidence() {
        use crate::vision_router::{
            observation_prompt_text, VisionAttachmentAnalysis, VisionAttachmentStatus,
            VisionObservationV1,
        };
        for archived in [false, true] {
            let (database, conversation) = checkpoint_with_retained_request();
            add_message(&database, &conversation, 3, Role::User);
            let message_id = if archived { "message-0" } else { "message-3" };
            let observation: VisionObservationV1 = serde_json::from_value(serde_json::json!({
                "schemaVersion": 1, "attachmentId": "image", "attachmentHash": "a".repeat(64),
                "profileHash": "b".repeat(64), "intent": "dense_text", "ocrText": "verified text",
                "fallbackUsed": false, "privacyScope": "local", "sources": [{"kind":"local_ocr","local":true}],
                "route": {"classifierVersion":1,"intent":"dense_text","plan":"ocr_only","classificationConfidence":1.0}
            })).unwrap();
            let replay = format!(
                "request\n\n{}",
                observation_prompt_text("scan.png", &observation).unwrap()
            );
            let mut image = ImageAttachment {
                base64_data: "source-image".into(),
                media_type: "image/png".into(),
                original_name: "scan.png".into(),
                attachment_id: Some(observation.attachment_id.clone()),
                attachment_hash: Some(observation.attachment_hash.clone()),
                vision_analysis: Some(VisionAttachmentAnalysis {
                    status: VisionAttachmentStatus::Observed,
                    profile_hash: Some(observation.profile_hash.clone()),
                    observation: Some(observation),
                    reason_code: None,
                }),
            };
            database
                .update_message_vision_context(message_id, &[image.clone()], &replay)
                .unwrap();
            if archived {
                let snapshot = load_compaction_snapshot(&database, &conversation).unwrap();
                let mut input = checkpoint_input(
                    &conversation,
                    "ctx-image",
                    &snapshot.messages[..2],
                    vec!["message-2".into(), "message-3".into()],
                    2,
                );
                input.snapshot_high_watermark = 3;
                input.expected_checkpoint_generation = snapshot.checkpoint_generation;
                commit_context_checkpoint(&database, &input, &CancellationToken::new()).unwrap();
            }
            image.vision_analysis.as_mut().unwrap().status = VisionAttachmentStatus::Cached;
            database
                .update_message_vision_context(message_id, &[image], &replay)
                .unwrap();
            assert!(
                load_context_projection(&database, &conversation)
                    .unwrap()
                    .projected,
                "analysis-cache status alone does not change model evidence"
            );
            database.clear_vision_observation_cache().unwrap();
            assert_eq!(
                load_context_projection(&database, &conversation)
                    .unwrap()
                    .projected,
                !archived,
                "cache expiry invalidates only source evidence, not the live tail"
            );
            assert_eq!(database.get_messages(&conversation).unwrap().len(), 4);
        }
    }
}
