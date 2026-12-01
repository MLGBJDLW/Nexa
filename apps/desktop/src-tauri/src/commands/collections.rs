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
    state: tauri::State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> Result<(), String> {
    use tauri_plugin_dialog::DialogExt;
    let format = match request
        .headers()
        .get("x-nexa-format")
        .and_then(|h| h.to_str().ok())
    {
        Some("md") => "md",
        Some("docx") => "docx",
        Some("pptx") => "pptx",
        Some("xlsx") => "xlsx",
        _ => return Err("Unsupported report format.".into()),
    };
    let tauri::ipc::InvokeBody::Raw(bytes) = request.body() else {
        return Err("Expected report bytes.".into());
    };
    let header = |key: &str| {
        request
            .headers()
            .get(key)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned)
    };
    let tracking = match (header("x-nexa-collection"), header("x-nexa-report")) {
        (None, None) => None,
        (Some(c), Some(r))
            if format == "docx"
                && uuid::Uuid::parse_str(&c).is_ok()
                && uuid::Uuid::parse_str(&r).is_ok() =>
        {
            Some((c, r))
        }
        _ => return Err("Invalid report tracking identity.".into()),
    };
    let extraction = if format == "xlsx" {
        let raw = header("x-nexa-extraction").ok_or("Missing extraction batch revision.")?;
        Some(
            serde_json::from_str::<nexa_core::extraction_batches::ExportRevision>(&raw)
                .map_err(|e| e.to_string())?,
        )
    } else {
        None
    };
    let bytes = bytes.clone();
    let saved = tokio::task::spawn_blocking(move || -> Result<_, String> {
        let Some(file) = app
            .dialog()
            .file()
            .add_filter(format.to_uppercase(), &[format])
            .set_file_name(if format == "xlsx" {
                "Extraction.xlsx".to_string()
            } else {
                format!("Collection.{format}")
            })
            .blocking_save_file()
        else {
            return Ok(None);
        };
        let path = file.into_path().map_err(|e| e.to_string())?;
        if !path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case(format))
        {
            return Err(format!("Choose a .{format} filename."));
        }
        let anchors = if tracking.is_some() {
            Some(
                nexa_core::collection_review::inspect_report(std::io::Cursor::new(&bytes))
                    .map_err(|e| e.to_string())?,
            )
        } else {
            None
        };
        Ok(Some((bytes, path, tracking.zip(anchors))))
    })
    .await
    .map_err(|e| e.to_string())??;
    if let Some((bytes, path, tracking)) = saved {
        if let Some(((collection, id), anchors)) = tracking {
            state
                .db_executor
                .write(move |db| {
                    db.register_collection_report(&collection, &id, &path, &anchors, || {
                        persist_report_bytes(&path, &bytes)
                    })
                })
                .await
                .map_err(|e| e.to_string())?;
        } else if let Some(extraction) = extraction {
            state
                .db_executor
                .write(move |db| {
                    nexa_core::extraction_batches::publish_if_current(db, &extraction, || {
                        persist_report_bytes(&path, &bytes)
                    })
                })
                .await
                .map_err(|e| e.to_string())?;
        } else {
            tokio::task::spawn_blocking(move || persist_report_bytes(&path, &bytes))
                .await
                .map_err(|e| e.to_string())?
                .map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

// For tracked exports this runs inside the owner's final revision check.
// A stale renderer cannot leave private bytes in a destination-side temp file.
fn persist_report_bytes(
    path: &std::path::Path,
    bytes: &[u8],
) -> Result<(), nexa_core::error::CoreError> {
    use std::io::Write;
    let parent = path.parent().ok_or_else(|| {
        nexa_core::error::CoreError::InvalidInput("Invalid output directory.".into())
    })?;
    let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
    tmp.write_all(bytes)?;
    tmp.persist(path)
        .map_err(|e| nexa_core::error::CoreError::Io(e.error))?;
    Ok(())
}

#[tauri::command]
pub async fn set_claim_comparison(
    state: tauri::State<'_, AppState>,
    id: String,
    input: nexa_core::collection_review::ComparisonInput,
) -> Result<(), String> {
    state
        .db_executor
        .write(move |db| db.set_claim_comparison(&id, input))
        .await
        .map(|r| r.value)
        .map_err(|e| e.to_string())
}
#[tauri::command]
pub async fn get_collection_review(
    state: tauri::State<'_, AppState>,
    id: String,
) -> Result<nexa_core::collection_review::CollectionReview, String> {
    state
        .db_executor
        .read(move |db| db.collection_review(&id))
        .await
        .map(|r| r.value)
        .map_err(|e| e.to_string())
}
#[tauri::command]
pub async fn add_collection_claim(
    state: tauri::State<'_, AppState>,
    id: String,
    input: nexa_core::collection_review::ClaimInput,
) -> Result<String, String> {
    state
        .db_executor
        .write(move |db| db.add_collection_claim(&id, input))
        .await
        .map(|r| r.value)
        .map_err(|e| e.to_string())
}
#[tauri::command]
pub async fn remove_collection_claim(
    state: tauri::State<'_, AppState>,
    id: String,
    claim_id: String,
) -> Result<(), String> {
    state
        .db_executor
        .write(move |db| db.delete_collection_claim(&id, &claim_id))
        .await
        .map(|r| r.value)
        .map_err(|e| e.to_string())
}
#[tauri::command]
pub async fn set_observation_origin(
    state: tauri::State<'_, AppState>,
    id: String,
    input: nexa_core::collection_review::OriginInput,
) -> Result<(), String> {
    state
        .db_executor
        .write(move |db| db.set_observation_origin(&id, input))
        .await
        .map(|r| r.value)
        .map_err(|e| e.to_string())
}
#[tauri::command]
pub async fn check_collection_report(
    state: tauri::State<'_, AppState>,
    id: String,
    report_id: String,
) -> Result<nexa_core::collection_review::ReportInspection, String> {
    state
        .db_executor
        .read(move |db| db.check_collection_report(&id, &report_id))
        .await
        .map(|r| r.value)
        .map_err(|e| e.to_string())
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
