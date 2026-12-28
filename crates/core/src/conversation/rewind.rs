//! Fork a chat at a model request boundary. File restoration is optional
//! and uses the versioned mutation journal for the selected and later turns.
use super::{new_id, Conversation};
use crate::{db::Database, error::CoreError};
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::PathBuf,
};

mod files;
#[cfg(test)]
mod tests;

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolStep {
    pub conversation_id: String,
    pub turn_id: String,
    pub call_id: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RewindPreview {
    pub recorded_trace: bool,
    pub untracked_commands: bool,
    pub revision: String,
    pub tools: Vec<String>,
    pub files: Vec<String>,
    pub issues: Vec<String>,
}

struct Boundary {
    trace_prefix: Option<Vec<serde_json::Value>>,
    message_id: String,
    order: i64,
    user_order: i64,
    watermark: Option<i64>,
    tools: Vec<String>,
    // Older chats have no file watermark. Attribute their receipts to the
    // owning round by ID; an ID used on both sides is ambiguous.
    before: HashSet<String>,
    after: HashSet<String>,
}

fn trace_boundary(
    conn: &Connection,
    step: &ToolStep,
    user_order: i64,
) -> Result<Boundary, CoreError> {
    let (user, trace): (String, Option<String>) = conn.query_row(
        "SELECT user_message_id,nexa_snapshot_json_v1(trace_json)
        FROM conversation_turns WHERE conversation_id=?1 AND id=?2",
        params![step.conversation_id, step.turn_id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let trace: serde_json::Value = trace
        .as_deref()
        .map(serde_json::from_str)
        .transpose()?
        .unwrap_or_default();
    let mut prefix = Vec::new();
    let mut selected = None;
    let mut before = HashSet::new();
    let mut after = HashSet::new();
    for item in trace["items"].as_array().into_iter().flatten() {
        if let Some(call) = item.get("toolCall").or_else(|| item.get("tool_call")) {
            let Some(id) = call["callId"].as_str() else {
                continue;
            };
            if id == step.call_id {
                if selected.is_some() {
                    return Err(CoreError::Conflict(
                        "This tool ID occurs more than once in the saved trace.".into(),
                    ));
                }
                selected = call["toolName"].as_str().map(str::to_string);
            }
            if selected.is_some() {
                after.insert(id.to_string());
            } else {
                before.insert(id.to_string());
            }
        }
        if selected.is_none() {
            prefix.push(item.clone());
        }
    }
    let name = selected.ok_or_else(|| {
        CoreError::NotFound("No saved request or trace identifies this tool step.".into())
    })?;
    Ok(Boundary {
        message_id: user,
        order: user_order,
        user_order,
        tools: vec![name],
        watermark: None,
        before,
        after,
        trace_prefix: Some(prefix),
    })
}

fn boundary(conn: &Connection, step: &ToolStep) -> Result<Boundary, CoreError> {
    let user_order = conn.query_row(
        "SELECT m.sort_order FROM conversation_turns t JOIN messages m ON m.id=t.user_message_id
         WHERE t.conversation_id=?1 AND t.id=?2 AND m.conversation_id=t.conversation_id",
        params![step.conversation_id,step.turn_id], |r| r.get::<_,i64>(0)).optional()?
        .ok_or_else(|| CoreError::NotFound("This tool step has no saved conversation turn.".into()))?;
    let mut stmt = conn.prepare(
        "SELECT m.id,m.sort_order,m.tool_calls_json,b.last_file_event FROM messages m
         LEFT JOIN tool_step_boundaries b ON b.message_id=m.id
         WHERE m.conversation_id=?1 AND m.role='assistant' AND m.tool_calls_json IS NOT NULL
           AND m.sort_order>?2 AND m.sort_order<coalesce((SELECT min(u.sort_order) FROM conversation_turns t
           JOIN messages u ON u.id=t.user_message_id WHERE t.conversation_id=?1 AND u.sort_order>?2),9223372036854775807)
         ORDER BY m.sort_order,m.id")?;
    let mut rounds = stmt.query(params![step.conversation_id, user_order])?;
    let mut selected = None;
    let mut before = HashSet::new();
    let mut after = HashSet::new();
    while let Some(row) = rounds.next()? {
        let calls: Vec<crate::llm::ToolCallRequest> =
            serde_json::from_str(&row.get::<_, String>(2)?)?;
        if calls.iter().any(|call| call.id == step.call_id) {
            if selected.is_some() || calls.iter().filter(|c| c.id == step.call_id).count() > 1 {
                return Err(CoreError::Conflict(
                    "This call ID was reused in this turn. Its step is ambiguous.".into(),
                ));
            }
            selected = Some((
                row.get(0)?,
                row.get(1)?,
                row.get(3)?,
                calls.iter().map(|c| c.name.clone()).collect(),
            ));
        }
        let set = if selected.is_some() {
            &mut after
        } else {
            &mut before
        };
        set.extend(calls.into_iter().map(|call| call.id));
    }
    let Some((message_id, order, watermark, tools)) = selected else {
        return trace_boundary(conn, step, user_order);
    };
    Ok(Boundary {
        message_id,
        order,
        user_order,
        watermark,
        tools,
        before,
        after,
        trace_prefix: None,
    })
}

fn has_active_work(conn: &Connection, chat: &str) -> Result<bool, CoreError> {
    Ok(conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM agent_task_runs WHERE conversation_id=?1
        AND status IN ('queued','running','waiting_approval','awaiting_user_input','cancelling'))
        OR EXISTS(SELECT 1 FROM agent_subtask_runs s JOIN agent_task_runs r ON r.id=s.parent_run_id
        WHERE r.conversation_id=?1 AND s.status IN ('queued','running','cancelling'))
        OR EXISTS(SELECT 1 FROM turn_file_change_events WHERE conversation_id=?1 AND pending=1)",
        [chat],
        |r| r.get(0),
    )?)
}

struct Plan {
    preview: RewindPreview,
    files: BTreeMap<String, files::Change>,
    // File events that were already present before the selected step.
    retained: HashSet<i64>,
}

fn copy_prefix(
    tx: &Connection,
    step: &ToolStep,
    point: &Boundary,
    plan: &Plan,
    branch: &str,
) -> Result<(), CoreError> {
    let chat = &step.conversation_id;
    let mut messages = HashMap::new();
    let mut marks = Vec::new();
    let mut stmt = tx.prepare("SELECT m.id,b.last_file_event FROM messages m LEFT JOIN tool_step_boundaries b ON b.message_id=m.id
        WHERE conversation_id=?1 AND ((sort_order,m.id)<(?2,?3) OR (?4 AND m.id=?3)) ORDER BY sort_order,m.id")?;
    let mut rows = stmt.query(params![
        chat,
        point.order,
        point.message_id,
        point.trace_prefix.is_some()
    ])?;
    while let Some(row) = rows.next()? {
        let id: String = row.get(0)?;
        let copy = new_id();
        tx.execute("INSERT INTO messages(id,conversation_id,role,content,tool_call_id,tool_calls_json,artifacts_json,token_count,
            created_at,sort_order,thinking,image_attachments_json)
            SELECT ?1,?2,role,nexa_copy_control(conversation_id,id,'content',content,?2,?1),tool_call_id,tool_calls_json,
            nexa_copy_control(conversation_id,id,'artifacts',artifacts_json,?2,?1),token_count,created_at,sort_order,
            nexa_copy_control(conversation_id,id,'thinking',thinking,?2,?1),image_attachments_json
            FROM messages WHERE id=?3 AND conversation_id=?4",params![copy,branch,id,chat])?;
        if let Some(mark) = row.get::<_, Option<i64>>(1)? {
            marks.push((copy.clone(), mark));
        }
        messages.insert(id, copy);
    }
    let mut turns = HashMap::new();
    let mut stmt=tx.prepare("SELECT t.id,t.user_message_id,t.assistant_message_id FROM conversation_turns t JOIN messages m ON m.id=t.user_message_id
        WHERE t.conversation_id=?1 AND (m.sort_order<?2 OR t.id=?3)")?;
    let mut rows = stmt.query(params![chat, point.user_order, step.turn_id])?;
    while let Some(row) = rows.next()? {
        let id: String = row.get(0)?;
        let user: String = row.get(1)?;
        let assistant: Option<String> = row.get(2)?;
        let copy = new_id();
        tx.execute("INSERT INTO conversation_turns(id,conversation_id,user_message_id,assistant_message_id,status,route_kind,
            trace_json,launch_project_id,created_at,updated_at,finished_at)
            SELECT ?1,?2,?3,?4,CASE WHEN id=?6 OR status IN ('running','queued','paused','waiting_approval','awaiting_user_input','cancelling')
            THEN 'completed' ELSE status END,route_kind,CASE WHEN id!=?6 THEN trace_json END,launch_project_id,created_at,updated_at,finished_at
            FROM conversation_turns WHERE id=?5",
            params![copy,branch,messages.get(&user),assistant.as_ref().and_then(|id|messages.get(id)),id,step.turn_id])?;
        if id != step.turn_id {
            tx.execute("INSERT INTO turn_file_changes SELECT ?1,?2,absolute_path,display_path,before_content,after_content,before_hash,
                after_hash,existed_before,exists_after,additions,deletions,content_kind,partial,revision
                FROM turn_file_changes WHERE conversation_id=?3 AND turn_id=?4",params![branch,copy,chat,id])?;
        }
        turns.insert(id, copy);
    }
    if let Some(prefix) = &point.trace_prefix {
        let notes:Vec<_>=prefix.iter().filter_map(|item| {
            if let Some(call)=item.get("toolCall").or_else(||item.get("tool_call")) {
                return Some(serde_json::json!({"tool":call["toolName"],"status":call["status"],"result":call["content"]}));
            }
            (item["kind"]=="reply").then(||serde_json::json!({"reply":item["text"]}))
        }).collect();
        if !notes.is_empty() {
            let id = new_id();
            let trace = serde_json::json!({"kind":"turnTrace","items":prefix});
            let context = format!(
                "Earlier recorded steps in this turn:\n{}",
                serde_json::to_string(&notes)?
            );
            let artifacts = serde_json::json!({"kind":"traceTimeline","items":prefix,super::LLM_CONTEXT_CONTENT_ARTIFACT_KEY:context});
            tx.execute("INSERT INTO messages(id,conversation_id,role,artifacts_json,sort_order) VALUES(?1,?2,'assistant',?3,?4)",
                params![id,branch,artifacts.to_string(),point.order+1])?;
            tx.execute(
                "UPDATE conversation_turns SET trace_json=?1,assistant_message_id=?2 WHERE id=?3",
                params![trace.to_string(), id, turns[&step.turn_id]],
            )?;
        }
    }
    // Remap monotonically increasing file revisions so earlier steps in a
    // rewind branch can themselves be rewound, without copying future bytes.
    let mut revisions = BTreeMap::new();
    let mut stmt=tx.prepare("SELECT e.id,e.turn_id FROM turn_file_change_events e JOIN conversation_turns t ON t.id=e.turn_id
        JOIN messages m ON m.id=t.user_message_id WHERE e.conversation_id=?1 AND m.sort_order<=?2 ORDER BY e.id")?;
    let mut rows = stmt.query(params![chat, point.user_order])?;
    while let Some(row) = rows.next()? {
        let id: i64 = row.get(0)?;
        let turn: String = row.get(1)?;
        let Some(copy) = turns.get(&turn) else {
            continue;
        };
        if turn == step.turn_id && !plan.retained.contains(&id) {
            continue;
        }
        tx.execute("INSERT INTO turn_file_change_events(conversation_id,turn_id,mutation_id,partial,pending,absolute_path,before_hash,after_hash,before_mode,rewind_before)
            SELECT ?1,?2,e.mutation_id,e.partial,0,e.absolute_path,e.before_hash,e.after_hash,e.before_mode,coalesce(e.rewind_before,
            (SELECT c.before_content FROM turn_file_changes c WHERE c.conversation_id=e.conversation_id AND c.turn_id=e.turn_id
            AND c.absolute_path=e.absolute_path AND c.before_hash=e.before_hash AND NOT EXISTS(SELECT 1 FROM file_checkpoints f WHERE f.id=e.mutation_id)))
            FROM turn_file_change_events e WHERE id=?3",params![branch,copy,id])?;
        revisions.insert(id, tx.last_insert_rowid());
    }
    for (message, old) in marks {
        let mark = revisions
            .range(..=old)
            .next_back()
            .map_or(0, |(_, new)| *new);
        tx.execute(
            "INSERT INTO tool_step_boundaries VALUES(?1,?2)",
            params![message, mark],
        )?;
    }
    if let Some(target_turn) = turns.get(&step.turn_id) {
        files::rebuild_summaries(tx, (chat, &step.turn_id), (branch, target_turn))?;
    }
    Ok(())
}

fn plan(
    conn: &Connection,
    step: &ToolStep,
    point: &Boundary,
    roots: Option<&[PathBuf]>,
) -> Result<Plan, CoreError> {
    let mut changes: BTreeMap<String, files::Change> = BTreeMap::new();
    let mut issues = Vec::new();
    let mut retained = HashSet::new();
    let mut stmt = conn.prepare("SELECT e.id,e.turn_id,e.mutation_id,e.absolute_path,e.before_hash,e.after_hash,
        e.partial,f.tool_call_id FROM turn_file_change_events e JOIN conversation_turns t ON t.id=e.turn_id
        JOIN messages u ON u.id=t.user_message_id LEFT JOIN file_checkpoints f ON f.id=e.mutation_id
        WHERE e.conversation_id=?1 AND u.sort_order>=?2 AND t.conversation_id=?1 ORDER BY e.id")?;
    let mut rows = stmt.query(params![step.conversation_id, point.user_order])?;
    let mut digest = blake3::Hasher::new();
    digest.update(point.message_id.as_bytes());
    digest.update(step.turn_id.as_bytes());
    digest.update(step.call_id.as_bytes());
    if let Some(prefix) = &point.trace_prefix {
        digest.update(&serde_json::to_vec(prefix)?);
    }
    // A new user message or a completed tool after preview requires a fresh review.
    let stamp: (i64, i64) = conn.query_row(
        "SELECT count(*),coalesce(max(rowid),0) FROM messages WHERE conversation_id=?1",
        [&step.conversation_id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    digest.update(&stamp.0.to_le_bytes());
    digest.update(&stamp.1.to_le_bytes());
    while let Some(row) = rows.next()? {
        let id: i64 = row.get(0)?;
        let turn: String = row.get(1)?;
        let mutation: String = row.get(2)?;
        let path: Option<String> = row.get(3)?;
        let partial: bool = row.get(6)?;
        let checkpoint_call: Option<String> = row.get(7)?;
        digest.update(&id.to_le_bytes());
        digest.update(&[u8::from(partial)]);
        if turn == step.turn_id {
            let included = if let Some(mark) = point.watermark {
                Some(id > mark)
            } else {
                let native_call = path
                    .as_ref()
                    .and_then(|path| mutation.strip_suffix(path))
                    .and_then(|prefix| prefix.strip_suffix(':'));
                let call = checkpoint_call
                    .as_deref()
                    .or(native_call)
                    .unwrap_or(&mutation);
                match (point.before.contains(call), point.after.contains(call)) {
                    (true, false) => Some(false),
                    (false, true) => Some(true),
                    _ => None,
                }
            };
            if included == Some(false) {
                retained.insert(id);
                continue;
            }
            if included.is_none() && (path.is_some() || partial) {
                issues.push(
                    "An older file change cannot be assigned to either side of this step.".into(),
                );
                continue;
            }
        }
        if partial {
            issues.push("The file journal reports incomplete changes in this range.".into());
        }
        if let Some(path) = path {
            let before: Option<String> = row.get(4)?;
            let after = row.get(5)?;
            if let Some(existing) = changes.get_mut(&path) {
                if existing.after != before {
                    issues.push(format!("Intervening edit: {path}"));
                }
                existing.after = after;
            } else {
                changes.insert(
                    path,
                    files::Change {
                        first: id,
                        before,
                        after,
                    },
                );
            }
        }
    }
    changes.retain(|_, c| c.before != c.after);
    if has_active_work(conn, &step.conversation_id)? {
        issues.push(
            "The original task is still running. Stop it before restoring shared workspace files."
                .into(),
        );
    }
    // Older tools could produce a file checkpoint without recording the
    // post-write hash. A preimage alone cannot distinguish later user edits.
    let mut missing = conn.prepare("SELECT DISTINCT f.path FROM messages m JOIN file_checkpoints f
        ON f.id=json_extract(CASE WHEN json_valid(m.artifacts_json) THEN m.artifacts_json END,'$.checkpoint.id')
        WHERE m.conversation_id=?1 AND m.role='tool' AND m.sort_order>=?2
        AND NOT EXISTS(SELECT 1 FROM turn_file_change_events e WHERE e.conversation_id=?1 AND e.mutation_id=f.id)")?;
    for path in missing.query_map(params![step.conversation_id, point.order], |row| {
        row.get::<_, String>(0)
    })? {
        issues.push(format!("No saved post-write version for {}", path?));
    }
    if let Some(roots) = roots {
        for (path, change) in &changes {
            if let Err(error) = files::preflight(conn, path, change, roots) {
                issues.push(error.to_string());
            }
        }
    }
    issues.sort();
    issues.dedup();
    if point.trace_prefix.is_some() && !changes.is_empty() {
        issues.push("This saved trace has no dispatch boundary for restoring files.".into());
    }
    let untracked_commands = conn.query_row("SELECT EXISTS(SELECT 1 FROM messages WHERE conversation_id=?1 AND role='tool'
        AND sort_order>=?2 AND json_extract(CASE WHEN json_valid(artifacts_json) THEN artifacts_json END,'$.fileChangeTracking')='untracked')",
        params![step.conversation_id,point.order], |r|r.get(0))?;
    Ok(Plan {
        preview: RewindPreview {
            recorded_trace: point.trace_prefix.is_some(),
            untracked_commands,
            revision: digest.finalize().to_hex().to_string(),
            tools: point.tools.clone(),
            files: changes.keys().cloned().collect(),
            issues,
        },
        files: changes,
        retained,
    })
}

fn already_rewound(
    conn: &Connection,
    step: &ToolStep,
    revision: &str,
    branch: &str,
    files: bool,
) -> Result<bool, CoreError> {
    let matches = conn
        .query_row(
            "SELECT source_id=?2 AND turn_id=?3 AND call_id=?4 AND revision=?5 AND restore_files=?6
        FROM tool_step_branches WHERE branch_id=?1",
            params![
                branch,
                step.conversation_id,
                step.turn_id,
                step.call_id,
                revision,
                files
            ],
            |r| r.get::<_, bool>(0),
        )
        .optional()?;
    match matches {
        Some(false) => Err(CoreError::Conflict(
            "This rewind request belongs to another step.".into(),
        )),
        _ => Ok(matches.is_some()),
    }
}

impl Database {
    fn rewind_roots(&self, chat: &str) -> Result<Vec<PathBuf>, CoreError> {
        let roots = match self.workspace_under_lease(chat)? {
            Some(workspace) => workspace.roots,
            None => crate::tools::scoped_sources(self, &self.get_linked_sources(chat)?)?
                .into_iter()
                .map(|s| s.root_path)
                .collect(),
        };
        Ok(roots
            .into_iter()
            .filter_map(|s| std::fs::canonicalize(s).ok())
            .collect())
    }

    pub fn preview_tool_step(&self, step: &ToolStep) -> Result<RewindPreview, CoreError> {
        let _lease = crate::chat_worktrees::activity(self, &step.conversation_id)?;
        let roots = self.rewind_roots(&step.conversation_id);
        let conn = self.conn();
        super::ensure_conversation_writable(&conn, &step.conversation_id)?;
        let point = boundary(&conn, step)?;
        let mut preview = plan(&conn, step, &point, roots.as_deref().ok())?.preview;
        if let Err(error) = roots {
            preview.issues.push(error.to_string());
        }
        Ok(preview)
    }

    pub fn rewind_tool_step(
        &self,
        step: &ToolStep,
        revision: &str,
        branch_id: &str,
        restore_files: bool,
    ) -> Result<Conversation, CoreError> {
        uuid::Uuid::parse_str(branch_id)
            .map_err(|_| CoreError::InvalidInput("Invalid rewind request ID.".into()))?;
        let chat = &step.conversation_id;
        let completed = already_rewound(&self.conn(), step, revision, branch_id, restore_files)?;
        if completed {
            return self.get_conversation(branch_id);
        }
        let _write_lease = restore_files
            .then(|| crate::chat_worktrees::exclusive(self, chat))
            .transpose()?;
        let _read_lease = (!restore_files)
            .then(|| crate::chat_worktrees::activity(self, chat))
            .transpose()?;
        let _tree = restore_files.then(|| {
            futures::executor::block_on(crate::file_mutation::lock_native_tree_mutation())
        });
        let roots = if restore_files {
            self.rewind_roots(chat)?
        } else {
            Vec::new()
        };
        let worktree = self.effective_chat_worktree(chat)?;
        let mut conn = self.conn();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if already_rewound(&tx, step, revision, branch_id, restore_files)? {
            drop(tx);
            drop(conn);
            return self.get_conversation(branch_id);
        }
        let point = boundary(&tx, step)?;
        super::ensure_conversation_writable(&tx, chat)?;
        let plan = plan(&tx, step, &point, restore_files.then_some(roots.as_slice()))?;
        if plan.preview.revision != revision {
            return Err(CoreError::Conflict(
                "The conversation changed. Preview this step again.".into(),
            ));
        }
        if restore_files && !plan.preview.issues.is_empty() {
            return Err(CoreError::Conflict(plan.preview.issues.join("\n")));
        }
        let title: String =
            tx.query_row("SELECT title FROM conversations WHERE id=?1", [chat], |r| {
                r.get(0)
            })?;
        super::insert_checkpoint_branch(
            &tx,
            chat,
            branch_id,
            &super::checkpoint_branch_title(&title, &point.tools.join(", ")),
        )?;
        tx.execute("INSERT INTO tool_step_branches(branch_id,source_id,turn_id,call_id,revision,restore_files,worktree_owner,worktree_id)
            VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",params![branch_id,chat,step.turn_id,step.call_id,revision,restore_files,
            worktree.as_ref().map(|w|&w.conversation_id),worktree.as_ref().map(|w|&w.id)])?;
        copy_prefix(&tx, step, &point, &plan, branch_id)?;
        let mut staged = if restore_files {
            files::stage(&tx, &plan.files, &roots)?
        } else {
            Vec::new()
        };
        files::apply(&mut staged, || tx.commit().map_err(CoreError::from))?;
        drop(conn);
        self.get_conversation(branch_id)
    }
}
