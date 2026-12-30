use crate::{
    conversation::{
        model_selection::LaunchModelRoute, AgentTaskRun, AgentTurnLaunchRecord,
        ConversationMessage, PHONE_RETRY_PREFIX, ROOT_PREDICATE,
    },
    db::Database,
    error::CoreError,
    mixture_of_agents::{MoaPresetId, MoaRoleModels},
    quality_profile::OrchestrationProfile,
    runtime::StartTurnRequest,
};
use serde_json::{json, Value};

impl Database {
    /// Both phone hosts bind a retry to its source run. A repeated request
    /// after a lost acknowledgement can only return that replacement.
    pub fn phone_retry_key(run_id: &str) -> String {
        format!("{PHONE_RETRY_PREFIX}{run_id}")
    }

    pub fn phone_retry_receipt(
        &self,
        conversation: &str,
        source_run_id: &str,
    ) -> Result<Option<AgentTurnLaunchRecord>, CoreError> {
        self.require_remote_conversation(conversation)?;
        let latest = self.remote_latest_run(conversation)?;
        if latest.as_deref() == Some(source_run_id) {
            return Ok(None);
        }
        self.find_agent_turn_by_idempotency_key(
            conversation,
            &Self::phone_retry_key(source_run_id),
        )?
        .filter(|record| latest.as_deref() == Some(record.run_id.as_str()))
        .map(Some)
        .ok_or_else(|| CoreError::Conflict("Refresh the conversation before retrying".into()))
    }

    pub(in crate::conversation) fn require_phone_retry_source(
        conn: &rusqlite::Connection,
        conversation: &str,
        run_id: &str,
        prompt_id: &str,
    ) -> Result<(), CoreError> {
        let matches: bool = conn.query_row(
            &format!(
                "SELECT EXISTS(SELECT 1 FROM agent_task_runs r
                 WHERE r.id=?2 AND r.conversation_id=?1 AND r.user_message_id=?3
                   AND r.user_message_id NOT GLOB 'duplex:*'
                   AND NOT EXISTS(SELECT 1 FROM workflow_automation_runs WHERE task_run_id=r.id)
                   AND ?3=(SELECT id FROM messages WHERE conversation_id=?1 AND {ROOT_PREDICATE}
                           ORDER BY sort_order DESC, id DESC LIMIT 1))"
            ),
            rusqlite::params![conversation, run_id, prompt_id],
            |row| row.get(0),
        )?;
        if !matches || Self::remote_latest_run_on(conn, conversation)?.as_deref() != Some(run_id) {
            return Err(CoreError::Conflict(
                "Retry is available only for the current chat task".into(),
            ));
        }
        Ok(())
    }

    pub fn phone_retry_prompt(
        &self,
        conversation: &str,
        run: &AgentTaskRun,
    ) -> Result<ConversationMessage, CoreError> {
        Self::require_phone_retry_source(
            &self.conn(),
            conversation,
            &run.id,
            &run.user_message_id,
        )?;
        self.turn_prompt(conversation, &run.user_message_id)
    }

    /// Reconstruct the prompt, media and execution policy on the desktop.
    /// The remote caller cannot supply a rewritten prompt or choose an account.
    pub fn paired_reply_retry(
        &self,
        conversation: &str,
        run_id: &str,
        revision: &str,
        plan_only: bool,
    ) -> Result<StartTurnRequest, CoreError> {
        let run = self.get_agent_task_run(run_id)?;
        let prompt = self.phone_retry_prompt(conversation, &run)?;
        let checkpoint = self.latest_task_resume_checkpoint(run_id)?;
        let mut request = self
            .paired_run_request(
                &run,
                Self::phone_retry_key(run_id),
                checkpoint.as_ref().map(|c| &c.state),
            )?
            .ok_or_else(|| {
                CoreError::InvalidInput("The original model connection is unavailable.".into())
            })?;
        request.retry_from_message_id = Some(prompt.id);
        request.retry_expected_tail =
            Some(crate::conversation::ReplyRetryTail::for_run(&run, revision));
        if plan_only {
            request.execution_mode = crate::agent::AgentExecutionMode::Plan;
        }
        request.message = prompt.content;
        request.attachments = prompt.image_attachments.unwrap_or_default();
        request.user_artifacts = prompt.artifacts;
        if let Some(artifacts) = &request.user_artifacts {
            let images = request
                .attachments
                .iter()
                .filter(|a| a.media_type.starts_with("image/"));
            if artifacts["visionOverrideAttachmentHashes"]
                .as_array()
                .is_some_and(|hashes| {
                    !hashes.is_empty()
                        && hashes.iter().all(Value::is_string)
                        && images
                            .map(|a| a.attachment_hash.as_deref())
                            .eq(hashes.iter().map(Value::as_str))
                })
            {
                request.vision_turn_override =
                    serde_json::from_value(artifacts["visionTurnOverride"].clone())?;
            }
        }
        Ok(request)
    }

    /// Standalone and paired phones both continue only the visible run. The
    /// deterministic key also survives a lost reply or mobile process restart.
    pub fn phone_checkpoint_key(checkpoint_id: &str) -> String {
        format!("paired-checkpoint-{checkpoint_id}")
    }

    /// Only the current paused run in a phone-visible conversation can be resumed.
    /// The phone never supplies a prompt, checkpoint, execution mode or account.
    pub fn paired_task_continuation(
        &self,
        conversation: &str,
        run_id: &str,
        allow_replay: bool,
    ) -> Result<Option<StartTurnRequest>, CoreError> {
        self.require_remote_conversation(conversation)?;
        if self.remote_latest_run(conversation)?.as_deref() != Some(run_id) {
            return Ok(None);
        }
        let run = self.get_agent_task_run(run_id)?;
        let chat = self.get_conversation(conversation)?;
        if chat.archived_at.is_some() || (!allow_replay && run.status != "paused") {
            return Ok(None);
        }
        // Scheduled tasks carry a workflow-owned tool allowlist and workspace grant.
        // Only their orchestrator can restore that policy.
        if self
            .get_workflow_automation_run_for_task_run(run_id)?
            .is_some()
        {
            return Ok(None);
        }
        let Some(checkpoint) = self.latest_task_resume_checkpoint(run_id)? else {
            return Ok(None);
        };
        let launch_key = Self::phone_checkpoint_key(&checkpoint.id);
        if run.status != "paused" {
            let already_launched: bool = self.conn().query_row(
                "SELECT EXISTS(SELECT 1 FROM task_resume_checkpoints WHERE id=?1
                    AND launch_idempotency_key=?2 AND response_message_id IS NOT NULL)",
                rusqlite::params![checkpoint.id, launch_key],
                |row| row.get(0),
            )?;
            if !already_launched {
                return Ok(None);
            }
        }
        let Some(mut request) =
            self.paired_run_request(&run, launch_key, Some(&checkpoint.state))?
        else {
            return Ok(None);
        };
        request.user_artifacts =
            Some(json!({"kind":"checkpointContinuation","version":1,"checkpointId":checkpoint.id}));
        request.resume_checkpoint_id = Some(checkpoint.id);
        request.message = checkpoint.resume_prompt;
        Ok(Some(request))
    }

    pub fn paired_question_continuation(
        &self,
        response: &crate::interaction::SubmitInteractionResponse,
    ) -> Result<StartTurnRequest, CoreError> {
        let (message, run) = self.prepare_phone_answer(response)?;
        if self
            .get_workflow_automation_run_for_task_run(&run.id)?
            .is_some()
        {
            return Err(CoreError::InvalidInput(
                "Continue this scheduled task on its host.".into(),
            ));
        }
        let mut request = self
            .paired_run_request(&run, response.interaction_id.clone(), None)?
            .ok_or_else(|| {
                CoreError::InvalidInput("The original model connection is unavailable.".into())
            })?;
        request.message = message.content;
        request.user_artifacts = message.artifacts;
        Ok(request)
    }

    fn paired_run_request(
        &self,
        run: &crate::conversation::AgentTaskRun,
        launch_key: String,
        state: Option<&Value>,
    ) -> Result<Option<StartTurnRequest>, CoreError> {
        let conversation = &run.conversation_id;
        let run_id = run.id.as_str();
        let chat = self.get_conversation(conversation)?;
        let Some(provider) = run.provider.as_deref() else {
            return Ok(None);
        };
        let Some(model) = run.model.as_deref() else {
            return Ok(None);
        };

        let runtime = run
            .artifacts
            .as_ref()
            .and_then(|a| a.pointer("/runtimeSession/config"))
            .or_else(|| state?.pointer("/run/artifacts/runtimeSession/config"));
        if let Some(snapshot) = runtime {
            if snapshot["conversationId"].as_str() != Some(conversation)
                || snapshot["taskRunId"].as_str() != Some(run_id)
                || snapshot["provider"].as_str() != Some(provider)
                || snapshot["model"].as_str() != Some(model)
            {
                return Ok(None);
            }
        }
        // Read the host's launch record alongside the original prompt. A stop
        // during initialization can predate the first runtimeSession snapshot.
        let (route, user_metadata): (Option<String>, Option<String>) = self.conn().query_row(
            "SELECT r.launch_route_json, m.artifacts_json FROM agent_task_runs r
             JOIN messages m ON m.id=r.user_message_id AND m.conversation_id=r.conversation_id
             WHERE r.id=?1 AND r.conversation_id=?2 AND m.id=?3 AND m.role='user'",
            rusqlite::params![run_id, conversation, run.user_message_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        let launch: Option<LaunchModelRoute> =
            route.as_deref().map(serde_json::from_str).transpose()?;
        let runtime_connection = runtime
            .and_then(|r| r.pointer("/metadata/agentConfigId"))
            .and_then(Value::as_str);
        if launch.as_ref().is_some_and(|route| {
            route.connection_id.trim().is_empty()
                || route.selection.model != model
                || runtime_connection.is_some_and(|id| id != route.connection_id)
        }) {
            return Ok(None);
        }
        let connection = launch
            .as_ref()
            .map(|route| route.connection_id.as_str())
            .or(runtime_connection);
        let profile = if let Some(id) = connection {
            match self.get_agent_config(id) {
                Ok(profile) if profile.provider == provider => Some(profile),
                Ok(_) | Err(CoreError::NotFound(_)) => None,
                Err(error) => return Err(error),
            }
        } else {
            // A different account's default model can match a manual choice
            // on the original account. Count *all* accounts for this provider.
            let mut matching = self
                .list_agent_configs()?
                .into_iter()
                .filter(|p| p.provider == provider);
            let first = matching.next();
            first.filter(|p| {
                matching.next().is_none()
                    && p.model == model
                    && chat.agent_config_id.as_deref() == Some(p.id.as_str())
            })
        };
        let Some(profile) = profile else {
            return Ok(None);
        };
        let user: Value = user_metadata
            .as_deref()
            .map(serde_json::from_str)
            .transpose()?
            .unwrap_or(Value::Null);
        let original = |path: &str| {
            run.artifacts
                .as_ref()
                .and_then(|a| a.pointer(path))
                .or_else(|| user.pointer(path))
        };
        let mode = |key: &str, path: &str, default: &'static str| {
            runtime
                .and_then(|r| r.get(key))
                .or_else(|| original(path))
                .and_then(Value::as_str)
                .unwrap_or(default)
                .to_owned()
        };
        let mut selection = launch
            .map(|route| route.selection)
            .or_else(|| {
                chat.model_selection.filter(|selection| {
                    chat.agent_config_id.as_deref() == Some(profile.id.as_str())
                        && selection.model == model
                })
            })
            .unwrap_or_else(|| crate::conversation::TurnModelSelection::from(&profile));
        selection.model = model.into();
        if let Some(runtime) = runtime {
            selection.reasoning_enabled = runtime["reasoningEnabled"].as_bool();
            selection.reasoning_effort = runtime["reasoningEffort"].as_str().map(str::to_owned);
            selection.thinking_budget = runtime["thinkingBudget"].as_i64();
        }
        let request = json!({
            "conversationId":conversation, "agentConfigId":profile.id, "modelSelection":selection,
            "idempotencyKey":launch_key, "message":"",
            "personaId":chat.persona_id,
            "skillIds":runtime.and_then(|r|r.pointer("/skillContext/availableSkillIds")).cloned().unwrap_or_else(||json!([])),
            "executionMode":mode("executionMode", "/executionMode/mode", "normal"),
            "powerMode":mode("powerMode", "/powerMode/mode", "standard"),
            "collaborationMode":mode("collaborationMode", "/collaborationMode/mode", "direct"),
            "moaPreset":mode("moaPreset", "/collaborationMode/preset", "fastReview"),
            "orchestrationProfile":mode("orchestrationProfile", "/orchestrationProfile/profile", "balanced"),
            "customOrchestration":runtime.and_then(|r|r.get("customOrchestration"))
        });
        let mut request: StartTurnRequest = serde_json::from_value(request)?;
        // The desktop launch path strips caller-provided markers and writes
        // these fields from the typed selection on the original user row.
        // Never recover an advisor from a phone payload, an interaction
        // answer, a trace, a newer conversation default or a partial roster.
        if request.collaboration_mode.is_moa() {
            if let Some(stored) = user.get("moaRoles") {
                let marker = &user["collaborationMode"];
                if marker["kind"] != "agentCollaborationMode"
                    || marker["version"] != 1
                    || marker["mode"] != request.collaboration_mode.as_str()
                    || marker["preset"] != request.moa_preset.as_str()
                {
                    return Ok(None);
                }
                let Ok(roles) = serde_json::from_value::<MoaRoleModels>(stored.clone()) else {
                    return Ok(None);
                };
                if roles.validate().is_err() {
                    return Ok(None);
                }
                // Preflight reads no advisor credentials. Normal launch
                // rechecks the bindings and applies the current host policy.
                {
                    let conn = self.conn();
                    let mut same = conn.prepare_cached(
                        "SELECT EXISTS(SELECT 1 FROM agent_configs WHERE id=?1
                         AND provider=?2 AND provider_endpoint_id IS ?3)",
                    )?;
                    for (_, _, pick) in roles.assignments() {
                        if !same.query_row(
                            rusqlite::params![
                                pick.connection_id,
                                pick.provider,
                                pick.provider_endpoint_id
                            ],
                            |row| row.get::<_, bool>(0),
                        )? {
                            return Ok(None);
                        }
                    }
                }
                request.moa_roles = Some(roles);
            } else if request.moa_preset == MoaPresetId::Custom {
                return Ok(None);
            }
        }
        // Preserve the user's explicit assignments on a paired continuation.
        // The desktop rechecks both the provider identity and the live binding.
        if let Some(value) = user.get("workerRoutes") {
            let Ok(routes) = serde_json::from_value::<crate::runtime::WorkerRoutes>(value.clone())
            else {
                return Ok(None);
            };
            if !routes.valid() {
                return Ok(None);
            }
            request.worker_routes = Some(routes);
        }
        // A retry before runtime initialization has only the launch record.
        // An explicit runtime value (including null) always takes precedence.
        if request.orchestration_profile == OrchestrationProfile::Custom
            && runtime
                .and_then(|config| config.get("customOrchestration"))
                .is_none()
        {
            if let Some(stored) = user.get("customOrchestration") {
                let marker = &user["orchestrationProfile"];
                if marker["kind"] != "orchestrationProfile"
                    || marker["version"] != 1
                    || marker["profile"] != "custom"
                {
                    return Ok(None);
                }
                let Ok(options) = serde_json::from_value(stored.clone()) else {
                    return Ok(None);
                };
                request.custom_orchestration = Some(options);
            }
        }
        Ok(Some(request))
    }
}
