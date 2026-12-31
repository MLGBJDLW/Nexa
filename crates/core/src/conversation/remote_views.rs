//! Phone projections avoid loading image blobs, tool payloads, and full traces.
use crate::{db::Database, error::CoreError};
mod continuation;
use rusqlite::{params, OptionalExtension};
use serde_json::{json, Value};

/// Read one public receipt, never the (possibly offloaded) full trace or
/// the provider conversation. This lookup is only used for reviewed turns.
pub(super) fn latest_advisor_review(
    conn: &rusqlite::Connection,
    run_id: &str,
) -> rusqlite::Result<Option<Value>> {
    let mut select = conn.prepare_cached(
        "SELECT payload_json FROM agent_task_run_events
         WHERE run_id=?1 AND event_type='advisorReview'
         ORDER BY created_at DESC, rowid DESC LIMIT 1",
    )?;
    let raw = select
        .query_row([run_id], |row| row.get::<_, Option<String>>(0))
        .optional()?
        .flatten();
    let Some(payload) = raw.and_then(|raw| serde_json::from_str::<Value>(&raw).ok()) else {
        return Ok(None);
    };
    let timeline = &payload["taskTimeline"];
    if timeline["version"] != 1
        || timeline["kind"] != "advisorReview"
        || timeline["visibility"] != "user"
    {
        return Ok(None);
    }
    Ok(
        crate::mixture_of_agents::AdvisorReview::for_display(&timeline["payload"])
            .map(|review| json!(review)),
    )
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct PhoneRun {
    id: String,
    status: String,
    phase: String,
    turn_id: String,
    user_message_id: String,
    final_message_id: Option<String>,
    error_message: Option<String>,
    retryable: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    retry_revision: Option<String>,
}

// Never load the plan, private tool results or turn trace just to poll status.
// This also keeps a malformed legacy snapshot from blocking recovery.
fn current_phone_run(
    conn: &rusqlite::Connection,
    conversation_id: &str,
) -> Result<Option<PhoneRun>, CoreError> {
    require_conversation_scope(conn, conversation_id, true)?;
    Ok(conn.prepare_cached(
        "SELECT r.id,r.status,r.phase,r.turn_id,r.user_message_id,t.assistant_message_id,r.error_message,
                r.status IN ('completed','paused','failed','timed_out','cancelled')
                AND r.user_message_id NOT GLOB 'duplex:*'
                AND r.model IS NOT NULL AND r.provider IS NOT NULL
                AND NOT EXISTS(SELECT 1 FROM workflow_automation_runs WHERE task_run_id=r.id),
                t.display_revision,t.status
         FROM agent_task_runs r
         LEFT JOIN conversation_turns t ON t.id=r.turn_id AND t.conversation_id=r.conversation_id
         WHERE r.conversation_id=?1 ORDER BY r.created_at DESC, r.rowid DESC LIMIT 1",
    )?.query_row([conversation_id], |row| {
        let turn_id: String = row.get(3)?;
        let final_message_id: Option<String> = row.get(5)?;
        let retryable: bool = row.get(7)?;
        let revision: Option<i64> = row.get(8)?;
        let turn_status: Option<String> = row.get(9)?;
        let retry_revision = revision.filter(|_| retryable).map(|revision| {
            super::timeline::display_version(&turn_id, revision, turn_status.as_deref().unwrap_or_default(),
                final_message_id.as_deref().unwrap_or_default(), "")
        });
        Ok(PhoneRun {
        id: row.get(0)?,
        status: row.get(1)?,
        phase: row.get(2)?,
        turn_id,
        user_message_id: row.get(4)?,
        final_message_id,
        error_message: row.get(6)?,
        retryable: retry_revision.is_some(),
        retry_revision,
    })}).optional()?)
}

fn has_duplex_allocations(conn: &rusqlite::Connection) -> Result<bool, CoreError> {
    Ok(conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_temp_master WHERE type='table' AND name='pending_duplex_chats')",
        [], |row| row.get(0),
    )?)
}

pub(crate) fn require_conversation_scope(
    conn: &rusqlite::Connection,
    id: &str,
    remote: bool,
) -> Result<(), CoreError> {
    let visible: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM conversations WHERE id=?1 AND (NOT ?2 OR (parent_conversation_id IS NULL AND id NOT GLOB 'fast-control-*')))",
        params![id, remote], |row| row.get(0),
    )?;
    if !visible {
        return Err(CoreError::NotFound("Conversation not found".into()));
    }
    Ok(())
}

/// The writer keeps the original route briefly so a paired client can roll
/// back just the chat it allocated. No ordinary chat writes touch receipts.
pub(super) fn register_duplex_allocation(
    tx: &rusqlite::Transaction<'_>,
    owner: &str,
    id: &str,
) -> Result<(), CoreError> {
    tx.execute_batch(
        "CREATE TEMP TABLE IF NOT EXISTS pending_duplex_chats(
             id TEXT PRIMARY KEY, owner TEXT NOT NULL, expires INTEGER NOT NULL, updated_at TEXT NOT NULL,
             provider TEXT NOT NULL, model TEXT NOT NULL, connection_id TEXT, selection TEXT);
         DELETE FROM pending_duplex_chats WHERE expires < unixepoch();",
    )?;
    tx.execute(
        "INSERT INTO pending_duplex_chats
         SELECT id,?2,unixepoch()+120,updated_at,provider,model,agent_config_id,model_selection_json
         FROM conversations WHERE id=?1",
        params![id, owner],
    )?;
    Ok(())
}

impl crate::db_executor::DatabaseExecutor {
    pub async fn remote_pending_interactions(
        &self,
        conversation_id: Option<String>,
    ) -> Result<Vec<crate::interaction::InteractionRequest>, CoreError> {
        // The common path is a read-only snapshot. Only a real expiration
        // belongs on the writer lane, where eligibility is checked again.
        let scope = conversation_id.clone();
        let snapshot = self
            .read(move |db| {
                let mut conn = db.conn();
                let tx = conn.transaction()?;
                if crate::interaction::expiration_cutoff(&tx)?.is_some() {
                    return Ok(None);
                }
                Database::phone_interaction_queue(&tx, scope.as_deref()).map(Some)
            })
            .await?
            .value;
        if let Some(requests) = snapshot {
            return Ok(requests);
        }
        self.write(move |db| {
            let mut conn = db.conn();
            crate::interaction::expire_due_requests(&mut conn)?;
            Database::phone_interaction_queue(&conn, conversation_id.as_deref())
        })
        .await
        .map(|result| result.value)
    }
}
impl Database {
    /// Once capture begins, even a silent call owns its chat. Serialize that
    /// binding against a delayed cancellation from a paired client.
    pub fn bind_duplex_chat(&self, id: &str, remote: bool) -> Result<(), CoreError> {
        let mut conn = self.conn();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        require_conversation_scope(&tx, id, remote)?;
        if has_duplex_allocations(&tx)? {
            tx.execute("DELETE FROM pending_duplex_chats WHERE id=?1", [id])?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn discard_empty_duplex_conversation(
        &self,
        owner: &str,
        id: &str,
    ) -> Result<bool, CoreError> {
        let mut conn = self.conn();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        if !has_duplex_allocations(&tx)? {
            return Ok(false);
        }
        let before = tx.total_changes();
        let removed = tx.execute(
            "DELETE FROM conversations WHERE id=?1 AND parent_conversation_id IS NULL
             AND title='' AND title_is_auto=1 AND archived_at IS NULL AND project_id IS NULL
             AND system_prompt='' AND system_prompt_origin='none' AND collection_context_json IS NULL
             AND persona_id IS NULL AND active_context_compaction_id IS NULL
             AND EXISTS(SELECT 1 FROM pending_duplex_chats p WHERE p.id=?1 AND p.owner=?2 AND p.expires>=unixepoch()
                        AND (p.updated_at,p.provider,p.model,p.connection_id,p.selection)
                         IS (conversations.updated_at,conversations.provider,conversations.model,
                             conversations.agent_config_id,conversations.model_selection_json))
             AND NOT EXISTS(SELECT 1 FROM messages WHERE conversation_id=?1)
             AND NOT EXISTS(SELECT 1 FROM agent_task_runs WHERE conversation_id=?1)
             AND NOT EXISTS(SELECT 1 FROM conversations WHERE parent_conversation_id=?1)
             AND NOT EXISTS(SELECT 1 FROM chat_worktrees WHERE conversation_id=?1)
             AND NOT EXISTS(SELECT 1 FROM workflow_automation_delivery_targets WHERE conversation_id=?1)
             AND NOT EXISTS(SELECT 1 FROM workflow_automation_schedule_configs
                            WHERE json_extract(config_json,'$.executionPolicy.conversationId')=?1)",
            params![id, owner],
        )?;
        // Any cascade, including SET NULL on a surviving record, means another
        // feature has claimed the chat. Dropping the transaction restores it all.
        if removed != 1 || tx.total_changes() != before + 1 {
            return Ok(false);
        }
        tx.execute("DELETE FROM pending_duplex_chats WHERE id=?1", [id])?;
        tx.commit()?;
        Ok(true)
    }

    /// Internal delegated transcripts have their own desktop workspace and are
    /// never independent phone chats, including direct-ID reads and controls.
    pub fn require_remote_conversation(&self, conversation_id: &str) -> Result<(), CoreError> {
        require_conversation_scope(&self.conn(), conversation_id, true)
    }

    /// The Fleet pill needs current sibling runs and worker counts, without
    /// transferring historical tasks, artifacts, or delegated transcripts.
    pub fn remote_fleet(
        &self,
        conversation_id: &str,
        include_project: bool,
    ) -> Result<Value, CoreError> {
        self.require_remote_conversation(conversation_id)?;
        let conn = self.conn();
        let mut query = conn.prepare(&format!(
            "SELECT r.id,c.id,r.title,r.status,r.phase,{}
             FROM agent_task_runs r JOIN conversations c ON c.id=r.conversation_id
             WHERE c.archived_at IS NULL AND c.parent_conversation_id IS NULL AND c.id NOT GLOB 'fast-control-*'
             AND (c.id=?1 OR (?2 AND c.project_id=(SELECT project_id FROM conversations WHERE id=?1)))
             AND r.status IN ('running','queued','cancelling','waiting_approval','awaiting_user_input','paused')
             ORDER BY r.updated_at DESC,r.id DESC", super::ACTIVE_WORKERS_SQL
        ))?;
        let runs = query
            .query_map(params![conversation_id, include_project], |row| {
                let (workers, names) = super::active_workers(row, 5)?;
                Ok(json!({
                    "id":row.get::<_,String>(0)?, "conversationId":row.get::<_,String>(1)?,
                    "title":row.get::<_,String>(2)?, "status":row.get::<_,String>(3)?,
                    "phase":row.get::<_,String>(4)?, "workers":workers, "workerNames":names
                }))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(json!(runs))
    }

    pub fn remote_conversations(&self, before: Option<&str>) -> Result<Value, CoreError> {
        let conn = self.conn();
        let mut query = conn.prepare(
            "WITH before AS (
                SELECT EXISTS(SELECT 1 FROM conversation_pins WHERE conversation_id=b.id),b.updated_at,b.id
                FROM conversations b WHERE b.id=?1 AND b.parent_conversation_id IS NULL
            )
            SELECT c.id,c.title,c.model,c.updated_at,c.provider,c.agent_config_id,c.model_selection_json,c.project_id,
                   (p.conversation_id IS NOT NULL) AS pinned
            FROM conversations c LEFT JOIN conversation_pins p ON p.conversation_id=c.id
            WHERE c.archived_at IS NULL AND c.parent_conversation_id IS NULL AND c.id NOT GLOB 'fast-control-*'
              AND (?1 IS NULL OR ((p.conversation_id IS NOT NULL),c.updated_at,c.id)<(SELECT * FROM before))
            ORDER BY pinned DESC,c.updated_at DESC,c.id DESC LIMIT 51"
        )?;
        let mut rows=query.query_map([before],|row|Ok(json!({"id":row.get::<_,String>(0)?,"title":row.get::<_,String>(1)?,"model":row.get::<_,String>(2)?,"updatedAt":row.get::<_,String>(3)?,"provider":row.get::<_,String>(4)?,"agentConfigId":row.get::<_,Option<String>>(5)?,"modelSelection":super::model_selection::read_selection(row,6)?,"projectId":row.get::<_,Option<String>>(7)?,"pinned":row.get::<_,bool>(8)?})))?.collect::<Result<Vec<_>,_>>()?;
        let more = rows.len() > 50;
        rows.truncate(50);
        let cursor = more.then(|| rows.last().unwrap()["id"].clone());
        Ok(json!({"items":rows,"nextCursor":cursor}))
    }
    /// Lightweight task history for the same top-level chats visible on the phone.
    pub fn remote_tasks(&self, before: Option<[String; 3]>) -> Result<Value, CoreError> {
        self.remote_task_page(before, false)
    }

    pub fn remote_task_page(
        &self,
        before: Option<[String; 3]>,
        scheduled_today: bool,
    ) -> Result<Value, CoreError> {
        let conn = self.conn();
        let mut query = conn.prepare(&format!(
            "SELECT r.id, r.conversation_id, substr(COALESCE(NULLIF(r.title,''), NULLIF(c.title,''), r.model),1,180),
                    r.status, r.updated_at, r.created_at, CASE WHEN r.finished_at IS NULL THEN {} ELSE '[]' END
             FROM agent_task_runs r JOIN conversations c ON c.id=r.conversation_id
             WHERE c.parent_conversation_id IS NULL AND c.id NOT GLOB 'fast-control-*' AND c.archived_at IS NULL
               AND (?4 = 0 OR EXISTS (SELECT 1 FROM workflow_automation_runs w
                    WHERE w.task_run_id = r.id AND w.scheduled_for IS NOT NULL
                      AND date(COALESCE(w.finished_at, w.created_at),'localtime') = date('now','localtime')))
               AND (?1 IS NULL OR (r.updated_at,r.created_at,r.id)<(?1,?2,?3))
             ORDER BY r.updated_at DESC,r.created_at DESC,r.id DESC LIMIT 51", super::ACTIVE_WORKERS_SQL
        ))?;
        let [updated, created, id] = before
            .as_ref()
            .map(|cursor| cursor.each_ref().map(String::as_str).map(Some))
            .unwrap_or([None; 3]);
        let mut items = query
            .query_map(params![updated, created, id, scheduled_today], |row| {
                let (_, names) = super::active_workers(row, 6)?;
                Ok(json!({
                    "id":row.get::<_,String>(0)?, "conversationId":row.get::<_,String>(1)?,
                    "title":row.get::<_,Option<String>>(2)?, "status":row.get::<_,String>(3)?,
                    "updatedAt":row.get::<_,String>(4)?, "createdAt":row.get::<_,String>(5)?,
                    "workerNames":names
                }))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let more = items.len() > 50;
        items.truncate(50);
        let cursor = more.then(|| {
            let last = &items[49];
            json!([last["updatedAt"], last["createdAt"], last["id"]])
        });
        Ok(json!({"items":items,"nextCursor":cursor}))
    }

    pub fn remote_archived_conversations(&self, before: Option<&str>) -> Result<Value, CoreError> {
        let cursor = before.map(serde_json::from_str).transpose()?;
        let page = self.conversation_storage_page("archived", cursor.as_ref())?;
        Ok(
            json!({"items":page.entries,"nextCursor":page.next.map(|cursor| serde_json::to_string(&cursor)).transpose()?}),
        )
    }
    /// Older phone builds recorded the exact account and model in the user
    /// message of each accepted turn, before recording them on the chat.
    pub fn remote_conversation_model(&self, id: &str) -> Result<super::Conversation, CoreError> {
        self.require_remote_conversation(id)?;
        let mut chat = self.get_conversation(id)?;
        if chat.agent_config_id.is_none() {
            let legacy = self.conn().query_row(
                "SELECT r.provider,r.model,
                        CASE WHEN json_valid(m.artifacts_json) THEN CAST(json_extract(m.artifacts_json,'$.phoneTurnOptions.connectionId') AS TEXT) END,
                        CASE WHEN json_valid(m.artifacts_json) THEN CAST(json_extract(m.artifacts_json,'$.phoneTurnOptions.modelSelection') AS TEXT) END
                 FROM agent_task_runs r JOIN messages m ON m.id=r.user_message_id
                 WHERE r.conversation_id=?1 ORDER BY r.created_at DESC,r.rowid DESC LIMIT 1",
                [id], |row| Ok((row.get::<_,Option<String>>(0)?,row.get::<_,Option<String>>(1)?,
                    row.get::<_,Option<String>>(2)?,row.get::<_,Option<String>>(3)?)),
            ).optional()?;
            if let Some((Some(provider), Some(model), Some(connection_id), Some(raw))) = legacy {
                if let Some(selection) = serde_json::from_str::<super::TurnModelSelection>(&raw)
                    .ok()
                    .filter(|selection| selection.model == model && !connection_id.is_empty())
                {
                    chat.provider = provider;
                    chat.model = model;
                    chat.agent_config_id = Some(connection_id);
                    chat.model_selection = Some(selection);
                }
            }
        }
        Ok(chat)
    }

    pub fn remote_messages(
        &self,
        conversation_id: &str,
        before: Option<i64>,
    ) -> Result<Value, CoreError> {
        let conversation = self.remote_conversation_model(conversation_id)?;
        let conn = self.conn();
        // Only project call IDs and names. Raw arguments, results, and private
        // provider envelopes should never enter the historical phone page.
        let mut query = conn.prepare(
            "WITH page AS (
                SELECT id, role, substr(content,1,8000) AS content, length(content) AS total,
                    sort_order, created_at, substr(COALESCE(thinking,''),1,4000) AS thinking,
                    length(COALESCE(thinking,'')) AS thinking_total,
                    (role='user' AND COALESCE(display_artifact_kind,'') IN ('steering','questionResponse')) AS continues_turn,
                    (role='user' AND COALESCE(display_artifact_kind,'')='steering') AS steering,
                    CASE WHEN role='assistant' AND json_valid(tool_calls_json) THEN tool_calls_json ELSE '[]' END AS calls,
                    CASE WHEN json_valid(image_attachments_json) THEN image_attachments_json ELSE '[]' END AS attachments,
                    CASE WHEN role='assistant' AND json_valid(artifacts_json) THEN json_extract(artifacts_json,'$.phase')='commentary' ELSE 0 END AS commentary,
                    CASE WHEN role='user' AND json_valid(artifacts_json) THEN json_extract(artifacts_json,'$.collaborationMode.mode')='mixtureOfAgents' ELSE 0 END AS reviewed
                FROM messages
                WHERE conversation_id=?1 AND role IN ('user','assistant')
                  AND (content <> '' OR COALESCE(thinking,'') <> '' OR image_attachments_json IS NOT NULL
                       OR (role='assistant' AND COALESCE(tool_calls_json,'[]') NOT IN ('','[]','null')))
                  AND COALESCE(display_artifact_kind,'') NOT IN ('checkpointContinuation','replayableRuntimeContext')
                  AND (?2 IS NULL OR sort_order<?2)
                ORDER BY sort_order DESC LIMIT 31
             )
             SELECT id,role,content,total,sort_order,created_at,thinking,thinking_total,
                    (COALESCE(commentary,0) OR json_array_length(calls)>0) AS intermediate,
                    (SELECT json_group_array(json_object('id',call_id,'name',name)) FROM (
                        SELECT substr(json_extract(value,'$.id'),1,256) AS call_id,
                               substr(json_extract(value,'$.name'),1,256) AS name
                        FROM json_each(page.calls) WHERE type='object' AND json_type(value,'$.name')='text'
                        LIMIT 32
                    )) AS tool_summaries, continues_turn, steering,
                    (SELECT json_group_array(json_object('index',key,'mediaType',json_extract(value,'$.mediaType'),'originalName',substr(json_extract(value,'$.originalName'),1,512)))
                     FROM json_each(page.attachments) WHERE type='object') AS attachment_summaries,
                    CASE WHEN reviewed AND NOT continues_turn THEN
                        (SELECT r.id FROM agent_task_runs r WHERE r.conversation_id=?1 AND r.user_message_id=page.id
                         ORDER BY r.created_at DESC, r.id DESC LIMIT 1) END AS reviewed_run
             FROM page ORDER BY sort_order DESC",
        )?;
        let mut rows = query
            .query_map(params![conversation_id, before], |row| {
                let calls: String = row.get(9)?;
                let tools: Value = serde_json::from_str(&calls).map_err(|error| {
                    rusqlite::Error::FromSqlConversionFailure(
                        9,
                        rusqlite::types::Type::Text,
                        Box::new(error),
                    )
                })?;
                let mut message = json!({"id":row.get::<_,String>(0)?, "role":row.get::<_,String>(1)?,
                "content":row.get::<_,String>(2)?, "totalChars":row.get::<_,u64>(3)?,
                "sortOrder":row.get::<_,i64>(4)?, "createdAt":row.get::<_,String>(5)?,
                "thinking":row.get::<_,String>(6)?, "thinkingTotalChars":row.get::<_,u64>(7)?,
                "intermediate":row.get::<_,bool>(8)?, "toolCalls":tools, "continuesTurn":row.get::<_,bool>(10)?,
                "steering":row.get::<_,bool>(11)?, "attachments":serde_json::from_str::<Value>(&row.get::<_,String>(12)?).unwrap_or_else(|_| json!([]))});
                if let Some(run) = row.get::<_,Option<String>>(13)? {
                    if let Some(review) = latest_advisor_review(&conn, &run)? {
                        message["advisorReviews"] = json!([review]);
                    }
                }
                Ok(message)
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let more = rows.len() > 30;
        rows.truncate(30);
        let cursor = more.then(|| rows.last().unwrap()["sortOrder"].clone());
        rows.reverse();
        // A page can begin inside a long turn. Include the owning prompt ID
        // on that boundary row so a phone can attach live replay without
        // loading an earlier page or guessing from tool names or text.
        if let Some(first) = rows
            .first_mut()
            .filter(|row| more && (row["role"] != "user" || row["continuesTurn"] == true))
        {
            let anchor: Option<String> = conn
                .query_row(
                    &format!(
                        "SELECT id FROM messages WHERE conversation_id=?1 AND {} AND sort_order<?2
                 ORDER BY sort_order DESC, id DESC LIMIT 1",
                        super::ROOT_PREDICATE
                    ),
                    params![conversation_id, first["sortOrder"].as_i64()],
                    |row| row.get(0),
                )
                .optional()?;
            if let Some(id) = anchor {
                first["precedingUserId"] = json!(id);
            }
        }
        Ok(
            json!({"conversation":{"id":conversation.id,"title":conversation.title,"model":conversation.model,"provider":conversation.provider,"agentConfigId":conversation.agent_config_id,"modelSelection":conversation.model_selection},"messages":rows,"beforeOrder":cursor}),
        )
    }
    pub fn remote_message_text(
        &self,
        conversation_id: &str,
        message_id: &str,
        offset: u32,
    ) -> Result<Value, CoreError> {
        self.require_remote_conversation(conversation_id)?;
        let conn = self.conn();
        Ok(conn.query_row("SELECT substr(content,?3+1,8000),length(content) FROM messages WHERE conversation_id=?1 AND id=?2 AND role IN ('user','assistant') AND COALESCE(display_artifact_kind,'') NOT IN ('checkpointContinuation','replayableRuntimeContext')",params![conversation_id,message_id,offset],|row|Ok(json!({"content":row.get::<_,String>(0)?,"totalChars":row.get::<_,u64>(1)?,"offset":offset})))?)
    }
    /// Fetch one attachment only when its thumbnail is visible. Never put image
    /// blobs or vision observations into the paginated history envelope.
    pub fn remote_message_attachment(
        &self,
        conversation_id: &str,
        message_id: &str,
        index: u32,
    ) -> Result<Value, CoreError> {
        self.require_remote_conversation(conversation_id)?;
        let raw: Option<String> = self.conn().query_row(
            "SELECT (SELECT entry FROM chat_image_parts WHERE message_id=messages.id AND ordinal=?3)
             FROM messages WHERE conversation_id=?1 AND id=?2 AND role='user'
             AND COALESCE(display_artifact_kind,'') NOT IN ('checkpointContinuation','replayableRuntimeContext')",
            params![conversation_id, message_id, index], |row| row.get(0),
        ).optional()?.flatten();
        let raw = raw.ok_or_else(|| CoreError::NotFound("Message attachment not found".into()))?;
        let attachment: Value = serde_json::from_str(&raw)?;
        let media_type = attachment["mediaType"].as_str().unwrap_or("");
        let data = attachment["base64Data"].as_str().unwrap_or("");
        if !matches!(
            media_type,
            "image/png" | "image/jpeg" | "image/webp" | "image/gif"
        ) || data.is_empty()
            || data.len() > 12 * 1024 * 1024
        {
            return Err(CoreError::InvalidInput(
                "Attachment cannot be displayed as an image".into(),
            ));
        }
        Ok(
            json!({"mediaType":media_type,"base64Data":data,"originalName":attachment["originalName"]}),
        )
    }

    pub fn remote_latest_run(&self, conversation_id: &str) -> Result<Option<String>, CoreError> {
        Self::remote_latest_run_on(&self.conn(), conversation_id)
    }

    pub(crate) fn remote_latest_run_on(
        conn: &rusqlite::Connection,
        conversation_id: &str,
    ) -> Result<Option<String>, CoreError> {
        Ok(conn.query_row("SELECT r.id FROM agent_task_runs r JOIN conversations c ON c.id=r.conversation_id WHERE r.conversation_id=?1 AND c.parent_conversation_id IS NULL AND c.id NOT GLOB 'fast-control-*' ORDER BY r.created_at DESC,r.rowid DESC LIMIT 1",[conversation_id],|row|row.get(0)).optional()?)
    }

    pub fn remote_message_thinking(
        &self,
        conversation_id: &str,
        message_id: &str,
        offset: u32,
    ) -> Result<Value, CoreError> {
        self.require_remote_conversation(conversation_id)?;
        Ok(self.conn().query_row("SELECT substr(COALESCE(thinking,''),?3+1,4000),length(COALESCE(thinking,'')) FROM messages WHERE conversation_id=?1 AND id=?2 AND role='assistant' AND COALESCE(display_artifact_kind,'') NOT IN ('checkpointContinuation','replayableRuntimeContext')",params![conversation_id,message_id,offset],|row|Ok(json!({"content":row.get::<_,String>(0)?,"totalChars":row.get::<_,u64>(1)?,"offset":offset})))?)
    }

    /// Standalone phone continuation needs only an identity. Admission and
    /// checkpoint consumption are still validated by the launch transaction.
    pub fn remote_current_run(&self, conversation_id: &str) -> Result<Value, CoreError> {
        let conn = self.conn();
        let run = current_phone_run(&conn, conversation_id)?;
        let checkpoint = if let Some(run) = run.as_ref().filter(|run| run.status == "paused") {
            conn.query_row(
                "SELECT checkpoint.id FROM task_resume_checkpoints checkpoint
                 JOIN conversations c ON c.id=?2 AND c.archived_at IS NULL
                 WHERE checkpoint.run_id=?1
                 ORDER BY datetime(checkpoint.created_at) DESC, checkpoint.rowid DESC LIMIT 1",
                params![run.id, conversation_id],
                |row| Ok(json!({"id":row.get::<_,String>(0)?})),
            )
            .optional()?
        } else {
            None
        };
        Ok(json!({"run": run, "checkpoint": checkpoint}))
    }

    /// A bounded run projection with a frozen ledger head. Sequence holes are
    /// intentional when live previews were not persisted; the phone must use
    /// this authority rather than wait forever for every integer in the stream.
    pub fn remote_run_page(
        &self,
        conversation_id: &str,
        known_run_id: Option<&str>,
        after_sequence: u64,
        durable_high_water: Option<u64>,
    ) -> Result<Value, CoreError> {
        let Some(run) = current_phone_run(&self.conn(), conversation_id)? else {
            if known_run_id.is_some() {
                return Err(CoreError::NotFound(
                    "Run does not belong to this conversation".into(),
                ));
            }
            return Ok(
                json!({"run":null,"events":[],"hasMore":false,"durableHighWater":0,"nextSequence":null}),
            );
        };
        let same_run = known_run_id == Some(run.id.as_str());
        let page = self.list_agent_run_event_page(
            &run.id,
            if same_run { after_sequence } else { 0 },
            if same_run { durable_high_water } else { None },
            128,
        )?;
        Ok(json!({
            "run":run,
            "events":page.events,"hasMore":page.has_more,"nextSequence":page.next_after_event_seq,
            "durableHighWater":page.durable_high_water,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        conversation::{ConversationMessage, CreateConversationInput},
        llm::Role,
    };
    fn phone_revision(db: &Database, chat: &str) -> String {
        current_phone_run(&db.conn(), chat)
            .unwrap()
            .unwrap()
            .retry_revision
            .unwrap()
    }
    #[test]
    fn discard_empty_duplex_chat_requires_an_unused_allocation_from_the_same_phone() {
        let db = Database::open_memory().unwrap();
        let selection = serde_json::from_value(json!({"model":"test"})).unwrap();
        let create = || {
            db.create_remote_routed_conversation("custom", "account", &selection, Some("phone-a"))
                .unwrap()
                .id
        };
        let normal = db
            .create_routed_conversation("custom", "account", &selection)
            .unwrap();
        assert!(!db
            .discard_empty_duplex_conversation("phone-a", &normal.id)
            .unwrap());
        let unused = create();
        assert!(!db
            .discard_empty_duplex_conversation("phone-b", &unused)
            .unwrap());
        assert!(db
            .discard_empty_duplex_conversation("phone-a", &unused)
            .unwrap());
        assert!(!db
            .discard_empty_duplex_conversation("phone-a", &unused)
            .unwrap());
        let bound = create();
        db.bind_duplex_chat(&bound, true).unwrap();
        assert!(!db
            .discard_empty_duplex_conversation("phone-a", &bound)
            .unwrap());
        let renamed = create();
        db.rename_conversation_by_user(&renamed, "Keep").unwrap();
        assert!(!db
            .discard_empty_duplex_conversation("phone-a", &renamed)
            .unwrap());
        let had_message = create();
        db.conn().execute("INSERT INTO messages(id,conversation_id,role,content,sort_order) VALUES('m',?1,'user','Keep',0)", [&had_message]).unwrap();
        assert!(!db
            .discard_empty_duplex_conversation("phone-a", &had_message)
            .unwrap());
        let pinned = create();
        db.conn()
            .execute(
                "INSERT INTO conversation_pins(conversation_id) VALUES(?1)",
                [&pinned],
            )
            .unwrap();
        assert!(!db
            .discard_empty_duplex_conversation("phone-a", &pinned)
            .unwrap());
        assert!(db.get_conversation(&pinned).is_ok());
        assert_eq!(
            db.conn()
                .query_row(
                    "SELECT COUNT(*) FROM conversation_pins WHERE conversation_id=?1",
                    [&pinned],
                    |row| row.get::<_, i64>(0)
                )
                .unwrap(),
            1
        );
    }
    #[tokio::test]
    async fn remote_interactions_work_with_a_file_backed_database() {
        let directory = tempfile::tempdir().unwrap();
        let db = Database::new(directory.path().join("remote.db")).unwrap();
        let executor = crate::db_executor::DatabaseExecutor::new(db, 8).unwrap();
        // A quiet phone must be able to inspect its inbox while the primary
        // connection is committing unrelated work.
        let mut writer = rusqlite::Connection::open(directory.path().join("remote.db")).unwrap();
        let lock = writer
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .unwrap();
        let requests = tokio::time::timeout(
            std::time::Duration::from_secs(2),
            executor.remote_pending_interactions(None),
        )
        .await;
        lock.rollback().unwrap();
        assert!(requests
            .expect("idle question polling waited for the writer")
            .unwrap()
            .is_empty());
    }
    #[test]
    fn remote_pages_preserve_unicode_and_skip_large_runtime_payloads() {
        let db = Database::open_memory().unwrap();
        let selection = super::super::TurnModelSelection {
            service_tier: None,
            model: "fixture".into(),
            reasoning_enabled: Some(true),
            reasoning_effort: Some("high".into()),
            thinking_budget: None,
        };
        let chat = db
            .create_routed_conversation("custom", "account-b", &selection)
            .unwrap();
        let list = db.remote_conversations(None).unwrap();
        assert_eq!(list["items"][0]["agentConfigId"], "account-b");
        assert_eq!(list["items"][0]["modelSelection"], json!(selection));
        for index in 0..35 {
            let mut artifacts = json!({"providerTurnEnvelope":{"secret":"never return"}, "huge":"x".repeat(100_000)});
            let mut tool_calls = Vec::new();
            if index == 3 || index == 31 {
                artifacts["kind"] = json!("steering");
            } else if index == 4 {
                artifacts["kind"] = json!("questionResponse");
            } else if index == 32 {
                artifacts["phase"] = json!("commentary");
            } else if index == 33 {
                tool_calls.push(crate::llm::ToolCallRequest {
                    id: "inspect".into(),
                    name: "read_file".into(),
                    arguments: json!({"path":"report.md"}).to_string(),
                    thought_signature: None,
                });
            }
            db.add_message(&ConversationMessage {
                id: format!("m{index}"),
                conversation_id: chat.id.clone(),
                role: if index == 5 || index >= 32 {
                    Role::Assistant
                } else {
                    Role::User
                },
                content: if index == 34 {
                    "你好🙂".repeat(3000)
                } else if index == 33 {
                    String::new()
                } else {
                    "message".into()
                },
                tool_call_id: None,
                tool_calls,
                artifacts: Some(artifacts),
                token_count: 1,
                created_at: String::new(),
                sort_order: index,
                thinking: None,
                image_attachments: (index == 30).then(|| {
                    vec![crate::conversation::ImageAttachment {
                        base64_data: "cGl4ZWxz".into(),
                        media_type: "image/png".into(),
                        original_name: "photo.png".into(),
                        attachment_id: None,
                        attachment_hash: None,
                        vision_analysis: None,
                    }]
                }),
            })
            .unwrap();
        }
        db.add_message(&ConversationMessage {
            id: "resume-control".into(),
            conversation_id: chat.id.clone(),
            role: Role::User,
            content: "Private checkpoint and runtime instructions".into(),
            tool_call_id: None,
            tool_calls: vec![],
            artifacts: Some(json!({"kind":"checkpointContinuation"})),
            token_count: 0,
            created_at: String::new(),
            sort_order: 35,
            thinking: None,
            image_attachments: None,
        })
        .unwrap();
        assert!(db
            .remote_message_text(&chat.id, "resume-control", 0)
            .is_err());
        let page = db.remote_messages(&chat.id, None).unwrap();
        assert_eq!(page["conversation"]["agentConfigId"], "account-b");
        assert_eq!(page["conversation"]["modelSelection"], json!(selection));
        assert!(!page.to_string().contains("Private checkpoint"));
        assert!(!page.to_string().contains("cGl4ZWxz"));
        assert_eq!(
            page["messages"][25]["attachments"],
            json!([{"index":0,"mediaType":"image/png","originalName":"photo.png"}])
        );
        assert_eq!(
            db.remote_message_attachment(&chat.id, "m30", 0).unwrap()["base64Data"],
            "cGl4ZWxz"
        );
        assert!(db.remote_message_attachment(&chat.id, "m30", 1).is_err());
        assert!(db
            .remote_message_attachment("other-conversation", "m30", 0)
            .is_err());
        assert!(db
            .remote_message_attachment(&chat.id, "resume-control", 0)
            .is_err());
        assert_eq!(
            db.get_messages(&chat.id)
                .unwrap()
                .iter()
                .find(|message| message.id == "m30")
                .unwrap()
                .image_attachments
                .as_ref()
                .unwrap()[0]
                .base64_data,
            "cGl4ZWxz"
        );
        assert_eq!(page["messages"].as_array().unwrap().len(), 30);
        assert_eq!(page["messages"][0]["sortOrder"], 5);
        assert_eq!(page["messages"][0]["precedingUserId"], "m2");
        assert_eq!(page["messages"][26]["continuesTurn"], true);
        assert_eq!(page["messages"][27]["intermediate"], true);
        assert_eq!(page["messages"][28]["intermediate"], true);
        assert_eq!(
            page["messages"][28]["toolCalls"],
            json!([{"id":"inspect","name":"read_file"}])
        );
        assert!(!page.to_string().contains("report.md"));
        assert_eq!(page["messages"][29]["intermediate"], false);
        assert_eq!(page["beforeOrder"], 5);
        assert!(!page.to_string().contains("never return"));
        let first = page["messages"][29]["content"].as_str().unwrap();
        assert_eq!(first.chars().count(), 8000);
        let tail = db.remote_message_text(&chat.id, "m34", 8000).unwrap();
        assert_eq!(
            format!("{first}{}", tail["content"].as_str().unwrap()),
            "你好🙂".repeat(3000)
        );
        let older = db.remote_messages(&chat.id, Some(5)).unwrap();
        assert_eq!(older["messages"].as_array().unwrap().len(), 5);
        assert!(older["beforeOrder"].is_null());
        assert!(db.remote_message_text("other", "m34", 0).is_err());
        assert!(db.remote_latest_run(&chat.id).unwrap().is_none());
        let mut latest = String::new();
        for message_id in ["m0", "m1"] {
            let turn = db
                .create_conversation_turn(&chat.id, message_id, None)
                .unwrap();
            latest = db
                .create_agent_task_run(&chat.id, &turn.id, message_id, "test", None, None)
                .unwrap()
                .id;
        }
        assert_eq!(
            db.remote_latest_run(&chat.id).unwrap().as_deref(),
            Some(latest.as_str())
        );
        assert!(db.remote_latest_run("other").unwrap().is_none());
        let child = db
            .delegated_conversation(&chat.id, "worker", "custom", "fixture")
            .unwrap();
        let message = ConversationMessage {
            id: "private-worker-message".into(),
            conversation_id: child.id.clone(),
            role: Role::User,
            content: "Internal worker transcript".into(),
            tool_call_id: None,
            tool_calls: vec![],
            artifacts: None,
            token_count: 4,
            created_at: String::new(),
            sort_order: 0,
            thinking: None,
            image_attachments: None,
        };
        db.add_message(&message).unwrap();
        let turn = db
            .create_conversation_turn(&child.id, &message.id, None)
            .unwrap();
        let run = db
            .create_agent_task_run(&child.id, &turn.id, &message.id, "worker", None, None)
            .unwrap();
        let listing = db.remote_conversations(None).unwrap();
        assert_eq!(listing["items"].as_array().unwrap().len(), 1);
        assert_eq!(listing["items"][0]["id"], chat.id);
        assert!(db.require_remote_conversation(&child.id).is_err());
        assert!(db.remote_messages(&child.id, None).is_err());
        assert!(db.remote_message_text(&child.id, &message.id, 0).is_err());
        assert!(db.remote_latest_run(&child.id).unwrap().is_none());
        assert!(db
            .remote_run_page(&child.id, Some(&run.id), 0, None)
            .is_err());
        assert!(
            db.get_conversation(&child.id).is_ok(),
            "the desktop child workspace remains available"
        );
    }

    #[test]
    fn remote_history_preserves_readable_thinking_without_private_replay() {
        let db = Database::open_memory().unwrap();
        let chat = db
            .create_conversation(&CreateConversationInput {
                provider: "custom".into(),
                model: "fixture".into(),
                system_prompt: None,
                collection_context: None,
                project_id: None,
                persona_id: None,
            })
            .unwrap();
        db.add_message(&ConversationMessage {
            id: "thinking-history".into(),
            conversation_id: chat.id.clone(),
            role: Role::Assistant,
            content: "Result".into(),
            tool_call_id: None,
            tool_calls: vec![],
            artifacts: Some(
                json!({"providerTurnEnvelope":{"secret":"opaque replay must stay private"}}),
            ),
            token_count: 1,
            created_at: String::new(),
            sort_order: 0,
            thinking: Some("思考🙂".repeat(3000)),
            image_attachments: None,
        })
        .unwrap();
        let page = db.remote_messages(&chat.id, None).unwrap();
        assert_eq!(page["messages"][0]["thinkingTotalChars"], 9000);
        assert_eq!(
            page["messages"][0]["thinking"]
                .as_str()
                .unwrap()
                .chars()
                .count(),
            4000
        );
        assert!(!page.to_string().contains("opaque replay"));
        let tail = db
            .remote_message_thinking(&chat.id, "thinking-history", 8000)
            .unwrap();
        assert_eq!(tail["content"].as_str().unwrap().chars().count(), 1000);
        assert!(db
            .remote_message_thinking("other", "thinking-history", 0)
            .is_err());
    }

    #[test]
    fn paired_retry_keeps_the_host_advisor_roster_private_and_fails_closed_on_drift() {
        let db = Database::open_memory().unwrap();
        let account = |id: &str| {
            db.save_agent_config(
                &serde_json::from_value(json!({
                    "id":id,"name":id,"provider":"open_ai","model":"gpt-5",
                    "apiKey":"private-key","isDefault":id=="actor"
                }))
                .unwrap(),
            )
            .unwrap()
        };
        let actor = account("actor");
        let advisor = account("advisor");
        let chat = db
            .create_routed_conversation(&actor.provider, &actor.id, &(&actor).into())
            .unwrap();
        let roles = json!({"advisors":[{"name":"Verifier","brief":"never-forward-this",
            "route":{"connectionId":advisor.id,"provider":advisor.provider,
                     "providerEndpointId":advisor.provider_endpoint_id,"model":"gpt-5-mini"}}]});
        let artifacts = json!({
            "collaborationMode":{"kind":"agentCollaborationMode","version":1,"mode":"mixtureOfAgents","preset":"custom"},
            "orchestrationProfile":{"kind":"orchestrationProfile","version":1,"profile":"custom"},
            "customOrchestration":{"maxParallel":3,"maxCallsPerTurn":5},"moaRoles":roles
        });
        let prompt: ConversationMessage = serde_json::from_value(json!({
            "id":"root","conversationId":chat.id,"role":"user","content":"Review",
            "toolCalls":[],"tokenCount":1,"createdAt":"","sortOrder":0,"artifacts":artifacts
        }))
        .unwrap();
        let selection = (&actor).into();
        let route = crate::conversation::TurnModelRoute::Conversation {
            provider: &actor.provider,
            connection_id: &actor.id,
            selection: &selection,
        };
        let run = db
            .create_agent_turn_with_route(&prompt, "Review", route, "initial", None)
            .unwrap();
        db.finish_agent_task_run(&run.run_id, "cancelled", None, None, None)
            .unwrap();
        db.finalize_conversation_turn(&run.turn_id, "cancelled", None, None)
            .unwrap();
        let revision = phone_revision(&db, &chat.id);
        let retry = || db.paired_reply_retry(&chat.id, &run.run_id, &revision, true);
        let request = retry().unwrap();
        assert_eq!(request.execution_mode.as_str(), "plan");
        assert_eq!(
            request.custom_orchestration.unwrap().max_calls_per_turn,
            Some(5)
        );
        let restored = request.moa_roles.unwrap();
        assert_eq!(restored.advisors[0].brief, "never-forward-this");
        assert_eq!(restored.advisors[0].route.connection_id, advisor.id);
        assert_eq!(restored.advisors[0].route.model, "gpt-5-mini");
        for view in [
            db.remote_messages(&chat.id, None).unwrap(),
            db.remote_current_run(&chat.id).unwrap(),
            db.remote_run_page(&chat.id, None, 0, None).unwrap(),
        ] {
            let output = view.to_string();
            assert!(!output.contains("never-forward-this") && !output.contains("private-key"));
        }
        // A runtime can set tighter limits. Embedded roles in the snapshot
        // have no authority to replace the original per-account selection.
        let runtime = |preset: &str| {
            let data = json!({"runtimeSession":{"config":{"conversationId":chat.id,
                "taskRunId":run.run_id,"provider":actor.provider,"model":actor.model,
                "metadata":{"agentConfigId":actor.id},"collaborationMode":"mixtureOfAgents",
                "moaPreset":preset,"moaRoles":{"advisors":[]},"orchestrationProfile":"custom",
                "customOrchestration":{"maxCallsPerTurn":1}}}});
            db.conn()
                .execute(
                    "UPDATE agent_task_runs SET artifacts_json=?2 WHERE id=?1",
                    params![run.run_id, data.to_string()],
                )
                .unwrap();
        };
        runtime("fastReview");
        assert!(retry().is_err());
        runtime("custom");
        let retry_with_runtime = retry().unwrap();
        assert_eq!(
            retry_with_runtime
                .custom_orchestration
                .unwrap()
                .max_calls_per_turn,
            Some(1)
        );
        assert_eq!(retry_with_runtime.moa_roles.unwrap(), restored);
        db.delete_agent_config(&advisor.id).unwrap();
        let error = retry().unwrap_err().to_string();
        assert!(!error.contains("never-forward-this"));
    }

    #[test]
    fn paired_retry_before_runtime_setup_keeps_the_launch_account_and_selection() {
        use crate::conversation::{TurnModelRoute, TurnModelSelection};
        let db = Database::open_memory().unwrap();
        let profile = |id: &str, model: &str| {
            db.save_agent_config(
                &serde_json::from_value(json!({
                    "id":id, "name":id, "provider":"open_ai", "model":model,
                    "baseUrl":format!("https://{id}.example.test"), "apiKey":"private-key",
                    "isDefault":id=="original"
                }))
                .unwrap(),
            )
            .unwrap()
        };
        let original = profile("original", "gpt-5");
        let other = profile("other", "gpt-5-mini");
        let selection = TurnModelSelection {
            model: other.model.clone(),
            reasoning_effort: Some("high".into()),
            ..TurnModelSelection::from(&original)
        };
        let chat = db
            .create_routed_conversation(&original.provider, &original.id, &selection)
            .unwrap();
        let prompt: ConversationMessage = serde_json::from_value(json!({
            "id":"image", "conversationId":chat.id, "role":"user", "content":"Describe",
            "toolCalls":[],"tokenCount":1,"createdAt":"","sortOrder":0,
            "imageAttachments":[{"mediaType":"image/png","base64Data":"AQID","originalName":"example.png"}]
        })).unwrap();
        let route = TurnModelRoute::Conversation {
            provider: &original.provider,
            connection_id: &original.id,
            selection: &selection,
        };
        let mut run = db
            .create_agent_turn_with_route(&prompt, "Describe", route, "start", None)
            .unwrap();
        for attempt in 0..2 {
            db.finish_agent_task_run(&run.run_id, "cancelled", None, None, None)
                .unwrap();
            db.finalize_conversation_turn(&run.turn_id, "cancelled", None, None)
                .unwrap();
            db.persist_conversation_model(&chat.id, &other).unwrap();
            let revision = phone_revision(&db, &chat.id);
            let retry = db
                .paired_reply_retry(&chat.id, &run.run_id, &revision, false)
                .unwrap();
            assert_eq!(retry.agent_config_id.as_deref(), Some(original.id.as_str()));
            assert_eq!(retry.model_selection.as_ref(), Some(&selection));
            assert_eq!(retry.attachments[0].base64_data, "AQID");
            if attempt == 0 {
                run = db
                    .retry_agent_turn_with_route(
                        &prompt,
                        &prompt.id,
                        "Describe",
                        route,
                        &retry.idempotency_key,
                        retry.retry_expected_tail.as_ref(),
                    )
                    .unwrap();
            }
        }
        // An old run with no identity is ambiguous even if only one account
        // has the selected model as its default. A removed account stays gone.
        let raw: String = db
            .conn()
            .query_row(
                "SELECT launch_route_json FROM agent_task_runs WHERE id=?1",
                [&run.run_id],
                |row| row.get(0),
            )
            .unwrap();
        assert!(!raw.contains("private-key") && !raw.contains("example.test"));
        db.conn()
            .execute(
                "UPDATE agent_task_runs SET launch_route_json=NULL WHERE id=?1",
                [&run.run_id],
            )
            .unwrap();
        let revision = phone_revision(&db, &chat.id);
        assert!(db
            .paired_reply_retry(&chat.id, &run.run_id, &revision, false)
            .is_err());
        db.conn()
            .execute(
                "UPDATE agent_task_runs SET launch_route_json=?2 WHERE id=?1",
                [&run.run_id, &raw],
            )
            .unwrap();
        db.delete_agent_config(&original.id).unwrap();
        assert!(db
            .paired_reply_retry(&chat.id, &run.run_id, &revision, false)
            .is_err());
    }

    #[test]
    fn phone_retry_keeps_the_original_attachment_and_rechecks_the_visible_run() {
        let db = Database::open_memory().unwrap();
        db.save_agent_config(
            &serde_json::from_value(json!({
                "id":"source","name":"source","provider":"open_ai","model":"fixture",
                "apiKey":"fixture","isDefault":true
            }))
            .unwrap(),
        )
        .unwrap();
        let saved = db.get_agent_config("source").unwrap();
        let chat = db
            .create_routed_conversation(&saved.provider, &saved.id, &(&saved).into())
            .unwrap();
        let prompt: ConversationMessage = serde_json::from_value(json!({
            "id":"root","conversationId":chat.id,"role":"user","content":"Review".repeat(1600),
            "toolCalls":[],"tokenCount":1,"createdAt":"","sortOrder":0,
            "imageAttachments":[{"mediaType":"image/png","base64Data":"AQID".repeat(8192),"originalName":"report.png"}],
        })).unwrap();
        let launch = db
            .create_agent_turn_and_run(
                &prompt,
                "Review",
                Some(&saved.provider),
                Some(&saved.model),
                "first",
            )
            .unwrap();
        let finish = |run: &str, turn: &str| {
            db.finish_agent_task_run(run, "completed", None, None, None)
                .unwrap();
            db.finalize_conversation_turn(turn, "success", None, None)
                .unwrap();
        };
        finish(&launch.run_id, &launch.turn_id);
        let revision = phone_revision(&db, &chat.id);
        let retry = db
            .paired_reply_retry(&chat.id, &launch.run_id, &revision, true)
            .unwrap();
        assert_eq!(retry.execution_mode.as_str(), "plan");
        assert_eq!(
            retry
                .retry_expected_tail
                .as_ref()
                .unwrap()
                .detail_revision
                .as_deref(),
            Some(revision.as_str())
        );
        assert_eq!(retry.agent_config_id.as_deref(), Some("source"));
        assert_eq!(retry.message, prompt.content);
        assert_eq!(retry.attachments[0].base64_data, "AQID".repeat(8192));
        assert!(retry.resume_checkpoint_id.is_none());
        let replace = |key: &str| {
            db.retry_agent_turn_and_run(
                &prompt,
                &prompt.id,
                "Review",
                Some(&saved.provider),
                Some(&saved.model),
                key,
            )
        };
        let next = replace(&retry.idempotency_key).unwrap();
        assert_eq!(
            db.phone_retry_receipt(&chat.id, &launch.run_id)
                .unwrap()
                .unwrap()
                .run_id,
            next.run_id
        );
        finish(&next.run_id, &next.turn_id);
        let revision = phone_revision(&db, &chat.id);
        let stale = db
            .paired_reply_retry(&chat.id, &next.run_id, &revision, false)
            .unwrap();
        let newer = replace("desktop-retry").unwrap();
        finish(&newer.run_id, &newer.turn_id);
        assert!(matches!(
            replace(&stale.idempotency_key),
            Err(CoreError::Conflict(_))
        ));
        assert_eq!(db.remote_latest_run(&chat.id).unwrap(), Some(newer.run_id));
        assert!(db.phone_retry_receipt(&chat.id, &launch.run_id).is_err());
    }

    #[test]
    fn remote_run_recovery_preserves_sparse_sequences_and_frozen_pages() {
        use crate::agent::StreamBlockChannel;
        use crate::agent_run::AgentRunEvent;
        let db = Database::open_memory().unwrap();
        let chat = db
            .create_conversation(&CreateConversationInput {
                provider: "custom".into(),
                model: "fixture".into(),
                system_prompt: None,
                collection_context: None,
                project_id: None,
                persona_id: None,
            })
            .unwrap();
        db.add_message(&ConversationMessage {
            id: "user".into(),
            conversation_id: chat.id.clone(),
            role: Role::User,
            content: "test".into(),
            tool_call_id: None,
            tool_calls: vec![],
            artifacts: Some(json!({"phoneTurnOptions":{"connectionId":"legacy-account",
                "modelSelection":{"model":"pinned","reasoningEffort":"high"}}})),
            token_count: 1,
            created_at: String::new(),
            sort_order: 0,
            thinking: None,
            image_attachments: None,
        })
        .unwrap();
        let turn = db.create_conversation_turn(&chat.id, "user", None).unwrap();
        let run = db
            .create_agent_task_run(
                &chat.id,
                &turn.id,
                "user",
                "test",
                Some("openai"),
                Some("pinned"),
            )
            .unwrap();
        let legacy = db.remote_conversation_model(&chat.id).unwrap();
        assert_eq!(legacy.agent_config_id.as_deref(), Some("legacy-account"));
        assert_eq!(legacy.provider, "openai");
        assert_eq!(legacy.model, "pinned");
        assert_eq!(
            legacy.model_selection.unwrap().reasoning_effort.as_deref(),
            Some("high")
        );
        let events = (0..130)
            .map(|index| {
                AgentRunEvent::output_delta(
                    &run.id,
                    Some(&turn.id),
                    index * 2 + 1,
                    "answer",
                    StreamBlockChannel::Answer,
                    index as usize,
                    "x",
                )
            })
            .collect::<Vec<_>>();
        db.save_agent_run_events(&events).unwrap();
        // Reconnecting does not need the plan or private tool artifacts.
        // A malformed legacy plan must not lock out the entire chat.
        db.conn()
            .execute(
                "UPDATE agent_task_runs SET plan_json='{' WHERE id=?1",
                [&run.id],
            )
            .unwrap();
        let first = db.remote_run_page(&chat.id, None, 999, Some(999)).unwrap();
        assert_eq!(
            db.remote_current_run(&chat.id).unwrap()["run"],
            first["run"]
        );
        assert_eq!(first["events"].as_array().unwrap().len(), 128);
        assert_eq!(first["durableHighWater"], 259);
        assert_eq!(first["nextSequence"], 255);
        assert_eq!(first["hasMore"], true);
        db.save_agent_run_events(&[AgentRunEvent::output_delta(
            &run.id,
            Some(&turn.id),
            261,
            "answer",
            StreamBlockChannel::Answer,
            130,
            "y",
        )])
        .unwrap();
        let second = db
            .remote_run_page(&chat.id, Some(&run.id), 255, Some(259))
            .unwrap();
        assert_eq!(second["events"].as_array().unwrap().len(), 2);
        assert_eq!(second["nextSequence"], 259);
        assert_eq!(second["hasMore"], false);
        assert!(second["run"]["finalMessageId"].is_null());
        assert!(db.remote_run_page("other", Some(&run.id), 0, None).is_err());
    }
}
