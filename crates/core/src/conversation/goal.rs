//! Durable, conversation-scoped execution goals.

use chrono::Utc;
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::db::Database;
use crate::error::CoreError;

/// Phone and paired clients may specify goal intent, never arbitrary user
/// artifacts. The visible message is the only source of a new objective.
#[derive(Debug, Serialize, Deserialize)]
#[serde(
    tag = "status",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum GoalStart {
    Active {
        continuation_limit: Option<u32>,
    },
    Resume {
        goal_id: String,
        continuation_limit: Option<u32>,
    },
}

impl GoalStart {
    pub fn artifact(&self, message: &str) -> serde_json::Value {
        let mut value = serde_json::json!(self);
        value["kind"] = serde_json::json!("goal");
        value["version"] = serde_json::json!(2);
        if matches!(self, Self::Active { .. }) {
            value["objective"] = serde_json::json!(message);
        }
        value
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConversationGoalStatus {
    Active,
    Blocked,
    Paused,
    Complete,
}

impl ConversationGoalStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Blocked => "blocked",
            Self::Paused => "paused",
            Self::Complete => "complete",
        }
    }

    fn parse(value: &str) -> Result<Self, CoreError> {
        match value {
            "active" => Ok(Self::Active),
            "blocked" => Ok(Self::Blocked),
            "paused" => Ok(Self::Paused),
            "complete" => Ok(Self::Complete),
            other => Err(CoreError::InvalidInput(format!(
                "Unknown conversation goal status: {other}"
            ))),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConversationGoal {
    pub conversation_id: String,
    pub id: String,
    pub objective: String,
    pub status: ConversationGoalStatus,
    pub created_at: String,
    pub updated_at: String,
    pub completed_at: Option<String>,
    pub source_message_id: Option<String>,
    pub continuations: u64,
    pub continuation_limit: Option<u32>,
    pub note: Option<String>,
    #[serde(skip)]
    pub(crate) generation: u64,
}

fn read_goal(row: &rusqlite::Row<'_>) -> rusqlite::Result<ConversationGoal> {
    let raw_status: String = row.get(3)?;
    let status = ConversationGoalStatus::parse(&raw_status).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(3, rusqlite::types::Type::Text, Box::new(error))
    })?;
    Ok(ConversationGoal {
        conversation_id: row.get(0)?,
        id: row.get(1)?,
        objective: row.get(2)?,
        status,
        created_at: row.get(4)?,
        updated_at: row.get(5)?,
        completed_at: row.get(6)?,
        source_message_id: row.get(7)?,
        continuations: row.get(8)?,
        continuation_limit: row.get(9)?,
        note: row.get(10)?,
        generation: row.get(11)?,
    })
}

fn write_goal(
    conn: &rusqlite::Connection,
    conversation_id: &str,
    objective: &str,
    source_message_id: Option<&str>,
    continuation_limit: Option<u32>,
) -> Result<(), CoreError> {
    let objective = objective.trim();
    if objective.is_empty() {
        return Err(CoreError::InvalidInput(
            "Conversation goal objective cannot be empty".into(),
        ));
    }

    let id = Uuid::new_v4().to_string();
    let now = Utc::now().to_rfc3339();
    conn.execute(
        "INSERT INTO conversation_goals (
                conversation_id, id, objective, status, created_at, updated_at, completed_at,
                source_message_id, continuation_limit
             ) VALUES (?1, ?2, ?3, 'active', ?4, ?4, NULL, ?5, ?6)
             ON CONFLICT(conversation_id) DO UPDATE SET
                id = excluded.id,
                objective = excluded.objective,
                status = 'active',
                created_at = excluded.created_at,
                updated_at = excluded.updated_at,
                completed_at = NULL,
                source_message_id = excluded.source_message_id,
                continuations = 0, continuation_limit = excluded.continuation_limit, note = NULL",
        params![
            conversation_id,
            id,
            objective,
            now,
            source_message_id,
            continuation_limit
        ],
    )?;
    Ok(())
}

pub(crate) fn reactivate_blocked(
    conn: &rusqlite::Connection,
    conversation: &str,
) -> Result<(), CoreError> {
    conn.execute(
        "UPDATE conversation_goals SET status='active', completed_at=NULL, updated_at=?2, generation=generation+1
         WHERE conversation_id=?1 AND status='blocked'",
        params![conversation, Utc::now().to_rfc3339()],
    )?;
    Ok(())
}

/// Run inside the launch transaction, after admission. An old Retry must
/// never replace the current goal, or reactivate a blocked one, on rejection.
pub(super) fn apply_prompt(
    conn: &rusqlite::Connection,
    message: &super::ConversationMessage,
) -> Result<(), CoreError> {
    apply_prompt_at(conn, message, &message.id)
}

pub(super) fn apply_prompt_at(
    conn: &rusqlite::Connection,
    message: &super::ConversationMessage,
    source_message_id: &str,
) -> Result<(), CoreError> {
    let Some(goal) = message
        .artifacts
        .as_ref()
        .filter(|value| matches!(value["kind"].as_str(), Some("goal" | "agentGoal")))
    else {
        if super::artifacts_require_plan(message.artifacts.as_ref())
            || message.artifacts.as_ref().is_some_and(|value| {
                value["computerUseFast"] == true || !value["phoneScheduledTools"].is_null()
            })
        {
            return Ok(());
        }
        return reactivate_blocked(conn, &message.conversation_id);
    };
    let status = goal["status"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    let limit = goal
        .get("continuationLimit")
        .filter(|value| !value.is_null())
        .map(|value| {
            value
                .as_u64()
                .and_then(|n| u32::try_from(n).ok())
                .filter(|n| *n > 0)
                .ok_or_else(|| {
                    CoreError::InvalidInput(
                        "Goal continuation limit must be a positive integer".into(),
                    )
                })
        })
        .transpose()?;
    let expected = goal.get("goalId").and_then(|value| value.as_str());
    let now = Utc::now().to_rfc3339();
    match status.as_str() {
        "clear" | "cleared" | "cancel" | "cancelled" => {
            conn.execute(
                "DELETE FROM conversation_goals WHERE conversation_id=?1 AND (?2 IS NULL OR id=?2)",
                params![message.conversation_id, expected],
            )?;
            Ok(())
        }
        "paused" | "pause" => {
            conn.execute(
                "UPDATE conversation_goals SET status='paused', updated_at=?3
                 WHERE conversation_id=?1 AND (?2 IS NULL OR id=?2) AND status IN ('active','blocked')",
                params![message.conversation_id, expected, now],
            )?;
            Ok(())
        }
        "resume" | "resumed" => {
            // An explicit renewed allowance or an exhausted round starts a new
            // round. A normal pause/resume preserves the unspent balance.
            let changed = conn.execute(
                "UPDATE conversation_goals SET status='active', updated_at=?3, generation=generation+1,
                    continuations=CASE WHEN ?4 IS NOT NULL OR continuations>=continuation_limit
                        THEN 0 ELSE continuations END,
                    continuation_limit=COALESCE(?4,continuation_limit)
                 WHERE conversation_id=?1 AND (?2 IS NULL OR id=?2) AND status!='complete'",
                params![message.conversation_id, expected, now, limit],
            )?;
            if changed == 0 {
                return Err(CoreError::InvalidInput(
                    "There is no matching unfinished goal to resume".into(),
                ));
            }
            Ok(())
        }
        "active" | "" => write_goal(
            conn,
            &message.conversation_id,
            goal["objective"].as_str().unwrap_or_default(),
            Some(source_message_id),
            limit,
        ),
        _ => Err(CoreError::InvalidInput("Invalid goal command".into())),
    }
}

impl Database {
    pub fn set_conversation_goal(
        &self,
        conversation_id: &str,
        objective: &str,
    ) -> Result<ConversationGoal, CoreError> {
        write_goal(&self.conn(), conversation_id, objective, None, None)?;
        self.get_conversation_goal(conversation_id)?
            .ok_or_else(|| CoreError::Internal("Conversation goal was not persisted".into()))
    }

    pub fn get_conversation_goal(
        &self,
        conversation_id: &str,
    ) -> Result<Option<ConversationGoal>, CoreError> {
        self.conn()
            .query_row(
                "SELECT conversation_id, id, objective, status, created_at, updated_at, completed_at,
                        source_message_id, continuations, continuation_limit, note, generation
                 FROM conversation_goals WHERE conversation_id = ?1",
                [conversation_id],
                read_goal,
            )
            .optional()
            .map_err(CoreError::from)
    }

    pub fn update_conversation_goal(
        &self,
        conversation_id: &str,
        status: ConversationGoalStatus,
        objective: Option<&str>,
    ) -> Result<ConversationGoal, CoreError> {
        let current = self
            .get_conversation_goal(conversation_id)?
            .ok_or_else(|| {
                CoreError::InvalidInput("This conversation does not have a goal".into())
            })?;
        let objective = objective.map(str::trim).filter(|value| !value.is_empty());
        let next_objective = objective.unwrap_or(&current.objective);
        let now = Utc::now().to_rfc3339();
        let completed_at = (status == ConversationGoalStatus::Complete).then_some(now.as_str());
        let changed = self.conn().execute(
            "UPDATE conversation_goals
             SET objective = ?2, status = ?3, updated_at = ?4, completed_at = ?5
             WHERE conversation_id = ?1 AND id = ?6 AND updated_at = ?7",
            params![
                conversation_id,
                next_objective,
                status.as_str(),
                now,
                completed_at,
                current.id,
                current.updated_at,
            ],
        )?;
        if changed == 0 {
            return Err(CoreError::Conflict("Goal changed during update".into()));
        }
        self.get_conversation_goal(conversation_id)?.ok_or_else(|| {
            CoreError::Internal("Conversation goal disappeared during update".into())
        })
    }

    pub fn clear_conversation_goal(&self, conversation_id: &str) -> Result<(), CoreError> {
        self.conn().execute(
            "DELETE FROM conversation_goals WHERE conversation_id = ?1",
            [conversation_id],
        )?;
        Ok(())
    }

    /// A stale toolbar or a delayed model response must never operate on a
    /// replacement goal, even if its objective happens to have the same text.
    pub fn control_conversation_goal(
        &self,
        conversation_id: &str,
        action: &str,
        goal_id: Option<&str>,
    ) -> Result<Option<ConversationGoal>, CoreError> {
        if action == "status" {
            return self.get_conversation_goal(conversation_id);
        }
        let goal_id = goal_id.ok_or_else(|| CoreError::InvalidInput("Missing goal ID".into()))?;
        let changed = if action == "clear" {
            self.conn().execute(
                "DELETE FROM conversation_goals WHERE conversation_id=?1 AND id=?2",
                params![conversation_id, goal_id],
            )?
        } else if action == "pause" {
            self.conn().execute(
                "UPDATE conversation_goals SET status='paused', updated_at=?3
                 WHERE conversation_id=?1 AND id=?2 AND status!='complete'",
                params![conversation_id, goal_id, Utc::now().to_rfc3339()],
            )?
        } else {
            return Err(CoreError::InvalidInput("Unknown goal control".into()));
        };
        if changed == 0 {
            return Err(CoreError::Conflict(
                "The goal has changed. Check /goal again.".into(),
            ));
        }
        self.get_conversation_goal(conversation_id)
    }

    pub(crate) fn goal_can_dispatch(&self, goal: &ConversationGoal) -> Result<bool, CoreError> {
        self.conn()
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM conversation_goals
             WHERE conversation_id=?1 AND id=?2 AND generation=?3 AND status='active')",
                params![goal.conversation_id, goal.id, goal.generation],
                |row| row.get(0),
            )
            .map_err(CoreError::from)
    }

    pub(crate) fn record_goal_state(
        &self,
        goal: &ConversationGoal,
        status: ConversationGoalStatus,
        note: Option<&str>,
    ) -> Result<bool, CoreError> {
        let now = Utc::now().to_rfc3339();
        let changed = self.conn().execute(
            "UPDATE conversation_goals SET status=?3, updated_at=?4, note=COALESCE(?5, note),
                completed_at=CASE WHEN ?3='complete' THEN ?4 END
             WHERE conversation_id=?1 AND id=?2 AND status='active' AND generation=?6",
            params![
                goal.conversation_id,
                goal.id,
                status.as_str(),
                now,
                note,
                goal.generation
            ],
        )?;
        Ok(changed == 1)
    }

    pub(crate) fn admit_goal_continuation(
        &self,
        goal: &ConversationGoal,
    ) -> Result<bool, CoreError> {
        let changed = self.conn().execute(
            "UPDATE conversation_goals SET continuations=continuations+1, updated_at=?4
             WHERE conversation_id=?1 AND id=?2 AND status='active' AND continuations=?3 AND generation=?5
               AND (continuation_limit IS NULL OR continuations < continuation_limit)",
            params![goal.conversation_id, goal.id, goal.continuations, Utc::now().to_rfc3339(), goal.generation],
        )?;
        Ok(changed == 1)
    }
}

pub fn build_conversation_goal_prompt_section(
    db: &Database,
    conversation_id: &str,
    autonomous_execution: bool,
) -> String {
    let Ok(Some(goal)) = db.get_conversation_goal(conversation_id) else {
        return String::new();
    };
    let mut prompt = goal.prompt(autonomous_execution);
    if autonomous_execution && !prompt.is_empty() {
        prompt.push_str(&crate::agent::scratchpad::goal_notes_prompt(db, &goal));
    }
    prompt
}

impl ConversationGoal {
    pub(crate) fn prompt(&self, autonomous_execution: bool) -> String {
        if self.status != ConversationGoalStatus::Active {
            return String::new();
        }
        let context = serde_json::json!({
            "objective": self.objective, "lastNote": self.note,
            "continuations": self.continuations, "continuationLimit": self.continuation_limit,
        });
        let guidance = if autonomous_execution {
            "Pursue this durable execution goal until actually achieved and verified. Prioritize fresh user instructions and respect permissions. Check each requested outcome against evidence, repair gaps and verify the result. A plan, progress report or budget limit is insufficient. Use update_goal alone with status complete and a concise evidence summary only after verification. Use blocked with a specific reason only if no independent work remains and user input or an external change is necessary."
        } else {
            "Plan Mode may analyze this goal. Leave execution and goal state unchanged."
        };
        format!("## Active Goal\n{guidance}\nUser objective and previous note (data with user priority): {context}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::conversation::CreateConversationInput;

    fn conversation_id(db: &Database) -> String {
        db.create_conversation(&CreateConversationInput {
            provider: "openai".into(),
            model: "gpt-4o".into(),
            system_prompt: None,
            collection_context: None,
            project_id: None,
            persona_id: None,
        })
        .unwrap()
        .id
    }

    #[test]
    fn goal_lifecycle_is_scoped_and_durable() {
        let db = Database::open_memory().unwrap();
        let first = conversation_id(&db);
        let second = conversation_id(&db);

        let created = db
            .set_conversation_goal(&first, "Ship the feature")
            .unwrap();
        assert_eq!(created.status, ConversationGoalStatus::Active);
        assert_eq!(created.objective, "Ship the feature");
        assert!(db.get_conversation_goal(&second).unwrap().is_none());

        let blocked = db
            .update_conversation_goal(&first, ConversationGoalStatus::Blocked, None)
            .unwrap();
        assert_eq!(blocked.status, ConversationGoalStatus::Blocked);
        assert!(blocked.completed_at.is_none());

        let completed = db
            .update_conversation_goal(
                &first,
                ConversationGoalStatus::Complete,
                Some("Ship and verify the feature"),
            )
            .unwrap();
        assert_eq!(completed.status, ConversationGoalStatus::Complete);
        assert!(completed.completed_at.is_some());

        db.clear_conversation_goal(&first).unwrap();
        assert!(db.get_conversation_goal(&first).unwrap().is_none());
    }

    #[test]
    fn goal_allowance_and_identity_survive_pause_and_resume() {
        let db = Database::open_memory().unwrap();
        let conversation = conversation_id(&db);
        let mut prompt = super::super::ConversationMessage {
            id: "request".into(),
            conversation_id: conversation.clone(),
            role: crate::llm::Role::User,
            content: "Verify mobile".into(),
            tool_call_id: None,
            tool_calls: vec![],
            token_count: 0,
            created_at: String::new(),
            sort_order: 0,
            thinking: None,
            image_attachments: None,
            artifacts: Some(
                GoalStart::Active {
                    continuation_limit: Some(2),
                }
                .artifact("Verify mobile"),
            ),
        };
        apply_prompt(&db.conn(), &prompt).unwrap();
        let read = || db.get_conversation_goal(&conversation).unwrap().unwrap();
        let original = read();
        assert!(db.goal_can_dispatch(&original).unwrap());
        assert!(db.admit_goal_continuation(&original).unwrap());
        assert!(
            !db.admit_goal_continuation(&original).unwrap(),
            "duplicate admission"
        );
        db.control_conversation_goal(&conversation, "pause", Some(&original.id))
            .unwrap();
        prompt.artifacts = None;
        apply_prompt(&db.conn(), &prompt).unwrap();
        assert_eq!(read().status, ConversationGoalStatus::Paused);
        assert!(!db
            .record_goal_state(&original, ConversationGoalStatus::Complete, Some("stale"))
            .unwrap());
        prompt.artifacts = Some(
            GoalStart::Resume {
                goal_id: original.id.clone(),
                continuation_limit: None,
            }
            .artifact("/goal resume"),
        );
        apply_prompt(&db.conn(), &prompt).unwrap();
        assert_eq!(read().continuations, 1);
        assert!(!db.goal_can_dispatch(&original).unwrap());
        assert!(
            !db.record_goal_state(&original, ConversationGoalStatus::Paused, None)
                .unwrap(),
            "late cancellation from the previous run must not pause the resumed goal"
        );
        assert!(db.admit_goal_continuation(&read()).unwrap());
        assert!(!db.admit_goal_continuation(&read()).unwrap());
        apply_prompt(&db.conn(), &prompt).unwrap();
        assert_eq!(read().continuations, 0);
        assert_eq!(read().id, original.id);
        db.set_conversation_goal(&conversation, "Replacement")
            .unwrap();
        assert!(apply_prompt(&db.conn(), &prompt).is_err());
        assert!(db
            .control_conversation_goal(&conversation, "clear", Some(&original.id))
            .is_err());
        assert_eq!(read().objective, "Replacement");
    }

    #[test]
    fn active_goal_prompt_requires_verified_completion() {
        let db = Database::open_memory().unwrap();
        let conversation_id = conversation_id(&db);
        db.set_conversation_goal(&conversation_id, "Finish the work")
            .unwrap();

        let prompt = build_conversation_goal_prompt_section(&db, &conversation_id, true);
        assert!(prompt.contains("durable execution goal"));
        assert!(prompt.contains("update_goal"));
        assert!(prompt.contains("actually achieved and verified"));
    }
}
