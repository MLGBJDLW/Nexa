use super::AppState;
use nexa_core::evidence::EvidenceRef;
use nexa_core::evidence_collections::{CollectionSummary, EvidenceAssessment, EvidenceCollection};

#[tauri::command]
pub async fn resolve_collection_passage(
    state: tauri::State<'_, AppState>,
    document_id: Option<String>,
    path: Option<String>,
    quote: String,
    anchor: Option<nexa_core::evidence_collections::PassageAnchor>,
) -> Result<Option<EvidenceRef>, String> {
    state
        .db_executor
        .read(move |db| {
            db.resolve_collection_passage(
                document_id.as_deref(),
                path.as_deref(),
                &quote,
                &anchor.unwrap_or_default(),
            )
        })
        .await
        .map(|r| r.value)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn list_evidence_collections(
    state: tauri::State<'_, AppState>,
) -> Result<Vec<CollectionSummary>, String> {
    state
        .db_executor
        .read(move |db| db.list_evidence_collections())
        .await
        .map(|reply| reply.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn get_evidence_collection(
    state: tauri::State<'_, AppState>,
    id: String,
) -> Result<EvidenceCollection, String> {
    state
        .db_executor
        .read(move |db| db.get_evidence_collection(&id))
        .await
        .map(|reply| reply.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn create_evidence_collection(
    state: tauri::State<'_, AppState>,
    title: String,
) -> Result<CollectionSummary, String> {
    state
        .db_executor
        .write(move |db| db.create_evidence_collection(&title))
        .await
        .map(|reply| reply.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn save_collection_evidence(
    state: tauri::State<'_, AppState>,
    id: String,
    reference: EvidenceRef,
) -> Result<(), String> {
    state
        .db_executor
        .write(move |db| db.save_collection_evidence(&id, &reference))
        .await
        .map(|reply| reply.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn review_collection_evidence(
    state: tauri::State<'_, AppState>,
    id: String,
    reference: EvidenceRef,
    assessment: Option<EvidenceAssessment>,
) -> Result<(), String> {
    state
        .db_executor
        .write(move |db| db.review_collection_evidence(&id, &reference, assessment))
        .await
        .map(|reply| reply.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn delete_evidence_collection(
    state: tauri::State<'_, AppState>,
    id: String,
) -> Result<(), String> {
    state
        .db_executor
        .write(move |db| db.delete_evidence_collection(&id))
        .await
        .map(|reply| reply.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn save_evidence_report(
    app: tauri::AppHandle,
    request: tauri::ipc::Request<'_>,
) -> Result<(), String> {
    use std::io::Write;
    use tauri_plugin_dialog::DialogExt;
    let format = match request
        .headers()
        .get("x-nexa-format")
        .and_then(|h| h.to_str().ok())
    {
        Some("md") => "md",
        Some("docx") => "docx",
        Some("pptx") => "pptx",
        _ => return Err("Unsupported report format.".into()),
    };
    let tauri::ipc::InvokeBody::Raw(bytes) = request.body() else {
        return Err("Expected report bytes.".into());
    };
    let bytes = bytes.clone();
    tokio::task::spawn_blocking(move || -> Result<(), String> {
        let Some(file) = app
            .dialog()
            .file()
            .add_filter(format.to_uppercase(), &[format])
            .set_file_name(format!("Collection.{format}"))
            .blocking_save_file()
        else {
            return Ok(());
        };
        let path = file.into_path().map_err(|e| e.to_string())?;
        if !path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case(format))
        {
            return Err(format!("Choose a .{format} filename."));
        }
        let mut tmp =
            tempfile::NamedTempFile::new_in(path.parent().ok_or("Invalid output directory.")?)
                .map_err(|e| e.to_string())?;
        tmp.write_all(&bytes).map_err(|e| e.to_string())?;
        tmp.persist(path).map_err(|e| e.to_string())?;
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn preview_chat_disclosure(
    state: tauri::State<'_, AppState>,
    text: String,
) -> Result<serde_json::Value, String> {
    state
        .db_executor
        .read(move |db| db.preview_chat_disclosure(&text))
        .await
        .map(|reply| serde_json::json!({"text":reply.value.0,"matches":reply.value.1}))
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn project_has_git_workspace(
    state: tauri::State<'_, AppState>,
    project_id: String,
) -> Result<bool, String> {
    let project = state
        .db_executor
        .read(move |db| db.get_project(&project_id))
        .await
        .map_err(|e| e.to_string())?
        .value;
    tokio::task::spawn_blocking(move || {
        project
            .workspace_roots
            .into_iter()
            .flatten()
            .any(|root| std::path::Path::new(&root).join(".git").exists())
    })
    .await
    .map_err(|e| e.to_string())
}
