//! Tools for inspecting and explicitly closing a durable conversation goal.

#[cfg(test)]
use crate::db::Database;

use std::sync::OnceLock;

use async_trait::async_trait;
use serde::Deserialize;

use crate::conversation::ConversationGoalStatus;
use crate::error::CoreError;

use super::{Tool, ToolDef, ToolResult};

static GET_DEF: OnceLock<ToolDef> = OnceLock::new();
static UPDATE_DEF: OnceLock<ToolDef> = OnceLock::new();
const GET_DEF_JSON: &str = include_str!("../../prompts/tools/get_goal.json");
const UPDATE_DEF_JSON: &str = include_str!("../../prompts/tools/update_goal.json");

pub struct GetGoalTool;
pub struct UpdateGoalTool;

// The main loop owns a completion proposal until its final evidence audit.
// Scope follows the dispatch future and cannot leak across chats or workers.
tokio::task_local! {
    pub(crate) static GOAL_OWNER: Option<(String, u64)>;
}

#[derive(Debug, Deserialize)]
struct UpdateGoalArgs {
    status: ConversationGoalStatus,
    #[serde(default)]
    objective: Option<String>,
    #[serde(default)]
    evidence: Option<String>,
}

fn missing_conversation_id() -> CoreError {
    CoreError::InvalidInput("Goal tools require an active conversation".into())
}

#[async_trait]
impl Tool for GetGoalTool {
    fn name(&self) -> &str {
        "get_goal"
    }

    fn description(&self) -> &str {
        &ToolDef::from_json(&GET_DEF, GET_DEF_JSON).description
    }

    fn parameters_schema(&self) -> serde_json::Value {
        ToolDef::from_json(&GET_DEF, GET_DEF_JSON)
            .parameters
            .clone()
    }

    async fn execute(
        &self,
        context: crate::tools::ToolExecutionContext<'_>,
    ) -> Result<ToolResult, CoreError> {
        let crate::tools::ToolExecutionContext {
            call_id,
            arguments: _arguments,
            db,
            source_scope: _source_scope,
            conversation_id,
            ..
        } = context;
        let conversation_id = conversation_id.ok_or_else(missing_conversation_id)?;
        let goal = db.get_conversation_goal(conversation_id)?;
        let artifacts = match &goal {
            Some(goal) => serde_json::to_value(goal)?,
            None => serde_json::json!({
                "kind": "goalState",
                "status": "none",
                "conversationId": conversation_id,
            }),
        };
        let content = match goal {
            Some(_) => serde_json::to_string(&artifacts)?,
            None => "This conversation has no goal.".to_string(),
        };

        Ok(ToolResult {
            call_id: call_id.to_string(),
            content,
            is_error: false,
            artifacts: Some(serde_json::json!({
                "kind": "goalState",
                "goal": artifacts,
            })),
        })
    }
}

#[async_trait]
impl Tool for UpdateGoalTool {
    fn name(&self) -> &str {
        "update_goal"
    }

    fn description(&self) -> &str {
        &ToolDef::from_json(&UPDATE_DEF, UPDATE_DEF_JSON).description
    }

    fn parameters_schema(&self) -> serde_json::Value {
        ToolDef::from_json(&UPDATE_DEF, UPDATE_DEF_JSON)
            .parameters
            .clone()
    }

    fn is_read_only(&self, _args: &serde_json::Value) -> bool {
        false
    }

    async fn execute(
        &self,
        context: crate::tools::ToolExecutionContext<'_>,
    ) -> Result<ToolResult, CoreError> {
        let crate::tools::ToolExecutionContext {
            call_id,
            arguments,
            db,
            source_scope: _source_scope,
            conversation_id,
            ..
        } = context;
        let conversation_id = conversation_id.ok_or_else(missing_conversation_id)?;
        let args: UpdateGoalArgs = serde_json::from_str(arguments).map_err(|error| {
            CoreError::InvalidInput(format!("Invalid update_goal arguments: {error}"))
        })?;
        let goal = db.get_conversation_goal(conversation_id)?.ok_or_else(|| {
            CoreError::InvalidInput("There is no goal for this conversation.".into())
        })?;
        let owner = GOAL_OWNER.try_with(Clone::clone).ok().flatten();
        if goal.status != ConversationGoalStatus::Active
            || owner
                .as_ref()
                .is_none_or(|(id, generation)| *id != goal.id || *generation != goal.generation)
            || args.status == ConversationGoalStatus::Paused
        {
            return Err(CoreError::InvalidInput(
                "Use update_goal on its own for the current active goal. Only the user may resume or pause a goal.".into(),
            ));
        }
        if args
            .objective
            .as_deref()
            .is_some_and(|text| text.trim() != goal.objective)
        {
            return Err(CoreError::InvalidInput(
                "The objective belongs to the user. Preserve it and report progress in evidence."
                    .into(),
            ));
        }
        let evidence = args
            .evidence
            .as_deref()
            .map(str::trim)
            .filter(|text| !text.is_empty());
        if args.status != ConversationGoalStatus::Active && evidence.is_none() {
            return Err(CoreError::InvalidInput(
                "Include evidence summarizing the verified results or explaining the specific blocker.".into(),
            ));
        }
        if args.status == ConversationGoalStatus::Complete {
            return Ok(ToolResult {
                call_id: call_id.to_string(),
                content: "Completion submitted for the final evidence checks. Give the user the verified result now, with required citations and any limitations.".into(),
                is_error: false,
                artifacts: Some(serde_json::json!({
                    "kind": "goalReview", "id": goal.id, "evidence": evidence,
                })),
            });
        }
        if !db.record_goal_state(&goal, args.status, evidence)? {
            return Err(CoreError::Conflict(
                "Goal changed before the update.".into(),
            ));
        }
        let goal = db
            .get_conversation_goal(conversation_id)?
            .filter(|updated| updated.id == goal.id)
            .ok_or_else(|| CoreError::Conflict("Goal changed after the update.".into()))?;
        let mut artifact = serde_json::to_value(&goal)?;
        artifact["kind"] = serde_json::json!("goal");

        Ok(ToolResult {
            call_id: call_id.to_string(),
            content: format!("Goal marked {}: {}", goal.status.as_str(), goal.objective),
            is_error: false,
            artifacts: Some(artifact),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::conversation::CreateConversationInput;

    #[tokio::test]
    async fn update_goal_requires_explicit_terminal_state() {
        let db = Database::open_memory().unwrap();
        let conversation = db
            .create_conversation(&CreateConversationInput {
                provider: "openai".into(),
                model: "gpt-4o".into(),
                system_prompt: None,
                collection_context: None,
                project_id: None,
                persona_id: None,
            })
            .unwrap();
        let goal = db
            .set_conversation_goal(&conversation.id, "Finish the work")
            .unwrap();

        let request = || {
            crate::tools::ToolExecutionContext::new(
                "call-1",
                r#"{"status":"complete","evidence":"All requested checks passed."}"#,
                &db,
                &[],
            )
            .with_conversation_id(Some(&conversation.id))
        };
        assert!(UpdateGoalTool.execute(request()).await.is_err());
        assert!(GOAL_OWNER
            .scope(
                Some((goal.id.clone(), goal.generation + 1)),
                UpdateGoalTool.execute(request())
            )
            .await
            .is_err());
        let result = GOAL_OWNER
            .scope(
                Some((goal.id.clone(), goal.generation)),
                UpdateGoalTool.execute(request()),
            )
            .await
            .unwrap();
        assert_eq!(result.artifacts.unwrap()["kind"], "goalReview");
        assert_eq!(
            db.get_conversation_goal(&conversation.id)
                .unwrap()
                .unwrap()
                .status,
            ConversationGoalStatus::Active
        );
    }
}
