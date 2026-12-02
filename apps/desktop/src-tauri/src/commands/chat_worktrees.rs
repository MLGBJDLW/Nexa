use super::AppState;
use nexa_core::chat_worktrees::{self, ChatWorktree};

mod backup;
pub use backup::*;

#[tauri::command]
pub async fn list_worker_candidates_cmd(
    state: tauri::State<'_, AppState>,
    conversation_id: Option<String>,
    project_id: Option<String>,
) -> Result<Vec<nexa_core::workspace::worker::WorkerCandidate>, String> {
    let db = state.db.clone();
    tokio::task::spawn_blocking(move || {
        if conversation_id.is_some() {
            nexa_core::workspace::worker::list(&db, conversation_id.as_deref())
        } else {
            nexa_core::workspace::worker::list_pending(&db, project_id.as_deref())
        }
    })
    .await
    .map_err(|error| error.to_string())?
    .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn read_worker_candidate_diff_cmd(
    state: tauri::State<'_, AppState>,
    conversation_id: String,
    id: String,
) -> Result<nexa_core::workspace::worker::CandidateDiff, String> {
    let db = state.db.clone();
    let id = uuid::Uuid::parse_str(&id).map_err(|error| error.to_string())?;
    tokio::task::spawn_blocking(move || {
        nexa_core::workspace::worker::preview(&db, &conversation_id, id)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn decide_worker_candidate_cmd(
    state: tauri::State<'_, AppState>,
    conversation_id: String,
    id: String,
    accept: bool,
) -> Result<(), String> {
    let id = uuid::Uuid::parse_str(&id).map_err(|error| error.to_string())?;
    let db = state.db.clone();
    tokio::spawn(async move {
        nexa_core::workspace::worker::decide(&db, &conversation_id, id, accept).await
    })
    .await
    .map_err(|error| error.to_string())?
    .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn list_project_worktree_bindings_cmd(
    state: tauri::State<'_, AppState>,
    project_id: String,
) -> Result<Vec<chat_worktrees::ProjectWorktreeBinding>, String> {
    let db = state.db.clone();
    tokio::task::spawn_blocking(move || db.project_worktree_bindings(&project_id))
        .await
        .map_err(|error| error.to_string())?
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn get_chat_worktree_cmd(
    state: tauri::State<'_, AppState>,
    conversation_id: String,
) -> Result<Option<ChatWorktree>, String> {
    chat_worktrees::inspect(&state.db, &conversation_id)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn change_chat_worktree_cmd(
    state: tauri::State<'_, AppState>,
    conversation_id: String,
    action: String,
    start_ref: Option<String>,
) -> Result<Option<ChatWorktree>, String> {
    let db = state.db.clone();
    // The host owns completion even when the renderer closes the panel.
    tokio::spawn(async move {
        match action.as_str() {
            "create" => chat_worktrees::create(
                &db,
                &conversation_id,
                start_ref.as_deref().unwrap_or("HEAD"),
            )
            .await
            .map(Some),
            "archive" => chat_worktrees::archive(&db, &conversation_id)
                .await
                .map(Some),
            "restore" => chat_worktrees::restore(&db, &conversation_id)
                .await
                .map(Some),
            "recover" => chat_worktrees::recover(&db, &conversation_id).await,
            _ => Err(nexa_core::error::CoreError::InvalidInput(
                "Unknown worktree action".into(),
            )),
        }
        .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}
