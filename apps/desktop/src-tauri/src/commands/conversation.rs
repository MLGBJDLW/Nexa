use super::*;
use crate::desktop_agent_session::{
    filter_desktop_tool_names_by_package_host, resolve_desktop_summarization_provider_config,
};
use nexa_core::package_host::{
    database_backed_builtin_package_host_snapshot, PackageHealthState, PackageHostSnapshot,
};

// ── Project Commands ────────────────────────────────────────────────────

#[tauri::command]
pub async fn create_workspace_folder_cmd(path: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        nexa_core::workspace::Workspace::create_folder(&path)
    })
    .await
    .map_err(|error| error.to_string())?
    .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn get_project_hooks_cmd(
    state: tauri::State<'_, AppState>,
    project_id: String,
) -> Result<serde_json::Value, String> {
    state.db_executor.read(move |db| {
        let project = db.get_project(&project_id)?;
        let workspace = nexa_core::workspace::Workspace { roots: project.workspace_roots.unwrap_or_default() };
        Ok(serde_json::json!({
            "hooks": db.project_hooks(&project_id)?,
            "runs": db.project_hook_runs(&project_id)?,
            "catalog": nexa_core::tools::project_tool::workspace_project_tool_catalog(db, &workspace)?,
        }))
    }).await.map(|result| result.value).map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn save_project_hook_cmd(
    state: tauri::State<'_, AppState>,
    project_id: String,
    hook: nexa_core::project_hooks::ProjectHook,
) -> Result<nexa_core::project_hooks::ProjectHook, String> {
    state
        .db_executor
        .write(move |db| db.save_project_hook(&project_id, hook))
        .await
        .map(|result| result.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn delete_project_hook_cmd(
    state: tauri::State<'_, AppState>,
    project_id: String,
    id: String,
) -> Result<(), String> {
    state
        .db_executor
        .write(move |db| db.delete_project_hook(&project_id, &id))
        .await
        .map(|result| result.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn get_project_rules_cmd(
    state: tauri::State<'_, AppState>,
    project_id: String,
    conversation_id: Option<String>,
    path: Option<String>,
) -> Result<nexa_core::workspace_rules::WorkspaceRules, String> {
    let activity = conversation_id
        .as_deref()
        .map(|id| nexa_core::chat_worktrees::activity(&state.db, id))
        .transpose()
        .map_err(|error| error.to_string())?;
    let workspace = state
        .db_executor
        .read(move |db| {
            if let Some(conversation_id) = conversation_id {
                let conversation = db.get_conversation(&conversation_id)?;
                if conversation.project_id.as_deref() != Some(&project_id) {
                    return Err(CoreError::InvalidInput(
                        "The conversation no longer belongs to this project".into(),
                    ));
                }
                return db.conversation_workspace(&conversation_id)?.ok_or_else(|| {
                    CoreError::InvalidInput("This chat has no configured workspace".into())
                });
            }
            let project = db.get_project(&project_id)?;
            Ok(nexa_core::workspace::Workspace {
                roots: project.workspace_roots.unwrap_or_default(),
            })
        })
        .await
        .map_err(|error| error.to_string())?
        .value;
    tokio::task::spawn_blocking(move || {
        let _activity = activity;
        nexa_core::workspace_rules::load(
            &workspace,
            &path
                .map(std::path::PathBuf::from)
                .into_iter()
                .collect::<Vec<_>>(),
        )
    })
    .await
    .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn create_project_cmd(
    state: tauri::State<'_, AppState>,
    input: CreateProjectInput,
) -> Result<Project, String> {
    state
        .db_executor
        .write(move |db| db.create_project(&input))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn list_projects_cmd(state: tauri::State<'_, AppState>) -> Result<Vec<Project>, String> {
    state
        .db_executor
        .read(move |db| db.list_projects())
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn get_project_cmd(
    state: tauri::State<'_, AppState>,
    id: String,
) -> Result<Project, String> {
    state
        .db_executor
        .read(move |db| db.get_project(&id))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn update_project_cmd(
    state: tauri::State<'_, AppState>,
    id: String,
    input: UpdateProjectInput,
) -> Result<Project, String> {
    state
        .db_executor
        .write(move |db| db.update_project(&id, &input))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn delete_project_cmd(
    state: tauri::State<'_, AppState>,
    id: String,
) -> Result<(), String> {
    state
        .db_executor
        .write(move |db| db.delete_project(&id))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn list_project_memories_cmd(
    state: tauri::State<'_, AppState>,
    project_id: String,
) -> Result<Vec<ProjectMemory>, String> {
    state
        .db_executor
        .read(move |db| db.project_memories_for_review(&project_id, true))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn get_project_workspace_cmd(
    state: tauri::State<'_, AppState>,
    project_id: String,
    query: Option<String>,
) -> Result<ProjectWorkspaceSnapshot, String> {
    let mut snapshot = state
        .db
        .get_project_workspace_snapshot(&project_id, query.as_deref())
        .map_err(|e| e.to_string())?;
    snapshot.episodes = state
        .db
        .list_project_episodes(&project_id, 100)
        .map_err(|e| e.to_string())?;
    snapshot.events = state
        .db
        .list_project_events(&project_id, 100)
        .map_err(|e| e.to_string())?;
    Ok(snapshot)
}

#[tauri::command]
pub async fn get_project_narrative_cmd(
    state: tauri::State<'_, AppState>,
    project_id: String,
    query: String,
) -> Result<NarrativeEvidencePlan, String> {
    state
        .db_executor
        .write(move |db| db.build_project_narrative_plan(&project_id, &query, 30))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn get_companion_projection_cmd(
    state: tauri::State<'_, AppState>,
    run_id: String,
) -> Result<CompanionProjection, String> {
    state
        .db_executor
        .read(move |db| db.get_companion_projection(&run_id))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn create_project_knowledge_claim_cmd(
    state: tauri::State<'_, AppState>,
    project_id: String,
    input: CreateKnowledgeClaimInput,
) -> Result<KnowledgeClaim, String> {
    state
        .db_executor
        .write(move |db| db.create_knowledge_claim(Some(&project_id), &input))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn review_project_knowledge_claim_cmd(
    state: tauri::State<'_, AppState>,
    id: String,
    review_state: String,
) -> Result<KnowledgeClaim, String> {
    state
        .db
        .review_knowledge_claim(&id, &review_state)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn create_project_memory_cmd(
    state: tauri::State<'_, AppState>,
    project_id: String,
    input: CreateProjectMemoryInput,
) -> Result<ProjectMemory, String> {
    state
        .db_executor
        .write(move |db| db.create_project_memory(&project_id, &input))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn update_project_memory_cmd(
    state: tauri::State<'_, AppState>,
    id: String,
    input: UpdateProjectMemoryInput,
) -> Result<ProjectMemory, String> {
    state
        .db_executor
        .write(move |db| db.update_project_memory(&id, &input))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn delete_project_memory_cmd(
    state: tauri::State<'_, AppState>,
    id: String,
) -> Result<(), String> {
    state
        .db_executor
        .write(move |db| db.delete_project_memory(&id))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn conversation_memory_impact_cmd(
    state: tauri::State<'_, AppState>,
    conversation_id: String,
) -> Result<(u64, u64), String> {
    state
        .db_executor
        .read(move |db| db.conversation_memory_impact(&conversation_id))
        .await
        .map(|result| result.value)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn move_conversation_to_project_cmd(
    state: tauri::State<'_, AppState>,
    conversation_id: String,
    project_id: String,
) -> Result<(), String> {
    state
        .db
        .move_conversation_to_project(&conversation_id, &project_id)
        .map_err(|e| e.to_string())?;
    if let Ok(project) = state.db.get_project(&project_id) {
        if let Some(source_scope) = project.source_scope {
            if !source_scope.is_empty() {
                let _ = state
                    .db
                    .set_conversation_sources(&conversation_id, &source_scope);
            }
        }
    }
    Ok(())
}

#[tauri::command]
pub async fn remove_conversation_from_project_cmd(
    state: tauri::State<'_, AppState>,
    conversation_id: String,
) -> Result<(), String> {
    state
        .db_executor
        .write(move |db| db.remove_conversation_from_project(&conversation_id))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

// ── Conversation Commands ───────────────────────────────────────────────

#[tauri::command]
pub fn create_conversation_cmd(
    state: tauri::State<'_, AppState>,
    provider: String,
    model: String,
    system_prompt: Option<String>,
    collection_context: Option<CollectionContext>,
    project_id: Option<String>,
    persona_id: Option<String>,
) -> Result<Conversation, String> {
    let input = CreateConversationInput {
        provider,
        model,
        system_prompt,
        collection_context,
        project_id,
        persona_id,
    };
    let conversation = state
        .db
        .create_conversation(&input)
        .map_err(|e| e.to_string())?;

    if let Some(project_id) = conversation.project_id.as_deref() {
        if let Ok(project) = state.db.get_project(project_id) {
            if let Some(source_scope) = project.source_scope {
                if !source_scope.is_empty() {
                    let _ = state
                        .db
                        .set_conversation_sources(&conversation.id, &source_scope);
                }
            }
        }
    }

    Ok(conversation)
}

#[tauri::command]
pub async fn list_conversations_cmd(
    state: tauri::State<'_, AppState>,
) -> Result<Vec<Conversation>, String> {
    state
        .db_executor
        .read(move |db| db.list_conversations())
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn list_archived_conversations_cmd(
    state: tauri::State<'_, AppState>,
) -> Result<Vec<Conversation>, String> {
    state
        .db_executor
        .read(move |db| db.list_archived_conversations())
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn get_conversation_cmd(
    state: tauri::State<'_, AppState>,
    id: String,
) -> Result<(Conversation, Vec<ConversationMessage>), String> {
    state
        .db_executor
        .read(move |db| {
            let conv = db.get_conversation(&id)?;
            let traced_assistant_ids = db.conversation_turn_assistant_ids(&id)?;
            let messages = db
                .get_messages(&id)?
                .into_iter()
                .map(|message| {
                    let has_trace = traced_assistant_ids.contains(&message.id);
                    nexa_core::conversation::conversation_message_for_display_with_turn_trace(
                        message, has_trace,
                    )
                })
                .collect();
            Ok((conv, messages))
        })
        .await
        .map(|execution| execution.value)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn conversation_goal_cmd(
    state: tauri::State<'_, AppState>,
    conversation_id: String,
    action: String,
    goal_id: Option<String>,
) -> Result<serde_json::Value, String> {
    let read_only = action == "status";
    let task = move |db: &nexa_core::db::Database| {
        db.control_conversation_goal(&conversation_id, &action, goal_id.as_deref())
    };
    let result = if read_only {
        state.db_executor.read(task).await
    } else {
        state.db_executor.write(task).await
    };
    result
        .map(|execution| serde_json::json!({ "goal": execution.value }))
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn get_conversation_turns_cmd(
    state: tauri::State<'_, AppState>,
    conversation_id: String,
) -> Result<Vec<ConversationTurn>, String> {
    state
        .db_executor
        .read(move |db| {
            db.get_conversation_turns(&conversation_id).map(|turns| {
                turns
                    .into_iter()
                    .map(nexa_core::conversation::conversation_turn_for_display)
                    .collect()
            })
        })
        .await
        .map(|execution| execution.value)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_conversation_timeline_page_cmd(
    state: tauri::State<'_, AppState>,
    conversation_id: String,
    before: Option<nexa_core::conversation::ConversationTimelineCursor>,
    after: Option<nexa_core::conversation::ConversationTimelineCursor>,
    anchor_message_id: Option<String>,
    limit: Option<usize>,
) -> Result<nexa_core::conversation::ConversationTimelinePage, String> {
    state
        .db_executor
        .read(move |db| {
            db.conversation_timeline_page(
                &conversation_id,
                before.as_ref(),
                after.as_ref(),
                anchor_message_id.as_deref(),
                limit,
            )
        })
        .await
        .map(|execution| {
            let mut page = execution.value;
            page.task_runs = page
                .task_runs
                .into_iter()
                .map(crate::agent_task_events::prepare_task_run_for_frontend)
                .collect();
            page
        })
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn get_conversation_timeline_details_cmd(
    state: tauri::State<'_, AppState>,
    conversation_id: String,
    anchor_message_id: String,
) -> Result<nexa_core::conversation::ConversationTimelineDetails, String> {
    state
        .db_executor
        .read(move |db| db.conversation_timeline_details(&conversation_id, &anchor_message_id))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn list_interaction_requests_cmd(
    state: tauri::State<'_, AppState>,
    conversation_id: Option<String>,
    include_terminal: Option<bool>,
) -> Result<Vec<InteractionRequest>, String> {
    state
        .db_executor
        .write(move |db| {
            db.list_interaction_requests(
                conversation_id.as_deref(),
                include_terminal.unwrap_or(false),
            )
        })
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn get_interaction_request_cmd(
    state: tauri::State<'_, AppState>,
    interaction_id: String,
) -> Result<InteractionRequest, String> {
    state
        .db_executor
        .write(move |db| db.get_interaction_request(&interaction_id))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn mark_interaction_presented_cmd(
    state: tauri::State<'_, AppState>,
    interaction_id: String,
) -> Result<InteractionRequest, String> {
    state
        .db_executor
        .write(move |db| db.mark_interaction_presented(&interaction_id))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn mark_interaction_partially_answered_cmd(
    state: tauri::State<'_, AppState>,
    interaction_id: String,
) -> Result<InteractionRequest, String> {
    state
        .db_executor
        .write(move |db| db.mark_interaction_partially_answered(&interaction_id))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn append_interaction_supplement_cmd(
    state: tauri::State<'_, AppState>,
    interaction_id: String,
    content: String,
) -> Result<ConversationMessage, String> {
    state
        .db_executor
        .write(move |db| db.append_interaction_supplement(&interaction_id, &content))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn submit_interaction_response_cmd(
    state: tauri::State<'_, AppState>,
    input: SubmitInteractionResponse,
) -> Result<InteractionResponse, String> {
    state
        .db_executor
        .write(move |db| db.submit_interaction_response(&input))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn get_interaction_response_cmd(
    state: tauri::State<'_, AppState>,
    interaction_id: String,
) -> Result<InteractionResponse, String> {
    state
        .db_executor
        .read(move |db| db.get_interaction_response(&interaction_id))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn acknowledge_interaction_cmd(
    state: tauri::State<'_, AppState>,
    interaction_id: String,
) -> Result<InteractionRequest, String> {
    state
        .db_executor
        .write(move |db| db.acknowledge_interaction(&interaction_id))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn cancel_interaction_cmd(
    state: tauri::State<'_, AppState>,
    interaction_id: String,
) -> Result<InteractionRequest, String> {
    state
        .db_executor
        .write(move |db| db.cancel_interaction(&interaction_id))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn supersede_interaction_cmd(
    state: tauri::State<'_, AppState>,
    interaction_id: String,
) -> Result<InteractionRequest, String> {
    state
        .db_executor
        .write(move |db| db.supersede_interaction(&interaction_id))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn fail_interaction_cmd(
    state: tauri::State<'_, AppState>,
    interaction_id: String,
) -> Result<InteractionRequest, String> {
    state
        .db_executor
        .write(move |db| db.fail_interaction(&interaction_id))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn get_agent_task_runs_cmd(
    state: tauri::State<'_, AppState>,
    conversation_id: String,
) -> Result<Vec<AgentTaskRun>, String> {
    state
        .db_executor
        .read(move |db| db.get_agent_task_run_presentations_for_conversation(&conversation_id))
        .await
        .map(|execution| {
            execution
                .value
                .into_iter()
                .map(crate::agent_task_events::prepare_task_run_for_frontend)
                .collect()
        })
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn list_recent_agent_task_runs_cmd(
    state: tauri::State<'_, AppState>,
    limit: Option<u32>,
) -> Result<Vec<AgentTaskRunListItem>, String> {
    state
        .db_executor
        .read(move |db| db.list_recent_agent_task_runs(limit.unwrap_or(50)))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn list_agent_task_run_summaries_cmd(
    state: tauri::State<'_, AppState>,
    limit: Option<u32>,
    cursor: Option<AgentTaskRunPageCursor>,
    status: Option<String>,
    project_id: Option<String>,
) -> Result<AgentTaskRunSummaryPage, String> {
    state
        .db_executor
        .read(move |db| {
            db.list_agent_task_run_summaries(
                limit.unwrap_or(25),
                cursor.as_ref(),
                status.as_deref(),
                project_id.as_deref(),
            )
        })
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn get_agent_task_run_summary_cmd(
    state: tauri::State<'_, AppState>,
    run_id: String,
) -> Result<Option<AgentTaskRunListItem>, String> {
    state
        .db_executor
        .read(move |db| db.get_agent_task_run_summary(&run_id))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn get_agent_task_run_plan_cmd(
    state: tauri::State<'_, AppState>,
    run_id: String,
) -> Result<Option<serde_json::Value>, String> {
    state
        .db_executor
        .read(move |db| db.get_agent_task_run_plan(&run_id))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn get_agent_task_history_cmd(
    state: tauri::State<'_, AppState>,
    run_id: String,
    include_developer: bool,
) -> Result<Vec<nexa_core::conversation::AgentTaskHistoryItem>, String> {
    state
        .db_executor
        .read(move |db| db.get_agent_task_history(&run_id, include_developer))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn get_agent_task_run_events_cmd(
    state: tauri::State<'_, AppState>,
    run_id: String,
) -> Result<Vec<AgentTaskRunEvent>, String> {
    state
        .db_executor
        .read(move |db| db.get_agent_task_run_events(&run_id))
        .await
        .map(|execution| execution.value)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_agent_run_events_cmd(
    state: tauri::State<'_, AppState>,
    run_id: String,
    after_event_seq: Option<u64>,
) -> Result<Vec<AgentRunEvent>, String> {
    state
        .db_executor
        .read(move |db| match after_event_seq {
            Some(after_event_seq) => {
                db.list_agent_run_events_after(&run_id, after_event_seq, 2_048)
            }
            None => db.list_agent_run_events(&run_id),
        })
        .await
        .map(|execution| execution.value)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_agent_run_event_page_cmd(
    state: tauri::State<'_, AppState>,
    run_id: String,
    after_event_seq: u64,
    durable_high_water: Option<u64>,
) -> Result<nexa_core::agent_run::AgentRunEventPage, String> {
    state
        .db_executor
        .read(move |db| {
            db.list_agent_run_event_page(&run_id, after_event_seq, durable_high_water, 2_048)
        })
        .await
        .map(|execution| execution.value)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_run_usage_snapshot_cmd(
    state: tauri::State<'_, AppState>,
    run_id: String,
) -> Result<Option<nexa_core::usage_snapshot::UsageSnapshot>, String> {
    state
        .db_executor
        .read(move |db| db.get_run_usage_snapshot(&run_id))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn get_conversation_usage_snapshot_cmd(
    state: tauri::State<'_, AppState>,
    conversation_id: String,
) -> Result<Option<nexa_core::usage_snapshot::UsageSnapshot>, String> {
    state
        .db_executor
        .read(move |db| db.get_conversation_usage_snapshot(&conversation_id))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn get_ai_usage_analytics_cmd(
    state: tauri::State<'_, AppState>,
    filter: nexa_core::usage_analytics::UsageAnalyticsFilter,
) -> Result<nexa_core::usage_analytics::UsageAnalytics, String> {
    state
        .db_executor
        .read(move |db| db.get_usage_analytics(&filter))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn delete_ai_usage_records_cmd(
    state: tauri::State<'_, AppState>,
    filter: nexa_core::usage_analytics::UsageAnalyticsFilter,
) -> Result<u64, String> {
    state
        .db_executor
        .write(move |db| db.delete_usage_records(&filter))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn export_ai_usage_cmd(
    state: tauri::State<'_, AppState>,
    filter: nexa_core::usage_analytics::UsageAnalyticsFilter,
    format: String,
    path: String,
) -> Result<(), String> {
    let analytics = state
        .db
        .get_usage_analytics(&filter)
        .map_err(|error| error.to_string())?;
    let content = match format.trim().to_ascii_lowercase().as_str() {
        "json" => serde_json::to_string_pretty(&analytics).map_err(|error| error.to_string())?,
        "csv" => usage_analytics_csv(&analytics),
        other => return Err(format!("Unsupported AI usage export format: {other}")),
    };
    std::fs::write(Path::new(path.trim()), content).map_err(|error| error.to_string())
}

fn usage_analytics_csv(analytics: &nexa_core::usage_analytics::UsageAnalytics) -> String {
    let mut lines = vec![
        "dimension,key,provider,model,requests,agent_runs,turns,successes,prompt_tokens,completion_tokens,thinking_tokens,total_tokens,cache_read_tokens,cache_miss_tokens,estimated_cost_micros".to_string(),
    ];
    for (dimension, rows) in [
        ("model", &analytics.by_model),
        ("operation", &analytics.by_operation),
    ] {
        for row in rows {
            lines.push(format!(
                "{},{},{},{},{},{},{},{},{},{},{},{},{},{},{}",
                dimension,
                csv_cell(&row.key),
                csv_cell(row.provider_id.as_deref().unwrap_or("")),
                csv_cell(row.model_id.as_deref().unwrap_or("")),
                row.request_count,
                row.agent_run_count,
                row.turn_count,
                row.success_count,
                row.prompt_tokens,
                row.completion_tokens,
                row.thinking_tokens,
                row.total_tokens,
                row.cache_read_tokens,
                row.cache_miss_tokens,
                row.estimated_cost_micros
                    .map(|value| value.to_string())
                    .unwrap_or_default(),
            ));
        }
    }
    lines.join("\n") + "\n"
}

fn csv_cell(value: &str) -> String {
    format!("\"{}\"", value.replace('"', "\"\""))
}

#[tauri::command]
pub async fn get_agent_subtask_runs_cmd(
    state: tauri::State<'_, AppState>,
    run_id: String,
) -> Result<Vec<AgentSubtaskRun>, String> {
    state
        .db_executor
        .read(move |db| db.list_agent_subtask_runs(&run_id))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn get_agent_execution_graph_cmd(
    state: tauri::State<'_, AppState>,
    run_id: String,
) -> Result<AgentExecutionGraph, String> {
    state
        .db_executor
        .read(move |db| db.get_agent_execution_graph(&run_id))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn get_agent_task_artifacts_cmd(
    state: tauri::State<'_, AppState>,
    run_id: String,
) -> Result<Vec<AgentTaskArtifactSummary>, String> {
    state
        .db_executor
        .read(move |db| db.list_agent_task_artifacts(&run_id))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn list_agent_task_artifact_summaries_cmd(
    state: tauri::State<'_, AppState>,
    run_id: String,
) -> Result<Vec<crate::agent_task_events::AgentTaskArtifactMetadata>, String> {
    state
        .db_executor
        .read(move |db| db.list_agent_task_artifact_metadata(&run_id))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn get_agent_task_artifact_detail_cmd(
    state: tauri::State<'_, AppState>,
    run_id: String,
    artifact_id: String,
) -> Result<AgentTaskArtifactSummary, String> {
    state
        .db_executor
        .read(move |db| db.get_agent_task_artifact_detail(&run_id, &artifact_id))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn list_persisted_agent_task_artifacts_cmd(
    state: tauri::State<'_, AppState>,
    run_id: String,
) -> Result<Vec<AgentTaskArtifact>, String> {
    state
        .db_executor
        .read(move |db| db.list_persisted_agent_task_artifacts(&run_id))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn create_agent_task_artifact_cmd(
    state: tauri::State<'_, AppState>,
    run_id: String,
    input: CreateAgentTaskArtifactInput,
) -> Result<AgentTaskArtifact, String> {
    state
        .db_executor
        .write(move |db| db.create_agent_task_artifact(&run_id, &input))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn update_agent_task_artifact_cmd(
    state: tauri::State<'_, AppState>,
    artifact_id: String,
    input: UpdateAgentTaskArtifactInput,
) -> Result<AgentTaskArtifact, String> {
    state
        .db_executor
        .write(move |db| db.update_agent_task_artifact(&artifact_id, &input))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn list_agent_task_artifact_versions_cmd(
    state: tauri::State<'_, AppState>,
    artifact_id: String,
) -> Result<Vec<AgentTaskArtifactVersion>, String> {
    state
        .db_executor
        .read(move |db| db.list_agent_task_artifact_versions(&artifact_id))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn list_tool_access_map_cmd(
    state: tauri::State<'_, AppState>,
    mcp_state: tauri::State<'_, McpManagerState>,
    worker_only: Option<bool>,
) -> Result<Vec<nexa_core::tool_access::ToolAccessInfo>, String> {
    let package_assembler =
        nexa_core::package_host::PackageRuntimeAssembler::database_builtin(state.db.as_ref())
            .map_err(|error| error.to_string())?;
    let mut registry = package_assembler.builtin_tool_registry();
    if worker_only.unwrap_or(false) {
        // Neither inherited reads nor checkout checks dispatch MCP calls.
        // Opening a provider form should not start unrelated MCP servers.
        let names = crate::subagent_tool::delegable_tools(&registry, None, true);
        let names = filter_desktop_tool_names_by_package_host(state.db.as_ref(), names)?;
        return Ok(nexa_core::tool_access::tool_access_map_for_names(names));
    }
    {
        let mcp_manager = &mcp_state.manager;
        match sync_enabled_mcp_servers(&state.db, mcp_manager).await {
            Ok(errors) => {
                for (server_id, error) in errors {
                    warn!("Failed to sync MCP server {server_id} for tool access map: {error}");
                }
            }
            Err(error) => {
                warn!("Failed to refresh enabled MCP servers for tool access map: {error}")
            }
        }
        if let Err(error) = mcp_manager.register_tools(&mut registry) {
            warn!("Failed to register MCP tools for tool access map: {error}");
        }
    }

    let mut names = registry.tool_names();
    names.extend([
        "list_subagent_models".to_string(),
        "spawn_subagent".to_string(),
        "spawn_subagent_batch".to_string(),
        "judge_subagent_results".to_string(),
    ]);
    let names = filter_desktop_tool_names_by_package_host(state.db.as_ref(), names)?;
    Ok(nexa_core::tool_access::tool_access_map_for_names(names))
}

#[tauri::command]
pub fn list_capability_packages_cmd(
    state: tauri::State<'_, AppState>,
    app_handle: AppHandle,
    include_runtime_checks: Option<bool>,
) -> Result<Vec<nexa_core::plugins::CapabilityPackageView>, String> {
    let mut config = state
        .db
        .load_speech_app_config()
        .map_err(|e| e.to_string())?;
    state
        .db
        .resolve_image_credential(&mut config.image_generation)
        .map_err(|e| e.to_string())?;
    state
        .db
        .resolve_system_one_credential(&mut config.system_one)
        .map_err(|e| e.to_string())?;
    let office_runtime = if include_runtime_checks.unwrap_or(false) {
        match app_handle.path().app_data_dir() {
            Ok(data_dir) => Some(nexa_core::office_runtime::check_office_runtime(&data_dir)),
            Err(error) => {
                warn!(
                    "Failed to resolve app data directory for capability runtime checks: {error}"
                );
                None
            }
        }
    } else {
        None
    };

    Ok(nexa_core::plugins::builtin_capability_views_with_context(
        nexa_core::plugins::CapabilityPackageViewContext {
            app_config: Some(&config),
            office_runtime: office_runtime.as_ref(),
        },
    ))
    .and_then(|manifests| {
        filter_desktop_capability_views_by_package_host(state.db.as_ref(), manifests)
    })
}

pub(crate) fn filter_desktop_capability_views_by_package_host(
    db: &Database,
    manifests: Vec<nexa_core::plugins::CapabilityPackageView>,
) -> Result<Vec<nexa_core::plugins::CapabilityPackageView>, String> {
    let snapshot = desktop_package_host_snapshot(db)?;
    let visible_package_ids = snapshot
        .records
        .iter()
        .filter(|record| record.is_runtime_visible())
        .map(|record| record.id.as_str())
        .collect::<std::collections::HashSet<_>>();
    Ok(manifests
        .into_iter()
        .filter(|manifest| visible_package_ids.contains(manifest.id.as_str()))
        .collect())
}

pub(crate) fn desktop_package_host_snapshot(db: &Database) -> Result<PackageHostSnapshot, String> {
    database_backed_builtin_package_host_snapshot(db).map_err(|e| e.to_string())
}

fn normalize_desktop_package_id(package_id: &str) -> Result<String, String> {
    let package_id = package_id.trim();
    if package_id.is_empty() {
        return Err("package_id must not be empty".to_string());
    }
    Ok(package_id.to_string())
}

fn ensure_desktop_package_host_package(db: &Database, package_id: &str) -> Result<(), String> {
    let package_id = normalize_desktop_package_id(package_id)?;
    let snapshot = desktop_package_host_snapshot(db)?;
    if snapshot
        .records
        .iter()
        .any(|record| record.id == package_id)
    {
        Ok(())
    } else {
        Err(format!("Unknown package id {package_id}"))
    }
}

pub(crate) fn set_desktop_package_host_package_enabled(
    db: &Database,
    package_id: &str,
    enabled: bool,
) -> Result<PackageHostSnapshot, String> {
    let package_id = normalize_desktop_package_id(package_id)?;
    ensure_desktop_package_host_package(db, &package_id)?;
    db.set_package_host_package_enabled(&package_id, enabled)
        .map_err(|e| e.to_string())?;
    desktop_package_host_snapshot(db)
}

pub(crate) fn set_desktop_package_host_package_health(
    db: &Database,
    package_id: &str,
    health_state: PackageHealthState,
) -> Result<PackageHostSnapshot, String> {
    let package_id = normalize_desktop_package_id(package_id)?;
    ensure_desktop_package_host_package(db, &package_id)?;
    db.set_package_host_package_health(&package_id, health_state)
        .map_err(|e| e.to_string())?;
    desktop_package_host_snapshot(db)
}

#[tauri::command]
pub async fn get_package_host_snapshot_cmd(
    state: tauri::State<'_, AppState>,
    project_id: Option<String>,
) -> Result<PackageHostSnapshot, String> {
    let db = state.db_executor.read_handle();
    let home = state.user_extensions.root().to_path_buf();
    tauri::async_runtime::spawn_blocking(move || {
        nexa_core::package_host::scoped_package_catalog(&db, &home, project_id.as_deref())
            .map(|c| c.snapshot)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn set_package_host_package_enabled_cmd(
    state: tauri::State<'_, AppState>,
    package_id: String,
    enabled: bool,
    project_id: Option<String>,
) -> Result<PackageHostSnapshot, String> {
    let db = state.db.clone();
    let home = state.user_extensions.root().to_path_buf();
    tauri::async_runtime::spawn_blocking(move || {
        let scoped = || {
            nexa_core::package_host::scoped_package_catalog(&db, &home, project_id.as_deref())
                .map(|c| c.snapshot)
                .map_err(|e| e.to_string())
        };
        if package_id.starts_with("cap:") {
            let prior = scoped()?;
            if !prior.records.iter().any(|r| {
                r.id == package_id
                    && r.state != nexa_core::package_host::PackageLifecycleState::Blocked
            }) {
                return Err(
                    "Package changed, is blocked, or is outside the selected project".to_owned(),
                );
            }
            db.set_package_host_package_enabled(&package_id, enabled)
                .map_err(|e| e.to_string())?;
        } else {
            set_desktop_package_host_package_enabled(&db, &package_id, enabled)?;
        }
        scoped()
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn set_package_host_package_health_cmd(
    state: tauri::State<'_, AppState>,
    package_id: String,
    health_state: PackageHealthState,
    project_id: Option<String>,
) -> Result<PackageHostSnapshot, String> {
    let db = state.db.clone();
    let home = state.user_extensions.root().to_path_buf();
    tauri::async_runtime::spawn_blocking(move || {
        set_desktop_package_host_package_health(&db, &package_id, health_state)?;
        nexa_core::package_host::scoped_package_catalog(&db, &home, project_id.as_deref())
            .map(|c| c.snapshot)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn list_project_tools_cmd(
    state: tauri::State<'_, AppState>,
    source_scope: Option<Vec<String>>,
) -> Result<nexa_core::tools::project_tool::ProjectToolCatalog, String> {
    let scope = source_scope.unwrap_or_default();
    nexa_core::tools::project_tool::list_project_tool_catalog(state.db.as_ref(), &scope)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn update_conversation_collection_context_cmd(
    state: tauri::State<'_, AppState>,
    id: String,
    collection_context: Option<CollectionContext>,
) -> Result<(), String> {
    state
        .db_executor
        .write(move |db| {
            db.update_conversation_collection_context(&id, collection_context.as_ref())
        })
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn update_conversation_persona_cmd(
    state: tauri::State<'_, AppState>,
    id: String,
    persona_id: Option<String>,
) -> Result<Conversation, String> {
    let normalized = persona_id.as_deref();
    state
        .db
        .update_conversation_persona(&id, normalized)
        .map_err(|e| e.to_string())?;
    state.db.get_conversation(&id).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn update_conversation_model_cmd(
    state: tauri::State<'_, AppState>,
    id: String,
    provider: String,
    model: String,
    agent_config_id: Option<String>,
    model_selection: Option<nexa_core::conversation::TurnModelSelection>,
) -> Result<Conversation, String> {
    if let Some(selection) = model_selection {
        let config_id = agent_config_id.ok_or("A model choice requires a configured connection")?;
        return state
            .db
            .select_conversation_model(&id, &config_id, &selection)
            .map_err(|error| error.to_string());
    }
    state
        .db
        .update_conversation_model(&id, &provider, &model)
        .map_err(|e| e.to_string())?;
    state.db.get_conversation(&id).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn delete_conversation_cmd(
    state: tauri::State<'_, AppState>,
    id: String,
) -> Result<(), String> {
    state
        .db_executor
        .write(move |db| db.delete_conversation(&id))
        .await
        .map(|execution| execution.value)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn archive_conversation_cmd(
    state: tauri::State<'_, AppState>,
    agent_state: tauri::State<'_, AgentState>,
    id: String,
) -> Result<Conversation, String> {
    if agent_state.sessions.contains(&id).await {
        return Err("Stop the running agent before archiving this conversation.".to_string());
    }
    state
        .db_executor
        .write(move |db| db.archive_conversation(&id))
        .await
        .map(|execution| execution.value)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn unarchive_conversation_cmd(
    state: tauri::State<'_, AppState>,
    id: String,
) -> Result<Conversation, String> {
    state
        .db_executor
        .write(move |db| db.unarchive_conversation(&id))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn delete_conversations_batch_cmd(
    state: tauri::State<'_, AppState>,
    ids: Vec<String>,
    scope: Option<nexa_core::conversation::ConversationDeleteScope>,
) -> Result<usize, String> {
    state
        .db_executor
        .write(move |db| db.delete_conversations_in_scope(&ids, scope))
        .await
        .map(|execution| execution.value)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_conversation_storage_page_cmd(
    state: tauri::State<'_, AppState>,
    scope: String,
    cursor: Option<nexa_core::conversation::ConversationStorageCursor>,
) -> Result<nexa_core::conversation::ConversationStoragePage, String> {
    state
        .db_executor
        .read(move |db| db.conversation_storage_page(&scope, cursor.as_ref()))
        .await
        .map(|result| result.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn archive_conversations_batch_cmd(
    state: tauri::State<'_, AppState>,
    ids: Vec<String>,
) -> Result<usize, String> {
    state
        .db_executor
        .write(move |db| db.archive_conversations_batch(&ids))
        .await
        .map(|result| result.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn delete_all_conversations_cmd(
    state: tauri::State<'_, AppState>,
) -> Result<usize, String> {
    state
        .db_executor
        .write(|db| db.delete_all_conversations())
        .await
        .map(|execution| execution.value)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn rename_conversation_cmd(
    state: tauri::State<'_, AppState>,
    id: String,
    title: String,
) -> Result<(), String> {
    state
        .db_executor
        .write(move |db| db.rename_conversation_by_user(&id, &title))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn generate_title_cmd(
    state: tauri::State<'_, AppState>,
    conversation_id: String,
) -> Result<String, String> {
    // 0. Respect user-initiated renames: if the user already set a title,
    //    skip auto regeneration.
    let lookup_id = conversation_id.clone();
    let (conversation, work) = state
        .db_executor
        .read(move |db| {
            let conversation = db.get_conversation(&lookup_id)?;
            let work = if conversation.initial_auto_title_pending
                && conversation.title.trim().is_empty()
            {
                Some((
                    db.title_generation_context(&lookup_id)?,
                    db.list_agent_configs()?,
                ))
            } else {
                None
            };
            Ok((conversation, work))
        })
        .await
        .map(|result| result.value)
        .map_err(|e| e.to_string())?;
    let Some((title_context, configs)) = work else {
        return Ok(conversation.title);
    };

    // 1. Load a bounded excerpt containing both the opening and latest turns.
    let mut title_context =
        title_context.ok_or_else(|| "No user message found for title generation.".to_string())?;
    let fallback_title = nexa_core::conversation::fallback_title(&title_context.fallback_message);

    // Bind the title to its owner. Legacy chats need one unambiguous match.
    let db_config = if let Some(owner) = conversation.agent_config_id.as_deref() {
        configs
            .iter()
            .find(|config| config.id == owner && config.provider == conversation.provider)
    } else {
        let mut matches = configs.iter().filter(|config| {
            config.provider.eq_ignore_ascii_case(&conversation.provider)
                && config.model == conversation.model
        });
        matches.next().filter(|_| matches.next().is_none())
    };
    let title = if let Some(db_config) = db_config {
        let provider_bundle =
            crate::desktop_agent_session::resolve_desktop_summarization_provider_config(
                &state.db, db_config,
            )
            .and_then(|route| {
                let (config, model) = match route {
                    Some((config, _, model)) => (config, model),
                    None => (
                        db_config_to_provider_config(db_config, None),
                        db_config
                            .summarization_model
                            .clone()
                            .unwrap_or_else(|| conversation.model.clone()),
                    ),
                };
                let provider_type = config.provider_type;
                create_provider(config)
                    .map(|provider| (provider, model, provider_type))
                    .map_err(|error| error.to_string())
            });

        match provider_bundle {
            Ok((provider, title_model, title_provider_type)) => {
                let lease = state
                    .db
                    .privacy_lease(&nexa_core::agent::CancellationToken::new())
                    .map_err(|e| e.to_string())?;
                title_context.excerpt = lease.policy.redact_text(&title_context.excerpt);
                title_context.fallback_message =
                    lease.policy.redact_text(&title_context.fallback_message);
                let generated = tokio::select! {
                    biased;
                    _ = lease.cancelled() => return Ok(fallback_title),
                    generated = lease.scope(nexa_core::conversation::generate_title_with_usage(
                        provider.as_ref(), &title_model, Some(title_provider_type), &title_context,
                    )) => generated,
                };
                lease.ensure_current().map_err(|e| e.to_string())?;
                if let Some(usage) = generated.usage.as_ref() {
                    let provider_id =
                        nexa_core::usage_analytics::provider_type_id(Some(title_provider_type));
                    let (estimated_cost_micros, currency, pricing_version) =
                        nexa_core::usage_analytics::usage_cost_metadata(Some(title_provider_type));
                    let raw = serde_json::to_value(usage).unwrap_or_else(|_| serde_json::json!({}));
                    let invocation_id = format!(
                        "title:{}:{}",
                        conversation_id,
                        blake3::hash(title_context.excerpt.as_bytes()).to_hex()
                    );
                    let _ =
                        state
                            .db
                            .record_ai_usage(&nexa_core::usage_analytics::AiUsageRecordInput {
                                invocation_id: &invocation_id,
                                occurred_at: None,
                                provider_id,
                                provider_type: provider_id,
                                model_id: &title_model,
                                raw_model_id: Some(&title_model),
                                modality: "language_model",
                                operation_kind: "conversation_title",
                                conversation_id: Some(&conversation_id),
                                turn_id: None,
                                run_id: None,
                                subtask_run_id: None,
                                project_id: None,
                                prompt_tokens: u64::from(usage.prompt_tokens),
                                completion_tokens: u64::from(usage.completion_tokens),
                                thinking_tokens: u64::from(usage.thinking_tokens.unwrap_or(0)),
                                total_tokens: u64::from(usage.total_tokens.max(
                                    usage.prompt_tokens.saturating_add(usage.completion_tokens),
                                )),
                                cache_read_tokens: u64::from(usage.cache_read_tokens.unwrap_or(0)),
                                cache_miss_tokens: u64::from(usage.cache_miss_tokens.unwrap_or(0)),
                                cache_creation_tokens: u64::from(
                                    usage.cache_creation_tokens.unwrap_or(0),
                                ),
                                usage_source: "provider",
                                request_status: "success",
                                latency_ms: None,
                                time_to_first_token_ms: None,
                                upstream_provider_id: None,
                                cache_outcome_reason: None,
                                estimated_cost_micros,
                                currency,
                                pricing_version,
                                provider_raw: &raw,
                            });
                }
                generated.title
            }
            Err(error) => {
                warn!("title provider unavailable ({error}); using fallback title");
                fallback_title.clone()
            }
        }
    } else {
        warn!(
            "no agent config available for conversation {}; using fallback title",
            conversation_id
        );
        fallback_title
    };

    // 4. The DB update is guarded by title_is_auto. Re-read the row so a
    //    concurrent user rename wins both in persistence and the returned UI.
    state
        .db_executor
        .write(move |db| {
            db.update_conversation_title(&conversation_id, &title)?;
            db.get_conversation(&conversation_id).map(|c| c.title)
        })
        .await
        .map(|result| result.value)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn update_conversation_system_prompt_cmd(
    state: tauri::State<'_, AppState>,
    id: String,
    system_prompt: String,
) -> Result<(), String> {
    state
        .db_executor
        .write(move |db| db.update_conversation_system_prompt(&id, &system_prompt))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

// ── Conversation Maintenance Commands ────────────────────────────────────

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompactConversationResult {
    pub conversation_id: String,
    pub messages_before: usize,
    pub messages_after: usize,
    pub tokens_before: u32,
    pub tokens_after: u32,
    pub evicted_messages: usize,
}

#[tauri::command]
pub async fn get_conversation_stats_cmd(
    state: tauri::State<'_, AppState>,
) -> Result<ConversationStats, String> {
    state
        .db_executor
        .read(move |db| db.get_conversation_stats())
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn cleanup_empty_conversations_cmd(
    state: tauri::State<'_, AppState>,
    days_old: u32,
) -> Result<usize, String> {
    state
        .db_executor
        .write(move |db| db.cleanup_empty_conversations(days_old))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn refine_chat_draft_cmd(
    state: tauri::State<'_, AppState>,
    connection_id: String,
    model_selection: Option<nexa_core::conversation::TurnModelSelection>,
    draft: String,
) -> Result<String, String> {
    let config = state
        .db_executor
        .read(move |db| {
            let config = db.get_agent_config(&connection_id)?;
            if crate::agent_runtime::AgentRuntimeKind::from_provider(&config.provider).is_some() {
                return Err(nexa_core::error::CoreError::InvalidInput(
                    "Select an API connection for model-assisted draft editing.".into(),
                ));
            }
            match model_selection {
                Some(selection) => selection.apply(&config),
                None => Ok(config),
            }
        })
        .await
        .map_err(|error| error.to_string())?
        .value;
    nexa_core::conversation::refine_draft(
        &state.db,
        db_config_to_provider_config(&config, None),
        &config.model,
        &draft,
    )
    .await
    .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn start_context_compaction_cmd(
    state: tauri::State<'_, AppState>,
    agent_state: tauri::State<'_, AgentState>,
    request: nexa_core::context_maintenance::StartContextCompactionRequest,
) -> Result<nexa_core::context_maintenance::ContextCompactionHandle, String> {
    let conversation_id = request.conversation_id.clone();
    let prepared = state
        .db_executor
        .read(move |database| {
            let conversation = database.get_conversation(&conversation_id)?;
            let config = select_agent_config_for_conversation(database, &conversation, None)
                .map_err(nexa_core::error::CoreError::InvalidInput)?;
            ensure_manual_compaction_supported(&config.provider)?;
            let mode = database.load_app_config()?.context_management_mode;
            let summary_provider =
                if mode == nexa_core::context_history::ContextManagementMode::Summary {
                    resolve_desktop_summarization_provider_config(database, &config)
                        .map_err(nexa_core::error::CoreError::InvalidInput)?
                } else {
                    None
                };
            let context_policy = nexa_core::context_policy::policy_snapshot(database, &config)?;
            Ok((conversation, config, summary_provider, mode, context_policy))
        })
        .await
        .map_err(|error| error.to_string())?
        .value;
    let (conversation, config, summary_provider, mode, context_policy) = prepared;
    let context_policy =
        super::context_policy::current_context_policy(&config, context_policy, mode).await;
    let (provider_config, provider_label, model) = summary_provider.unwrap_or_else(|| {
        (
            db_config_to_provider_config(&config, None),
            config.name.clone(),
            config
                .summarization_model
                .clone()
                .unwrap_or_else(|| config.model.clone()),
        )
    });
    let provider_type = provider_config.provider_type;
    let provider = if mode == nexa_core::context_history::ContextManagementMode::Summary {
        Some(Arc::from(
            create_provider(provider_config).map_err(|error| error.to_string())?,
        ))
    } else {
        None
    };
    let job = nexa_core::context_maintenance::ContextCompactionJob {
        mode,
        request,
        snapshot_version: conversation.updated_at,
        model,
        context_window: context_policy.effective_context_window,
        max_response_tokens: context_policy.response_reserve,
        provider_type: Some(provider_type),
        provider_label,
        summarizer: provider,
    };
    let live_target = if mode.uses_history() {
        agent_state
            .sessions
            .context_fork_target(&job.request.conversation_id)
            .await
    } else {
        None
    };
    state
        .context_compaction
        .start_with_live_target(job, live_target)
        .await
        .map_err(|error| error.to_string())
}

fn ensure_manual_compaction_supported(provider: &str) -> Result<(), nexa_core::error::CoreError> {
    if crate::agent_runtime::AgentRuntimeKind::from_provider(provider).is_some() {
        return Err(nexa_core::error::CoreError::InvalidInput("Manual context compaction is unavailable for subscription conversations. Their official runtime manages context during each active turn.".into()));
    }
    Ok(())
}

#[cfg(test)]
mod subscription_compaction_tests {
    #[test]
    fn native_routes_are_rejected_before_constructing_an_http_summarizer() {
        for provider in [
            "github_copilot",
            "openai_codex",
            "github_copilot_acp",
            "hermes",
            "acp_pi_acp",
        ] {
            assert!(super::ensure_manual_compaction_supported(provider).is_err());
        }
        assert!(super::ensure_manual_compaction_supported("open_ai").is_ok());
    }
}

#[tauri::command]
pub async fn observe_context_compaction_cmd(
    state: tauri::State<'_, AppState>,
    operation_id: String,
    after_seq: u64,
) -> Result<nexa_core::activity::ActivityObservation, String> {
    state
        .context_compaction
        .observe(&operation_id, after_seq, Duration::from_millis(2_000))
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn cancel_context_compaction_cmd(
    state: tauri::State<'_, AppState>,
    operation_id: String,
) -> Result<(), String> {
    state
        .context_compaction
        .cancel(&operation_id, "user_requested")
        .await
        .map_err(|error| error.to_string())
}

/// Compatibility adapter for older clients. Product UI uses the immediate
/// start/observe/cancel protocol above; no compaction implementation lives in
/// this command.
#[tauri::command]
pub async fn compact_conversation_cmd(
    state: tauri::State<'_, AppState>,
    agent_state: tauri::State<'_, AgentState>,
    conversation_id: String,
) -> Result<CompactConversationResult, String> {
    let handle = start_context_compaction_cmd(
        state.clone(),
        agent_state,
        nexa_core::context_maintenance::StartContextCompactionRequest {
            conversation_id,
            idempotency_key: Uuid::new_v4().to_string(),
            policy: Default::default(),
        },
    )
    .await?;
    let mut cursor = 0;
    loop {
        let observation = state
            .context_compaction
            .observe(&handle.operation_id, cursor, Duration::from_millis(2_500))
            .await
            .map_err(|error| error.to_string())?;
        cursor = observation.cursor;
        if !observation.record.state.is_terminal() {
            continue;
        }
        let detail = observation
            .events
            .last()
            .and_then(|event| event.payload.get("detail"));
        if observation.record.state == nexa_core::activity::ActivityState::Completed {
            let result = detail
                .and_then(|detail| detail.get("result"))
                .cloned()
                .ok_or_else(|| "Context compaction completed without a result".to_string())?;
            let result: nexa_core::context_maintenance::ContextCompactionResult =
                serde_json::from_value(result).map_err(|error| error.to_string())?;
            return Ok(CompactConversationResult {
                conversation_id: result.conversation_id,
                messages_before: result.messages_before,
                messages_after: result.messages_after,
                tokens_before: result.tokens_before,
                tokens_after: result.tokens_after,
                evicted_messages: result.evicted_messages,
            });
        }
        return Err(detail
            .and_then(|detail| detail.get("error").or_else(|| detail.get("reason")))
            .and_then(|value| value.as_str())
            .unwrap_or("Context compaction did not complete")
            .to_string());
    }
}

#[tauri::command]
pub async fn search_conversations_cmd(
    state: tauri::State<'_, AppState>,
    query: String,
    limit: Option<usize>,
) -> Result<Vec<nexa_core::conversation::ConversationSearchResult>, String> {
    state
        .db_executor
        .read(move |db| db.search_conversations(&query, limit.unwrap_or(20)))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn search_chat_history_cmd(
    state: tauri::State<'_, AppState>,
    query: String,
    archived: bool,
    before: Option<[String; 2]>,
) -> Result<nexa_core::conversation::HistorySearchPage, String> {
    state
        .db_executor
        .read(move |db| db.search_chat_history(&query, archived, before.as_ref()))
        .await
        .map(|read| read.value)
        .map_err(|e| e.to_string())
}

// ── Checkpoint Commands ─────────────────────────────────────────────────

#[tauri::command]
pub async fn list_checkpoints_cmd(
    state: tauri::State<'_, AppState>,
    conversation_id: String,
) -> Result<nexa_core::context_maintenance::CheckpointHistory, String> {
    state
        .db_executor
        .read(move |db| db.checkpoint_history(&conversation_id))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn restore_checkpoint_cmd(
    state: tauri::State<'_, AppState>,
    checkpoint_id: String,
) -> Result<Vec<ConversationMessage>, String> {
    state
        .db_executor
        .write(move |db| db.restore_checkpoint_into_conversation(&checkpoint_id))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn branch_checkpoint_cmd(
    state: tauri::State<'_, AppState>,
    checkpoint_id: String,
) -> Result<CheckpointBranch, String> {
    state
        .db_executor
        .write(move |db| db.branch_checkpoint(&checkpoint_id))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn delete_checkpoint_cmd(
    state: tauri::State<'_, AppState>,
    checkpoint_id: String,
) -> Result<(), String> {
    state
        .db_executor
        .write(move |db| db.delete_checkpoint(&checkpoint_id))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

// ── File Checkpoint Commands ───────────────────────────────────────────────

#[tauri::command]
pub async fn list_file_checkpoints_cmd(
    state: tauri::State<'_, AppState>,
    conversation_id: Option<String>,
) -> Result<Vec<nexa_core::file_checkpoint::FileCheckpoint>, String> {
    state
        .db_executor
        .read(move |db| db.list_file_checkpoints(conversation_id.as_deref()))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn restore_file_checkpoint_cmd(
    state: tauri::State<'_, AppState>,
    checkpoint_id: String,
) -> Result<nexa_core::file_checkpoint::FileCheckpointRestore, String> {
    let db = state.db.clone();
    tokio::task::spawn_blocking(move || db.restore_file_checkpoint(&checkpoint_id))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn delete_file_checkpoint_cmd(
    state: tauri::State<'_, AppState>,
    checkpoint_id: String,
) -> Result<(), String> {
    state
        .db_executor
        .write(move |db| db.delete_file_checkpoint(&checkpoint_id))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

// ── Agent Config Commands ───────────────────────────────────────────────

#[tauri::command]
pub async fn set_conversation_sources_cmd(
    state: tauri::State<'_, AppState>,
    conversation_id: String,
    source_ids: Vec<String>,
) -> Result<(), String> {
    state
        .db_executor
        .write(move |db| db.set_conversation_sources(&conversation_id, &source_ids))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn get_conversation_sources_cmd(
    state: tauri::State<'_, AppState>,
    conversation_id: String,
) -> Result<Vec<String>, String> {
    state
        .db_executor
        .read(move |db| db.get_linked_sources(&conversation_id))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

// ── User Memory Commands ────────────────────────────────────────────────

#[tauri::command]
pub async fn list_user_memories_cmd(
    state: tauri::State<'_, AppState>,
) -> Result<Vec<nexa_core::personalization::UserMemory>, String> {
    state
        .db_executor
        .read(move |db| db.list_user_memories())
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

/// Debug / inspection endpoint for the per-conversation agent scratchpad.
#[tauri::command]
pub async fn get_agent_scratchpad_cmd(
    state: tauri::State<'_, AppState>,
    conversation_id: String,
) -> Result<Option<nexa_core::agent::scratchpad::AgentScratchpad>, String> {
    state
        .db_executor
        .read(move |db| db.get_agent_scratchpad(&conversation_id))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn create_user_memory_cmd(
    state: tauri::State<'_, AppState>,
    content: String,
    pinned: Option<bool>,
) -> Result<nexa_core::personalization::UserMemory, String> {
    state
        .db_executor
        .write(move |db| {
            if pinned.unwrap_or(false) {
                db.create_user_preference(&content)
            } else {
                db.create_user_memory(&content)
            }
        })
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn update_user_memory_cmd(
    state: tauri::State<'_, AppState>,
    id: String,
    content: String,
) -> Result<nexa_core::personalization::UserMemory, String> {
    state
        .db_executor
        .write(move |db| db.update_user_memory(&id, &content))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn delete_user_memory_cmd(
    state: tauri::State<'_, AppState>,
    id: String,
) -> Result<(), String> {
    state
        .db_executor
        .write(move |db| db.delete_user_memory(&id))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn list_agent_procedural_memories_cmd(
    state: tauri::State<'_, AppState>,
    limit: Option<u32>,
    query: Option<String>,
) -> Result<Vec<AgentProceduralMemory>, String> {
    state
        .db_executor
        .read(move |db| {
            db.search_agent_procedural_memories(
                query.as_deref().unwrap_or_default(),
                limit.unwrap_or(20).min(100) as usize,
            )
        })
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn delete_agent_procedural_memory_cmd(
    state: tauri::State<'_, AppState>,
    id: String,
) -> Result<(), String> {
    state
        .db_executor
        .write(move |db| db.delete_agent_procedural_memory(&id))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

// ── Agent Config Commands (LLM providers) ───────────────────────────────

#[tauri::command]
pub async fn list_agent_configs_cmd(
    state: tauri::State<'_, AppState>,
) -> Result<Vec<DbAgentConfig>, String> {
    state
        .db_executor
        .read(move |db| db.list_agent_configs())
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn save_agent_config_cmd(
    state: tauri::State<'_, AppState>,
    app: AppHandle,
    config: SaveAgentConfigInput,
) -> Result<DbAgentConfig, String> {
    let saved = state
        .db_executor
        .write(move |db| db.save_agent_config(&config))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())?;
    crate::app_events::emit_app_event(&app, "agent-configs-changed", &serde_json::json!({}));
    Ok(saved)
}

#[tauri::command]
pub async fn delete_agent_config_cmd(
    state: tauri::State<'_, AppState>,
    app: AppHandle,
    id: String,
) -> Result<(), String> {
    state
        .db_executor
        .write(move |db| db.delete_agent_config(&id))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())?;
    crate::app_events::emit_app_event(&app, "agent-configs-changed", &serde_json::json!({}));
    Ok(())
}

#[tauri::command]
pub async fn set_default_agent_config_cmd(
    state: tauri::State<'_, AppState>,
    app: AppHandle,
    id: String,
) -> Result<(), String> {
    state
        .db_executor
        .write(move |db| db.set_default_agent_config(&id))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())?;
    crate::app_events::emit_app_event(&app, "agent-configs-changed", &serde_json::json!({}));
    Ok(())
}

// Settings Schema V2 remains compatible with AgentConfig during PR 8. These
// commands expose migration state and explicit rollback without coupling the
// future Settings UI to the legacy provider form.

#[tauri::command]
pub fn get_settings_schema_state_v2_cmd(
    state: tauri::State<'_, AppState>,
) -> Result<SettingsSchemaStateV2, String> {
    state
        .db
        .settings_schema_state_v2()
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn list_settings_profiles_v2_cmd(
    state: tauri::State<'_, AppState>,
) -> Result<Vec<SettingsProfileV2>, String> {
    state
        .db_executor
        .write(move |db| db.list_settings_profiles_v2())
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn save_settings_profile_v2_cmd(
    state: tauri::State<'_, AppState>,
    profile: SettingsProfileV2,
    expected_revision: Option<u64>,
) -> Result<SettingsProfileV2, String> {
    state
        .db_executor
        .write(move |db| db.save_settings_profile_v2(&profile, expected_revision))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn save_capability_binding_v2_cmd(
    state: tauri::State<'_, AppState>,
    scope: SettingsScopeV2,
    capability_id: String,
    binding: CapabilityBindingV2,
    expected_profile_revision: u64,
) -> Result<SettingsProfileV2, String> {
    state
        .db_executor
        .write(move |db| {
            db.save_capability_binding_v2(
                &scope,
                &capability_id,
                &binding,
                expected_profile_revision,
            )
        })
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn delete_vision_observation_cache_cmd(
    state: tauri::State<'_, AppState>,
    attachment_hash: String,
    profile_hash: Option<String>,
) -> Result<usize, String> {
    state
        .db_executor
        .write(move |db| {
            db.delete_vision_observation_cache(&attachment_hash, profile_hash.as_deref())
        })
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn clear_vision_observation_cache_cmd(
    state: tauri::State<'_, AppState>,
) -> Result<usize, String> {
    state
        .db_executor
        .write(move |db| db.clear_vision_observation_cache())
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn migrate_settings_schema_v2_cmd(
    state: tauri::State<'_, AppState>,
) -> Result<SettingsMigrationReportV2, String> {
    state
        .db_executor
        .write(move |db| db.migrate_settings_schema_v2())
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn rollback_settings_schema_v2_cmd(
    state: tauri::State<'_, AppState>,
) -> Result<bool, String> {
    state
        .db_executor
        .write(move |db| db.rollback_settings_schema_v2())
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn get_capability_registry_projection_cmd(
    state: tauri::State<'_, AppState>,
    scope: RegistryScope,
) -> Result<CapabilityRegistryProjection, String> {
    state
        .db_executor
        .write(move |db| db.capability_registry_projection(&scope))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn set_capability_registry_read_mode_cmd(
    state: tauri::State<'_, AppState>,
    capability_id: String,
    scope: SettingsScopeV2,
    mode: RegistryReadMode,
    expected_revision: u64,
) -> Result<RegistryActivationRecord, String> {
    state
        .db_executor
        .write(move |db| db.set_registry_read_mode(&capability_id, &scope, mode, expected_revision))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn test_agent_connection_cmd(
    config: SaveAgentConfigInput,
) -> Result<ProviderModelCatalogSnapshot, String> {
    validate_agent_config_credential_contract(&config).map_err(|error| error.to_string())?;
    let provider_config = ProviderConfig {
        provider_type: provider_type_for_input(&config),
        api_key: Some(config.api_key.clone()),
        base_url: normalize_optional_base_url(config.base_url.clone()),
        org_id: None,
        timeout_secs: None,
        streaming: config.provider_streaming,
    };
    let provider = create_provider(provider_config).map_err(|e| e.to_string())?;

    provider
        .complete(&build_connection_probe_request(&config))
        .await
        .map_err(|e| e.to_string())?;

    let verified_model_id = config
        .model_id
        .as_deref()
        .map(str::trim)
        .filter(|model_id| !model_id.is_empty())
        .unwrap_or_else(|| config.model.trim());
    Ok(nexa_core::model_choices::catalog_after_connection_probe(
        provider.as_ref(),
        &config.provider,
        config.base_url.as_deref(),
        verified_model_id,
    )
    .await)
}

#[tauri::command]
pub async fn refresh_provider_model_catalog_cmd(
    config: SaveAgentConfigInput,
) -> Result<ProviderModelCatalogSnapshot, String> {
    validate_agent_config_credential_contract(&config).map_err(|error| error.to_string())?;
    let provider_config = ProviderConfig {
        provider_type: provider_type_for_input(&config),
        api_key: Some(config.api_key.clone()),
        base_url: normalize_optional_base_url(config.base_url.clone()),
        org_id: None,
        timeout_secs: None,
        streaming: config.provider_streaming,
    };
    let selected =
        (provider_config.provider_type == ProviderType::Ollama).then_some(config.model.as_str());
    let provider = create_provider(provider_config).map_err(|e| e.to_string())?;
    let refreshed_at = Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true);

    if let Some(snapshot) = provider
        .discover_picker_catalog(selected)
        .await
        .map_err(|e| e.to_string())?
    {
        return Ok(snapshot);
    }
    match provider.list_models().await {
        Ok(models) => Ok(build_effective_model_catalog(
            &config.provider,
            config.base_url.as_deref(),
            Some(models),
            None,
            refreshed_at,
        )),
        Err(error) => {
            warn!(
                "Model catalog refresh failed for provider {}: {}",
                config.provider, error
            );
            Ok(build_effective_model_catalog(
                &config.provider,
                config.base_url.as_deref(),
                None,
                None,
                refreshed_at,
            ))
        }
    }
}

#[tauri::command]
pub fn list_provider_presets_cmd() -> Result<Vec<ProviderPreset>, String> {
    load_provider_presets().map_err(|e| e.to_string())
}
