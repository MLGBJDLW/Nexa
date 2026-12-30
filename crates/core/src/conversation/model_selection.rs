//! Conversation and turn model choices never edit shared connection credentials.
use super::AgentConfig;
use crate::error::CoreError;
use serde::{Deserialize, Serialize};

/// Older clients could save both the selected level and the suggested
/// numeric budget. Resolve that conflict only on routes that explicitly
/// declare these controls exclusive. The same number on its own is a valid
/// user-selected budget.
pub(super) fn selected_thinking_budget(
    provider: &str,
    base_url: Option<&str>,
    model: &str,
    effort: Option<&str>,
    budget: Option<i64>,
) -> Option<i64> {
    let (Some(level), Some(_)) = (effort, budget) else {
        return budget;
    };
    let exclusive = crate::provider_catalog::find_endpoint_model_preset(provider, base_url, model)
        .and_then(|preset| preset.capabilities.as_ref())
        .and_then(|caps| caps.reasoning.as_ref())
        .is_some_and(|reasoning| {
            reasoning.effort_budget_exclusive
                && reasoning.effort_levels.iter().any(|option| option == level)
        });
    if exclusive {
        None
    } else {
        budget
    }
}

pub(crate) fn read_selection(
    row: &rusqlite::Row<'_>,
    column: usize,
) -> rusqlite::Result<Option<TurnModelSelection>> {
    row.get::<_, Option<String>>(column)?
        .map(|json| {
            serde_json::from_str(&json).map_err(|error| {
                rusqlite::Error::FromSqlConversionFailure(
                    column,
                    rusqlite::types::Type::Text,
                    Box::new(error),
                )
            })
        })
        .transpose()
}

impl From<&AgentConfig> for TurnModelSelection {
    fn from(config: &AgentConfig) -> Self {
        Self {
            model: config.model.clone(),
            reasoning_enabled: config.reasoning_enabled,
            service_tier: config.service_tier,
            reasoning_effort: config.reasoning_effort.clone(),
            thinking_budget: selected_thinking_budget(
                &config.provider,
                config.base_url.as_deref(),
                &config.model,
                config.reasoning_effort.as_deref(),
                config.thinking_budget,
            ),
        }
    }
}

impl From<&crate::connection_sync::SharedModelConnection> for TurnModelSelection {
    fn from(connection: &crate::connection_sync::SharedModelConnection) -> Self {
        Self {
            model: connection.model.clone(),
            reasoning_enabled: connection.reasoning_enabled,
            service_tier: connection.service_tier,
            reasoning_effort: connection.reasoning_effort.clone(),
            thinking_budget: selected_thinking_budget(
                &connection.provider,
                connection.base_url.as_deref(),
                &connection.model,
                connection.reasoning_effort.as_deref(),
                connection.thinking_budget,
            ),
        }
    }
}

/// A launch can use a model for this run or also save it for the next turn.
#[derive(Clone, Copy)]
pub enum TurnModelRoute<'a> {
    RunOnly {
        provider: Option<&'a str>,
        model: Option<&'a str>,
    },
    Conversation {
        provider: &'a str,
        connection_id: &'a str,
        selection: &'a TurnModelSelection,
    },
}

/// Durable host routing identity only. No URL, key, prompt or phone-supplied
/// metadata is involved. Runtime artifacts may arrive later or be replaced.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct LaunchModelRoute {
    pub(super) connection_id: String,
    pub(super) selection: TurnModelSelection,
}

impl TurnModelRoute<'_> {
    pub(super) fn launch_route_json(&self) -> Result<Option<String>, CoreError> {
        let Self::Conversation {
            connection_id,
            selection,
            ..
        } = self
        else {
            return Ok(None);
        };
        Ok(Some(serde_json::to_string(&LaunchModelRoute {
            connection_id: (*connection_id).to_owned(),
            selection: (*selection).clone(),
        })?))
    }

    pub(super) fn provider_model(&self) -> (Option<&str>, Option<&str>) {
        match self {
            Self::RunOnly { provider, model } => (*provider, *model),
            Self::Conversation {
                provider,
                selection,
                ..
            } => (Some(provider), Some(&selection.model)),
        }
    }

    pub(super) fn update_conversation(
        &self,
        conn: &rusqlite::Connection,
        id: &str,
    ) -> Result<(), CoreError> {
        let affected = match self {
            Self::RunOnly { .. } => conn.execute("UPDATE conversations SET updated_at=datetime('now') WHERE id=?1", [id])?,
            Self::Conversation { provider, connection_id, selection } => conn.execute(
                "UPDATE conversations SET provider=?2, model=?3, agent_config_id=?4, model_selection_json=?5, updated_at=datetime('now') WHERE id=?1",
                rusqlite::params![id, provider, selection.model, connection_id, serde_json::to_string(selection)?])?,
        };
        if affected == 0 {
            return Err(CoreError::NotFound(format!("Conversation {id}")));
        }
        Ok(())
    }
}

impl crate::db::Database {
    pub fn create_routed_conversation(
        &self,
        provider: &str,
        connection_id: &str,
        selection: &TurnModelSelection,
    ) -> Result<super::Conversation, CoreError> {
        self.create_remote_routed_conversation(provider, connection_id, selection, None)
    }

    pub fn create_remote_routed_conversation(
        &self,
        provider: &str,
        connection_id: &str,
        selection: &TurnModelSelection,
        pending_duplex_owner: Option<&str>,
    ) -> Result<super::Conversation, CoreError> {
        self.create_conversation_with_selection(
            &super::CreateConversationInput {
                provider: provider.into(),
                model: selection.model.clone(),
                system_prompt: None,
                collection_context: None,
                project_id: None,
                persona_id: None,
            },
            Some(connection_id),
            Some(selection),
            pending_duplex_owner,
        )
    }

    pub fn select_conversation_model(
        &self,
        id: &str,
        config_id: &str,
        selection: &TurnModelSelection,
    ) -> Result<super::Conversation, CoreError> {
        let config = self.get_agent_config(config_id)?;
        let selected = selection.apply(&config)?;
        self.persist_conversation_model(id, &selected)?;
        self.get_conversation(id)
    }

    /// The resolved route is captured before a run; no secret is stored here.
    pub fn persist_conversation_model(
        &self,
        id: &str,
        config: &AgentConfig,
    ) -> Result<(), CoreError> {
        TurnModelRoute::Conversation {
            provider: &config.provider,
            connection_id: &config.id,
            selection: &TurnModelSelection::from(config),
        }
        .update_conversation(&self.conn(), id)
    }

    pub fn resolve_conversation_agent_config(
        &self,
        conversation: &super::Conversation,
        requested_id: Option<&str>,
    ) -> Result<AgentConfig, CoreError> {
        let id = requested_id
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .or(conversation.agent_config_id.as_deref());
        let configs = self.list_agent_configs()?;
        let config = if let Some(id) = id {
            configs.iter().find(|config| config.id == id).ok_or_else(|| CoreError::InvalidInput(
                "This conversation's model connection was removed. Select an available connection before continuing.".into()))?
        } else {
            // Legacy chats have no connection identity. Match their provider;
            // never silently switch providers because another window did.
            configs
                .iter()
                .find(|config| {
                    config.provider == conversation.provider
                        && config.model == conversation.model
                        && config.is_default
                })
                .or_else(|| {
                    configs.iter().find(|config| {
                        config.provider == conversation.provider
                            && config.model == conversation.model
                    })
                })
                .or_else(|| {
                    configs.iter().find(|config| {
                        config.provider == conversation.provider && config.is_default
                    })
                })
                .or_else(|| {
                    configs
                        .iter()
                        .find(|config| config.provider == conversation.provider)
                })
                .ok_or_else(|| {
                    CoreError::InvalidInput(
                        "Select a model connection for this conversation.".into(),
                    )
                })?
        };
        if conversation
            .agent_config_id
            .as_deref()
            .is_some_and(|saved| saved == config.id)
        {
            if config.provider != conversation.provider {
                return Err(CoreError::InvalidInput(
                    "The connection provider changed. Select a connection again before continuing."
                        .into(),
                ));
            }
            if let Some(selection) = &conversation.model_selection {
                return selection.apply(config);
            }
        }
        if requested_id.is_none()
            || conversation.agent_config_id.as_deref() == Some(config.id.as_str())
        {
            let mut selection = TurnModelSelection::from(config);
            selection.model = conversation.model.clone();
            return selection.apply(config);
        }
        Ok(config.clone())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TurnModelSelection {
    pub model: String,
    pub reasoning_enabled: Option<bool>,
    pub reasoning_effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service_tier: Option<crate::model_catalog::ServiceTier>,
    pub thinking_budget: Option<i64>,
}

impl TurnModelSelection {
    pub fn apply(&self, saved: &AgentConfig) -> Result<AgentConfig, CoreError> {
        self.validate_for_provider(&saved.provider, saved.base_url.as_deref())?;
        let mut selected = saved.clone();
        selected.model = self.model.trim().into();
        selected.model_id = Some(selected.model.clone());
        selected.model_selection_resolution = None;
        selected.service_tier = self.service_tier_for(&saved.provider, saved.base_url.as_deref());
        selected.reasoning_effort =
            self.selected_effort(&saved.provider, saved.base_url.as_deref());
        selected.reasoning_enabled = Some(selected.reasoning_effort.as_deref() != Some("none"));
        selected.thinking_budget = selected_thinking_budget(
            &saved.provider,
            saved.base_url.as_deref(),
            &selected.model,
            selected.reasoning_effort.as_deref(),
            self.thinking_budget.filter(|budget| *budget > 0),
        );
        Ok(selected)
    }

    pub fn apply_to_shared(
        &self,
        saved: &mut crate::connection_sync::SharedModelConnection,
    ) -> Result<(), CoreError> {
        self.validate_for_provider(&saved.provider, saved.base_url.as_deref())?;
        saved.model = self.model.trim().into();
        saved.service_tier = self.service_tier_for(&saved.provider, saved.base_url.as_deref());
        saved.reasoning_effort = self.selected_effort(&saved.provider, saved.base_url.as_deref());
        saved.reasoning_enabled = Some(saved.reasoning_effort.as_deref() != Some("none"));
        saved.thinking_budget = selected_thinking_budget(
            &saved.provider,
            saved.base_url.as_deref(),
            &saved.model,
            saved.reasoning_effort.as_deref(),
            self.thinking_budget.filter(|budget| *budget > 0),
        );
        Ok(())
    }

    fn selected_effort(&self, provider: &str, base_url: Option<&str>) -> Option<String> {
        if crate::external_agent::preset(provider).is_some() {
            // The ACP session validates its own option IDs before prompting.
            return self.reasoning_effort.clone();
        }
        let route = crate::provider_registry::provider_type_for_parts(provider, base_url);
        self.reasoning_effort.clone().filter(|effort| {
            effort != "none"
                || route.accepts_explicit_off(&self.model)
                || route.is_vercel_gateway(base_url)
        })
    }

    fn service_tier_for(
        &self,
        provider: &str,
        base_url: Option<&str>,
    ) -> Option<crate::model_catalog::ServiceTier> {
        // Codex validates its live, account-scoped catalog at launch. Dropping stale API
        // speeds lets saved and scheduled conversations continue after an endpoint change.
        self.service_tier.filter(|tier| {
            provider == "openai_codex"
                || crate::provider_catalog::model_service_tiers(provider, base_url, &self.model)
                    .contains(tier)
        })
    }

    fn validate_for_provider(
        &self,
        provider: &str,
        base_url: Option<&str>,
    ) -> Result<(), CoreError> {
        let model = self.model.trim();
        if model.is_empty() || model.len() > 512 || model.chars().any(char::is_control) {
            return Err(CoreError::InvalidInput("Choose a valid model ID".into()));
        }
        if self.reasoning_effort.as_deref().is_some_and(|effort| {
            let route = crate::provider_registry::provider_type_for_parts(provider, base_url);
            if crate::external_agent::preset(provider).is_some()
                || route.accepts_native_efforts()
                || route.is_vercel_gateway(base_url)
            {
                // ACP option IDs are opaque. The connected session validates
                // membership after selecting the actual model, before prompting.
                effort.is_empty() || effort.len() > 512 || effort.chars().any(char::is_control)
            } else if effort == "persistent" {
                !(model == "gpt-6.3-astra"
                    && self.reasoning_enabled != Some(false)
                    && self.thinking_budget.is_none()
                    && route == crate::llm::ProviderType::OpenAi
                    && crate::llm::provider_boundary::is_openai_public_endpoint(route, base_url))
            } else {
                !matches!(
                    effort,
                    "none" | "minimal" | "low" | "medium" | "high" | "xhigh" | "max" | "ultra"
                )
            }
        }) || self
            .thinking_budget
            .is_some_and(|budget| !(0..=i64::from(u32::MAX)).contains(&budget))
        {
            return Err(CoreError::InvalidInput(
                "Invalid model reasoning options".into(),
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qwen4_token_plan_legacy_budget_is_removed_only_with_an_exclusive_level() {
        let db = crate::db::Database::open_memory().unwrap();
        let endpoint = "https://token-plan.cn-beijing.maas.aliyuncs.com/compatible-mode/v1";
        let mut input: super::super::SaveAgentConfigInput =
            serde_json::from_value(serde_json::json!({
                "id":"token-fixture", "name":"Token Plan", "provider":"qwen", "baseUrl":endpoint,
                "model":"qwen4-max", "apiKey":"sk-sp-not-a-credential", "isDefault":true,
                "reasoningEnabled":true, "reasoningEffort":"high", "thinkingBudget":131072
            }))
            .unwrap();
        let saved = db.save_agent_config(&input).unwrap();
        assert_eq!(saved.reasoning_effort.as_deref(), Some("high"));
        assert_eq!(saved.thinking_budget, None);
        let stored: Option<i64> = db
            .conn()
            .query_row(
                "SELECT thinking_budget FROM agent_configs WHERE id=?1",
                [&saved.id],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(stored, None);
        db.conn()
            .execute(
                "UPDATE agent_configs SET thinking_budget=131072 WHERE id=?1",
                [&saved.id],
            )
            .unwrap();
        for loaded in [
            db.get_agent_config(&saved.id).unwrap(),
            db.get_default_agent_config().unwrap().unwrap(),
            db.list_agent_configs().unwrap().remove(0),
        ] {
            assert_eq!(loaded.reasoning_effort.as_deref(), Some("high"));
            assert_eq!(loaded.thinking_budget, None);
        }
        let mut selection = TurnModelSelection::from(&saved);
        selection.thinking_budget = Some(131_072);
        assert_eq!(selection.apply(&saved).unwrap().thinking_budget, None);
        selection.reasoning_effort = None;
        assert_eq!(
            selection.apply(&saved).unwrap().thinking_budget,
            Some(131_072)
        );
        input.reasoning_effort = None;
        for tokens in [131_072, 8_192] {
            input.thinking_budget = Some(tokens);
            assert_eq!(
                db.save_agent_config(&input).unwrap().thinking_budget,
                Some(tokens)
            );
        }
        assert_eq!(
            selected_thinking_budget(
                "qwen",
                Some("https://custom.invalid/v1"),
                "qwen4-max",
                Some("high"),
                Some(131_072)
            ),
            Some(131_072)
        );
    }

    #[test]
    fn conversation_choice_survives_connection_edits_and_default_changes() {
        let db = crate::db::Database::open_memory().unwrap();
        let save = |id: &str, model: &str, default: bool| -> AgentConfig {
            let input = serde_json::from_value(serde_json::json!({
                "id":id,"name":id,"provider":"open_ai","apiKey":"test-key","model":model,"isDefault":default
            })).unwrap();
            db.save_agent_config(&input).unwrap()
        };
        let config = save("connection-a", "model-a", true);
        let conversation = db
            .create_conversation(&super::super::CreateConversationInput {
                provider: config.provider.clone(),
                model: config.model.clone(),
                system_prompt: None,
                collection_context: None,
                project_id: None,
                persona_id: None,
            })
            .unwrap();
        let selection = TurnModelSelection {
            service_tier: Some(crate::model_catalog::ServiceTier::Ultrafast),
            model: "gpt-6.2-sol".into(),
            reasoning_enabled: Some(true),
            reasoning_effort: Some("high".into()),
            thinking_budget: None,
        };
        let mut changed_endpoint = config.clone();
        changed_endpoint.base_url = Some("https://private.example/v1".into());
        assert!(selection
            .apply(&changed_endpoint)
            .unwrap()
            .service_tier
            .is_none());
        db.select_conversation_model(&conversation.id, &config.id, &selection)
            .unwrap();
        save("connection-a", "another-window-model", false);
        save("connection-b", "default-model", true);
        let reloaded = db.get_conversation(&conversation.id).unwrap();
        assert_eq!(reloaded.model_selection, Some(selection));
        for requested in [None, Some("connection-a")] {
            let resolved = db
                .resolve_conversation_agent_config(&reloaded, requested)
                .unwrap();
            assert_eq!(resolved.model, "gpt-6.2-sol");
            assert_eq!(resolved.reasoning_effort.as_deref(), Some("high"));
            assert_eq!(
                resolved.service_tier,
                Some(crate::model_catalog::ServiceTier::Ultrafast)
            );
            assert_eq!(resolved.api_key, "test-key");
        }
        assert_eq!(
            db.get_agent_config("connection-a").unwrap().model,
            "another-window-model"
        );
        let explicitly_switched = db
            .resolve_conversation_agent_config(&reloaded, Some("connection-b"))
            .unwrap();
        assert_eq!(explicitly_switched.id, "connection-b");
        assert_eq!(explicitly_switched.model, "default-model");
        let message = super::super::ConversationMessage {
            id: "branch-seed".into(),
            conversation_id: conversation.id.clone(),
            role: crate::llm::Role::User,
            content: "Continue this saved task.".into(),
            tool_call_id: None,
            tool_calls: vec![],
            artifacts: None,
            token_count: 5,
            created_at: String::new(),
            sort_order: 0,
            thinking: None,
            image_attachments: None,
        };
        db.add_message(&message).unwrap();
        let checkpoint = db
            .create_checkpoint_with_messages(
                &conversation.id,
                "manual",
                5,
                std::slice::from_ref(&message),
            )
            .unwrap();
        let branch = db.branch_checkpoint(&checkpoint).unwrap();
        assert_eq!(
            branch.conversation.agent_config_id,
            reloaded.agent_config_id
        );
        assert_eq!(
            branch.conversation.model_selection,
            reloaded.model_selection
        );
        let branch_config = db
            .resolve_conversation_agent_config(&branch.conversation, None)
            .unwrap();
        assert_eq!(branch_config.id, "connection-a");
        assert_eq!(branch_config.model, "gpt-6.2-sol");
        assert_eq!(branch_config.reasoning_effort.as_deref(), Some("high"));
        db.delete_agent_config("connection-a").unwrap();
        assert!(db
            .resolve_conversation_agent_config(&reloaded, None)
            .is_err());
        assert!(db
            .resolve_conversation_agent_config(&branch.conversation, None)
            .is_err());
    }
    #[test]
    fn selection_keeps_endpoint_credentials_limits_and_saved_config_owned_by_host() {
        let saved: AgentConfig = serde_json::from_value(serde_json::json!({
            "id":"private", "name":"Private API", "provider":"open_ai",
            "apiKey":"host-only", "baseUrl":"https://private.example/v1",
            "providerEndpointId":"text:private", "model":"original", "modelId":"original",
            "isDefault":true,"maxTokens":999,"maxIterations":7,"createdAt":"", "updatedAt":""
        }))
        .unwrap();
        let selection = TurnModelSelection {
            service_tier: None,
            model: "another-model".into(),
            reasoning_enabled: Some(true),
            reasoning_effort: Some("high".into()),
            thinking_budget: None,
        };
        let selected = selection.apply(&saved).unwrap();
        assert_eq!(saved.model, "original");
        assert_eq!(selected.model_id.as_deref(), Some("another-model"));
        assert_eq!(selected.provider_endpoint_id, saved.provider_endpoint_id);
        assert_eq!(selected.base_url, saved.base_url);
        assert_eq!(selected.api_key, saved.api_key);
        assert_eq!(selected.max_tokens, saved.max_tokens);
        assert_eq!(selected.max_iterations, saved.max_iterations);
        assert!(serde_json::from_value::<TurnModelSelection>(
            serde_json::json!({"model":"model", "baseUrl":"https://other.example"})
        )
        .is_err());
        let mut persistent = TurnModelSelection {
            model: "gpt-6.3-astra".into(),
            reasoning_effort: Some("persistent".into()),
            ..selection.clone()
        };
        assert!(persistent.validate_for_provider("open_ai", None).is_ok());
        assert!(persistent
            .validate_for_provider("openai_codex", None)
            .is_ok());
        assert!(persistent
            .validate_for_provider("open_ai", Some("https://example.org/v1"))
            .is_err());
        persistent.model = "gpt-6.2-astra".into();
        assert!(persistent.validate_for_provider("open_ai", None).is_err());

        let mut native_selection = selection.clone();
        native_selection.reasoning_effort = Some("balanced/native".into());
        assert!(
            native_selection.apply(&saved).is_err(),
            "API effort enum stays strict"
        );
        let mut native = saved.clone();
        native.provider = "opencode".into();
        assert_eq!(
            native_selection
                .apply(&native)
                .unwrap()
                .reasoning_effort
                .as_deref(),
            Some("balanced/native")
        );
        native_selection.reasoning_effort = Some("none".into());
        assert_eq!(
            native_selection
                .apply(&native)
                .unwrap()
                .reasoning_effort
                .as_deref(),
            Some("none")
        );
        native_selection.reasoning_effort = Some("bad\nvalue".into());
        assert!(native_selection.apply(&native).is_err());
    }
}
