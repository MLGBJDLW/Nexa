use super::*;
use nexa_core::conversation::rewind::{RewindPreview, ToolStep};
use nexa_core::turn_file_changes::TurnFileChangeSummary;

#[tauri::command]
pub async fn preview_tool_step_cmd(
    state: tauri::State<'_, AppState>,
    step: ToolStep,
) -> Result<RewindPreview, String> {
    let db = state.db.clone();
    tokio::task::spawn_blocking(move || db.preview_tool_step(&step))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn rewind_tool_step_cmd(
    state: tauri::State<'_, AppState>,
    step: ToolStep,
    revision: String,
    branch_id: String,
    restore_files: bool,
) -> Result<nexa_core::conversation::Conversation, String> {
    let db = state.db.clone();
    tokio::task::spawn_blocking(move || {
        db.rewind_tool_step(&step, &revision, &branch_id, restore_files)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_conversation_file_changes_cmd(
    state: tauri::State<'_, AppState>,
    conversation_id: String,
    turn_ids: Option<Vec<String>>,
) -> Result<Vec<TurnFileChangeSummary>, String> {
    let db = state.db.clone();
    tokio::task::spawn_blocking(move || {
        db.conversation_file_changes_for_turns(&conversation_id, turn_ids.as_deref())
            .map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn get_turn_file_diff_cmd(
    state: tauri::State<'_, AppState>,
    conversation_id: String,
    turn_id: String,
    absolute_path: String,
) -> Result<serde_json::Value, String> {
    let db = state.db.clone();
    tokio::task::spawn_blocking(move || {
        db.turn_file_diff(&conversation_id, &turn_id, &absolute_path)
            .map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| error.to_string())?
}
