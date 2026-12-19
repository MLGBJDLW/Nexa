use crate::{db::Database, error::CoreError, runtime::StartTurnRequest};
use serde_json::{json, Value};

impl Database {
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
        let profile = if let Some(id) = runtime
            .and_then(|r| r.pointer("/metadata/agentConfigId"))
            .and_then(Value::as_str)
        {
            match self.get_agent_config(id) {
                Ok(profile) if profile.provider == provider => Some(profile),
                Ok(_) | Err(CoreError::NotFound(_)) => None,
                Err(error) => return Err(error),
            }
        } else {
            // Legacy snapshots have no connection identity. Ambiguous accounts must not be guessed.
            let mut matching = self
                .list_agent_configs()?
                .into_iter()
                .filter(|p| p.provider == provider && p.model == model);
            let first = matching.next();
            first.filter(|_| matching.next().is_none())
        };
        let Some(profile) = profile else {
            return Ok(None);
        };
        let user_metadata: Option<String> = self.conn().query_row(
            "SELECT artifacts_json FROM messages WHERE id=?1 AND conversation_id=?2 AND role='user'",
            rusqlite::params![run.user_message_id, conversation], |row| row.get(0))?;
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
        let mut selection = chat
            .model_selection
            .filter(|selection| {
                chat.agent_config_id.as_deref() == Some(profile.id.as_str())
                    && selection.model == model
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
        Ok(Some(serde_json::from_value(request)?))
    }
}
