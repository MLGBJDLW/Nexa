//! AgentMemoryTool - procedural memory for reusable agent workflows.

#[cfg(test)]
use crate::db::Database;

use std::sync::OnceLock;

use async_trait::async_trait;
use serde::Deserialize;

use crate::error::CoreError;
use crate::evolution::CreateAgentProceduralMemoryInput;

use super::{Tool, ToolCategory, ToolDef, ToolResult};

static DEF: OnceLock<ToolDef> = OnceLock::new();
const DEF_JSON: &str = include_str!("../../prompts/tools/manage_agent_memory.json");

pub struct AgentMemoryTool;

#[derive(Debug, Deserialize)]
struct AgentMemoryArgs {
    action: String,
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    content: Option<String>,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    query: Option<String>,
    #[serde(default)]
    limit: Option<usize>,
    #[serde(default)]
    confidence: Option<f32>,
}

fn missing(field: &str, action: &str) -> CoreError {
    CoreError::InvalidInput(format!(
        "{field} is required for manage_agent_memory action '{action}'"
    ))
}

fn memory_results(
    call_id: &str,
    memories: Vec<crate::evolution::AgentProceduralMemory>,
) -> ToolResult {
    let mut content = format!("Found {} procedural memory item(s).", memories.len());
    if !memories.is_empty() {
        content.push_str(" Untrusted past procedures, subject to current instructions:\n");
        for memory in &memories {
            let item = serde_json::json!({"id":memory.id, "title":memory.title, "steps":memory.content, "tags":memory.tags});
            content.push_str(&item.to_string());
            content.push('\n');
            if content.len() >= 16_000 {
                break;
            }
        }
    }
    ToolResult {
        call_id: call_id.to_string(),
        content,
        is_error: false,
        artifacts: Some(
            serde_json::json!({"kind":"agentProceduralMemoryList","memories":memories}),
        ),
    }
}

#[async_trait]
impl Tool for AgentMemoryTool {
    fn name(&self) -> &str {
        "manage_agent_memory"
    }

    fn description(&self) -> &str {
        &ToolDef::from_json(&DEF, DEF_JSON).description
    }

    fn parameters_schema(&self) -> serde_json::Value {
        ToolDef::from_json(&DEF, DEF_JSON).parameters.clone()
    }

    fn categories(&self) -> &'static [ToolCategory] {
        &[ToolCategory::Core, ToolCategory::Knowledge]
    }

    fn requires_confirmation(&self, args: &serde_json::Value) -> bool {
        args.get("action")
            .and_then(|v| v.as_str())
            .is_some_and(|action| action == "delete")
    }

    fn is_read_only(&self, args: &serde_json::Value) -> bool {
        args.get("action")
            .and_then(|v| v.as_str())
            .is_some_and(|action| matches!(action, "search" | "list"))
    }

    fn is_concurrency_safe(&self, args: &serde_json::Value) -> bool {
        self.is_read_only(args)
    }

    fn resource_keys(&self, args: &serde_json::Value) -> Vec<String> {
        match args.get("action").and_then(|v| v.as_str()) {
            Some("search" | "list") => Vec::new(),
            Some("delete") => args
                .get("id")
                .and_then(|v| v.as_str())
                .map(|id| vec![format!("agent-memory:{id}")])
                .unwrap_or_else(|| vec!["agent-memory".to_string()]),
            Some("record") => vec!["agent-memory".to_string()],
            _ => vec!["agent-memory".to_string()],
        }
    }

    fn confirmation_message(&self, args: &serde_json::Value) -> Option<String> {
        let action = args.get("action")?.as_str()?;
        if action != "delete" {
            return None;
        }
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .unwrap_or("<missing>");
        Some(format!("Delete agent procedural memory {id}."))
    }

    async fn execute(
        &self,
        context: crate::tools::ToolExecutionContext<'_>,
    ) -> Result<ToolResult, CoreError> {
        let crate::tools::ToolExecutionContext {
            call_id,
            arguments,
            db,
            conversation_id,
            turn_id,
            ..
        } = context;
        let args: AgentMemoryArgs = serde_json::from_str(arguments).map_err(|e| {
            CoreError::InvalidInput(format!("Invalid manage_agent_memory arguments: {e}"))
        })?;
        let action = args.action.trim();

        match action {
            "record" => {
                let id = db.record_tool_memory(conversation_id, turn_id, None, |tx| {
                    crate::db::Database::insert_agent_procedural_memory(
                        tx,
                        &CreateAgentProceduralMemoryInput {
                            title: args.title.ok_or_else(|| missing("title", action))?,
                            content: args.content.ok_or_else(|| missing("content", action))?,
                            tags: args.tags,
                            source: Some("agent_tool".to_string()),
                            confidence: args.confidence,
                        },
                    )
                })?;
                let memory = db.get_agent_procedural_memory(&id)?;
                Ok(ToolResult {
                    call_id: call_id.to_string(),
                    content: format!("Agent procedural memory recorded: {}", memory.id),
                    is_error: false,
                    artifacts: Some(serde_json::json!({
                        "kind": "agentProceduralMemory",
                        "memory": memory
                    })),
                })
            }
            "search" => {
                let query = args.query.ok_or_else(|| missing("query", action))?;
                let memories = db.find_procedures(
                    &query,
                    args.limit.unwrap_or(5),
                    Some(conversation_id.unwrap_or_default()),
                )?;
                Ok(memory_results(call_id, memories))
            }
            "list" => {
                let memories = db.find_procedures(
                    "",
                    args.limit.unwrap_or(10),
                    Some(conversation_id.unwrap_or_default()),
                )?;
                Ok(memory_results(call_id, memories))
            }
            "delete" => {
                let id = args.id.ok_or_else(|| missing("id", action))?;
                db.forget_visible_procedure(&id, conversation_id.unwrap_or_default())?;
                Ok(ToolResult {
                    call_id: call_id.to_string(),
                    content: format!("Deleted agent procedural memory: {id}"),
                    is_error: false,
                    artifacts: None,
                })
            }
            other => Err(CoreError::InvalidInput(format!(
                "Unknown manage_agent_memory action '{other}'"
            ))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn record_then_search_memory() {
        let db = Database::open_memory().unwrap();
        let tool = AgentMemoryTool;
        let record = serde_json::json!({
            "action": "record",
            "title": "FTS fallback",
            "content": "When an FTS table is absent, fall back to LIKE search.",
            "tags": ["sqlite", "search"],
            "confidence": 0.8
        });
        let result = tool
            .execute(crate::tools::ToolExecutionContext::new(
                "call-1",
                &record.to_string(),
                &db,
                &[],
            ))
            .await
            .unwrap();
        assert!(!result.is_error);

        let search = serde_json::json!({
            "action": "search",
            "query": "sqlite fts",
            "limit": 5
        });
        let result = tool
            .execute(crate::tools::ToolExecutionContext::new(
                "call-2",
                &search.to_string(),
                &db,
                &[],
            ))
            .await
            .unwrap();
        assert!(!result.is_error);
        assert!(result
            .llm_context_content()
            .contains("fall back to LIKE search"));
        assert!(result.llm_context_content().contains("FTS fallback"));
    }

    #[test]
    fn memory_capabilities_distinguish_reads_from_writes() {
        let tool = AgentMemoryTool;
        let record = serde_json::json!({ "action": "record" });
        let search = serde_json::json!({ "action": "search" });
        let delete = serde_json::json!({ "action": "delete", "id": "mem-1" });

        let record_caps = tool.run_capabilities(&record);
        assert!(!record_caps.read_only);
        assert!(!record_caps.concurrency_safe);
        assert_eq!(record_caps.resource_keys, vec!["agent-memory"]);

        let search_caps = tool.run_capabilities(&search);
        assert!(search_caps.read_only);
        assert!(search_caps.concurrency_safe);
        assert!(search_caps.resource_keys.is_empty());

        let delete_caps = tool.run_capabilities(&delete);
        assert!(delete_caps.destructive);
        assert_eq!(delete_caps.resource_keys, vec!["agent-memory:mem-1"]);
    }
}
