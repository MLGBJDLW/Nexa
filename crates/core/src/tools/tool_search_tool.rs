//! ToolSearchTool - searchable enabled tool catalog.

#[cfg(test)]
use crate::db::Database;

use std::sync::OnceLock;

use async_trait::async_trait;
use serde::Deserialize;
use serde_json::json;

use crate::error::CoreError;

use super::{
    default_tool_registry, Tool, ToolCategory, ToolDef, ToolExecutionContext, ToolRegistry,
    ToolResult,
};

static DEF: OnceLock<ToolDef> = OnceLock::new();
const DEF_JSON: &str = include_str!("../../prompts/tools/tool_search.json");

#[derive(Deserialize)]
struct ToolSearchArgs {
    query: String,
    #[serde(default)]
    limit: Option<usize>,
}

#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct ToolSearchMatch {
    name: String,
    score: usize,
    description: String,
}

pub struct ToolSearchTool;

#[async_trait]
impl Tool for ToolSearchTool {
    fn name(&self) -> &str {
        "tool_search"
    }

    fn description(&self) -> &str {
        &ToolDef::from_json(&DEF, DEF_JSON).description
    }

    fn parameters_schema(&self) -> serde_json::Value {
        ToolDef::from_json(&DEF, DEF_JSON).parameters.clone()
    }

    fn categories(&self) -> &'static [ToolCategory] {
        &[ToolCategory::Core]
    }

    async fn execute(&self, ctx: ToolExecutionContext<'_>) -> Result<ToolResult, CoreError> {
        if let Some(registry) = ctx.tool_registry {
            self.execute_against_registry(ctx.call_id, ctx.arguments, registry)
        } else {
            let registry = default_tool_registry();
            self.execute_against_registry(ctx.call_id, ctx.arguments, &registry)
        }
    }
}

impl ToolSearchTool {
    fn execute_against_registry(
        &self,
        call_id: &str,
        arguments: &str,
        registry: &ToolRegistry,
    ) -> Result<ToolResult, CoreError> {
        let args: ToolSearchArgs = serde_json::from_str(arguments)
            .map_err(|e| CoreError::InvalidInput(format!("Invalid tool_search arguments: {e}")))?;
        let query = args.query.trim();
        if query.is_empty() {
            return Ok(ToolResult {
                call_id: call_id.to_string(),
                content: "tool_search query must not be empty.".to_string(),
                is_error: true,
                artifacts: None,
            });
        }

        let limit = args.limit.unwrap_or(8).clamp(1, 20);
        let query_terms = tokenize(query)
            .into_iter()
            .map(|term| {
                if super::unified_control::is_backend(&term) && registry.contains(&term) {
                    super::unified_control::TOOL_NAME.to_string()
                } else {
                    super::canonical_tool_name(&term).to_owned()
                }
            })
            .collect::<Vec<_>>();
        let mut matches = registry
            .definitions()
            .into_iter()
            .filter_map(|tool| {
                let score = score_tool(&tool, &query_terms);
                (score > 0).then(|| ToolSearchMatch {
                    name: tool.name,
                    score,
                    description: truncate_description(&tool.description),
                })
            })
            .collect::<Vec<_>>();

        matches.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.name.cmp(&b.name)));
        matches.truncate(limit);

        let mut content = format!(
            "Found {} enabled tool match(es) for {:?}. Matching hidden tools are activated for the next model step when dynamic visibility is enabled.",
            matches.len(),
            query
        );
        for item in &matches {
            content.push_str(&format!("\n- {}: {}", item.name, item.description));
        }
        if matches.is_empty() {
            content.push_str("\nNo enabled tool matched. Disabled MCP connectors are not discoverable until they are connected.");
        }

        Ok(ToolResult {
            call_id: call_id.to_string(),
            content,
            is_error: false,
            artifacts: Some(json!({
                "kind": "toolSearchResults",
                "query": query,
                "matches": matches,
            })),
        })
    }
}

fn tokenize(query: &str) -> Vec<String> {
    query
        .to_lowercase()
        .split(|ch: char| !ch.is_alphanumeric() && ch != '_')
        .filter(|term| !term.is_empty())
        .map(str::to_string)
        .collect()
}

fn score_tool(tool: &crate::llm::ToolDefinition, terms: &[String]) -> usize {
    let mut score = 0usize;
    let lower_name = tool.name.to_lowercase();
    let description = tool.description.to_lowercase();
    // Recognize exact actions from the enabled adapters without paying to
    // repeat their enums in the description. Count a term at most once.
    let actions = if tool.name == super::unified_control::TOOL_NAME {
        tool.parameters
            .pointer("/properties/action/enum")
            .and_then(serde_json::Value::as_array)
    } else {
        None
    };
    for term in terms {
        if lower_name == *term {
            score += 20;
        } else if lower_name.contains(term) {
            score += 12;
        } else if description.contains(term)
            || actions.is_some_and(|values| values.iter().any(|value| value == term.as_str()))
        {
            score += 4;
        }
    }
    score
}

fn truncate_description(description: &str) -> String {
    const LIMIT: usize = 180;
    let mut text = description.lines().next().unwrap_or("").trim().to_string();
    if text.chars().count() > LIMIT {
        text = text.chars().take(LIMIT).collect::<String>();
        text.push_str("...");
    }
    text
}

#[cfg(test)]
mod tests {
    use async_trait::async_trait;

    use super::*;

    struct RuntimeMcpTool;

    #[async_trait]
    impl Tool for RuntimeMcpTool {
        fn name(&self) -> &str {
            "mcp__runtime__browser_snapshot"
        }

        fn description(&self) -> &str {
            "Captures browser snapshot data from a connected runtime MCP connector."
        }

        fn parameters_schema(&self) -> serde_json::Value {
            serde_json::json!({
                "type": "object",
                "properties": {
                    "selector": { "type": "string" }
                }
            })
        }

        fn categories(&self) -> &'static [ToolCategory] {
            &[ToolCategory::Mcp]
        }

        async fn execute(
            &self,
            context: crate::tools::ToolExecutionContext<'_>,
        ) -> Result<ToolResult, CoreError> {
            let crate::tools::ToolExecutionContext {
                call_id,
                arguments: _arguments,
                db: _db,
                source_scope: _source_scope,
                ..
            } = context;
            Ok(ToolResult {
                call_id: call_id.to_string(),
                content: "ok".to_string(),
                is_error: false,
                artifacts: None,
            })
        }
    }

    #[tokio::test]
    async fn discovery_returns_one_scoped_control_entry_for_legacy_or_capability_queries() {
        let mut registry = ToolRegistry::new();
        registry.register(Box::new(
            crate::tools::computer_use_tool::ComputerObserveTool,
        ));
        registry.register(Box::new(
            crate::tools::computer_use_tool::ComputerControlTool,
        ));
        let db = Database::open_memory().unwrap();
        for query in ["computer_observe", "computer_control", "native window"] {
            let args = json!({"query":query}).to_string();
            let result = ToolSearchTool
                .execute(ToolExecutionContext {
                    tool_registry: Some(&registry),
                    ..ToolExecutionContext::new("search", &args, &db, &[])
                })
                .await
                .unwrap();
            let matches = result.artifacts.unwrap()["matches"]
                .as_array()
                .unwrap()
                .clone();
            assert_eq!(matches.len(), 1);
            assert_eq!(matches[0]["name"], "computer_use");
        }
        let readonly = registry.filtered(&["computer_observe".into()]);
        let result = ToolSearchTool
            .execute_against_registry("search", r#"{"query":"computer_control"}"#, &readonly)
            .unwrap();
        assert!(
            result.artifacts.unwrap()["matches"]
                .as_array()
                .unwrap()
                .is_empty(),
            "a removed legacy backend must not be rediscovered through the facade"
        );
        let fast = registry.with_computer_use_mode(crate::app_settings::ComputerUseMode::Fast);
        let readonly = fast.filtered(&["computer_observe".into()]);
        for (scope, operation, available) in [
            (&fast, "set_value", true),
            (&readonly, "set_value", false),
            (&readonly, "wait_for_change", true),
            (&fast, "list_sessions", false),
        ] {
            let args = json!({"query":operation}).to_string();
            let result = ToolSearchTool
                .execute_against_registry("search", &args, scope)
                .unwrap();
            let matches = result.artifacts.unwrap()["matches"]
                .as_array()
                .unwrap()
                .clone();
            assert_eq!(matches.len(), usize::from(available), "{operation}");
            if available {
                assert_eq!(matches[0]["score"], 4);
                assert!(result.content.contains("list_windows"));
                assert!(!result.content.contains("list_devices"));
            }
        }
    }

    #[tokio::test]
    async fn tool_search_finds_file_search_tools() {
        let db = Database::open_memory().unwrap();
        let args = serde_json::json!({ "query": "grep local files" });
        let result = ToolSearchTool
            .execute(crate::tools::ToolExecutionContext::new(
                "tool-search",
                &args.to_string(),
                &db,
                &[],
            ))
            .await
            .unwrap();

        assert!(!result.is_error, "unexpected error: {}", result.content);
        assert!(result.content.contains("search_files"));
    }

    #[tokio::test]
    async fn tool_search_uses_runtime_registry_for_mcp_tools() {
        let db = Database::open_memory().unwrap();
        let mut registry = ToolRegistry::new();
        registry.register(Box::new(RuntimeMcpTool));
        let args = serde_json::json!({ "query": "browser snapshot" });
        let result = ToolSearchTool
            .execute(ToolExecutionContext {
                workspace: None,
                file_change_owner: None,
                call_id: "tool-search",
                arguments: &args.to_string(),
                db: &db,
                source_scope: &[],
                activity_runtime: None,
                conversation_id: None,
                turn_id: None,
                execution_id: None,
                tool_registry: Some(&registry),
                cancel_token: None,
                event_tx: None,
            })
            .await
            .unwrap();

        assert!(!result.is_error, "unexpected error: {}", result.content);
        assert!(result.content.contains("mcp__runtime__browser_snapshot"));
    }
}
