use super::AppState;
use nexa_core::evidence::EvidenceRef;
use nexa_core::evidence_collections::{CollectionSummary, EvidenceAssessment, EvidenceCollection};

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
