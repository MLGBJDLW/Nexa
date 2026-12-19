use super::*;

pub fn resolve_desktop_summarization_provider_config(
    database: &Database,
    db_config: &DbAgentConfig,
) -> Result<Option<(ProviderConfig, String, String)>, String> {
    let Some(provider_name) = db_config
        .summarization_provider
        .as_deref()
        .map(str::trim)
        .filter(|provider| !provider.is_empty())
    else {
        return Ok(None);
    };

    let requested_type = provider_type_for_parts(provider_name, None);
    // A transport adapter alone is not an identity. Unknown keys must
    // never match a different custom or subscription connection.
    let matches_provider = |candidate: &DbAgentConfig| {
        if crate::agent_runtime::AgentRuntimeKind::from_provider(&candidate.provider).is_some()
            || provider_type_for_config(candidate) != requested_type
        {
            return false;
        }
        let same_name = candidate.provider.eq_ignore_ascii_case(provider_name);
        if requested_type == ProviderType::Custom {
            return same_name;
        }
        if requested_type == ProviderType::OpenAi {
            let requested = if matches!(
                provider_name.to_ascii_lowercase().as_str(),
                "openai" | "open_ai"
            ) {
                "openai"
            } else {
                provider_name
            };
            let key = if candidate.provider.eq_ignore_ascii_case("openai") {
                "open_ai"
            } else {
                &candidate.provider
            };
            if let Some(preset) =
                nexa_core::provider_catalog::display_preset_id(key, candidate.base_url.as_deref())
            {
                return preset.eq_ignore_ascii_case(requested);
            }
            return same_name || (requested == "openai" && key == "open_ai");
        }
        true
    };
    if matches_provider(db_config) {
        return Ok(Some((
            desktop_provider_config(db_config),
            db_config.name.clone(),
            db_config
                .summarization_model
                .clone()
                .unwrap_or_else(|| db_config.model.clone()),
        )));
    }

    let mut candidates = database
        .list_agent_configs()
        .map_err(|error| error.to_string())?
        .into_iter()
        .filter(matches_provider)
        .collect::<Vec<_>>();
    if candidates.is_empty() {
        return Err(format!(
            "Summarization provider '{provider_name}' needs its own saved provider configuration; main-agent credentials are never reused across providers"
        ));
    }
    if let Some(model) = db_config
        .summarization_model
        .as_deref()
        .map(str::trim)
        .filter(|model| !model.is_empty())
    {
        let model_matches = candidates
            .iter()
            .filter(|candidate| candidate.model == model)
            .map(|candidate| candidate.id.clone())
            .collect::<Vec<_>>();
        if model_matches.len() == 1 {
            candidates.retain(|candidate| candidate.id == model_matches[0]);
        }
    }
    if candidates.len() != 1 {
        return Err(format!(
            "Summarization provider '{provider_name}' matches multiple saved configurations; select a unique summarization model or keep summarization on the main provider"
        ));
    }
    let selected = candidates.pop().expect("one summarization candidate");
    let summary_model = db_config
        .summarization_model
        .clone()
        .unwrap_or_else(|| selected.model.clone());
    Ok(Some((
        desktop_provider_config(&selected),
        selected.name,
        summary_model,
    )))
}

pub fn desktop_memory_extraction_model(db_config: &DbAgentConfig) -> &str {
    db_config
        .summarization_model
        .as_deref()
        .unwrap_or(&db_config.model)
}

/// Retry one failed example per successful turn. Keep synchronous ONNX and
/// HTTP work off the async executor and prevent a burst of upvotes starting
/// an unbounded queue of model loads.
pub(crate) fn schedule_feedback_index(db: Arc<Database>, project_id: Option<String>) {
    static SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
    let Ok(slot) = SLOTS.try_acquire() else {
        return;
    };
    tokio::task::spawn_blocking(move || {
        let _slot = slot;
        if db.index_feedback_example(project_id.as_deref()).is_err() {
            warn!("Feedback indexing deferred until a later successful turn");
        }
    });
}

pub async fn run_desktop_agent_post_success_learning(
    request: DesktopAgentPostSuccessLearningRequest,
) {
    let DesktopAgentPostSuccessLearningRequest {
        db,
        conversation_id,
        turn_id,
        db_config,
    } = request;

    let Ok(app_cfg) = db.load_app_config() else {
        warn!("Skipping background learning because permissions could not be loaded");
        return;
    };
    if app_cfg.feedback_learning {
        if let Ok(conversation) = db.get_conversation(&conversation_id) {
            schedule_feedback_index(db.clone(), conversation.project_id);
        }
    }
    if app_cfg.auto_memory_extraction && !db.turn_skips_personal_memory(&turn_id).unwrap_or(true) {
        let extraction_route = match resolve_desktop_summarization_provider_config(&db, &db_config)
        {
            Ok(Some((config, _, model))) => Some((config, model)),
            Ok(None) => Some((
                desktop_provider_config(&db_config),
                desktop_memory_extraction_model(&db_config).to_string(),
            )),
            Err(error) => {
                warn!("Auto memory extraction skipped for {conversation_id}: {error}");
                None
            }
        };
        if let Some((extract_provider_config, extract_model)) = extraction_route {
            let extract_provider_type = extract_provider_config.provider_type;
            match create_provider(extract_provider_config) {
                Ok(extract_llm) => {
                    match nexa_core::personalization::auto_extract_and_save(
                        &db,
                        &conversation_id,
                        &turn_id,
                        &db_config.id,
                        extract_llm.as_ref(),
                        &extract_model,
                        Some(extract_provider_type),
                    )
                    .await
                    {
                        Ok(report) => info!(
                            "Automatic user memory extraction {} (saved {}, rejected {})",
                            report.status, report.saved, report.rejected
                        ),
                        Err(_) => warn!("Automatic user memory extraction failed during storage"),
                    }
                }
                Err(error) => {
                    warn!("Auto memory extraction provider failed for {conversation_id}: {error}");
                }
            }
        }
    }

    if app_cfg.auto_skill_learning {
        match nexa_core::evolution::review_recent_traces_for_evolution(&db, 5) {
            Ok(review) if review.events_created > 0 => {
                info!(
                    "Agent evolution review created {} event(s) for conversation {}",
                    review.events_created, conversation_id
                );
            }
            Err(e) => warn!("Agent evolution review failed for {conversation_id}: {e}"),
            _ => {}
        }
    }

    if app_cfg.dreaming.enabled && app_cfg.dreaming.after_successful_turn {
        if desktop_background_dream_budget_available(&db, &app_cfg) {
            match db.start_dream_run(nexa_core::dreaming::StartDreamInput {
                trigger_kind: Some("after_turn".to_string()),
                scope_json: Some(nexa_core::dreaming_scope::merge_configured_dream_scope(
                    &app_cfg.dreaming,
                    serde_json::json!({
                        "conversationId": conversation_id,
                        "surface": "desktop_agent_post_success_learning"
                    }),
                )),
                max_artifacts: Some(app_cfg.dreaming.max_artifacts_per_run),
            }) {
                Ok(run) => {
                    info!(
                        "Dreaming consolidation run {} completed after successful conversation {}",
                        run.id, conversation_id
                    );
                }
                Err(e) => warn!("Dreaming consolidation failed for {conversation_id}: {e}"),
            }
        } else {
            info!("Dreaming consolidation skipped for {conversation_id}: daily background budget reached");
        }
    }
}

pub(crate) fn desktop_background_dream_budget_available(
    db: &Database,
    app_cfg: &AppConfig,
) -> bool {
    let max_runs = app_cfg.dreaming.max_runs_per_day;
    if max_runs == 0 {
        return false;
    }
    let today = Utc::now().format("%Y-%m-%d").to_string();
    let Ok(runs) = db.list_dream_runs(200) else {
        return false;
    };
    let used = runs
        .iter()
        .filter(|run| run.trigger_kind != "manual" && run.created_at.starts_with(&today))
        .count();
    used < max_runs
}
