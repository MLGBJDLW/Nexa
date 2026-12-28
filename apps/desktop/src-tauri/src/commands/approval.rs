use super::*;

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingToolApprovalSnapshot {
    conversation_id: String,
    run_id: String,
    request: nexa_core::approval::ApprovalRequest,
}

/// Recover pending prompts after a WebView reconnect without replaying every run.
/// The live responder map remains authoritative; this is a disclosure-safe view.
#[tauri::command]
pub async fn list_pending_tool_approvals_cmd(
    state: tauri::State<'_, AppState>,
    approval_state: tauri::State<'_, ApprovalState>,
) -> Result<Vec<PendingToolApprovalSnapshot>, String> {
    let pending: Vec<_> = approval_state
        .pending
        .lock()
        .await
        .values()
        .filter(|pending| !pending.sender.is_closed())
        .map(|pending| {
            (
                pending.task_run_id.clone(),
                pending.request.audit_safe_for_persistence(),
            )
        })
        .collect();
    if pending.is_empty() {
        return Ok(Vec::new());
    }
    let mut snapshot = state
        .db_executor
        .read(move |db| {
            pending
                .into_iter()
                .map(|(run_id, request)| {
                    let run = db.get_agent_task_run(&run_id)?;
                    Ok(PendingToolApprovalSnapshot {
                        conversation_id: run.conversation_id,
                        run_id,
                        request,
                    })
                })
                .collect::<Result<Vec<_>, CoreError>>()
        })
        .await
        .map_err(|error| error.to_string())?
        .value;
    // Do not republish a request consumed while the database lookup was in flight.
    let current = approval_state.pending.lock().await;
    snapshot.retain(|entry| {
        current.get(&entry.request.id).is_some_and(|pending| {
            pending.task_run_id == entry.run_id && !pending.sender.is_closed()
        })
    });
    snapshot.sort_by(|left, right| {
        left.run_id
            .cmp(&right.run_id)
            .then_with(|| left.request.id.cmp(&right.request.id))
    });
    Ok(snapshot)
}

// ── Tool Approval ───────────────────────────────────────────────────

/// Resolve a pending [`ApprovalRequest`] emitted by the agent executor.
///
/// The frontend calls this after the user clicks a button in the approval
/// dialog. Decision strings: `allow_once`, `allow_session`, `deny`, `never`.
#[tauri::command]
pub async fn approve_tool_call_cmd(
    approval_state: tauri::State<'_, ApprovalState>,
    request_id: String,
    decision: String,
) -> Result<(), String> {
    let decision = ApprovalDecision::parse(&decision)
        .ok_or_else(|| format!("Unknown approval decision: {decision}"))?;
    let sender = {
        let mut pending = approval_state.pending.lock().await;
        if let Some(request) = pending.get(&request_id).map(|pending| &pending.request) {
            if let ApprovalDecision::SelectOption(index) = decision {
                if index as usize >= request.choices.len() {
                    return Err("Native choice is unavailable for this approval request".into());
                }
            } else if !request.choices.is_empty() && decision.is_allowed() {
                return Err("Select one of the native options explicitly".into());
            }
        }
        pending.remove(&request_id)
    };
    match sender {
        Some(pending) => {
            pending
                .sender
                .send(decision)
                .map_err(|_| "Approval request already resolved or expired".to_string())?;
            Ok(())
        }
        None => Err(format!("Unknown approval request id: {request_id}")),
    }
}

#[tauri::command]
pub fn list_tool_permission_policies_cmd(
    state: tauri::State<'_, AppState>,
    approval_state: tauri::State<'_, ApprovalState>,
) -> Result<serde_json::Value, String> {
    let persisted = state
        .db
        .list_tool_permission_policies()
        .map_err(|e| e.to_string())?;
    let session: Vec<serde_json::Value> = approval_state
        .session_store
        .list()
        .into_iter()
        .filter_map(|(permission_key, decision)| {
            let key = ToolPermissionKey::parse(&permission_key)?;
            Some(serde_json::json!({
                "toolName": key.tool_name,
                "permissionKey": permission_key,
                "targetKind": key.target_kind,
                "targetValue": key.target_value,
                "decision": decision.as_str(),
            }))
        })
        .collect();
    Ok(serde_json::json!({
        "persisted": persisted,
        "session": session,
    }))
}

#[tauri::command]
pub fn delete_tool_permission_policy_cmd(
    state: tauri::State<'_, AppState>,
    approval_state: tauri::State<'_, ApprovalState>,
    scope: Option<String>,
    permission_key: String,
) -> Result<(), String> {
    match scope.as_deref() {
        Some("session") => approval_state.session_store.remove(&permission_key),
        Some("forever") | None => {
            state
                .db
                .delete_tool_permission_policy(&permission_key)
                .map_err(|e| e.to_string())?;
        }
        Some(other) => return Err(format!("Unknown scope: {other}")),
    }
    Ok(())
}

#[tauri::command]
pub fn clear_tool_permission_policies_cmd(
    state: tauri::State<'_, AppState>,
    approval_state: tauri::State<'_, ApprovalState>,
) -> Result<(), String> {
    approval_state.session_store.clear();
    state
        .db
        .clear_tool_permission_policies()
        .map_err(|e| e.to_string())?;
    Ok(())
}
