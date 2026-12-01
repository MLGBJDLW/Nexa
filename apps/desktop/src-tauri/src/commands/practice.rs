use super::*;
use nexa_core::conversation::practice::{
    self, PracticePair, PracticeSample, RehearsalFeedback, RehearsalQuestion,
};
use nexa_core::evidence::EvidenceRef;

#[derive(Serialize)]
pub struct PracticeConnection {
    id: String,
    name: String,
    model: String,
}

#[tauri::command]
pub async fn list_practice_connections_cmd(
    state: tauri::State<'_, AppState>,
) -> Result<Vec<PracticeConnection>, String> {
    state
        .db_executor
        .read(|db| {
            Ok(db
                .list_agent_configs()?
                .into_iter()
                .filter(|c| {
                    crate::agent_runtime::AgentRuntimeKind::from_provider(&c.provider).is_none()
                        && !c.model.trim().is_empty()
                })
                .map(|c| PracticeConnection {
                    id: c.id,
                    name: c.name,
                    model: c.model,
                })
                .collect())
        })
        .await
        .map(|v| v.value)
        .map_err(|e| e.to_string())
}

async fn practice_connection(state: &AppState, id: String) -> Result<DbAgentConfig, String> {
    state
        .db_executor
        .read(move |db| {
            let config = db.get_agent_config(&id)?;
            if crate::agent_runtime::AgentRuntimeKind::from_provider(&config.provider).is_some() {
                return Err(CoreError::InvalidInput(
                    "Choose an API or local model connection for a read-only evaluation.".into(),
                ));
            }
            Ok(config)
        })
        .await
        .map(|v| v.value)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn list_rule_samples_cmd(
    state: tauri::State<'_, AppState>,
    project_id: String,
) -> Result<Vec<PracticeSample>, String> {
    state
        .db_executor
        .read(move |db| db.practice_samples(&project_id, None))
        .await
        .map(|v| v.value)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn compare_project_rule_cmd(
    state: tauri::State<'_, AppState>,
    project_id: String,
    message_id: String,
    connection_id: String,
    rule: String,
) -> Result<PracticePair, String> {
    let config = practice_connection(&state, connection_id).await?;
    practice::compare_rule(
        &state.db,
        db_config_to_provider_config(&config, None),
        &config.model,
        &project_id,
        &message_id,
        &rule,
    )
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn rehearse_evidence_cmd(
    state: tauri::State<'_, AppState>,
    connection_id: String,
    reference: EvidenceRef,
    comparison: Option<EvidenceRef>,
    language: String,
) -> Result<Vec<RehearsalQuestion>, String> {
    let config = practice_connection(&state, connection_id).await?;
    practice::rehearsal_questions(
        &state.db,
        db_config_to_provider_config(&config, None),
        &config.model,
        practice::RehearsalSources {
            primary: &reference,
            comparison: comparison.as_ref(),
        },
        &language,
    )
    .await
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn review_rehearsal_answer_cmd(
    state: tauri::State<'_, AppState>,
    connection_id: String,
    reference: EvidenceRef,
    comparison: Option<EvidenceRef>,
    question: RehearsalQuestion,
    answer: String,
    language: String,
) -> Result<RehearsalFeedback, String> {
    let config = practice_connection(&state, connection_id).await?;
    practice::rehearsal_feedback(
        &state.db,
        db_config_to_provider_config(&config, None),
        &config.model,
        practice::RehearsalSources {
            primary: &reference,
            comparison: comparison.as_ref(),
        },
        &question,
        &answer,
        &language,
    )
    .await
    .map_err(|e| e.to_string())
}
