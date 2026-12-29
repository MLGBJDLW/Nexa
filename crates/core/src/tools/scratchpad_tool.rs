//! UpdateScratchpadTool — mutates the per-conversation agent scratchpad.
//!
//! History handoffs archive these notes for on-demand retrieval. Summary mode
//! can include the notes directly in the next turn's prompt.

use std::sync::OnceLock;

use async_trait::async_trait;
use chrono::Utc;
use serde::Deserialize;

use crate::agent::scratchpad::{TaskNotes, MAX_SCRATCHPAD_CHARS};
use crate::db::Database;
use crate::error::CoreError;

use super::{Tool, ToolCategory, ToolDef, ToolResult};

static DEF: OnceLock<ToolDef> = OnceLock::new();
const DEF_JSON: &str = include_str!("../../prompts/tools/update_scratchpad.json");

pub struct UpdateScratchpadTool;

#[derive(Deserialize)]
struct UpdateScratchpadArgs {
    action: String,
    #[serde(default)]
    path: Option<String>,
    #[serde(default)]
    offset: u32,
    #[serde(default)]
    content: Option<String>,
}

fn error_result(call_id: &str, message: impl Into<String>) -> ToolResult {
    ToolResult {
        call_id: call_id.to_string(),
        content: message.into(),
        is_error: true,
        artifacts: None,
    }
}

#[async_trait]
impl Tool for UpdateScratchpadTool {
    fn name(&self) -> &str {
        "update_scratchpad"
    }

    fn description(&self) -> &str {
        if TaskNotes::available() {
            &ToolDef::from_json(&DEF, DEF_JSON).description
        } else {
            "Save a concise conversation handoff of verified facts, decisions or evidence IDs. The newest 4000 characters are retained. Skip secrets, reasoning and checklists."
        }
    }

    fn parameters_schema(&self) -> serde_json::Value {
        let mut schema = ToolDef::from_json(&DEF, DEF_JSON).parameters.clone();
        if !TaskNotes::available() {
            let fields = schema["properties"]
                .as_object_mut()
                .expect("scratchpad properties");
            fields.remove("path");
            fields.remove("offset");
            fields["action"]["enum"] = serde_json::json!(["append", "replace", "clear"]);
            fields["action"]["description"] = serde_json::json!(
                "Append a timestamped entry, replace the conversation scratchpad or clear it."
            );
        }
        schema
    }

    fn categories(&self) -> &'static [ToolCategory] {
        &[ToolCategory::Knowledge]
    }

    fn is_read_only(&self, args: &serde_json::Value) -> bool {
        matches!(args["action"].as_str(), Some("list" | "read"))
    }

    fn is_concurrency_safe(&self, _args: &serde_json::Value) -> bool {
        false
    }

    fn resource_keys(&self, _args: &serde_json::Value) -> Vec<String> {
        vec!["conversation:scratchpad".to_string()]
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
            turn_id,
            cancel_token,
            tool_registry,
            ..
        } = context;
        let Some(conversation_id) = conversation_id else {
            return Ok(error_result(
                call_id,
                "update_scratchpad can only be used inside a conversation.",
            ));
        };

        let args: UpdateScratchpadArgs = serde_json::from_str(arguments).map_err(|e| {
            CoreError::InvalidInput(format!("Invalid update_scratchpad arguments: {e}"))
        })?;

        let action = args.action.to_lowercase();
        if args.path.is_some() || matches!(action.as_str(), "list" | "read") {
            if tool_registry.is_some_and(|r| r.is_worker_workspace() || r.is_read_only_worker()) {
                return Ok(error_result(
                    call_id,
                    "Task notes belong to the parent conversation.",
                ));
            }
            let owner = TaskNotes::admitted(conversation_id, turn_id)?;
            let database = db.clone();
            let cancellation = cancel_token.cloned();
            let result = tokio::task::spawn_blocking(move || {
                owner.bind_control(&database)?.execute(
                    &database,
                    &action,
                    args.path.as_deref(),
                    args.content.as_deref(),
                    args.offset,
                    cancellation.as_ref(),
                )
            })
            .await
            .map_err(|_| CoreError::Internal("Task note operation interrupted".into()))?;
            return match result {
                Ok(receipt) => Ok(ToolResult {
                    call_id: call_id.to_owned(),
                    content: receipt.to_string(),
                    is_error: false,
                    artifacts: None,
                }),
                Err(CoreError::InvalidInput(reason)) => Ok(error_result(call_id, reason)),
                Err(CoreError::Internal(_)) => Ok(error_result(call_id,
                    "Secure task notes are unavailable on this host. The conversation scratchpad remains separate.")),
                Err(error) => Err(error),
            };
        }
        if conversation_id.starts_with("fast-control-") {
            return Ok(error_result(
                call_id,
                "Control tasks support only named, protected pages. Specify a path.",
            ));
        }
        match action.as_str() {
            "append" => {
                let content = args.content.unwrap_or_default();
                if content.trim().is_empty() {
                    return Ok(error_result(
                        call_id,
                        "'content' must be non-empty for action 'append'.",
                    ));
                }
                let existing = db
                    .get_agent_scratchpad(conversation_id)?
                    .map(|s| s.content)
                    .unwrap_or_default();
                let stamp = Utc::now().format("%Y-%m-%d %H:%M UTC");
                let new_body = if existing.trim().is_empty() {
                    format!("{stamp}\n{}", content.trim_end())
                } else {
                    format!(
                        "{}\n\n---\n{stamp}\n{}",
                        existing.trim_end(),
                        content.trim_end()
                    )
                };
                db.upsert_agent_scratchpad(conversation_id, &new_body)?;
                echo_state(db, call_id, conversation_id, "append")
            }
            "replace" => {
                let content = args.content.unwrap_or_default();
                if content.trim().is_empty() {
                    return Ok(error_result(
                        call_id,
                        "'content' must be non-empty for action 'replace'. Use 'clear' to empty the scratchpad.",
                    ));
                }
                db.upsert_agent_scratchpad(conversation_id, &content)?;
                echo_state(db, call_id, conversation_id, "replace")
            }
            "clear" => {
                db.clear_agent_scratchpad(conversation_id)?;
                Ok(ToolResult {
                    call_id: call_id.to_string(),
                    content: format!("Scratchpad cleared. 0 / {MAX_SCRATCHPAD_CHARS} chars used."),
                    is_error: false,
                    artifacts: None,
                })
            }
            other => Ok(error_result(
                call_id,
                format!("Unknown action '{other}'. Use list, read, append, replace or clear."),
            )),
        }
    }
}

/// Read back the scratchpad and build a human-readable confirmation.
fn echo_state(
    db: &Database,
    call_id: &str,
    conversation_id: &str,
    action: &str,
) -> Result<ToolResult, CoreError> {
    let stored = db
        .get_agent_scratchpad(conversation_id)?
        .map(|s| s.content)
        .unwrap_or_default();
    let used = stored.chars().count();
    let byte_len = stored.len();
    let text = format!(
        "Scratchpad updated ({action}). {used} chars / {MAX_SCRATCHPAD_CHARS} cap (bytes: {byte_len})."
    );
    Ok(ToolResult {
        call_id: call_id.to_string(),
        content: text,
        is_error: false,
        artifacts: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn append_writes_and_cap_reports() {
        let db = Database::open_memory().unwrap();
        let tool = UpdateScratchpadTool;
        let args = serde_json::json!({ "action": "append", "content": "first note" });
        let res = tool
            .execute(
                crate::tools::ToolExecutionContext::new("c", &args.to_string(), &db, &[])
                    .with_conversation_id(Some("conv-1")),
            )
            .await
            .unwrap();
        assert!(!res.is_error);
        let stored = db.get_agent_scratchpad("conv-1").unwrap().unwrap();
        assert!(stored.content.contains("first note"));
    }

    #[tokio::test]
    async fn replace_overwrites_prior_content() {
        let db = Database::open_memory().unwrap();
        let tool = UpdateScratchpadTool;
        db.upsert_agent_scratchpad("conv-1", "old").unwrap();
        let args = serde_json::json!({ "action": "replace", "content": "brand new" });
        tool.execute(
            crate::tools::ToolExecutionContext::new("c", &args.to_string(), &db, &[])
                .with_conversation_id(Some("conv-1")),
        )
        .await
        .unwrap();
        let stored = db.get_agent_scratchpad("conv-1").unwrap().unwrap();
        assert_eq!(stored.content, "brand new");
    }

    #[tokio::test]
    async fn clear_removes_row() {
        let db = Database::open_memory().unwrap();
        let tool = UpdateScratchpadTool;
        db.upsert_agent_scratchpad("conv-1", "x").unwrap();
        let args = serde_json::json!({ "action": "clear" });
        tool.execute(
            crate::tools::ToolExecutionContext::new("c", &args.to_string(), &db, &[])
                .with_conversation_id(Some("conv-1")),
        )
        .await
        .unwrap();
        assert!(db.get_agent_scratchpad("conv-1").unwrap().is_none());
    }

    #[tokio::test]
    async fn errors_without_conversation_id() {
        let db = Database::open_memory().unwrap();
        let tool = UpdateScratchpadTool;
        let args = serde_json::json!({ "action": "append", "content": "hi" });
        let res = tool
            .execute(
                crate::tools::ToolExecutionContext::new("c", &args.to_string(), &db, &[])
                    .with_conversation_id(None),
            )
            .await
            .unwrap();
        assert!(res.is_error);
    }

    #[tokio::test]
    async fn unknown_action_is_error() {
        let db = Database::open_memory().unwrap();
        let tool = UpdateScratchpadTool;
        let args = serde_json::json!({ "action": "zap" });
        let res = tool
            .execute(
                crate::tools::ToolExecutionContext::new("c", &args.to_string(), &db, &[])
                    .with_conversation_id(Some("conv-1")),
            )
            .await
            .unwrap();
        assert!(res.is_error);
    }

    #[test]
    fn scratchpad_capabilities_are_conversation_write_scoped() {
        let tool = UpdateScratchpadTool;
        let args = serde_json::json!({ "action": "append", "content": "note" });

        let caps = tool.run_capabilities(&args);

        assert!(!caps.read_only);
        assert!(!caps.concurrency_safe);
        assert_eq!(caps.resource_keys, vec!["conversation:scratchpad"]);
        let fields = &tool.parameters_schema()["properties"];
        assert_eq!(fields.get("path").is_some(), TaskNotes::available());
        assert_eq!(
            fields["action"]["enum"]
                .as_array()
                .unwrap()
                .contains(&serde_json::json!("read")),
            TaskNotes::available()
        );
    }
}
