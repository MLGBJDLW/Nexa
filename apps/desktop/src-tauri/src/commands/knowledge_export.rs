use super::AppState;
use crate::agent_runtime::acp::host_tools::Bridge;
use nexa_core::protocol_exports::KnowledgeExport;
use serde::Serialize;
use serde_json::{json, Value};
use std::{collections::BTreeMap, sync::Mutex};
use tauri::{State, WebviewWindow};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons};

#[derive(Default)]
pub struct KnowledgeExports(Mutex<BTreeMap<String, (ExportSummary, Bridge)>>);

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportSummary {
    id: String,
    source_ids: Vec<String>,
    root_paths: Vec<String>,
}

fn require_settings(window: &WebviewWindow) -> Result<(), String> {
    if window.label() == "main" {
        Ok(())
    } else {
        Err("Open knowledge settings in the main Nexa window.".into())
    }
}

#[tauri::command]
pub fn list_knowledge_exports(
    window: WebviewWindow,
    exports: State<'_, KnowledgeExports>,
) -> Result<Vec<ExportSummary>, String> {
    require_settings(&window)?;
    let mut grants = exports.0.lock().unwrap_or_else(|e| e.into_inner());
    grants.retain(|_, (_, bridge)| !bridge.is_revoked());
    Ok(grants
        .values()
        .map(|(summary, _)| summary.clone())
        .collect())
}

#[tauri::command]
pub async fn approve_knowledge_export(
    window: WebviewWindow,
    state: State<'_, AppState>,
    exports: State<'_, KnowledgeExports>,
    source_ids: Vec<String>,
) -> Result<Value, String> {
    require_settings(&window)?;
    let (grant, sources) = state
        .db_executor
        .read(move |db| KnowledgeExport::scoped(db, &source_ids))
        .await
        .map_err(|e| e.to_string())?
        .value;
    let paths = sources
        .iter()
        .map(|s| format!("• {}", s.root_path.escape_debug()))
        .collect::<Vec<_>>()
        .join("\n");
    let (reply, receive) = tokio::sync::oneshot::channel();
    window.dialog().message(format!("Anyone with the generated MCP configuration can search and read these indexed sources until you revoke access or close Nexa.\n\n{paths}"))
        .title("Nexa · Approve read-only knowledge access").buttons(MessageDialogButtons::OkCancel)
        .show(move |approved| { let _ = reply.send(approved); });
    if !receive.await.unwrap_or(false) {
        return Err("Knowledge export was not approved.".into());
    }
    let bridge = Bridge::knowledge(grant).await.map_err(|e| e.to_string())?;
    let server = bridge.server().map_err(|e| e.to_string())?;
    let args: Value = serde_json::from_str(
        server
            .args
            .as_deref()
            .ok_or("Missing MCP command arguments")?,
    )
    .map_err(|e| e.to_string())?;
    let env: Value = serde_json::from_str(
        server
            .env_json
            .as_deref()
            .ok_or("Missing MCP environment")?,
    )
    .map_err(|e| e.to_string())?;
    let summary = ExportSummary {
        id: uuid::Uuid::new_v4().to_string(),
        root_paths: sources
            .iter()
            .map(|source| source.root_path.clone())
            .collect(),
        source_ids: sources.into_iter().map(|source| source.id).collect(),
    };
    let configuration =
        json!({"mcpServers":{"nexa-knowledge":{"command":server.command,"args":args,"env":env}}});
    let result = json!({"grant":summary,"configuration":configuration});
    exports
        .0
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(summary.id.clone(), (summary, bridge));
    Ok(result)
}

#[tauri::command]
pub fn revoke_knowledge_export(
    window: WebviewWindow,
    exports: State<'_, KnowledgeExports>,
    id: String,
) -> Result<(), String> {
    require_settings(&window)?;
    exports
        .0
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&id);
    Ok(())
}
