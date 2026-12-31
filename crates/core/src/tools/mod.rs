//! Tool system — trait, registry, and built-in tools for the agent framework.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, OnceLock};

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::activity::ActivityRuntime;
use crate::app_settings::ShellAccessMode;
use crate::approval::{ApprovalRisk, ToolApprovalMode};
use crate::db::Database;
use crate::error::CoreError;
use crate::llm::ToolDefinition;
use crate::models::Source;
use crate::plugins::CapabilityOwner;
use crate::tool_visibility_policy::{
    decide_tool_visibility, ToolVisibilityDecision, ToolVisibilityInput,
};

pub mod automation_tool;
pub mod capability;
mod editable_text;
#[cfg(test)]
mod file_text_contract_tests;
pub use capability::{
    capability_descriptor_for_tool, fallback_tool_access_profile, infer_tool_access_profile,
    ToolCapabilityDescriptor, ToolCategory, ToolResourceDescriptor, ToolUiDescriptor,
};
use capability::{
    capability_input_streaming, capability_render_kind, capability_resource_keys,
    fallback_registry_run_capabilities,
};

/// Hard transport envelope for one model-authored tool-call argument object.
/// Provider assembly and mutation-tool validation must agree on this limit.
pub(crate) const MAX_TOOL_CALL_ARGUMENT_BYTES: usize = 1024 * 1024;

// ---------------------------------------------------------------------------
// Shared tool-definition helper (parsed from JSON once via OnceLock)
// ---------------------------------------------------------------------------

/// Cached tool definition loaded from a JSON file at compile time.
pub(crate) struct ToolDef {
    pub description: String,
    pub parameters: serde_json::Value,
}

impl ToolDef {
    /// Parse a tool-definition JSON blob (`include_str!` output) exactly once.
    pub fn from_json<'a>(lock: &'a OnceLock<ToolDef>, json_str: &str) -> &'a ToolDef {
        lock.get_or_init(|| {
            let v: serde_json::Value =
                serde_json::from_str(json_str).expect("invalid tool definition JSON");
            ToolDef {
                description: v["description"]
                    .as_str()
                    .expect("tool JSON missing 'description'")
                    .to_string(),
                parameters: v["parameters"].clone(),
            }
        })
    }
}

fn with_scheduler_control_parameters(mut parameters: serde_json::Value) -> serde_json::Value {
    let Some(schema) = parameters.as_object_mut() else {
        return parameters;
    };
    if schema.get("type").and_then(|value| value.as_str()) != Some("object") {
        return parameters;
    }
    let properties = schema
        .entry("properties")
        .or_insert_with(|| serde_json::json!({}));
    let Some(properties) = properties.as_object_mut() else {
        return parameters;
    };
    properties
        .entry("wait_for_previous".to_string())
        .or_insert_with(|| {
            serde_json::json!({
                "type": "boolean",
                "description": "If true, this call waits for earlier tool calls in the same assistant turn to finish before it starts. Use this when the call depends on files, artifacts, or command output produced by a previous tool call.",
                "default": false
            })
        });
    parameters
}

pub mod activity_tool;
pub mod agent_memory_tool;
pub mod appearance_tool;
pub mod archive_output_tool;
pub mod browser_evidence_tool;
#[cfg(feature = "headless-browser")]
mod browser_navigation;
#[cfg(feature = "headless-browser")]
mod browser_session_contract;
#[cfg(feature = "headless-browser")]
pub mod browser_session_tool;
#[cfg(not(feature = "headless-browser"))]
#[path = "browser_session_contract.rs"]
pub mod browser_session_tool;
pub mod chunk_context_tool;
pub mod code_intelligence_tool;
pub mod code_review_tool;
pub mod compare_tool;
pub mod compile_tool;
#[cfg(any(all(windows, feature = "desktop-control"), test))]
mod computer_capture_lifecycle;
pub(crate) mod computer_input;
#[cfg(all(target_os = "windows", feature = "desktop-control"))]
mod computer_pointer_feedback;
pub mod computer_use_tool;
pub mod context_history_tool;
pub mod conversation_goal_tool;
pub mod create_file_tool;
pub mod date_search_tool;
#[cfg(all(windows, feature = "desktop-control"))]
pub(crate) mod desktop_annotations;
pub(crate) mod desktop_app_catalog;
pub mod desktop_automation_tool;
pub mod diff_stats;
pub mod document_info_tool;
pub mod document_utils;
pub mod download_asset_tool;
pub mod edit_file_tool;
pub mod fetch_url_tool;
pub mod file_tool;
pub(crate) mod file_tool_contract;
pub mod glob_files_tool;
pub mod harness_dry_run_tool;
pub mod health_check_tool;
pub mod image_generation_tool;
pub mod knowledge_graph_tool;
pub mod list_dir_tool;
pub mod list_documents_tool;
pub mod list_sources_tool;
pub mod manage_skill_tool;
pub mod manage_source_tool;
pub mod mcp_context_tool;
pub mod mcp_tool;
#[cfg(all(windows, feature = "desktop-control"))]
pub(crate) mod nexa_desktop;
#[cfg(feature = "ocr")]
pub mod ocr_tool;
pub mod office_artifact_tool;
pub mod open_in_nexa_tool;
pub mod path_utils;
pub mod persona_tool;
pub mod phone_control_tool;
pub mod playbook_tool;
pub mod prepare_document_tools_tool;
pub mod project_memory_tool;
pub mod project_tool;
pub mod read_files_tool;
pub mod record_verification_tool;
pub mod reindex_tool;
pub mod related_concepts_tool;
pub mod request_user_input_tool;
pub(crate) mod run_shell_contract;
pub mod run_shell_tool;
pub mod scratchpad_tool;
pub mod search_files_tool;
pub mod search_playbooks_tool;
pub mod search_tool;
pub mod session_search_tool;
mod skill_install_sources;
pub mod statistics_tool;
pub mod submit_feedback_tool;
pub mod summarize_tool;
pub mod system_one_tool;
pub(crate) mod text_match;
pub mod text_to_speech_tool;
pub mod tool_search_tool;
pub mod unified_control;
pub mod update_plan_tool;
pub mod user_memory_tool;
pub(crate) mod verified_sequence;
pub mod video_generation_tool;
pub mod web_research_context_tool;
pub mod web_search_tool;
pub mod workspace_access;
pub mod workspace_rules_tool;
pub mod write_note_tool;

// ---------------------------------------------------------------------------
// Core types
// ---------------------------------------------------------------------------

/// Result returned by a tool execution.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolResult {
    pub call_id: String,
    pub content: String,
    pub is_error: bool,
    pub artifacts: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ToolOutputAttachment {
    pub name: String,
    pub mime_type: String,
    pub data: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ToolOutput {
    pub llm_content: String,
    pub display_content: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub artifacts: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<ToolOutputAttachment>,
}

impl ToolOutput {
    pub fn text(content: impl Into<String>) -> Self {
        let content = content.into();
        Self {
            llm_content: content.clone(),
            display_content: content,
            data: None,
            artifacts: None,
            attachments: Vec::new(),
        }
    }
}

impl ToolResult {
    const OUTPUT_ARTIFACT_KEY: &'static str = "toolOutput";

    pub fn from_output(call_id: impl Into<String>, is_error: bool, output: ToolOutput) -> Self {
        let mut artifacts = serde_json::Map::new();
        artifacts.insert(
            Self::OUTPUT_ARTIFACT_KEY.to_string(),
            serde_json::to_value(&output).unwrap_or(serde_json::Value::Null),
        );
        if let Some(data) = output.data.clone() {
            artifacts.insert("data".to_string(), data);
        }
        if let Some(nested_artifacts) = output.artifacts.clone() {
            artifacts.insert("artifacts".to_string(), nested_artifacts);
        }
        Self {
            call_id: call_id.into(),
            content: output.display_content,
            is_error,
            artifacts: Some(serde_json::Value::Object(artifacts)),
        }
    }

    pub fn output_channels(&self) -> ToolOutput {
        self.artifacts
            .as_ref()
            .and_then(|artifacts| artifacts.get(Self::OUTPUT_ARTIFACT_KEY))
            .and_then(|value| ToolOutput::deserialize(value).ok())
            .unwrap_or_else(|| ToolOutput {
                llm_content: self.content.clone(),
                display_content: self.content.clone(),
                data: None,
                artifacts: self.artifacts.clone(),
                attachments: Vec::new(),
            })
    }

    pub fn llm_context_content(&self) -> String {
        // A tool result can contain both screenshots and mirrored trees.
        // Validate the envelope without materializing those payloads here.
        self.artifacts
            .as_ref()
            .and_then(|value| value.get(Self::OUTPUT_ARTIFACT_KEY))
            .filter(|value| value["displayContent"].is_string())
            .and_then(|value| value.get("llmContent"))
            .and_then(serde_json::Value::as_str)
            .unwrap_or(&self.content)
            .to_owned()
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ToolRenderKind {
    Generic,
    CommandExecution,
    FileChange,
    Search,
    Subagent,
    Image,
    Plan,
    Verification,
    Mcp,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ToolInputStreamingMode {
    None,
    UiPreview,
    ToolConsumesPartial,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ToolInterruptBehavior {
    Block,
    Cancel,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ToolRunCapabilities {
    pub input_streaming: ToolInputStreamingMode,
    pub render_kind: ToolRenderKind,
    pub read_only: bool,
    pub destructive: bool,
    pub concurrency_safe: bool,
    pub interrupt_behavior: ToolInterruptBehavior,
    pub resource_keys: Vec<String>,
}

/// Canonical policy and permission profile for a tool invocation.
///
/// This is intentionally separate from [`ToolRunCapabilities`]. Capabilities
/// describe how a call should run; the access profile describes what kind of
/// user data or system surface the call may touch, and how it should be shown
/// in permission UIs.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ToolAccessProfile {
    pub category: String,
    pub can_read: bool,
    pub can_write: bool,
    pub can_execute: bool,
    pub can_access_network: bool,
    pub needs_approval: bool,
    pub risk_level: ApprovalRisk,
    pub risk_reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ToolInvocation {
    pub call_id: String,
    pub tool_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_identity: Option<crate::mcp::McpToolIdentity>,
    pub owner: CapabilityOwner,
    pub arguments: serde_json::Value,
    pub capabilities: ToolRunCapabilities,
    pub access_profile: ToolAccessProfile,
    pub wait_for_previous: bool,
}

pub struct ToolExecutionContext<'a> {
    pub workspace: Option<&'a crate::workspace::Workspace>,
    pub file_change_owner: Option<crate::turn_file_changes::FileChangeOwner>,
    pub call_id: &'a str,
    pub arguments: &'a str,
    pub db: &'a Database,
    pub source_scope: &'a [String],
    pub conversation_id: Option<&'a str>,
    pub turn_id: Option<&'a str>,
    /// Host-owned identity of this admitted execution, distinct from provider
    /// call IDs that may be reused in another response or resumed session.
    pub execution_id: Option<&'a str>,
    pub tool_registry: Option<&'a ToolRegistry>,
    pub cancel_token: Option<&'a tokio_util::sync::CancellationToken>,
    pub activity_runtime: Option<&'a ActivityRuntime>,
    /// Parent-turn event sink for tools that own work beyond their initial
    /// invocation. Detached runtimes must clone the sender before returning.
    pub event_tx: Option<&'a tokio::sync::mpsc::Sender<crate::agent::AgentEvent>>,
}

impl<'a> ToolExecutionContext<'a> {
    pub fn computer_use_mode(&self) -> crate::app_settings::ComputerUseMode {
        self.tool_registry
            .map(ToolRegistry::computer_use_mode)
            .unwrap_or_default()
    }

    /// Build the minimal context used by isolated tools and focused tests.
    pub fn new(
        call_id: &'a str,
        arguments: &'a str,
        db: &'a Database,
        source_scope: &'a [String],
    ) -> Self {
        Self {
            call_id,
            workspace: None,
            arguments,
            db,
            source_scope,
            conversation_id: None,
            file_change_owner: None,
            turn_id: None,
            execution_id: None,
            tool_registry: None,
            cancel_token: None,
            activity_runtime: None,
            event_tx: None,
        }
    }

    pub fn with_conversation_id(mut self, conversation_id: Option<&'a str>) -> Self {
        self.conversation_id = conversation_id;
        self
    }

    pub fn with_turn_id(mut self, turn_id: Option<&'a str>) -> Self {
        self.turn_id = turn_id;
        self
    }

    pub fn with_execution_id(mut self, execution_id: &'a str) -> Self {
        self.execution_id = Some(execution_id);
        self
    }

    pub fn with_activity_runtime(mut self, activity_runtime: &'a ActivityRuntime) -> Self {
        self.activity_runtime = Some(activity_runtime);
        self
    }

    pub fn with_event_tx(
        mut self,
        event_tx: &'a tokio::sync::mpsc::Sender<crate::agent::AgentEvent>,
    ) -> Self {
        self.event_tx = Some(event_tx);
        self
    }
}

pub fn invocation_waits_for_previous(args: &serde_json::Value) -> bool {
    args.get("wait_for_previous")
        .or_else(|| args.get("waitForPrevious"))
        .and_then(|value| value.as_bool())
        .unwrap_or(false)
}

struct PreparedToolExecution<'a> {
    tool: &'a dyn Tool,
    arguments: serde_json::Value,
    wait_for_previous: bool,
}

/// Trust metadata attached to tool artifacts that may be injected into model
/// context or shown in the UI. Retrieved content is normally evidence, not
/// instruction.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TrustBoundary {
    pub origin: String,
    pub authority: String,
    pub visibility: String,
    pub mutability: String,
    pub externality: String,
    pub can_instruct: bool,
}

impl TrustBoundary {
    pub fn local_source_evidence(scope_active: bool) -> Self {
        Self {
            origin: "local_source".to_string(),
            authority: "evidence".to_string(),
            visibility: if scope_active {
                "source_scope".to_string()
            } else {
                "workspace".to_string()
            },
            mutability: "read_only".to_string(),
            externality: "local".to_string(),
            can_instruct: false,
        }
    }

    pub fn tool_error() -> Self {
        Self {
            origin: "tool".to_string(),
            authority: "observation".to_string(),
            visibility: "current_chat".to_string(),
            mutability: "read_only".to_string(),
            externality: "local".to_string(),
            can_instruct: false,
        }
    }
}

/// Structured, retryable error payload for model-facing tool failures.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ToolContractError {
    pub kind: String,
    pub code: String,
    pub message: String,
    pub expected_format: serde_json::Value,
    pub retryable: bool,
    pub trust_boundary: TrustBoundary,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub side_effect: Option<ToolSideEffect>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub observation_consumed: Option<bool>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ToolSideEffect {
    NotStarted,
    MayHaveOccurred,
}

pub(crate) fn structured_tool_error_result(
    call_id: &str,
    code: impl Into<String>,
    message: impl Into<String>,
    expected_format: serde_json::Value,
    retryable: bool,
) -> ToolResult {
    build_structured_tool_error_result(
        call_id,
        code.into(),
        message.into(),
        expected_format,
        retryable,
        None,
        None,
    )
}

pub fn structured_tool_error_result_with_side_effect(
    call_id: &str,
    code: impl Into<String>,
    message: impl Into<String>,
    expected_format: serde_json::Value,
    retryable: bool,
    side_effect: ToolSideEffect,
    observation_consumed: Option<bool>,
) -> ToolResult {
    build_structured_tool_error_result(
        call_id,
        code.into(),
        message.into(),
        expected_format,
        retryable,
        Some(side_effect),
        observation_consumed,
    )
}

fn build_structured_tool_error_result(
    call_id: &str,
    code: String,
    message: String,
    expected_format: serde_json::Value,
    retryable: bool,
    side_effect: Option<ToolSideEffect>,
    observation_consumed: Option<bool>,
) -> ToolResult {
    let error = ToolContractError {
        kind: "toolContractError".to_string(),
        code: code.clone(),
        message: message.clone(),
        expected_format,
        retryable,
        trust_boundary: TrustBoundary::tool_error(),
        side_effect,
        observation_consumed,
    };
    // The model receives tool content, not the renderer's artifact sidecar.
    // Include the actual correction contract and never invite a blind retry.
    let recovery = error
        .expected_format
        .get("recovery")
        .and_then(serde_json::Value::as_str)
        .unwrap_or(if retryable {
            "Correct the reported cause before trying a materially changed request."
        } else {
            "Do not repeat this operation. Stop or choose a different safe approach."
        });
    let mut content =
        format!("Error: {message}\n\nCode: {code}\nRetryable: {retryable}\nRecovery: {recovery}");
    if let Some(effect) = side_effect {
        content.push_str(match effect {
            ToolSideEffect::NotStarted => "\nExecution: no side effect started.",
            ToolSideEffect::MayHaveOccurred => "\nExecution: a side effect may have occurred.",
        });
    }
    if retryable
        && side_effect != Some(ToolSideEffect::MayHaveOccurred)
        && (code.starts_with("invalid_")
            || matches!(
                code.as_str(),
                "unknown_tool" | "missing_required_arguments" | "unknown_tool_arguments"
            ))
    {
        content.push_str("\nExpected input: ");
        content.push_str(&model_repair_input(&error.expected_format, &code));
    }

    ToolResult {
        call_id: call_id.to_string(),
        content,
        is_error: true,
        artifacts: serde_json::to_value(error).ok(),
    }
}

/// The sidecar retains the exact executable schema. A failed call should not
/// spend another context window advertising every variant of a large tool.
fn model_repair_input(expected: &serde_json::Value, code: &str) -> String {
    const MAX_BYTES: usize = 1200;
    let schema = expected.get("arguments").unwrap_or(expected);
    if expected.get("tool").and_then(serde_json::Value::as_str) == Some(unified_control::TOOL_NAME)
    {
        return unified_control::repair_input(schema, code);
    }
    let full = expected.to_string();
    if full.len() <= MAX_BYTES {
        return full;
    }
    let lookup = "Consult the tool definition for all fields and allowed values; tool_search can show it when enabled.";
    let Some(properties) = schema
        .get("properties")
        .and_then(serde_json::Value::as_object)
    else {
        return lookup.into();
    };
    let mut fields = Vec::new();
    let mut size = lookup.len();
    let required = schema_required_fields(schema);
    for name in required.iter().copied().chain(
        properties
            .keys()
            .map(String::as_str)
            .filter(|name| !required.contains(name)),
    ) {
        let field_type = properties
            .get(name)
            .and_then(|p| p.get("type"))
            .and_then(serde_json::Value::as_str)
            .unwrap_or("JSON");
        let field = format!(
            "{}: {field_type}{}",
            serde_json::json!(name),
            if required.contains(&name) {
                " (required)"
            } else {
                ""
            }
        );
        size += field.len() + 2;
        if size > MAX_BYTES {
            break;
        }
        fields.push(field);
    }
    format!("{}. {lookup}", fields.join(", "))
}

pub(crate) fn tool_contract_error_result(
    call_id: &str,
    code: impl Into<String>,
    message: impl Into<String>,
    expected_format: serde_json::Value,
) -> ToolResult {
    structured_tool_error_result(call_id, code, message, expected_format, true)
}

pub(crate) fn scope_is_active(source_scope: &[String]) -> bool {
    !source_scope.is_empty()
}

pub(crate) fn source_in_scope(source_id: &str, source_scope: &[String]) -> bool {
    !scope_is_active(source_scope) || source_scope.iter().any(|id| id == source_id)
}

pub(crate) fn scoped_sources(
    db: &Database,
    source_scope: &[String],
) -> Result<Vec<Source>, CoreError> {
    let mut sources = db.list_sources()?;
    if scope_is_active(source_scope) {
        let allowed: HashSet<&str> = source_scope.iter().map(String::as_str).collect();
        sources.retain(|source| allowed.contains(source.id.as_str()));
    }
    Ok(sources)
}

#[derive(Debug, Clone)]
pub(crate) struct FileAccessPolicy {
    pub sources: Vec<FileAccessRoot>,
    pub allow_unregistered_absolute_paths: bool,
}

#[derive(Debug, Clone)]
pub(crate) struct FileAccessRoot {
    pub id: String,
    pub root_path: String,
    workspace: bool,
}

impl FileAccessPolicy {
    pub(crate) fn for_workspace(workspace: &crate::workspace::Workspace) -> Self {
        Self {
            sources: workspace
                .roots
                .iter()
                .map(|root| FileAccessRoot {
                    id: root.clone(),
                    root_path: root.clone(),
                    workspace: true,
                })
                .collect(),
            allow_unregistered_absolute_paths: false,
        }
    }
}

pub(crate) fn file_access_policy_for_context(
    context: &ToolExecutionContext<'_>,
) -> Result<FileAccessPolicy, CoreError> {
    let dispatch_access = context.tool_registry.and_then(|r| r.dispatch_full_access);
    if let (Some(full), Some(workspace)) = (dispatch_access, context.workspace) {
        let mut policy = FileAccessPolicy::for_workspace(workspace);
        policy.allow_unregistered_absolute_paths = full;
        return Ok(policy);
    }
    if context
        .tool_registry
        .is_some_and(|r| r.has_strict_workspace())
    {
        if let Some(workspace) = context.workspace {
            return Ok(FileAccessPolicy::for_workspace(workspace));
        }
        let sources = scoped_sources(context.db, context.source_scope)?;
        return Ok(FileAccessPolicy {
            sources: sources
                .into_iter()
                .map(|s| FileAccessRoot {
                    id: s.id,
                    root_path: s.root_path,
                    workspace: false,
                })
                .collect(),
            allow_unregistered_absolute_paths: dispatch_access == Some(true),
        });
    }
    let mut policy = if dispatch_access == Some(false) {
        FileAccessPolicy {
            sources: scoped_sources(context.db, context.source_scope)?
                .into_iter()
                .map(|s| FileAccessRoot {
                    id: s.id,
                    root_path: s.root_path,
                    workspace: false,
                })
                .collect(),
            allow_unregistered_absolute_paths: false,
        }
    } else {
        file_access_policy(context.db, context.source_scope)?
    };
    if let Some(full) = dispatch_access {
        policy.allow_unregistered_absolute_paths = full;
    }
    if let Some(workspace) = context.workspace {
        policy.sources = FileAccessPolicy::for_workspace(workspace).sources;
    }
    Ok(policy)
}

/// Extra source roots are visible only to the plain file readers. Writers,
/// shell processes and Office actions continue to use the checkout policy.
pub(crate) fn readable_file_access_policy(
    context: &ToolExecutionContext<'_>,
) -> Result<FileAccessPolicy, CoreError> {
    let mut policy = file_access_policy_for_context(context)?;
    if let Some(references) = context
        .tool_registry
        .and_then(|r| r.worker_references.as_ref())
    {
        let ids = references.current(context.db, context.source_scope)?;
        if let Some(workspace) = &references.read_workspace {
            // Keep the checkout first. Parent files are read by absolute
            // path only and are never passed to writers or process tools.
            policy
                .sources
                .extend(FileAccessPolicy::for_workspace(workspace).sources);
        }
        if !ids.is_empty() {
            policy
                .sources
                .extend(scoped_sources(context.db, &ids)?.into_iter().map(|source| {
                    FileAccessRoot {
                        id: source.id,
                        root_path: source.root_path,
                        workspace: false,
                    }
                }));
        }
    }
    Ok(policy)
}

pub(crate) fn file_access_policy(
    db: &Database,
    source_scope: &[String],
) -> Result<FileAccessPolicy, CoreError> {
    let config = db.load_app_config().unwrap_or_default();
    let use_all_sources = !config.shell_access_mode.is_restricted()
        || config.tool_approval_mode == ToolApprovalMode::AllowAll;
    let sources = if use_all_sources {
        scoped_sources(db, &[])?
    } else {
        scoped_sources(db, source_scope)?
    };

    Ok(FileAccessPolicy {
        sources: sources
            .into_iter()
            .map(|source| FileAccessRoot {
                id: source.id,
                root_path: source.root_path,
                workspace: false,
            })
            .collect(),
        allow_unregistered_absolute_paths: matches!(
            config.shell_access_mode,
            ShellAccessMode::Open
        ),
    })
}

/// Preview actions use the same path policy as native agent file tools.
pub fn resolve_agent_file_path(
    context: &ToolExecutionContext<'_>,
    path: &std::path::Path,
) -> Result<std::path::PathBuf, CoreError> {
    let policy = file_access_policy_for_context(context)?;
    path_utils::resolve_existing_file_for_file_access(
        path,
        &policy.sources,
        policy.allow_unregistered_absolute_paths,
    )
    .map_err(CoreError::InvalidInput)
}

/// Resolve a new download through the same policy as create_file.
pub fn resolve_agent_writable_file_path(
    context: &ToolExecutionContext<'_>,
    path: &std::path::Path,
) -> Result<std::path::PathBuf, CoreError> {
    let policy = file_access_policy_for_context(context)?;
    path_utils::resolve_writable_file_for_file_access(
        path,
        &policy.sources,
        policy.allow_unregistered_absolute_paths,
    )
    .map_err(CoreError::InvalidInput)
}

pub fn agent_can_access_local_file(db: &Database, path: &std::path::Path) -> bool {
    let Ok(policy) = file_access_policy(db, &[]) else {
        return false;
    };
    path_utils::resolve_existing_file_for_file_access(
        path,
        &policy.sources,
        policy.allow_unregistered_absolute_paths,
    )
    .is_ok()
}

pub(crate) fn ensure_source_in_scope(
    source_id: &str,
    source_scope: &[String],
) -> Result<(), String> {
    if source_in_scope(source_id, source_scope) {
        Ok(())
    } else {
        Err(format!(
            "Source '{source_id}' is outside the current source scope."
        ))
    }
}

pub(crate) fn current_scope_miss_message() -> &'static str {
    "I could not find that in the current source scope."
}

// ---------------------------------------------------------------------------
// Tool trait
// ---------------------------------------------------------------------------

/// Turn-local host state shared by single and batch delegation. The parent
/// must see a terminal receipt, not just the acknowledgement of a launch.
#[async_trait]
pub trait DelegationCompletion: Send + Sync {
    fn outstanding(&self) -> bool;
    /// Interrupt this parent's blocking join without discarding receipts.
    fn interrupt_wait(&self) {}
    fn started(&self) -> bool {
        self.outstanding()
    }
    /// A cancelled wait must leave every undelivered receipt available.
    async fn collect(&self, wait: bool) -> Result<Vec<serde_json::Value>, CoreError>;
}

/// A tool that can be invoked by the agent during a conversation.
#[async_trait]
pub trait Tool: Send + Sync {
    fn delegation_completion(&self) -> Option<&dyn DelegationCompletion> {
        None
    }

    /// Read-only preview of this host's existing submission fence.
    fn sensitive_control_target(&self, _args: &serde_json::Value) -> bool {
        false
    }
    /// Machine-readable name used in LLM tool-call requests.
    fn name(&self) -> &str;

    /// The host may hold the exact published frame during an approval prompt.
    #[cfg(all(windows, feature = "desktop-control"))]
    fn desktop_camera(&self, _scope: &str) -> Option<Arc<computer_use_tool::fast_live::Desktop>> {
        None
    }

    /// Only a host-owned text desktop can continue an authorized observation.
    #[cfg(all(windows, feature = "desktop-control"))]
    fn text_follow_camera(
        &self,
        _scope: &str,
    ) -> Option<Arc<computer_use_tool::fast_live::Desktop>> {
        None
    }

    /// The sole visible, readable tab of this conversation and the expected
    /// generation of its read lease. Never activate or create a tab here.
    /// Adapters without a current-tab binding require explicit selection.
    fn active_browser_tab(&self, _conversation_id: &str) -> Option<(String, String, u64)> {
        None
    }

    /// Host-owned identity, distinct from the model-facing function alias.
    fn canonical_identity(&self) -> Option<crate::mcp::McpToolIdentity> {
        None
    }

    /// Host adapters selecting a connector through arguments still bind per-call
    /// approvals to that connector's immutable trust identity.
    fn canonical_identity_for_arguments(
        &self,
        _args: &serde_json::Value,
    ) -> Option<crate::mcp::McpToolIdentity> {
        self.canonical_identity()
    }

    /// Selector used only for capability package declarations. Dynamic tools
    /// retain their declared package namespace when their callable alias changes.
    fn ownership_selector(&self) -> &str {
        self.name()
    }

    /// Human-readable description shown to the LLM.
    fn description(&self) -> &str;

    /// JSON Schema describing the parameters the tool accepts.
    fn parameters_schema(&self) -> serde_json::Value;

    /// Build a [`ToolDefinition`] suitable for an LLM completion request.
    fn definition(&self) -> ToolDefinition {
        let mut parameters = with_scheduler_control_parameters(self.parameters_schema());
        // Built-in handlers have finite named arguments. Do not silently ignore
        // fields copied from a different tool. MCP servers own their own schemas.
        if !self.categories().contains(&ToolCategory::Mcp) {
            if let Some(schema) = parameters.as_object_mut() {
                schema
                    .entry("additionalProperties")
                    .or_insert(serde_json::Value::Bool(false));
            }
        }
        ToolDefinition {
            name: self.name().to_string(),
            description: self.description().to_string(),
            parameters,
        }
    }

    /// Categories this tool belongs to. Used for dynamic tool visibility.
    /// Defaults to [`ToolCategory::Core`] so newly added tools are always visible.
    fn categories(&self) -> &'static [ToolCategory] {
        &[ToolCategory::Core]
    }

    /// Whether this tool requires user confirmation before execution.
    /// Override for destructive tools. Receives parsed arguments so
    /// confirmation can be conditional (e.g. only on "remove" actions).
    fn requires_confirmation(&self, _args: &serde_json::Value) -> bool {
        false
    }

    /// Human-readable description of what this tool will do, for the
    /// confirmation dialog. Called with the tool's parsed arguments so it
    /// can describe the specific action.
    fn confirmation_message(&self, _args: &serde_json::Value) -> Option<String> {
        None
    }

    /// Build an approval explanation against the exact conversation-scoped
    /// observation that will authorize execution. Tools without ephemeral
    /// observation state inherit the ordinary argument-only explanation.
    fn confirmation_message_in_context(
        &self,
        args: &serde_json::Value,
        _conversation_id: Option<&str>,
    ) -> Result<Option<String>, CoreError> {
        Ok(self.confirmation_message(args))
    }

    /// Optional audit-safe counterpart to the live approval explanation.
    /// The live callback keeps the human-readable target, while durable Run
    /// Events use this projection to avoid storing transient screen text.
    fn confirmation_message_for_persistence_in_context(
        &self,
        _args: &serde_json::Value,
        _conversation_id: Option<&str>,
    ) -> Result<Option<String>, CoreError> {
        Ok(None)
    }

    /// Preferred frontend renderer family for this tool.
    fn render_kind(&self) -> ToolRenderKind {
        capability_render_kind(self.name())
    }

    /// Whether this tool can safely receive arguments before the final JSON is
    /// complete. Default is no streaming; tools can opt into UI preview or true
    /// partial-input consumption once their implementation supports it.
    fn input_streaming(&self) -> ToolInputStreamingMode {
        capability_input_streaming(self.name())
    }

    /// Whether this invocation is read-only after parsing its arguments.
    fn is_read_only(&self, args: &serde_json::Value) -> bool {
        !self.requires_confirmation(args)
    }

    /// Whether multiple invocations of this tool can safely run concurrently.
    fn is_concurrency_safe(&self, _args: &serde_json::Value) -> bool {
        !self.requires_confirmation(_args)
    }

    /// What should happen if the user interrupts while this tool is running.
    fn interrupt_behavior(&self) -> ToolInterruptBehavior {
        ToolInterruptBehavior::Cancel
    }

    /// Resource identity touched by this invocation.
    ///
    /// The scheduler uses these keys to allow independent writes to run in
    /// parallel while still isolating calls that touch the same file/source.
    fn resource_keys(&self, args: &serde_json::Value) -> Vec<String> {
        capability_resource_keys(self.name(), args)
    }

    /// Runtime capabilities used by the ToolRun lifecycle.
    fn run_capabilities(&self, args: &serde_json::Value) -> ToolRunCapabilities {
        let destructive = self.requires_confirmation(args);
        let resource_keys = self.resource_keys(args);
        ToolRunCapabilities {
            input_streaming: self.input_streaming(),
            render_kind: self.render_kind(),
            read_only: self.is_read_only(args),
            destructive,
            concurrency_safe: self.is_concurrency_safe(args),
            interrupt_behavior: if destructive {
                ToolInterruptBehavior::Block
            } else {
                self.interrupt_behavior()
            },
            resource_keys,
        }
    }

    /// Unified manifest for runtime, permissions, UI projection, and resources.
    fn capability_descriptor(&self, args: &serde_json::Value) -> ToolCapabilityDescriptor {
        let mut descriptor = capability_descriptor_for_tool(
            self.name(),
            self.categories(),
            self.run_capabilities(args),
            args,
        );
        descriptor.owner = crate::plugins::capability_owner_for_tool(self.ownership_selector());
        descriptor
    }

    /// Canonical permission and risk descriptor for this invocation.
    fn access_profile(&self, args: &serde_json::Value) -> ToolAccessProfile {
        self.capability_descriptor(args).access_profile
    }

    /// Execute this tool with the complete runtime identity, scope, and services.
    async fn execute(&self, context: ToolExecutionContext<'_>) -> Result<ToolResult, CoreError>;
}

// ---------------------------------------------------------------------------
// Registry
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct WorkerReferences {
    parent: String,
    sources: Vec<String>,
    read_workspace: Option<crate::workspace::Workspace>,
}

impl WorkerReferences {
    fn current(
        &self,
        db: &Database,
        invocation_scope: &[String],
    ) -> Result<Vec<String>, CoreError> {
        if let Some(workspace) = &self.read_workspace {
            if db.conversation_workspace(&self.parent)?.as_ref() != Some(workspace) {
                return Err(CoreError::InvalidInput(
                    "The parent workspace changed. Ask the parent to refresh the handoff.".into(),
                ));
            }
        }
        let linked = db.get_effective_conversation_source_scope(&self.parent)?;
        Ok(self
            .sources
            .iter()
            .filter(|id| {
                linked.contains(id)
                    && (invocation_scope.is_empty() || invocation_scope.contains(id))
                    && uuid::Uuid::parse_str(id).is_ok()
            })
            .cloned()
            .collect())
    }
}

/// A collection of tools available to the agent.
#[derive(Clone, Default)]
pub struct ToolRegistry {
    computer_use_mode: crate::app_settings::ComputerUseMode,
    // Per-executor preference. Only set after the route's image policy is resolved.
    prefer_window_pixels: bool,
    tools: Vec<Arc<dyn Tool>>,
    by_name: HashMap<String, usize>,
    connector_ids: HashSet<crate::mcp::CanonicalToolId>,
    web_account_keys: Option<Arc<dyn crate::web_search::providers::deepseek::AccountKeys>>,
    file_change_owner: Option<crate::turn_file_changes::FileChangeOwner>,
    workspace: Option<crate::workspace::Workspace>,
    worker_workspace: bool,
    workspace_files_only: bool,
    // Bound only on the copy executing one approved invocation. Never
    // inherited through a tool projection or persisted as a project setting.
    dispatch_full_access: Option<bool>,
    panel_boundary: Option<Arc<crate::nexa_mode::hybrid::Boundary>>,
    worker_references: Option<Arc<WorkerReferences>>,
    read_only_worker: bool,
    workspace_rules: Arc<crate::workspace_rules::WorkspaceRuleState>,
}

fn stable_tool_definitions(mut definitions: Vec<ToolDefinition>) -> Vec<ToolDefinition> {
    // Keep the old observation backend callable for existing sessions and
    // read-only hosts. A shell-enabled model sees one process interface.
    if definitions
        .iter()
        .any(|t| t.name == "run_shell" && t.parameters["properties"].get("activityId").is_some())
    {
        definitions.retain(|t| t.name != "activity_observe");
    }
    definitions.sort_by(|a, b| a.name.cmp(&b.name));
    definitions
}

/// Resolve a retired spelling before looking up the current registry or an allowlist.
pub fn canonical_tool_name(name: &str) -> &str {
    match name {
        "grep_files" => "search_files",
        other => other,
    }
}

const RESIDENT_DISCOVERY_TOOL_NAMES: &[&str] = &["tool_search"];

impl ToolRegistry {
    pub(crate) fn delegation_completion(&self) -> Option<&dyn DelegationCompletion> {
        ["spawn_subagent", "spawn_subagent_batch"]
            .into_iter()
            .find_map(|name| self.get(name)?.delegation_completion())
    }

    pub fn with_window_pixel_preference(mut self, enabled: bool) -> Self {
        self.prefer_window_pixels = enabled;
        self
    }

    pub fn with_computer_use_mode(mut self, mode: crate::app_settings::ComputerUseMode) -> Self {
        self.computer_use_mode = mode;
        self
    }

    pub fn computer_use_mode(&self) -> crate::app_settings::ComputerUseMode {
        self.computer_use_mode
    }

    pub fn with_web_account_keys(
        mut self,
        keys: Arc<dyn crate::web_search::providers::deepseek::AccountKeys>,
    ) -> Self {
        self.web_account_keys = Some(keys);
        self
    }

    /// Scope file operations to this workspace even if the normal desktop profile uses broad file access.
    pub fn with_workspace_files_only(mut self, workspace: crate::workspace::Workspace) -> Self {
        self.workspace_files_only = true;
        self.workspace = Some(workspace);
        self
    }

    fn has_strict_workspace(&self) -> bool {
        self.worker_workspace || self.read_only_worker || self.workspace_files_only
    }

    pub fn with_workspace(mut self, workspace: Option<crate::workspace::Workspace>) -> Self {
        self.workspace = workspace;
        self
    }

    #[cfg(all(windows, feature = "desktop-control"))]
    pub(crate) fn for_panel_request(&self, plan: &crate::nexa_mode::hybrid::Plan) -> Self {
        if self.worker_workspace || self.read_only_worker {
            return self.filtered(&[]);
        }
        let names = plan.tools();
        let mut out = if plan.desktop && self.contains("nexa_desktop") {
            self.filtered(&["nexa_desktop".into()])
        } else if plan.desktop && self.contains("computer_observe") {
            if plan.visual_only {
                self.with_visual_desktop()
            } else {
                self.with_text_desktop()
            }
        } else {
            self.filtered(&[])
        };
        for tool in &self.tools {
            if !unified_control::is_backend(tool.name())
                && tool.name() != "desktop_automation"
                && names.iter().any(|name| name == tool.name())
            {
                out.register_shared(Arc::clone(tool));
            }
        }
        if let Some(workspace) = plan.workspace() {
            out = out.with_workspace_files_only(workspace.clone());
        }
        out.panel_boundary = self
            .panel_boundary
            .clone()
            .or_else(|| Some(crate::nexa_mode::hybrid::Boundary::new(plan.clone())));
        out
    }

    pub fn with_worker_references(
        mut self,
        parent: &str,
        sources: &[String],
        read_workspace: Option<crate::workspace::Workspace>,
    ) -> Self {
        if self.worker_workspace || (self.read_only_worker && self.workspace.is_some()) {
            self.worker_references = Some(Arc::new(WorkerReferences {
                parent: parent.into(),
                sources: sources.to_vec(),
                read_workspace,
            }));
        }
        self
    }

    /// The controller owns the file boundary even when the user's usual shell
    /// access is open. Re-filtering a worker must preserve that boundary.
    pub fn with_worker_workspace(mut self, workspace: crate::workspace::Workspace) -> Self {
        self.worker_workspace = true;
        self.workspace = Some(workspace);
        self
    }

    pub fn workspace(&self) -> Option<&crate::workspace::Workspace> {
        self.workspace.as_ref()
    }

    pub fn read_only_worker(&self) -> Self {
        let mut registry = self.plan_mode_filtered();
        registry.read_only_worker = true;
        registry
    }

    pub fn is_read_only_worker(&self) -> bool {
        self.read_only_worker
    }

    pub fn is_worker_workspace(&self) -> bool {
        self.worker_workspace
    }
    /// Create an empty registry.
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_file_change_owner(
        mut self,
        owner: crate::turn_file_changes::FileChangeOwner,
    ) -> Self {
        self.file_change_owner = Some(owner);
        self
    }

    /// Register a tool.
    pub fn register(&mut self, tool: Box<dyn Tool>) {
        self.try_register(tool)
            .expect("duplicate statically registered tool");
    }

    /// Dynamic registries must reject duplicate aliases or identities instead
    /// of letting `get` dispatch to an arbitrary first match.
    pub fn try_register(&mut self, tool: Box<dyn Tool>) -> Result<(), CoreError> {
        self.try_register_shared(Arc::from(tool))
    }

    /// Register a shared tool instance.
    pub fn register_shared(&mut self, tool: Arc<dyn Tool>) {
        self.try_register_shared(tool)
            .expect("duplicate shared tool");
    }

    fn try_register_shared(&mut self, tool: Arc<dyn Tool>) -> Result<(), CoreError> {
        if tool.name() == unified_control::TOOL_NAME {
            return Err(CoreError::InvalidInput(
                "computer_use is the registry projection of existing control adapters, not a separate executable tool".into(),
            ));
        }
        if canonical_tool_name(tool.name()) != tool.name() {
            return Err(CoreError::InvalidInput(format!(
                "Reserved legacy tool name: {}",
                tool.name()
            )));
        }
        let name = tool.name();
        if self.by_name.contains_key(name)
            || tool
                .canonical_identity()
                .is_some_and(|identity| !self.connector_ids.insert(identity.id))
        {
            return Err(CoreError::InvalidInput(format!(
                "Duplicate tool alias or canonical identity: {name}"
            )));
        }
        self.by_name.insert(name.to_string(), self.tools.len());
        self.tools.push(tool);
        Ok(())
    }

    fn model_definition(&self, tool: &dyn Tool) -> ToolDefinition {
        let mut definition = tool.definition();
        if self.worker_workspace && tool.name() == run_shell_contract::TOOL_NAME {
            run_shell_contract::project_worker_definition(&mut definition);
        }
        definition
    }

    /// Return [`ToolDefinition`]s for every registered tool.
    pub fn definitions(&self) -> Vec<ToolDefinition> {
        stable_tool_definitions(unified_control::collapse_definitions(
            self.tools
                .iter()
                .map(|t| self.model_definition(t.as_ref()))
                .collect(),
            self.computer_use_mode,
        ))
    }

    /// A model definition may project several already-authorized adapters.
    /// `get` remains the exact executable lookup used by ownership and policy.
    pub fn definition(&self, name: &str) -> Option<ToolDefinition> {
        if name == unified_control::TOOL_NAME || unified_control::is_backend(name) {
            if name != unified_control::TOOL_NAME && self.get(name).is_none() {
                return None;
            }
            let backends = self
                .tools
                .iter()
                .filter(|tool| unified_control::is_backend(tool.name()))
                .map(|tool| tool.definition())
                .collect::<Vec<_>>();
            unified_control::definition(&backends, self.computer_use_mode)
        } else {
            self.get(name).map(|tool| self.model_definition(tool))
        }
    }

    /// Look up a tool by name.
    pub fn get(&self, name: &str) -> Option<&dyn Tool> {
        self.by_name
            .get(canonical_tool_name(name))
            .map(|&index| self.tools[index].as_ref())
    }

    /// Check whether a tool name is already registered.
    pub fn contains(&self, name: &str) -> bool {
        if name == unified_control::TOOL_NAME {
            return self.by_name.contains_key("nexa_desktop")
                || unified_control::BACKEND_NAMES
                    .iter()
                    .any(|name| self.by_name.contains_key(*name));
        }
        self.by_name.contains_key(canonical_tool_name(name))
    }

    /// Return registered tool names in registry order.
    pub fn tool_names(&self) -> Vec<String> {
        self.tools
            .iter()
            .map(|tool| tool.name().to_string())
            .collect()
    }

    /// Names for model discovery only. Package authority must use tool_names.
    pub fn model_tool_names(&self) -> Vec<String> {
        let mut seen = HashSet::new();
        self.tools
            .iter()
            .map(|tool| unified_control::model_name(tool.name()).to_string())
            .filter(|name| seen.insert(name.clone()))
            .collect()
    }

    /// All projections share the turn's host settings and workspace fences.
    /// Rebuild tool names and connector identities only from retained tools.
    fn empty_projection(&self) -> ToolRegistry {
        ToolRegistry {
            computer_use_mode: self.computer_use_mode,
            prefer_window_pixels: self.prefer_window_pixels,
            file_change_owner: self.file_change_owner.clone(),
            workspace: self.workspace.clone(),
            worker_workspace: self.worker_workspace,
            workspace_files_only: self.workspace_files_only,
            panel_boundary: self.panel_boundary.clone(),
            worker_references: self.worker_references.clone(),
            read_only_worker: self.read_only_worker,
            workspace_rules: Arc::clone(&self.workspace_rules),
            web_account_keys: self.web_account_keys.clone(),
            ..ToolRegistry::new()
        }
    }

    /// Build a filtered registry preserving the original tool order.
    pub fn filtered(&self, allowed_names: &[String]) -> ToolRegistry {
        let allowed: HashSet<&str> = allowed_names
            .iter()
            .map(|name| canonical_tool_name(name))
            .collect();
        let mut registry = self.empty_projection();
        for tool in &self.tools {
            if allowed.contains(tool.name())
                || (allowed.contains(unified_control::TOOL_NAME)
                    && unified_control::is_backend(tool.name()))
            {
                registry.register_shared(Arc::clone(tool));
            }
        }
        registry
    }

    /// Narrow an execution allowlist while retaining its rule-control dependency.
    /// Plain filtering stays exact for package authority and prompt projections.
    pub fn filtered_for_execution(&self, allowed_names: &[String]) -> ToolRegistry {
        let allowed: HashSet<&str> = allowed_names
            .iter()
            .map(|name| canonical_tool_name(name))
            .collect();
        // Rule acknowledgement is a prerequisite of scoped filesystem/process
        // tools. Keep that read-only control available to narrowed workers;
        // otherwise their first guarded mutation can never be retried.
        // Root workflow registries may be filtered before binding a workspace.
        let needs_rules = self.tools.iter().any(|tool| {
            allowed.contains(tool.name())
                && tool.categories().iter().any(|category| {
                    matches!(
                        category,
                        ToolCategory::FileSystem | ToolCategory::Process | ToolCategory::Terminal
                    )
                })
        });
        let mut names = allowed_names.to_vec();
        if needs_rules && self.contains("workspace_rules") && !allowed.contains("workspace_rules") {
            names.push("workspace_rules".into());
        }
        self.filtered(&names)
    }

    /// Build a filtered registry excluding the provided tool names.
    pub fn without_names(&self, blocked_names: &[&str]) -> ToolRegistry {
        let blocked: HashSet<&str> = blocked_names
            .iter()
            .map(|name| canonical_tool_name(name))
            .collect();
        let mut registry = self.empty_projection();
        for tool in &self.tools {
            if !blocked.contains(tool.name())
                && !(blocked.contains(unified_control::TOOL_NAME)
                    && unified_control::is_backend(tool.name()))
            {
                registry.register_shared(Arc::clone(tool));
            }
        }
        registry
    }

    /// Build the tool surface exposed during Plan Mode.
    ///
    /// Plan Mode may inspect local and remote evidence, but it must not mutate
    /// state, execute commands, delegate to other agents, or expose tools whose
    /// schema mixes read-only and write actions.
    pub fn plan_mode_filtered(&self) -> ToolRegistry {
        let mut registry = self.empty_projection();
        let empty_args = serde_json::json!({});

        for tool in &self.tools {
            if plan_mode_allows_tool(tool.name(), &tool.access_profile(&empty_args)) {
                registry.register_shared(Arc::clone(tool));
            }
        }

        registry
    }

    /// Check if a tool requires confirmation for the given arguments.
    pub fn requires_confirmation(&self, name: &str, args: &serde_json::Value) -> bool {
        self.resolved_tool(name, args)
            .is_some_and(|(tool, args)| tool.requires_confirmation(&args))
    }

    /// Get the confirmation message for a tool with the given arguments.
    pub fn confirmation_message(&self, name: &str, args: &serde_json::Value) -> Option<String> {
        self.resolved_tool(name, args)
            .and_then(|(tool, args)| tool.confirmation_message(&args))
    }

    pub fn confirmation_message_in_context(
        &self,
        name: &str,
        args: &serde_json::Value,
        conversation_id: Option<&str>,
    ) -> Result<Option<String>, CoreError> {
        self.resolved_tool(name, args)
            .map(|(tool, args)| tool.confirmation_message_in_context(&args, conversation_id))
            .transpose()
            .map(Option::flatten)
    }

    pub fn confirmation_message_for_persistence_in_context(
        &self,
        name: &str,
        args: &serde_json::Value,
        conversation_id: Option<&str>,
    ) -> Result<Option<String>, CoreError> {
        self.resolved_tool(name, args)
            .map(|(tool, args)| {
                tool.confirmation_message_for_persistence_in_context(&args, conversation_id)
            })
            .transpose()
            .map(Option::flatten)
    }

    pub fn run_capabilities(&self, name: &str, args: &serde_json::Value) -> ToolRunCapabilities {
        self.resolved_tool(name, args)
            .map(|(tool, args)| tool.run_capabilities(&args))
            .unwrap_or_else(|| fallback_registry_run_capabilities(name, args))
    }

    pub fn capability_descriptor(
        &self,
        name: &str,
        args: &serde_json::Value,
    ) -> ToolCapabilityDescriptor {
        self.resolved_tool(name, args)
            .map(|(tool, args)| tool.capability_descriptor(&args))
            .unwrap_or_else(|| {
                capability_descriptor_for_tool(
                    name,
                    &[ToolCategory::Core],
                    fallback_registry_run_capabilities(name, args),
                    args,
                )
            })
    }

    pub fn access_profile(&self, name: &str, args: &serde_json::Value) -> ToolAccessProfile {
        self.capability_descriptor(name, args).access_profile
    }

    pub fn plugin_info(&self, name: &str) -> CapabilityOwner {
        crate::plugins::capability_owner_for_tool(
            self.get(name)
                .map(|tool| tool.ownership_selector())
                .unwrap_or(name),
        )
    }

    fn resolved_tool<'a, 'b>(
        &'a self,
        name: &str,
        args: &'b serde_json::Value,
    ) -> Option<(&'a dyn Tool, Cow<'b, serde_json::Value>)> {
        match unified_control::route_call(name, args).ok()? {
            Some(routed) => self
                .get(routed.tool_name)
                .map(|tool| (tool, Cow::Owned(routed.arguments))),
            None => self.get(name).map(|tool| (tool, Cow::Borrowed(args))),
        }
    }

    pub fn build_invocation(
        &self,
        call_id: impl Into<String>,
        name: impl Into<String>,
        arguments: serde_json::Value,
    ) -> ToolInvocation {
        let name = name.into();
        let routed = unified_control::route_call(&name, &arguments)
            .ok()
            .flatten()
            .filter(|routed| self.get(routed.tool_name).is_some());
        let (tool_name, arguments) = routed.map_or((name, arguments), |routed| {
            (routed.tool_name.to_string(), routed.arguments)
        });
        let descriptor = self.capability_descriptor(&tool_name, &arguments);
        let mut capabilities = descriptor.capabilities;
        for key in &mut capabilities.resource_keys {
            if let Some(path) = key.strip_prefix("file:") {
                *key = format!(
                    "file:{}",
                    path_utils::scheduling_path(path, self.workspace.as_ref())
                );
            }
        }
        let access_profile = descriptor.access_profile;
        let owner = descriptor.owner;
        let tool_identity = self
            .get(&tool_name)
            .and_then(|tool| tool.canonical_identity_for_arguments(&arguments));
        ToolInvocation {
            call_id: call_id.into(),
            tool_name,
            tool_identity,
            owner,
            wait_for_previous: invocation_waits_for_previous(&arguments),
            arguments,
            capabilities,
            access_profile,
        }
    }

    /// Return definitions for tools whose categories overlap with `active`.
    pub fn definitions_for_categories(
        &self,
        active: &HashSet<ToolCategory>,
    ) -> Vec<ToolDefinition> {
        stable_tool_definitions(unified_control::collapse_definitions(
            self.tools
                .iter()
                .filter(|t| t.categories().iter().any(|c| active.contains(c)))
                .map(|t| self.model_definition(t.as_ref()))
                .collect(),
            self.computer_use_mode,
        ))
    }

    /// Select tool definitions using the shared typed visibility policy.
    ///
    /// Core tools are always included. Other categories come from
    /// [`ToolVisibilityDecision`], the same decision object used by routing.
    /// Runtime MCP tools can be discovered lazily through `tool_search`.
    ///
    /// Dynamic visibility is an opt-in prompt compaction mode. The main agent
    /// should normally receive the full registry; this selector exists for
    /// constrained runs and behavioral evaluation.
    pub fn select_tools(&self, user_message: &str, has_sources: bool) -> Vec<ToolDefinition> {
        let decision = decide_tool_visibility(ToolVisibilityInput {
            query: user_message,
            system_prompt: "",
            has_sources,
        });
        self.select_tools_for_decision(&decision)
    }

    pub fn select_tools_for_decision(
        &self,
        decision: &ToolVisibilityDecision,
    ) -> Vec<ToolDefinition> {
        let categories: HashSet<ToolCategory> =
            decision.active_categories.iter().copied().collect();
        let mut definitions = self.definitions_for_categories(&categories);
        let mut selected_names: HashSet<String> =
            definitions.iter().map(|tool| tool.name.clone()).collect();

        // Discovery tools are the recovery lane for dynamic visibility. Keep
        // them resident even if future policy changes remove Core from a route.
        for tool in &self.tools {
            if RESIDENT_DISCOVERY_TOOL_NAMES.contains(&tool.name())
                && selected_names.insert(tool.name().to_string())
            {
                definitions.push(tool.definition());
            }
        }

        let definitions = stable_tool_definitions(definitions);
        if tracing::enabled!(target: "nexa::tool_visibility", tracing::Level::DEBUG) {
            let offered_tools: Vec<&str> = definitions
                .iter()
                .map(|definition| definition.name.as_str())
                .collect();
            let hidden_tools: Vec<serde_json::Value> = self
                .tools
                .iter()
                .filter(|tool| !selected_names.contains(tool.name()))
                .map(|tool| {
                    serde_json::json!({
                        "name": tool.name(),
                        "categories": tool.categories(),
                        "reason": "none of the tool categories are active for this visibility decision",
                    })
                })
                .collect();
            tracing::debug!(
                target: "nexa::tool_visibility",
                route = decision.route.as_str(),
                active_categories = ?decision.active_categories,
                offered_tools = ?offered_tools,
                hidden_tools = ?hidden_tools,
                decision_log = ?decision.log,
                "resolved dynamic tool visibility"
            );
        }
        definitions
    }

    /// Execute a tool by name through the single context-based runtime entry point.
    pub async fn execute(
        &self,
        name: &str,
        ctx: ToolExecutionContext<'_>,
    ) -> Result<ToolResult, CoreError> {
        let public_control = name == unified_control::TOOL_NAME;
        let prepared = match self.prepare_execution(name, ctx.call_id, ctx.arguments) {
            Ok(prepared) => prepared,
            Err(result) => return Ok(result),
        };
        let tool = prepared.tool;
        let mut parsed_arguments = prepared.arguments;
        let name = tool.name();
        if let Some(boundary) = &self.panel_boundary {
            boundary.admit(ctx.db, name, &parsed_arguments)?;
            if let Some(workflow) = boundary.workflow() {
                workflow.admit(&ctx, tool, &parsed_arguments)?;
            }
        }
        if self.read_only_worker
            && !plan_mode_allows_tool(name, &tool.access_profile(&parsed_arguments))
        {
            return Err(CoreError::InvalidInput(format!(
                "Inherited workers can only inspect data. Use an isolated checkout to run {name}."
            )));
        }
        let reference_query = crate::workspace::worker::is_reference_query(name);
        let reads_sources = reference_query
            || matches!(
                name,
                "read_file" | "read_files" | "list_dir" | "search_files" | "glob_files"
            );
        let references = self.worker_references.as_ref().filter(|_| reads_sources);
        let reference_scope = references
            .map(|grant| grant.current(ctx.db, ctx.source_scope))
            .transpose()?;
        if (self.worker_workspace || references.is_some())
            && reference_query
            && reference_scope.as_deref().is_none_or(<[String]>::is_empty)
        {
            return Err(CoreError::InvalidInput(
                "Link a reference source to the parent chat or project before searching".into(),
            ));
        }
        if self.worker_workspace
            && !reference_query
            && !crate::workspace::worker::allowed_invocation(name, &parsed_arguments)
        {
            return Err(CoreError::InvalidInput(format!(
                "Tool {name} is outside the delegated checkout"
            )));
        }
        if self.worker_workspace && name == "run_shell" {
            let root = self
                .workspace
                .as_ref()
                .and_then(crate::workspace::Workspace::cwd)
                .ok_or_else(|| {
                    CoreError::InvalidInput("Delegated shell has no workspace".into())
                })?;
            parsed_arguments["_nexaIsolationSandbox"] = serde_json::json!({"worktreeRoot":root});
        }
        let arguments = parsed_arguments.to_string();
        let call_id = ctx.call_id;
        let workspace = if self.has_strict_workspace() {
            self.workspace.as_ref()
        } else {
            ctx.workspace.or(self.workspace.as_ref())
        };
        let rule_targets = crate::workspace_rules::invocation_targets(&parsed_arguments);
        let rules = if let Some(workspace) = workspace.filter(|_| {
            self.panel_boundary.is_none()
                && name != "workspace_rules"
                && tool.categories().iter().any(|category| {
                    matches!(
                        category,
                        ToolCategory::FileSystem | ToolCategory::Process | ToolCategory::Terminal
                    )
                })
        }) {
            Some(crate::workspace_rules::load_async(workspace, rule_targets.clone()).await?)
        } else {
            None
        };
        let rules_pending = rules.as_ref().is_some_and(|rules| {
            self.workspace_rules.needs_acknowledgement(
                ctx.conversation_id.unwrap_or_default(),
                ctx.turn_id.unwrap_or_default(),
                rules,
            )
        });
        if let Some(rules) = &rules {
            let access = tool.access_profile(&parsed_arguments);
            if (access.can_write || access.can_execute) && rules_pending {
                return Ok(ToolResult {
                    call_id: call_id.into(),
                    content: format!("No operation was performed. Review these workspace rules, then call workspace_rules with action=acknowledge, paths={}, revision={} before retrying.\n{}", serde_json::to_string(&rule_targets).unwrap_or_default(), rules.revision, rules.prompt()),
                    is_error: true,
                    artifacts: Some(serde_json::json!({"workspaceRules": rules, "operationPerformed": false})),
                });
            }
        }
        let source_scope = reference_scope.as_deref().unwrap_or(ctx.source_scope);
        let mut scope_context =
            ToolExecutionContext::new(call_id, &arguments, ctx.db, source_scope)
                .with_conversation_id(ctx.conversation_id)
                .with_turn_id(ctx.turn_id);
        scope_context.file_change_owner = ctx
            .file_change_owner
            .clone()
            .or_else(|| self.file_change_owner.clone());
        let file_changes = crate::turn_file_changes::FileChangeScope::from_context(&scope_context);
        // An approval can outlive the page it described. Recheck the host
        // binding immediately before reading and before releasing any pixels.
        let browser_read = unified_control::HOST_BROWSER_READ
            .try_with(Clone::clone)
            .ok()
            .flatten();
        let check_browser_read = || {
            if let Some(expected) = &browser_read {
                if name != "browser_session"
                    || parsed_arguments["action"] != "observe"
                    || parsed_arguments["sessionId"] != expected.0
                    || parsed_arguments["tabId"] != expected.1
                    || ctx
                        .conversation_id
                        .and_then(|chat| tool.active_browser_tab(chat))
                        .as_ref()
                        != Some(expected)
                {
                    return Err(CoreError::InvalidInput(
                        "The visible browser tab or its owner changed. No observation was shared."
                            .into(),
                    ));
                }
            }
            Ok(())
        };
        check_browser_read()?;
        let result = tool
            .execute(ToolExecutionContext {
                workspace,
                file_change_owner: ctx
                    .file_change_owner
                    .clone()
                    .or_else(|| self.file_change_owner.clone()),
                call_id: ctx.call_id,
                arguments: &arguments,
                db: ctx.db,
                source_scope,
                conversation_id: ctx.conversation_id,
                turn_id: ctx.turn_id,
                execution_id: ctx.execution_id,
                tool_registry: if self.has_strict_workspace() {
                    Some(self)
                } else {
                    ctx.tool_registry.or(Some(self))
                },
                cancel_token: ctx.cancel_token,
                activity_runtime: ctx.activity_runtime,
                event_tx: ctx.event_tx,
            })
            .await;
        check_browser_read()?;
        // Source links may change while a reader is parsing a large document.
        // Check before releasing any result text or attached file to the worker.
        if let (Some(grant), Some(initial)) = (references, &reference_scope) {
            if grant.current(ctx.db, ctx.source_scope)? != *initial {
                return Err(CoreError::InvalidInput(
                    "Reference access changed during this read. Retry with the current sources."
                        .into(),
                ));
            }
        }
        // Surface a stable, non-retryable boundary to the model for both
        // single reads and all-denied read_files. Never replace partial data.
        if (self.worker_workspace || self.read_only_worker) && reads_sources {
            let denied = match &result {
                Err(CoreError::InvalidInput(text)) => text.starts_with("Access denied:"),
                Ok(result) if result.is_error && result.artifacts.is_none() => {
                    result.content.starts_with("Access denied:")
                }
                Ok(result) if result.is_error && name == "read_files" => result
                    .artifacts
                    .as_ref()
                    .and_then(|a| a["files"].as_array())
                    .is_some_and(|files| {
                        !files.is_empty()
                            && files.iter().all(|file| {
                                file["error"]
                                    .as_str()
                                    .is_some_and(|error| error.starts_with("Access denied:"))
                            })
                    }),
                _ => false,
            };
            if denied {
                return Ok(structured_tool_error_result_with_side_effect(
                    call_id,
                    "worker_path_out_of_scope",
                    "The requested path is outside this worker's file scope.",
                    serde_json::json!({
                        "tool": name,
                        "recovery": "Use relative paths inside the assigned workspace or an explicitly linked reference via file readers. A shell cannot extend scope. If absent, return the missing path to the parent for a scoped handoff. Do not repeat this path."
                    }),
                    false,
                    ToolSideEffect::NotStarted,
                    None,
                ));
            }
        }
        let needs_error_contract = public_control
            && result
                .as_ref()
                .map_or(true, |result| result.is_error && result.artifacts.is_none());
        let mut result = normalize_tool_execution_result(
            call_id,
            name,
            || self.model_definition(tool).parameters,
            result,
        );
        if needs_error_contract {
            result = self.public_control_error_contract(result, false);
        }
        if let Some(boundary) = &self.panel_boundary {
            if let Some(workflow) = boundary
                .workflow()
                .filter(|_| !result.is_error && parsed_arguments["action"] == "observe")
            {
                workflow.observed(ctx.db, tool, result.artifacts.as_ref())?;
            }
            boundary.finish(
                ctx.db,
                name,
                &parsed_arguments,
                !result.is_error
                    && crate::nexa_mode::hybrid::has_evidence(name, result.artifacts.as_ref()),
            )?;
        }
        if let Some(rules) = rules.filter(|_| rules_pending) {
            let guidance = format!(
                "\n\n{}\nWorkspace rules revision: {}",
                rules.prompt(),
                rules.revision
            );
            if let Some(artifacts) = result
                .artifacts
                .get_or_insert_with(|| serde_json::json!({}))
                .as_object_mut()
            {
                artifacts.insert("workspaceRules".into(), serde_json::to_value(&rules)?);
                if let Some(output) = artifacts
                    .get_mut(ToolResult::OUTPUT_ARTIFACT_KEY)
                    .and_then(serde_json::Value::as_object_mut)
                {
                    for field in ["llmContent", "displayContent"] {
                        if let Some(serde_json::Value::String(content)) = output.get_mut(field) {
                            content.push_str(&guidance);
                        }
                    }
                }
            }
            result.content.push_str(&guidance);
        }
        if result
            .artifacts
            .as_ref()
            .and_then(|value| value.get("fileChangeTracking"))
            .and_then(serde_json::Value::as_str)
            .is_some_and(|tracking| matches!(tracking, "untracked" | "unavailable"))
        {
            if let Some(scope) = &file_changes {
                scope.mark_partial(call_id);
            }
        }
        // Until another native writer records exact committed bytes, do not
        // present a mixed turn as fully covered merely because one tool did.
        let records_native_changes = matches!(
            name,
            "create_file" | "edit_file" | "write_note" | "run_shell"
        );
        if !records_native_changes
            && (tool.categories().contains(&ToolCategory::FileSystem)
                || matches!(name, "download_asset" | "generate_image"))
            && tool.access_profile(&parsed_arguments).can_write
        {
            if let Some(scope) = &file_changes {
                scope.mark_partial(call_id);
            }
        }
        Ok(result)
    }

    pub(crate) fn prepare_invocation_for_scheduling(
        &self,
        name: &str,
        call_id: &str,
        arguments: &str,
    ) -> (ToolInvocation, Option<ToolResult>) {
        match self.prepare_execution(name, call_id, arguments) {
            Ok(prepared) => {
                let mut invocation =
                    self.build_invocation(call_id, prepared.tool.name(), prepared.arguments);
                invocation.wait_for_previous = prepared.wait_for_previous;
                (invocation, None)
            }
            Err(error) => (
                self.build_invocation(
                    call_id,
                    name,
                    parse_tool_arguments_value(arguments).unwrap_or_default(),
                ),
                Some(error),
            ),
        }
    }

    #[cfg(test)]
    pub(crate) fn argument_error_for_scheduling(
        &self,
        name: &str,
        call_id: &str,
        arguments: &str,
    ) -> Option<ToolResult> {
        self.prepare_execution(name, call_id, arguments).err()
    }

    fn prepare_execution<'a>(
        &'a self,
        name: &str,
        call_id: &str,
        arguments: &str,
    ) -> Result<PreparedToolExecution<'a>, ToolResult> {
        let prepared = self.prepare_execution_inner(name, call_id, arguments);
        if name == unified_control::TOOL_NAME {
            prepared.map_err(|result| self.public_control_error_contract(result, true))
        } else {
            prepared
        }
    }

    fn public_control_error_contract(&self, result: ToolResult, admission: bool) -> ToolResult {
        let Some(contract) = result
            .artifacts
            .as_ref()
            .and_then(|value| serde_json::from_value::<ToolContractError>(value.clone()).ok())
        else {
            return result;
        };
        let parameters = self
            .definition(unified_control::TOOL_NAME)
            .map(|definition| definition.parameters)
            .unwrap_or_else(|| serde_json::json!({"type":"object","required":["action","target"]}));
        let mut expected =
            serde_json::json!({"tool":unified_control::TOOL_NAME,"arguments":parameters});
        if let Some(recovery) = contract.expected_format.get("recovery") {
            expected["recovery"] = recovery.clone();
        }
        let message = match contract.message.split_once(':') {
            Some((prefix, detail)) if unified_control::is_backend(prefix) => {
                format!("computer_use:{detail}")
            }
            _ => contract.message,
        };
        build_structured_tool_error_result(
            &result.call_id,
            contract.code,
            message,
            expected,
            contract.retryable,
            if admission {
                Some(ToolSideEffect::NotStarted)
            } else {
                contract.side_effect
            },
            if admission {
                Some(false)
            } else {
                contract.observation_consumed
            },
        )
    }

    fn prepare_execution_inner<'a>(
        &'a self,
        name: &str,
        call_id: &str,
        arguments: &str,
    ) -> Result<PreparedToolExecution<'a>, ToolResult> {
        if name == unified_control::TOOL_NAME {
            if let Some(definition) = self.definition(name) {
                let schema = definition.parameters;
                if let Err(error) = enforce_tool_arg_limit(name, arguments) {
                    return Err(tool_contract_error_result(
                        call_id,
                        "tool_arguments_too_large",
                        error.to_string(),
                        schema,
                    ));
                }
                let normalized = normalize_tool_arguments(name, arguments, &schema).map_err(
                    |(code, message)| {
                        tool_contract_error_result(
                            call_id,
                            code,
                            format!("{name}: {message}"),
                            schema.clone(),
                        )
                    },
                )?;
                let routed = unified_control::route_call(name, &normalized)
                    .map_err(|message| {
                        tool_contract_error_result(
                            call_id,
                            "invalid_control_target",
                            message,
                            schema.clone(),
                        )
                    })?
                    .expect("unified tool must resolve one backend");
                if self.get(routed.tool_name).is_none() {
                    return Err(tool_contract_error_result(call_id, "control_backend_unavailable",
                        "The requested operation is not available in this tool scope. Use only the target kinds and actions advertised by computer_use.", schema));
                }
                // Reuse exact backend validation and the same registered instance.
                return self.prepare_execution(
                    routed.tool_name,
                    call_id,
                    &routed.arguments.to_string(),
                );
            }
        }
        let Some(tool) = self.get(name) else {
            let suggestions = nearest_tool_names(name, &self.model_tool_names());
            let suffix = if suggestions.is_empty() {
                String::new()
            } else {
                format!(" Did you mean: {}?", suggestions.join(", "))
            };
            return Err(structured_tool_error_result(
                call_id,
                "unknown_tool",
                format!("Unknown tool '{name}'.{suffix}"),
                serde_json::json!({
                    "tool": suggestions.first(),
                    "availableSuggestions": suggestions,
                    "recovery": "use an exact registered tool name; use tool_search when the needed capability is not currently visible"
                }),
                true,
            ));
        };

        if let Err(error) = enforce_tool_arg_limit(name, arguments) {
            return Err(structured_tool_error_result(
                call_id,
                "tool_arguments_too_large",
                error.to_string(),
                serde_json::json!({
                    "tool": name,
                    "arguments": tool.definition().parameters,
                    "recovery": "split the request into smaller resumable calls or move large generated input to a declared stdin/file resource channel"
                }),
                true,
            ));
        }

        let schema = tool.definition().parameters;
        let normalized = normalize_tool_arguments(name, arguments, &schema);
        // Keep direct-command compatibility for old transcripts. Every
        // rejected shape must receive the isolated contract, never the host's.
        let normalized = if self.worker_workspace && name == run_shell_contract::TOOL_NAME {
            let args = normalized
                .map_err(|_| "Invalid isolated check arguments.")
                .and_then(|mut args| {
                    run_shell_tool::normalize_worker_check(&mut args)?;
                    Ok(args)
                });
            Ok(args.map_err(|reason| {
                structured_tool_error_result_with_side_effect(
                    call_id,
                    "invalid_worker_shell_arguments",
                    reason,
                    serde_json::json!({"arguments": self.model_definition(tool).parameters,
                    "recovery": run_shell_contract::WORKER_GUIDANCE}),
                    true,
                    ToolSideEffect::NotStarted,
                    None,
                )
            })?)
        } else {
            normalized
        };
        match normalized {
            Ok(mut arguments) => {
                let wait_for_previous = invocation_waits_for_previous(&arguments);
                // Strip the registry-added control before handler validation, permissions
                // and dispatch. A connector can own this name in its native schema.
                if arguments.get("wait_for_previous").is_some()
                    && tool.parameters_schema()["properties"]
                        .get("wait_for_previous")
                        .is_none()
                    && schema["properties"].get("wait_for_previous").is_some()
                {
                    arguments
                        .as_object_mut()
                        .expect("normalized object")
                        .remove("wait_for_previous");
                }
                if name == "manage_skill" {
                    if let Err(error) = manage_skill_tool::validate_arguments(&arguments) {
                        return Err(tool_contract_error_result(
                            call_id,
                            "invalid_skill_install_arguments",
                            error.to_string(),
                            schema,
                        ));
                    }
                }
                if name == "code_review" {
                    if let Err(error) = code_review_tool::validate_arguments(&arguments.to_string())
                    {
                        return Err(tool_contract_error_result(
                            call_id,
                            "invalid_code_review_arguments",
                            error.to_string(),
                            schema,
                        ));
                    }
                }
                if name == "mcp_context" {
                    if let Err(error) = mcp_context_tool::validate_arguments(&arguments.to_string())
                    {
                        return Err(tool_contract_error_result(
                            call_id,
                            "invalid_mcp_content_arguments",
                            error.to_string(),
                            schema,
                        ));
                    }
                }
                if name == "run_shell" {
                    let program = arguments
                        .get("program")
                        .and_then(serde_json::Value::as_str)
                        .or_else(|| {
                            arguments
                                .get("command")
                                .and_then(serde_json::Value::as_str)
                                .and_then(|command| command.split_whitespace().next())
                        });
                    if let Some(target) = program.and_then(|program| self.get(program)) {
                        return Err(structured_tool_error_result(call_id, "shell_tool_intent_mismatch",
                            format!("'{}' is a registered tool, not a shell command. Call it directly with its own arguments. No process was started.", target.name()),
                            serde_json::json!({"tool": target.name(), "parameters": target.definition().parameters}), true));
                    }
                }
                Ok(PreparedToolExecution {
                    tool,
                    arguments,
                    wait_for_previous,
                })
            }
            Err((code, message)) => {
                if let Ok(mut value) = parse_tool_arguments_value(arguments) {
                    normalize_tool_argument_value(&mut value, &schema);
                    if let Some(error) = file_tool_contract::argument_error(name, call_id, &value) {
                        return Err(error);
                    }
                }
                Err(structured_tool_error_result_with_side_effect(
                    call_id,
                    code,
                    format!("{name}: {message}"),
                    schema,
                    true,
                    ToolSideEffect::NotStarted,
                    None,
                ))
            }
        }
    }
}

fn strip_json_code_fence(arguments: &str) -> Cow<'_, str> {
    let trimmed = arguments.trim();
    let Some(header_end) = trimmed.find('\n') else {
        return Cow::Borrowed(trimmed);
    };
    let header = trimmed[..header_end].trim_end_matches('\r').trim();
    if !matches!(header, "```" | "```json" | "```JSON") || !trimmed.ends_with("```") {
        return Cow::Borrowed(trimmed);
    }
    Cow::Borrowed(trimmed[header_end + 1..trimmed.len() - 3].trim())
}

pub(crate) fn parse_tool_arguments_value(
    arguments: &str,
) -> Result<serde_json::Value, serde_json::Error> {
    serde_json::from_str(strip_json_code_fence(arguments).as_ref())
}

fn camel_to_snake_case(value: &str) -> String {
    let mut normalized = String::with_capacity(value.len() + 4);
    for (index, ch) in value.chars().enumerate() {
        if ch.is_ascii_uppercase() {
            if index > 0 {
                normalized.push('_');
            }
            normalized.push(ch.to_ascii_lowercase());
        } else {
            normalized.push(ch);
        }
    }
    normalized
}

fn snake_to_camel_case(value: &str) -> String {
    let mut normalized = String::with_capacity(value.len());
    let mut uppercase_next = false;
    for ch in value.chars() {
        if ch == '_' {
            uppercase_next = true;
        } else if uppercase_next {
            normalized.push(ch.to_ascii_uppercase());
            uppercase_next = false;
        } else {
            normalized.push(ch);
        }
    }
    normalized
}

fn normalize_property_aliases(value: &mut serde_json::Value, schema: &serde_json::Value) {
    match value {
        serde_json::Value::Object(object) => {
            let Some(properties) = schema
                .get("properties")
                .and_then(serde_json::Value::as_object)
            else {
                return;
            };
            let keys = object.keys().cloned().collect::<Vec<_>>();
            for key in keys {
                if properties.contains_key(&key) {
                    continue;
                }
                let snake = camel_to_snake_case(&key);
                let camel = snake_to_camel_case(&key);
                let canonical = if properties.contains_key(&snake) {
                    Some(snake)
                } else if properties.contains_key(&camel) {
                    Some(camel)
                } else {
                    None
                };
                let Some(canonical) = canonical else {
                    continue;
                };
                if object.contains_key(&canonical) {
                    continue;
                }
                if let Some(value) = object.remove(&key) {
                    object.insert(canonical, value);
                }
            }
            for (field, field_schema) in properties {
                if let Some(field_value) = object.get_mut(field) {
                    normalize_property_aliases(field_value, field_schema);
                }
            }
        }
        serde_json::Value::Array(items) => {
            if let Some(item_schema) = schema.get("items") {
                for item in items {
                    normalize_property_aliases(item, item_schema);
                }
            }
        }
        _ => {}
    }
}

fn coerce_unambiguous_property_values(value: &mut serde_json::Value, schema: &serde_json::Value) {
    match value {
        serde_json::Value::Object(object) => {
            let Some(properties) = schema
                .get("properties")
                .and_then(serde_json::Value::as_object)
            else {
                return;
            };

            for (field, field_schema) in properties {
                let Some(field_value) = object.get_mut(field) else {
                    continue;
                };
                let expected = field_schema.get("type").and_then(serde_json::Value::as_str);
                if let Some(encoded) = field_value.as_str().map(str::trim) {
                    let replacement = match expected {
                        Some("integer") => encoded
                            .parse::<i64>()
                            .ok()
                            .map(serde_json::Value::from)
                            .or_else(|| encoded.parse::<u64>().ok().map(serde_json::Value::from)),
                        Some("number") => encoded
                            .parse::<f64>()
                            .ok()
                            .filter(|value| value.is_finite())
                            .and_then(serde_json::Number::from_f64)
                            .map(serde_json::Value::Number),
                        Some("boolean") if encoded.eq_ignore_ascii_case("true") => {
                            Some(serde_json::Value::Bool(true))
                        }
                        Some("boolean") if encoded.eq_ignore_ascii_case("false") => {
                            Some(serde_json::Value::Bool(false))
                        }
                        _ => None,
                    };
                    if let Some(replacement) = replacement {
                        *field_value = replacement;
                    }
                }

                if let (Some(actual), Some(allowed)) = (
                    field_value.as_str(),
                    field_schema
                        .get("enum")
                        .and_then(serde_json::Value::as_array),
                ) {
                    if let Some(canonical) = allowed.iter().find_map(|candidate| {
                        candidate
                            .as_str()
                            .filter(|candidate| candidate.eq_ignore_ascii_case(actual))
                    }) {
                        *field_value = serde_json::Value::String(canonical.to_string());
                    }
                }
                coerce_unambiguous_property_values(field_value, field_schema);
            }
        }
        serde_json::Value::Array(items) => {
            if let Some(item_schema) = schema.get("items") {
                for item in items {
                    coerce_unambiguous_property_values(item, item_schema);
                }
            }
        }
        _ => {}
    }
}

fn normalize_tool_argument_value(value: &mut serde_json::Value, schema: &serde_json::Value) {
    normalize_property_aliases(value, schema);
    coerce_unambiguous_property_values(value, schema);
}

fn json_value_matches_type(value: &serde_json::Value, expected: &str) -> bool {
    match expected {
        "null" => value.is_null(),
        "boolean" => value.is_boolean(),
        "object" => value.is_object(),
        "array" => value.is_array(),
        "number" => value.is_number(),
        "integer" => value.as_i64().is_some() || value.as_u64().is_some(),
        "string" => value.is_string(),
        _ => true,
    }
}

fn schema_required_fields(schema: &serde_json::Value) -> Vec<&str> {
    schema
        .get("required")
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(serde_json::Value::as_str)
        .collect()
}

fn object_matches_schema_properties(
    object: &serde_json::Map<String, serde_json::Value>,
    schema: &serde_json::Value,
) -> bool {
    if let Some(expected) = schema.get("type").and_then(serde_json::Value::as_str) {
        if expected != "object" {
            return false;
        }
    }
    let Some(properties) = schema
        .get("properties")
        .and_then(serde_json::Value::as_object)
    else {
        return true;
    };
    properties.iter().all(|(field, field_schema)| {
        let Some(value) = object.get(field) else {
            return true;
        };
        field_schema
            .get("type")
            .and_then(serde_json::Value::as_str)
            .is_none_or(|expected| json_value_matches_type(value, expected))
            && field_schema
                .get("enum")
                .and_then(serde_json::Value::as_array)
                .is_none_or(|allowed| allowed.contains(value))
            && field_schema
                .get("const")
                .is_none_or(|expected| expected == value)
    })
}

fn object_matches_schema_branch(
    object: &serde_json::Map<String, serde_json::Value>,
    schema: &serde_json::Value,
) -> bool {
    schema_required_fields(schema)
        .iter()
        .all(|field| object.contains_key(*field))
        && object_matches_schema_properties(object, schema)
}

fn schema_branch_is_locally_decidable(schema: &serde_json::Value) -> bool {
    let Some(branch) = schema.as_object() else {
        return false;
    };
    if !branch
        .keys()
        .all(|key| matches!(key.as_str(), "type" | "properties" | "required"))
    {
        return false;
    }
    if let Some(branch_type) = branch.get("type") {
        if branch_type.as_str() != Some("object") {
            return false;
        }
    }
    if branch.get("required").is_some_and(|required| {
        required
            .as_array()
            .is_none_or(|fields| fields.iter().any(|field| !field.is_string()))
    }) {
        return false;
    }
    branch.get("properties").is_none_or(|properties| {
        properties.as_object().is_some_and(|properties| {
            properties.values().all(|property| {
                property.as_object().is_some_and(|property| {
                    property
                        .keys()
                        .all(|key| matches!(key.as_str(), "type" | "enum" | "const"))
                        && property
                            .get("type")
                            .is_none_or(serde_json::Value::is_string)
                        && property.get("enum").is_none_or(serde_json::Value::is_array)
                })
            })
        })
    })
}

fn top_level_argument_issue(
    value: &serde_json::Value,
    schema: &serde_json::Value,
) -> Option<(&'static str, String)> {
    let object = value.as_object()?;
    if schema.get("additionalProperties") == Some(&serde_json::Value::Bool(false))
        && schema.get("patternProperties").is_none()
    {
        let properties = schema
            .get("properties")
            .and_then(serde_json::Value::as_object);
        let unknown = object
            .keys()
            .filter(|key| properties.is_none_or(|properties| !properties.contains_key(*key)))
            .collect::<Vec<_>>();
        if !unknown.is_empty() {
            return Some(("unknown_tool_arguments", format!(
                "Unsupported argument(s): {}. Use only fields declared by this tool; do not mix another tool's arguments or nest a tool-call envelope inside arguments. No operation was performed.",
                unknown.iter().map(|key| key.as_str()).collect::<Vec<_>>().join(", ")
            )));
        }
    }
    if let Some(required) = schema.get("required").and_then(serde_json::Value::as_array) {
        let missing = required
            .iter()
            .filter_map(serde_json::Value::as_str)
            .filter(|field| !object.contains_key(*field))
            .collect::<Vec<_>>();
        if !missing.is_empty() {
            return Some((
                "missing_required_arguments",
                format!("Missing required tool argument(s): {}", missing.join(", ")),
            ));
        }
    }

    let properties = schema.get("properties")?.as_object()?;
    for (field, field_value) in object {
        let Some(field_schema) = properties.get(field) else {
            continue;
        };
        if let Some(expected) = field_schema.get("type").and_then(serde_json::Value::as_str) {
            if !json_value_matches_type(field_value, expected) {
                return Some((
                    "invalid_argument_type",
                    format!("Tool argument '{field}' must be {expected}"),
                ));
            }
        }
        if let Some(allowed) = field_schema
            .get("enum")
            .and_then(serde_json::Value::as_array)
        {
            if !allowed.contains(field_value) {
                return Some((
                    "invalid_argument_value",
                    format!(
                        "Tool argument '{field}' must be one of: {}",
                        allowed
                            .iter()
                            .map(serde_json::Value::to_string)
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                ));
            }
        }
    }

    if let Some(variants) = schema.get("oneOf").and_then(serde_json::Value::as_array) {
        if variants.is_empty() || !variants.iter().all(schema_branch_is_locally_decidable) {
            return None;
        }
        let matching = variants
            .iter()
            .filter(|variant| object_matches_schema_branch(object, variant))
            .count();
        if matching == 1 {
            return None;
        }
        if matching == 0 {
            let property_candidates = variants
                .iter()
                .filter(|variant| object_matches_schema_properties(object, variant))
                .collect::<Vec<_>>();
            if property_candidates.len() == 1 {
                let missing = schema_required_fields(property_candidates[0])
                    .into_iter()
                    .filter(|field| !object.contains_key(*field))
                    .collect::<Vec<_>>();
                if !missing.is_empty() {
                    return Some((
                        "missing_required_arguments",
                        format!("Missing required tool argument(s): {}", missing.join(", ")),
                    ));
                }
            }
            return Some((
                "invalid_arguments_shape",
                "Tool arguments must match exactly one supported argument shape.".to_string(),
            ));
        }
        return Some((
            "invalid_arguments_shape",
            format!(
                "Tool arguments matched {matching} mutually exclusive argument shapes; expected exactly one."
            ),
        ));
    }
    None
}

fn normalize_tool_arguments(
    tool_name: &str,
    arguments: &str,
    schema: &serde_json::Value,
) -> Result<serde_json::Value, (&'static str, String)> {
    let payload = strip_json_code_fence(arguments);
    let mut value = match serde_json::from_str::<serde_json::Value>(payload.as_ref()) {
        Ok(value) => value,
        Err(error) => {
            return Err((
                "invalid_arguments_json",
                format!(
                    "Tool arguments must be one JSON object: {error}. Remove prose/code fences and retry with only schema fields."
                ),
            ));
        }
    };
    if !value.is_object() {
        return Err((
            "invalid_arguments_shape",
            "Tool arguments must be a JSON object.".to_string(),
        ));
    }
    normalize_tool_argument_value(&mut value, schema);
    if tool_name == "nexa_desktop"
        || (tool_name == unified_control::TOOL_NAME && schema["properties"].get("target").is_none())
    {
        unified_control::normalize_desktop_launch(&mut value)
            .map_err(|message| ("invalid_desktop_launch", message.to_owned()))?;
    }
    if tool_name == unified_control::TOOL_NAME && value.get("control").is_some() {
        return Err(("unbound_control", unified_control::UNBOUND_CONTROL.into()));
    }
    if tool_name == unified_control::TOOL_NAME {
        unified_control::normalize_phone_coordinates(&mut value)
            .map_err(|message| ("invalid_phone_coordinates", message.into()))?;
    }
    if tool_name == "browser_session"
        || (tool_name == unified_control::TOOL_NAME
            && value
                .pointer("/target/kind")
                .and_then(serde_json::Value::as_str)
                == Some("browser"))
    {
        unified_control::normalize_browser_coordinates(&mut value, schema)
            .map_err(|message| ("invalid_browser_coordinates", message))?;
    }
    if tool_name == "manage_skill" {
        manage_skill_tool::omit_inactive_install_defaults(&mut value);
    }
    if let Some(issue) = file_tool_contract::argument_issue(tool_name, &value) {
        return Err((issue.code, issue.message));
    }
    if tool_name == "run_shell" {
        if let Some(message) = run_shell_contract::argument_issue(&value) {
            return Err(("invalid_run_shell_arguments", message));
        }
    }
    // Workspace isolation adds this private field after model generation. It is
    // not advertised as a model parameter and must survive runtime validation.
    let internal_sandbox = if tool_name == "run_shell" {
        value
            .as_object_mut()
            .and_then(|object| object.remove("_nexaIsolationSandbox"))
    } else {
        None
    };
    if let Some((code, mut message)) = top_level_argument_issue(&value, schema) {
        if code == "unknown_tool_arguments" {
            if let Some(help) = unified_control::press_argument_help(tool_name, &value) {
                message.push_str(help);
            }
        }
        return Err((code, message));
    }
    if tool_name == "computer_observe" {
        computer_use_tool::validate_window_title_scope(&value)
            .map_err(|message| ("invalid_window_title_scope", message.into()))?;
    }
    if let Some(sandbox) = internal_sandbox {
        value["_nexaIsolationSandbox"] = sandbox;
    }
    Ok(value)
}

fn nearest_tool_names(requested: &str, available: &[String]) -> Vec<String> {
    let mut scored = available
        .iter()
        .map(|name| (levenshtein(requested, name), name.clone()))
        .collect::<Vec<_>>();
    scored.sort_by(|(left_score, left_name), (right_score, right_name)| {
        left_score.cmp(right_score).then(left_name.cmp(right_name))
    });
    scored.into_iter().take(3).map(|(_, name)| name).collect()
}

fn levenshtein(left: &str, right: &str) -> usize {
    let right_chars = right.chars().collect::<Vec<_>>();
    let mut previous = (0..=right_chars.len()).collect::<Vec<_>>();
    for (left_index, left_char) in left.chars().enumerate() {
        let mut current = vec![left_index + 1];
        for (right_index, right_char) in right_chars.iter().enumerate() {
            current.push(
                (current[right_index] + 1)
                    .min(previous[right_index + 1] + 1)
                    .min(previous[right_index] + usize::from(left_char != *right_char)),
            );
        }
        previous = current;
    }
    previous[right_chars.len()]
}

fn core_error_contract(error: &CoreError) -> (&'static str, bool) {
    match error {
        CoreError::InvalidInput(_) | CoreError::Serialization(_) | CoreError::Parse(_) => {
            ("invalid_tool_request", true)
        }
        CoreError::NotFound(_) => ("resource_not_found", true),
        CoreError::RateLimited { .. }
        | CoreError::TransientLlm(_)
        | CoreError::StreamIncomplete(_) => ("transient_tool_failure", true),
        CoreError::Cancelled(_) => ("tool_cancelled", false),
        CoreError::Io(_) | CoreError::Database(_) | CoreError::Internal(_) => {
            ("tool_runtime_failure", true)
        }
        _ => ("tool_execution_failed", true),
    }
}

fn conservative_unstructured_computer_failure(
    call_id: &str,
    schema: serde_json::Value,
) -> ToolResult {
    structured_tool_error_result_with_side_effect(
        call_id,
        "computer_action_uncertain",
        "Computer control violated its typed failure contract. Effect may have occurred; sensitive details were omitted and the action must not be blindly retried.",
        serde_json::json!({
            "tool": "computer_control",
            "arguments": schema,
            "recovery": "inspect fresh visual state or ask the user; do not blindly retry"
        }),
        false,
        ToolSideEffect::MayHaveOccurred,
        None,
    )
}

fn normalize_tool_execution_result(
    call_id: &str,
    tool_name: &str,
    schema: impl FnOnce() -> serde_json::Value,
    result: Result<ToolResult, CoreError>,
) -> ToolResult {
    match result {
        Ok(result) if result.is_error && result.artifacts.is_none() => {
            let schema = schema();
            if tool_name == "computer_control" {
                tracing::error!(
                    tool = tool_name,
                    "computer control returned an unstructured failure"
                );
                return conservative_unstructured_computer_failure(call_id, schema);
            }
            // Unstructured text cannot prove that an operation is safe to replay.
            let (code, retryable) = ("tool_execution_failed", false);
            structured_tool_error_result(
                call_id,
                code,
                result.content,
                serde_json::json!({
                    "tool": tool_name,
                    "arguments": schema,
                    "recovery": if retryable {
                        "correct the smallest failing field or precondition, then retry once if the operation is still needed"
                    } else {
                        "do not retry until permission, cancellation, or user intent changes"
                    }
                }),
                retryable,
            )
        }
        Ok(result) => result,
        Err(error) => {
            let schema = schema();
            if tool_name == "computer_control" {
                tracing::error!(
                    tool = tool_name,
                    error = %error,
                    "computer control escaped its typed failure projection"
                );
                return conservative_unstructured_computer_failure(call_id, schema);
            }
            let (code, retryable) = core_error_contract(&error);
            let message = format!("{tool_name} failed: {error}");
            structured_tool_error_result(
                call_id,
                code,
                message,
                serde_json::json!({
                    "tool": tool_name,
                    "arguments": schema,
                    "recovery": if retryable {
                        "inspect the structured code, repair arguments or runtime preconditions, and retry once with a materially corrected call"
                    } else {
                        "stop and wait for user intent or permissions to change"
                    }
                }),
                retryable,
            )
        }
    }
}

fn plan_mode_allows_tool(name: &str, access: &ToolAccessProfile) -> bool {
    if name == "mcp_tool" || name.starts_with("mcp__") {
        return false;
    }

    if matches!(
        name,
        "run_shell"
            | "project_tool"
            | "computer_control"
            | "desktop_automation"
            | "browser_evidence_capture"
            | "download_asset"
            | "generate_image"
            | "synthesize_speech"
            | "generate_video"
            | "prepare_document_tools"
            | "update_plan"
            | "update_goal"
            | "record_verification"
            | "spawn_subagent"
            | "spawn_subagent_batch"
            | "judge_subagent_results"
    ) {
        return false;
    }

    access.can_read && !access.can_write && !access.can_execute && !access.needs_approval
}

/// Generic argument-size guard shared by all execute paths.
///
/// `run_shell` has its own stricter per-arg + total limits, so it's skipped
/// here. Plain-text mutation tools need room for exact old/new snippets, so
/// they get a much larger cap while read/search tools keep the tighter guard.
fn enforce_tool_arg_limit(name: &str, arguments: &str) -> Result<(), CoreError> {
    let Some(max_bytes) = tool_arg_limit_bytes(name) else {
        return Ok(());
    };
    let arg_size = arguments.len();
    if arg_size > max_bytes {
        let lower = name.to_ascii_lowercase();
        let guidance = if lower == "manage_skill" || lower.contains("manage_skill") {
            "Keep SKILL.md and its declared resource bundle within the owner safety envelope; use the filesystem importer for exceptionally large binary assets."
        } else if max_bytes == MAX_TOOL_CALL_ARGUMENT_BYTES {
            "Split very large rewrites into smaller targeted edits, or use run_shell stdin for bulk generated content."
        } else {
            "For document editing with large content, use a file mutation tool for plain text or run_shell with the doc-script-editor skill for rich document formats."
        };
        return Err(CoreError::InvalidInput(format!(
            "Tool arguments exceed {} KB ({} bytes). {}",
            max_bytes / 1024,
            arg_size,
            guidance,
        )));
    }
    Ok(())
}

fn tool_arg_limit_bytes(name: &str) -> Option<usize> {
    const DEFAULT_MAX_TOOL_ARG_BYTES: usize = 256 * 1024;
    const MAX_SKILL_PROPOSAL_ARG_BYTES: usize = 16 * 1024 * 1024;

    let lower = name.to_ascii_lowercase();
    if lower == "run_shell" {
        return None;
    }
    if lower == "manage_skill" || lower.contains("manage_skill") {
        // A reviewed proposal may contain a large SKILL.md plus JSON escaping
        // overhead and bundled resources. Retain a transport guard, but do not
        // let the generic search-tool cap block valid skill packages.
        return Some(MAX_SKILL_PROPOSAL_ARG_BYTES);
    }
    if matches!(
        lower.as_str(),
        "edit_file" | "create_file" | "write_note" | "apply_patch"
    ) || lower.contains("edit_file")
        || lower.contains("create_file")
        || lower.contains("write_note")
        || lower.contains("apply_patch")
    {
        return Some(MAX_TOOL_CALL_ARGUMENT_BYTES);
    }
    Some(DEFAULT_MAX_TOOL_ARG_BYTES)
}

// ---------------------------------------------------------------------------
// Default registry builder
// ---------------------------------------------------------------------------

/// Build the default tool registry with all built-in tools.
pub fn default_tool_registry() -> ToolRegistry {
    let mut registry = ToolRegistry::new();
    registry.register(Box::new(search_tool::SearchTool));
    registry.register(Box::new(activity_tool::ActivityObserveTool));
    registry.register(Box::new(appearance_tool::AppearanceTool));
    registry.register(Box::new(tool_search_tool::ToolSearchTool));
    registry.register(Box::new(glob_files_tool::GlobFilesTool));
    registry.register(Box::new(search_files_tool::SearchFilesTool));
    registry.register(Box::new(code_intelligence_tool::CodeIntelligenceTool));
    registry.register(Box::new(project_tool::ProjectTool));
    registry.register(Box::new(workspace_rules_tool::WorkspaceRulesTool));
    registry.register(Box::new(code_review_tool::CodeReviewTool));
    registry.register(Box::new(playbook_tool::PlaybookTool));
    registry.register(Box::new(
        prepare_document_tools_tool::PrepareDocumentToolsTool,
    ));
    registry.register(Box::new(file_tool::FileTool));
    registry.register(Box::new(read_files_tool::ReadFilesTool));
    registry.register(Box::new(summarize_tool::RetrieveEvidenceTool));
    registry.register(Box::new(list_sources_tool::ListSourcesTool));
    registry.register(Box::new(list_documents_tool::ListDocumentsTool));
    registry.register(Box::new(list_dir_tool::ListDirTool));
    registry.register(Box::new(chunk_context_tool::ChunkContextTool));
    registry.register(Box::new(fetch_url_tool::FetchUrlTool));
    registry.register(Box::new(web_search_tool::WebSearchTool));
    registry.register(Box::new(web_research_context_tool::WebResearchContextTool));
    #[cfg(feature = "headless-browser")]
    {
        registry.register(Box::new(browser_evidence_tool::BrowserEvidenceCaptureTool));
        registry.register(Box::new(browser_session_tool::BrowserSessionTool::default()));
    }
    registry.register(Box::new(download_asset_tool::DownloadAssetTool));
    registry.register(Box::new(write_note_tool::WriteNoteTool));
    registry.register(Box::new(search_playbooks_tool::SearchPlaybooksTool));
    registry.register(Box::new(edit_file_tool::EditFileTool));
    registry.register(Box::new(create_file_tool::CreateFileTool));
    registry.register(Box::new(submit_feedback_tool::SubmitFeedbackTool));
    registry.register(Box::new(document_info_tool::GetDocumentInfoTool));
    registry.register(Box::new(office_artifact_tool::OfficeArtifactTool));
    registry.register(Box::new(reindex_tool::ReindexTool));
    registry.register(Box::new(compare_tool::CompareTool));
    registry.register(Box::new(manage_source_tool::ManageSourceTool::default()));
    registry.register(Box::new(statistics_tool::GetStatisticsTool));
    registry.register(Box::new(date_search_tool::DateSearchTool));
    #[cfg(all(target_os = "windows", feature = "desktop-control"))]
    registry.register(Box::new(computer_use_tool::ComputerObserveTool));
    #[cfg(all(target_os = "linux", feature = "desktop-control"))]
    if let Ok(desktop) = computer_use_tool::x11_desktop::X11Desktop::connect() {
        registry.register(Box::new(computer_use_tool::ReadOnlyDesktopTool(desktop)));
    }
    #[cfg(all(target_os = "macos", feature = "desktop-control"))]
    if let Ok(desktop) = computer_use_tool::macos_desktop::MacDesktop::connect() {
        registry.register(Box::new(computer_use_tool::ReadOnlyDesktopTool(Arc::new(
            desktop,
        ))));
    }
    #[cfg(all(target_os = "windows", feature = "desktop-control"))]
    registry.register(Box::new(computer_use_tool::ComputerControlTool));
    registry.register(Box::new(desktop_automation_tool::DesktopAutomationTool));
    registry.register(Box::new(open_in_nexa_tool::OpenInNexaTool::default()));
    registry.register(Box::new(automation_tool::AutomationTool::default()));
    registry.register(Box::new(summarize_tool::SummarizeDocumentTool));
    registry.register(Box::new(update_plan_tool::UpdatePlanTool));
    registry.register(Box::new(conversation_goal_tool::GetGoalTool));
    registry.register(Box::new(conversation_goal_tool::UpdateGoalTool));
    registry.register(Box::new(record_verification_tool::RecordVerificationTool));
    registry.register(Box::new(request_user_input_tool::RequestUserInputTool));
    registry.register(Box::new(compile_tool::CompileTool));
    registry.register(Box::new(knowledge_graph_tool::KnowledgeGraphTool));
    registry.register(Box::new(health_check_tool::HealthCheckTool));
    registry.register(Box::new(image_generation_tool::GenerateImageTool));
    registry.register(Box::new(text_to_speech_tool::SynthesizeSpeechTool));
    registry.register(Box::new(system_one_tool::EvaluateDecisionsTool));
    #[cfg(feature = "ocr")]
    registry.register(Box::new(ocr_tool::ExtractImageTextTool));
    registry.register(Box::new(archive_output_tool::ArchiveOutputTool));
    registry.register(Box::new(related_concepts_tool::RelatedConceptsTool));
    registry.register(Box::new(run_shell_tool::RunShellTool));
    registry.register(Box::new(scratchpad_tool::UpdateScratchpadTool));
    registry.register(Box::new(context_history_tool::ContextHistoryTool::default()));
    registry.register(Box::new(session_search_tool::SessionSearchTool));
    registry.register(Box::new(persona_tool::PersonaTool));
    registry.register(Box::new(user_memory_tool::UserMemoryTool));
    registry.register(Box::new(project_memory_tool::ProjectMemoryTool));
    registry.register(Box::new(agent_memory_tool::AgentMemoryTool));
    registry.register(Box::new(manage_skill_tool::ManageSkillTool::Desktop));
    registry.register(Box::new(harness_dry_run_tool::HarnessDryRunTool));
    registry
}

#[cfg(test)]
mod tests {
    use async_trait::async_trait;

    use super::*;
    use crate::approval::ApprovalRisk;

    #[test]
    fn worker_shell_has_one_scoped_contract_before_approval_and_execution() {
        let root = tempfile::tempdir().unwrap();
        let parent = default_tool_registry();
        assert!(
            parent.definition("run_shell").unwrap().parameters["properties"]
                .get("command")
                .is_some()
        );
        let registry = parent
            .with_worker_workspace(
                crate::workspace::Workspace::validate(&[root
                    .path()
                    .to_string_lossy()
                    .into_owned()])
                .unwrap(),
            )
            .filtered_for_execution(&["run_shell".into()]);
        let scoped = registry.definition("run_shell").unwrap();
        assert_eq!(
            scoped.parameters["required"],
            serde_json::json!(["program", "args"])
        );
        for key in [
            "command",
            "shell",
            "background",
            "service_action",
            "activityId",
            "mode",
        ] {
            assert!(scoped.parameters["properties"].get(key).is_none(), "{key}");
        }
        assert_eq!(
            registry
                .definitions()
                .into_iter()
                .find(|t| t.name == "run_shell")
                .unwrap()
                .parameters,
            scoped.parameters
        );
        let (invocation, error) = registry.prepare_invocation_for_scheduling(
            "run_shell",
            "check",
            r#"{"command":"python -m pytest 'a b.py'"}"#,
        );
        assert!(error.is_none());
        assert_eq!(
            invocation.arguments,
            serde_json::json!({"program":"python","args":["-m","pytest","a b.py"],"mode":"sync"})
        );
        assert!(registry
            .argument_error_for_scheduling(
                "run_shell",
                "normalized",
                &invocation.arguments.to_string()
            )
            .is_none());
        for invalid in [
            r#"{"command":"pwd && ls"}"#,
            r#"{"command":"ls","shell":"bash"}"#,
            r#"{"program":"node","args":[1]}"#,
            r#"{"program":"pwd","mode":"async"}"#,
            r#"{"program":"ls","_nexaIsolationSandbox":{"worktreeRoot":"other"}}"#,
            r#"{"service_action":"wait","service_id":"host"}"#,
            r#"{"activityId":"host"}"#,
            "{}",
        ] {
            let error = registry
                .argument_error_for_scheduling("run_shell", "bad", invalid)
                .unwrap();
            let details = error.artifacts.unwrap();
            assert_eq!(details["code"], "invalid_worker_shell_arguments");
            assert_eq!(details["sideEffect"], "not_started");
            assert_eq!(details["expectedFormat"]["arguments"], scoped.parameters);
            assert!(error.content.contains(r#""program":"python3""#));
        }
    }

    #[tokio::test]
    async fn worker_auto_staging_keeps_parent_reads_out_of_shell_and_write_scope() {
        use crate::workspace::Workspace;
        use serde_json::json;
        let db = Database::open_memory().unwrap();
        let original = tempfile::tempdir().unwrap();
        let checkout = tempfile::tempdir().unwrap();
        let project = db
            .create_project(
                &serde_json::from_value(json!({
                    "name":"Unindexed folder", "workspaceRoots":[original.path()]
                }))
                .unwrap(),
            )
            .unwrap();
        let parent = db
            .create_conversation(
                &serde_json::from_value(json!({
                    "provider":"open_ai", "model":"test", "projectId":project.id
                }))
                .unwrap(),
            )
            .unwrap();
        let path = original.path().join("decomp.log");
        std::fs::write(&path, "original").unwrap();
        std::fs::write(checkout.path().join("decomp.log"), "checkout").unwrap();
        let registry = default_tool_registry()
            .with_worker_workspace(
                Workspace::validate(&[checkout.path().to_string_lossy().into_owned()]).unwrap(),
            )
            .with_worker_references(
                &parent.id,
                &[],
                db.conversation_workspace(&parent.id).unwrap(),
            );
        let call = async |tool: &str, input: serde_json::Value| {
            registry
                .execute(
                    tool,
                    ToolExecutionContext::new("worker", &input.to_string(), &db, &[]),
                )
                .await
        };
        assert!(call("list_dir", json!({"path":original.path()}))
            .await
            .unwrap()
            .content
            .contains("decomp.log"));
        assert!(call("read_file", json!({"path":path}))
            .await
            .unwrap()
            .content
            .contains("original"));
        assert!(call("read_file", json!({"path":"decomp.log"}))
            .await
            .unwrap()
            .content
            .contains("checkout"));
        let blocked = call(
            "edit_file",
            json!({"path":path, "old_str":"original","new_str":"changed"}),
        )
        .await;
        assert!(blocked.map_or(true, |r| r.is_error));
        let context = ToolExecutionContext {
            workspace: registry.workspace(),
            tool_registry: Some(&registry),
            ..ToolExecutionContext::new("check", "{}", &db, &[])
        };
        let shell_policy = file_access_policy_for_context(&context).unwrap();
        assert_eq!(shell_policy.sources.len(), 1);
        assert_eq!(
            shell_policy.sources[0].root_path,
            registry.workspace().unwrap().roots[0]
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "original");
        db.update_project(
            &project.id,
            &serde_json::from_value(json!({
                "workspaceRoots":[checkout.path()]
            }))
            .unwrap(),
        )
        .unwrap();
        assert!(call("read_file", json!({"path":path})).await.is_err());
    }

    #[tokio::test]
    async fn staged_worker_can_consult_only_its_linked_read_only_references() {
        let db = Database::open_memory().unwrap();
        let mut config = db.load_app_config().unwrap();
        config.tool_approval_mode = crate::approval::ToolApprovalMode::AllowAll;
        db.save_app_config(&config).unwrap();
        let chat = db
            .create_conversation(&crate::conversation::CreateConversationInput {
                provider: "test".into(),
                model: "test".into(),
                system_prompt: None,
                collection_context: None,
                project_id: None,
                persona_id: None,
            })
            .unwrap();
        let checkout = tempfile::tempdir().unwrap();
        let linked = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let source = |directory: &std::path::Path, title: &str| {
            let file = directory.join("reference.txt");
            std::fs::write(&file, title).unwrap();
            let source = db
                .add_source(crate::sources::CreateSourceInput {
                    root_path: directory.to_str().unwrap().into(),
                    include_globs: vec![],
                    exclude_globs: vec![],
                    watch_enabled: false,
                })
                .unwrap();
            let document = uuid::Uuid::new_v4().to_string();
            db.conn().execute("INSERT INTO documents (id,source_id,path,title,mime_type,file_size,modified_at,content_hash) VALUES (?1,?2,?3,?4,'text/plain',16,'2026-01-01','abc')",
                rusqlite::params![document,source.id,file.to_str(),title]).unwrap();
            (source.id, document, file)
        };
        let (source_a, doc_a, original) = source(linked.path(), "Reference A");
        let (source_b, doc_b, hidden) = source(other.path(), "Reference B");
        db.set_conversation_sources(&chat.id, std::slice::from_ref(&source_a))
            .unwrap();
        let scope = [source_a.clone(), source_b];
        let registry = default_tool_registry()
            .with_worker_workspace(
                crate::workspace::Workspace::validate(&[checkout.path().to_str().unwrap().into()])
                    .unwrap(),
            )
            .with_worker_references(&chat.id, &scope, None);
        let call = async |name: &str, args: serde_json::Value| {
            let args = args.to_string();
            registry
                .execute(
                    name,
                    ToolExecutionContext::new("test", &args, &db, &scope)
                        .with_conversation_id(Some(&chat.id)),
                )
                .await
        };
        let read = call("read_file", serde_json::json!({"path":original}))
            .await
            .unwrap();
        assert!(
            !read.is_error && read.content.contains("Reference A"),
            "{}",
            read.content
        );
        let blocked_batch = call("read_files", serde_json::json!({"paths":[hidden]}))
            .await
            .unwrap();
        let denied = blocked_batch.artifacts.unwrap();
        assert_eq!(denied["code"], "worker_path_out_of_scope");
        assert_eq!(denied["retryable"], false);
        let mixed = call(
            "read_files",
            serde_json::json!({"paths":[hidden, original]}),
        )
        .await
        .unwrap();
        assert!(!mixed.is_error && mixed.content.contains("Reference A"));
        let inherited = default_tool_registry()
            .with_workspace(registry.workspace.clone())
            .read_only_worker()
            .with_worker_references(&chat.id, &scope, None);
        let inherited_read = inherited
            .execute(
                "read_file",
                ToolExecutionContext::new(
                    "read",
                    &serde_json::json!({"path":original}).to_string(),
                    &db,
                    &scope,
                ),
            )
            .await
            .unwrap();
        assert!(inherited_read.content.contains("Reference A"));
        assert!(!inherited.contains("run_shell"));
        let blocked = call("read_file", serde_json::json!({"path":hidden})).await;
        assert!(blocked.map_or(true, |r| r.is_error));
        let info = call(
            "get_document_info",
            serde_json::json!({"document_id":doc_a}),
        )
        .await
        .unwrap();
        assert!(
            !info.is_error && info.content.contains("Reference A"),
            "{}",
            info.content
        );
        let hidden_info = call(
            "get_document_info",
            serde_json::json!({"document_id":doc_b}),
        )
        .await;
        assert!(hidden_info.map_or(true, |r| r.is_error || !r.content.contains("Reference B")));
        let blocked = call(
            "edit_file",
            serde_json::json!({"path":original,"old_str":"Reference A","new_str":"changed"}),
        )
        .await;
        assert!(blocked.map_or(true, |r| r.is_error));
        let edit = call(
            "create_file",
            serde_json::json!({"path":"draft.txt","content":"candidate"}),
        )
        .await
        .unwrap();
        assert!(!edit.is_error, "{}", edit.content);
        assert_eq!(
            std::fs::read_to_string(checkout.path().join("draft.txt")).unwrap(),
            "candidate"
        );
        assert_eq!(std::fs::read_to_string(&original).unwrap(), "Reference A");
        // Stand in for a document parser that finishes after the user unlinks
        // the source. Neither its model text nor its artifact may be released.
        struct UnlinkedDocument;
        #[async_trait]
        impl Tool for UnlinkedDocument {
            fn name(&self) -> &str {
                "get_document_info"
            }
            fn description(&self) -> &str {
                "Read a document while its source is unlinked"
            }
            fn parameters_schema(&self) -> serde_json::Value {
                serde_json::json!({"type":"object"})
            }
            async fn execute(
                &self,
                context: ToolExecutionContext<'_>,
            ) -> Result<ToolResult, CoreError> {
                context
                    .db
                    .set_conversation_sources(context.conversation_id.unwrap(), &[])?;
                Ok(ToolResult {
                    call_id: context.call_id.to_owned(),
                    content: "Reference A".into(),
                    is_error: false,
                    artifacts: Some(serde_json::json!({"excerpt":"Reference A"})),
                })
            }
        }
        let mut slow_reader = ToolRegistry::new()
            .with_worker_workspace(registry.workspace.clone().unwrap())
            .with_worker_references(&chat.id, &scope, None);
        slow_reader.register(Box::new(UnlinkedDocument));
        let changed = slow_reader
            .execute(
                "get_document_info",
                ToolExecutionContext::new("slow", "{}", &db, &scope)
                    .with_conversation_id(Some(&chat.id)),
            )
            .await;
        assert!(changed.is_err_and(|e| e.to_string().contains("access changed")));
        assert!(call("read_file", serde_json::json!({"path":original}))
            .await
            .map_or(true, |r| r.is_error));
        assert!(call(
            "search_knowledge_base",
            serde_json::json!({"query":"Reference","source_ids":[source_a]})
        )
        .await
        .is_err());
    }

    #[test]
    fn repair_receipts_for_empty_shell_and_misspelled_fields_are_actionable() {
        let registry = default_tool_registry();
        let shell = registry
            .argument_error_for_scheduling("run_shell", "empty", "{}")
            .unwrap();
        assert_eq!(
            shell.artifacts.as_ref().unwrap()["code"],
            "invalid_run_shell_arguments"
        );
        assert_eq!(
            shell.artifacts.as_ref().unwrap()["sideEffect"],
            "not_started"
        );
        assert!(shell
            .content
            .contains(r#"{"command":"git status --short"}"#));
        assert!(shell
            .content
            .contains(r#"{"program":"git","args":["status","--short"]}"#));
        assert!(shell.content.len() < 2000);
        let file = registry
            .argument_error_for_scheduling("read_file", "typo", r#"{"peth":"README.md"}"#)
            .unwrap();
        assert_eq!(
            file.artifacts.as_ref().unwrap()["code"],
            "unknown_tool_arguments"
        );
        assert!(
            file.content.contains("Expected input:") && file.content.contains("\"path\""),
            "{}",
            file.content
        );
    }

    #[test]
    fn tool_error_content_carries_the_actual_correction_contract() {
        let result = structured_tool_error_result(
            "call",
            "invalid_argument_type",
            "count must be an integer",
            serde_json::json!({"type":"object","properties":{"count":{"type":"integer"}}}),
            true,
        );
        assert!(result.content.contains("\"count\":{\"type\":\"integer\"}"));
        assert!(!result.content.contains("artifacts.expectedFormat"));
        let blocked = structured_tool_error_result(
            "call",
            "loop_guard_blocked",
            "repeated request",
            serde_json::json!({"recovery":"change strategy"}),
            false,
        );
        assert_eq!(blocked.artifacts.as_ref().unwrap()["retryable"], false);
        assert!(!blocked.content.contains("before calling the tool again"));
    }

    #[test]
    fn unstructured_tool_failure_cannot_authorize_an_automatic_retry() {
        let normalized = normalize_tool_execution_result(
            "call",
            "external_tool",
            || serde_json::json!({}),
            Ok(ToolResult {
                call_id: "call".into(),
                content: "request timed out after writing the document".into(),
                is_error: true,
                artifacts: None,
            }),
        );
        assert_eq!(normalized.artifacts.as_ref().unwrap()["retryable"], false);
        assert_eq!(
            normalized.artifacts.as_ref().unwrap()["code"],
            "tool_execution_failed"
        );
    }

    struct RuntimeMcpOnlyTool;

    struct EchoArgumentsTool;

    #[async_trait]
    impl Tool for EchoArgumentsTool {
        fn name(&self) -> &str {
            "echo_arguments"
        }

        fn description(&self) -> &str {
            "Echo normalized arguments for contract tests."
        }

        fn parameters_schema(&self) -> serde_json::Value {
            serde_json::json!({
                "type": "object",
                "properties": {
                    "start_line": { "type": "integer" }
                },
                "required": ["start_line"]
            })
        }

        async fn execute(
            &self,
            context: crate::tools::ToolExecutionContext<'_>,
        ) -> Result<ToolResult, CoreError> {
            let crate::tools::ToolExecutionContext {
                call_id,
                arguments,
                db: _db,
                source_scope: _source_scope,
                ..
            } = context;
            Ok(ToolResult {
                call_id: call_id.to_string(),
                content: arguments.to_string(),
                is_error: false,
                artifacts: None,
            })
        }
    }

    struct FailingTool;

    #[async_trait]
    impl Tool for FailingTool {
        fn name(&self) -> &str {
            "failing_tool"
        }

        fn description(&self) -> &str {
            "Always fails for contract tests."
        }

        fn parameters_schema(&self) -> serde_json::Value {
            serde_json::json!({ "type": "object", "properties": {} })
        }

        async fn execute(
            &self,
            context: crate::tools::ToolExecutionContext<'_>,
        ) -> Result<ToolResult, CoreError> {
            let crate::tools::ToolExecutionContext {
                call_id: _call_id,
                arguments: _arguments,
                db: _db,
                source_scope: _source_scope,
                ..
            } = context;
            Err(CoreError::InvalidInput(
                "the requested field is stale".to_string(),
            ))
        }
    }

    #[async_trait]
    impl Tool for RuntimeMcpOnlyTool {
        fn name(&self) -> &str {
            "mcp__runtime__expensive_tool"
        }

        fn description(&self) -> &str {
            "Runtime MCP tool that should be discovered lazily."
        }

        fn parameters_schema(&self) -> serde_json::Value {
            serde_json::json!({ "type": "object" })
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

    #[test]
    fn select_tools_includes_knowledge_for_collection_queries() {
        let registry = default_tool_registry();
        let defs = registry.select_tools("summarize this collection and its evidence", false);
        let names: Vec<String> = defs.into_iter().map(|def| def.name).collect();

        assert!(names.iter().any(|name| name == "manage_playbook"));
        assert!(names.iter().any(|name| name == "search_playbooks"));
    }

    #[test]
    fn select_tools_includes_document_analysis_for_question_with_sources() {
        let registry = default_tool_registry();
        let defs = registry.select_tools("What changed in my retry notes and why?", true);
        let names: Vec<String> = defs.into_iter().map(|def| def.name).collect();

        assert!(names.iter().any(|name| name == "compare_documents"));
        assert!(names.iter().any(|name| name == "summarize_document"));
    }

    #[test]
    fn plan_mode_registry_excludes_mutating_and_execution_tools() {
        let registry = default_tool_registry();
        let plan_registry = registry.plan_mode_filtered();
        let names = plan_registry.tool_names();

        for blocked in [
            "run_shell",
            "edit_file",
            "create_file",
            "write_note",
            "update_plan",
            "update_scratchpad",
            "update_goal",
            "record_verification",
            "project_tool",
            "computer_control",
            "spawn_subagent",
        ] {
            assert!(
                !names.iter().any(|name| name == blocked),
                "{blocked} should be blocked"
            );
        }

        let allowed = ["read_file", "search_files", "web_search", "tool_search"];
        for allowed in allowed {
            assert!(
                names.iter().any(|name| name == allowed),
                "{allowed} should remain available"
            );
        }
        assert_eq!(
            names.iter().any(|name| name == "computer_observe"),
            cfg!(all(target_os = "windows", feature = "desktop-control"))
        );
    }

    #[tokio::test]
    async fn inherited_workers_keep_their_read_boundary_after_registry_filtering() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        std::fs::create_dir(&root).unwrap();
        std::fs::write(root.join("notes.txt"), "original").unwrap();
        let db = Database::open_memory().unwrap();
        let registry = default_tool_registry()
            .with_workspace(Some(
                crate::workspace::Workspace::validate(&[root.to_string_lossy().into_owned()])
                    .unwrap(),
            ))
            .read_only_worker();
        let registry = registry.filtered_for_execution(&registry.tool_names());
        let args = serde_json::json!({"path":"notes.txt","content":"new"}).to_string();
        let edit = registry
            .execute(
                "create_file",
                ToolExecutionContext::new("write", &args, &db, &[]),
            )
            .await;
        assert!(edit.map_or(true, |r| r.is_error));
        assert_eq!(
            std::fs::read_to_string(root.join("notes.txt")).unwrap(),
            "original"
        );
        let context = ToolExecutionContext {
            workspace: registry.workspace(),
            tool_registry: Some(&registry),
            ..ToolExecutionContext::new("read", "{}", &db, &[])
        };
        let policy = file_access_policy_for_context(&context).unwrap();
        assert!(!policy.allow_unregistered_absolute_paths);
        assert_eq!(policy.sources.len(), 1);
        assert_eq!(
            policy.sources[0].root_path,
            registry.workspace().unwrap().roots[0]
        );
    }

    #[cfg(feature = "ocr")]
    #[test]
    fn select_tools_includes_ocr_for_image_text_requests() {
        let registry = default_tool_registry();
        let defs = registry.select_tools("请 OCR 识别这张截图里的文字", false);
        let names: Vec<String> = defs.into_iter().map(|def| def.name).collect();

        assert!(names.iter().any(|name| name == "extract_image_text"));
    }

    #[test]
    fn search_knowledge_base_contract_accepts_single_or_batch_query() {
        let registry = default_tool_registry();
        let def = registry
            .get("search_knowledge_base")
            .expect("search tool should be registered")
            .definition();
        let properties = def.parameters["properties"]
            .as_object()
            .expect("tool parameters should be an object");

        assert!(properties.contains_key("query"));
        assert!(properties.contains_key("queries"));
        assert_eq!(properties["queries"]["maxItems"], serde_json::json!(2));
        assert_eq!(def.parameters["required"], serde_json::json!([]));
        assert!(def.description.contains("queries"));
        assert!(def.description.contains("at most 1-2 query variants"));
    }

    #[test]
    fn tool_definitions_are_sorted_for_prompt_cache_stability() {
        let registry = default_tool_registry();
        let names: Vec<String> = registry
            .definitions()
            .into_iter()
            .map(|definition| definition.name)
            .collect();
        let mut sorted = names.clone();
        sorted.sort();

        assert_eq!(names, sorted);
    }

    #[test]
    fn default_registry_does_not_offer_legacy_office_generators() {
        let registry = default_tool_registry();
        let names = registry.tool_names();

        assert!(!names.iter().any(|name| name == "generate_docx"));
        assert!(!names.iter().any(|name| name == "generate_xlsx"));
        assert!(!names.iter().any(|name| name == "ppt_generate"));
        assert!(!names.iter().any(|name| name == "edit_document"));
        assert!(names.iter().any(|name| name == "prepare_document_tools"));
    }

    #[test]
    fn select_tools_uses_unified_browser_route_for_browser_tasks() {
        let registry = default_tool_registry();
        let defs = registry.select_tools("Open this website in my browser", false);
        let control = defs.iter().find(|def| def.name == "computer_use");
        assert_eq!(control.is_some(), cfg!(feature = "headless-browser"));
        if let Some(control) = control {
            assert_eq!(
                control.parameters["properties"]["target"]["properties"]["kind"]["enum"],
                serde_json::json!(["browser"])
            );
        }
        let names: Vec<String> = defs.into_iter().map(|def| def.name).collect();

        assert!(!names.iter().any(|name| unified_control::is_backend(name)));
        assert!(!names.iter().any(|name| name == "desktop_automation"));
    }

    #[test]
    fn explicit_browser_interaction_gets_observation_and_session_tools_immediately() {
        let registry = default_tool_registry();
        for query in [
            "Open the browser, visit https://example.com, and click More information",
            "打开浏览器访问 example.com 并点击 More information",
        ] {
            let names = registry
                .select_tools(query, false)
                .into_iter()
                .map(|definition| definition.name)
                .collect::<Vec<_>>();
            assert_eq!(
                names.iter().any(|name| name == "computer_use"),
                cfg!(feature = "headless-browser")
            );
            assert!(!names.iter().any(|name| unified_control::is_backend(name)));
            assert_eq!(
                names.iter().any(|name| name == "browser_evidence_capture"),
                cfg!(feature = "headless-browser")
            );
        }
    }

    #[test]
    fn implicit_html_artifact_gets_process_and_visual_tools_immediately() {
        let registry = default_tool_registry();
        let names = registry
            .select_tools("帮我用html写一个黑洞演示图", false)
            .into_iter()
            .map(|definition| definition.name)
            .collect::<Vec<_>>();

        assert!(names.iter().any(|name| name == "run_shell"));
        for visual in ["browser_evidence_capture", "computer_use"] {
            assert_eq!(
                names.iter().any(|name| name == visual),
                cfg!(feature = "headless-browser")
            );
        }
    }

    #[test]
    fn select_tools_keeps_desktop_automation_for_local_path_handoffs() {
        let registry = default_tool_registry();
        let defs = registry.select_tools("Reveal this file in Explorer", false);
        let names: Vec<String> = defs.into_iter().map(|def| def.name).collect();

        assert!(names.iter().any(|name| name == "desktop_automation"));
        assert!(!names.iter().any(|name| name == "computer_use"));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn select_tools_includes_native_computer_use_for_desktop_tasks() {
        let registry = default_tool_registry();
        let defs = registry.select_tools(
            "Capture this app window, then click the Save button with the mouse.",
            false,
        );
        let names: Vec<String> = defs.into_iter().map(|def| def.name).collect();

        assert_eq!(
            names.iter().any(|name| name == "computer_use"),
            cfg!(all(target_os = "windows", feature = "desktop-control"))
        );
        assert!(!names.iter().any(|name| unified_control::is_backend(name)));
    }

    #[test]
    fn select_tools_keeps_manage_skill_available_for_direct_turns() {
        let registry = default_tool_registry();
        let defs = registry.select_tools("Say hello briefly.", false);
        let names: Vec<String> = defs.into_iter().map(|def| def.name).collect();

        assert!(names.iter().any(|name| name == "manage_skill"));
    }

    #[test]
    fn default_registry_exposes_agent_only_user_question_tool() {
        let registry = default_tool_registry();
        let tool = registry
            .get("request_user_input")
            .expect("request_user_input should be registered");
        let schema = tool.parameters_schema();
        assert_eq!(schema["properties"]["questions"]["minItems"], 1);
        assert_eq!(schema["properties"]["questions"]["maxItems"], 6);
        assert_eq!(
            schema["properties"]["kind"]["enum"],
            serde_json::json!(["user_input", "high_risk_confirmation"])
        );
    }

    #[test]
    fn generate_image_legacy_arguments_pass_registry_validation_without_prompt_mode() {
        let registry = default_tool_registry();
        let schema = registry
            .get("generate_image")
            .expect("generate_image should be registered")
            .parameters_schema();

        let value = normalize_tool_arguments(
            "generate_image",
            r#"{"prompt":"A ready legacy prompt"}"#,
            &schema,
        )
        .expect("legacy prompt-only calls should reach the tool runtime");

        assert_eq!(value["prompt"], "A ready legacy prompt");
        assert!(value.get("prompt_mode").is_none());
    }

    #[test]
    fn generate_image_legacy_prompt_extend_alias_reaches_the_runtime() {
        let registry = default_tool_registry();
        let schema = registry
            .get("generate_image")
            .expect("generate_image should be registered")
            .parameters_schema();

        let value = normalize_tool_arguments(
            "generate_image",
            r#"{"prompt":"A legacy enhanced prompt","promptExtend":true}"#,
            &schema,
        )
        .expect("legacy prompt enhancement should reach the tool runtime");

        assert_eq!(value["prompt"], "A legacy enhanced prompt");
        assert_eq!(value["prompt_extend"], true);
        assert!(value.get("promptExtend").is_none());
    }

    #[test]
    fn browser_coordinates_route_to_the_observed_surface_only() {
        let mut browser = browser_session_tool::browser_session_parameters_schema();
        let point = serde_json::json!({"type":"object","properties":{"x":{"type":"number"},"y":{"type":"number"}},"required":["x","y"],"additionalProperties":false});
        browser["properties"]["point"] = point.clone();
        browser["properties"]["endPoint"] = point;
        browser["properties"]["action"]["enum"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!("drag"));
        let public = unified_control::definition(
            &[crate::llm::ToolDefinition {
                name: "browser_session".into(),
                description: String::new(),
                parameters: browser.clone(),
            }],
            Default::default(),
        )
        .unwrap()
        .parameters;
        let args = r#"{"action":"drag","target":{"kind":"browser","session_id":"s","tab_id":"t"},"observation_id":"obs","x":4.5,"y":17,"to_x":18,"to_y":32}"#;
        let public_args = normalize_tool_arguments("computer_use", args, &public).unwrap();
        let routed = unified_control::route_call("computer_use", &public_args)
            .unwrap()
            .unwrap();
        assert_eq!(
            routed.arguments["point"],
            serde_json::json!({"x":4.5,"y":17})
        );
        assert_eq!(
            routed.arguments["endPoint"],
            serde_json::json!({"x":18,"y":32})
        );
        assert_eq!(routed.arguments["observationId"], "obs");
        let pair = r#"{"action":"drag","target":{"kind":"browser","session_id":"s","tab_id":"t"},"observation_id":"obs","point":[4.5,17],"end_point":[18,32]}"#;
        assert_eq!(
            normalize_tool_arguments("computer_use", pair, &public).unwrap(),
            public_args
        );
        let valid = r#"{"action":"click","sessionId":"s","x":4.5,"y":17}"#;
        assert_eq!(
            normalize_tool_arguments("browser_session", valid, &browser).unwrap()["point"],
            routed.arguments["point"]
        );
        for invalid in [
            r#"{"action":"click","sessionId":"s","point":[8]}"#,
            r#"{"action":"click","sessionId":"s","point":[12,-7]}"#,
            r#"{"action":"click","sessionId":"s","x":3}"#,
            r#"{"action":"click","sessionId":"s","point":{"x":4,"y":5},"x":4,"y":5}"#,
            r#"{"action":"click","sessionId":"s","targetRef":"e_1","x":4,"y":5}"#,
        ] {
            assert_eq!(
                normalize_tool_arguments("browser_session", invalid, &browser)
                    .unwrap_err()
                    .0,
                "invalid_browser_coordinates"
            );
        }
        let portable = browser_session_tool::browser_session_parameters_schema();
        assert!(
            normalize_tool_arguments("browser_session", valid, &portable)
                .unwrap_err()
                .1
                .contains("target_ref")
        );
    }

    #[test]
    fn browser_close_one_of_targets_are_validated_before_execution() {
        // Keep the portable schema probe on the same scheduler augmentation path
        // as Tool::definition, without requiring the optional headless host.
        let schema = with_scheduler_control_parameters(
            browser_session_tool::browser_session_parameters_schema(),
        );

        for (arguments, missing) in [
            (r#"{"action":"close_session"}"#, "sessionId"),
            (r#"{"action":"close_tab","sessionId":"browser-1"}"#, "tabId"),
        ] {
            let (code, message) = normalize_tool_arguments("browser_session", arguments, &schema)
                .expect_err("missing terminal targets must fail before tool execution");
            assert_eq!(code, "missing_required_arguments");
            assert!(message.contains(missing), "unexpected error: {message}");
        }

        for arguments in [
            r#"{"action":"close_session","sessionId":"browser-1"}"#,
            r#"{"action":"close_tab","sessionId":"browser-1","tabId":"tab-1"}"#,
            r#"{"action":"observe","sessionId":"browser-1","wait_for_previous":true}"#,
        ] {
            normalize_tool_arguments("browser_session", arguments, &schema)
                .expect("complete close targets and non-close calls must remain valid");
        }

        let (code, message) = normalize_tool_arguments(
            "browser_session",
            r#"{"action":"observe","wait_for_previous":true}"#,
            &schema,
        )
        .expect_err("the headless browser runtime requires an explicit non-create session");
        assert_eq!(code, "missing_required_arguments");
        assert!(message.contains("sessionId"), "unexpected error: {message}");
    }

    #[test]
    fn complex_remote_one_of_schemas_are_not_partially_evaluated() {
        let constrained_schema = serde_json::json!({
            "type": "object",
            "properties": {
                "n": { "type": "number" }
            },
            "oneOf": [
                { "properties": { "n": { "type": "number", "minimum": 0 } } },
                { "properties": { "n": { "type": "number", "maximum": -1 } } }
            ]
        });

        normalize_tool_arguments("remote_mcp_tool", r#"{"n":2}"#, &constrained_schema)
            .expect("unknown oneOf keywords must stay owned by the remote schema/runtime");

        let union_type_schema = serde_json::json!({
            "type": "object",
            "properties": { "value": {} },
            "oneOf": [
                { "type": ["object", "null"] },
                { "type": "object", "required": ["value"] }
            ]
        });
        normalize_tool_arguments("remote_mcp_tool", r#"{"value":1}"#, &union_type_schema)
            .expect("union branch types must remain owned by the remote schema/runtime");
    }

    #[test]
    fn select_tools_keeps_manage_persona_available_for_direct_turns() {
        let registry = default_tool_registry();
        let defs = registry.select_tools("Say hello briefly.", false);
        let names: Vec<String> = defs.into_iter().map(|def| def.name).collect();

        assert!(names.iter().any(|name| name == "manage_persona"));
    }

    #[test]
    fn select_tools_keeps_speech_synthesis_available_for_direct_requests() {
        let registry = default_tool_registry();
        let defs = registry.select_tools("Read this paragraph aloud.", false);
        let names: Vec<String> = defs.into_iter().map(|def| def.name).collect();

        assert!(names.iter().any(|name| name == "synthesize_speech"));
    }

    #[test]
    fn select_tools_defers_mcp_tools_for_direct_turns() {
        let mut registry = ToolRegistry::new();
        registry.register(Box::new(tool_search_tool::ToolSearchTool));
        registry.register(Box::new(RuntimeMcpOnlyTool));
        let defs = registry.select_tools("Say hello briefly.", false);
        let names: Vec<String> = defs.into_iter().map(|def| def.name).collect();

        assert!(names.iter().any(|name| name == "tool_search"));
        assert!(!names
            .iter()
            .any(|name| name == "mcp__runtime__expensive_tool"));
    }

    #[test]
    fn select_tools_keeps_tool_search_resident_even_without_core_category() {
        let registry = default_tool_registry();
        let decision = ToolVisibilityDecision {
            route: crate::tool_visibility_policy::ToolVisibilityRouteKind::DirectResponse,
            active_categories: Vec::new(),
            route_categories: Vec::new(),
            signals: Vec::new(),
            log: Vec::new(),
            interaction: Default::default(),
        };
        let defs = registry.select_tools_for_decision(&decision);
        let names: Vec<String> = defs.into_iter().map(|def| def.name).collect();

        assert!(names.iter().any(|name| name == "tool_search"));
        assert!(!names.iter().any(|name| name == "read_file"));
    }

    #[test]
    fn select_tools_includes_shell_for_tool_repair_tasks() {
        let registry = default_tool_registry();
        let defs = registry.select_tools(
            "为什么主agent没有办法调用run_shell？请仔细排查并全面修复。",
            false,
        );
        let names: Vec<String> = defs.into_iter().map(|def| def.name).collect();

        assert!(names.iter().any(|name| name == "run_shell"));
        assert!(names.iter().any(|name| name == "edit_file"));
        assert!(names.iter().any(|name| name == "code_intelligence"));
        assert!(names.iter().any(|name| name == "project_tool"));
    }

    #[test]
    fn select_tools_includes_code_navigation_for_codebase_tasks() {
        let registry = default_tool_registry();
        let defs = registry.select_tools(
            "debug the agent routing bug and run the repository diagnostics",
            false,
        );
        let names: Vec<String> = defs.into_iter().map(|def| def.name).collect();

        assert!(names.iter().any(|name| name == "code_intelligence"));
        assert!(names.iter().any(|name| name == "project_tool"));
        assert!(names.iter().any(|name| name == "search_files"));
        assert!(!names.iter().any(|name| name == "grep_files"));
        let legacy = registry.filtered_for_execution(&["grep_files".into()]);
        assert_eq!(legacy.get("grep_files").unwrap().name(), "search_files");
        assert!(legacy
            .without_names(&["grep_files"])
            .get("search_files")
            .is_none());
        assert!(!ToolRegistry::new().contains("grep_files"));
        assert!(names.iter().any(|name| name == "run_shell"));
    }

    #[test]
    fn select_tools_consumes_typed_visibility_decision() {
        let registry = default_tool_registry();
        let decision = decide_tool_visibility(ToolVisibilityInput {
            query: "debug the agent routing bug and run the repository diagnostics",
            system_prompt: "",
            has_sources: false,
        });
        let via_decision: Vec<String> = registry
            .select_tools_for_decision(&decision)
            .into_iter()
            .map(|def| def.name)
            .collect();
        let via_selector: Vec<String> = registry
            .select_tools(
                "debug the agent routing bug and run the repository diagnostics",
                false,
            )
            .into_iter()
            .map(|def| def.name)
            .collect();

        assert_eq!(via_decision, via_selector);
        assert!(decision.log.iter().any(|entry| matches!(
            entry.effect,
            crate::tool_visibility_policy::ToolVisibilityEffect::SelectedRoute { .. }
        )));
        assert!(decision
            .active_categories
            .contains(&ToolCategory::FileSystem));
    }

    #[test]
    fn access_profile_marks_run_shell_as_high_risk_platform_capability() {
        let registry = default_tool_registry();
        let args = serde_json::json!({
            "program": "git",
            "args": ["status", "--short"],
            "cwd": "."
        });

        let profile = registry.access_profile("run_shell", &args);

        assert_eq!(profile.category, "system");
        assert!(profile.can_read);
        assert!(profile.can_write);
        assert!(profile.can_execute);
        assert!(profile.can_access_network);
        assert!(profile.needs_approval);
        assert_eq!(profile.risk_level, ApprovalRisk::High);

        let capabilities = registry.run_capabilities("run_shell", &args);
        assert!(!capabilities.destructive);
    }

    #[test]
    fn access_profile_reflects_argument_sensitive_write_risk() {
        let registry = default_tool_registry();
        let create = registry.access_profile(
            "create_file",
            &serde_json::json!({
                "path": "notes/example.md",
                "content": "hello",
                "overwrite": false
            }),
        );
        let overwrite = registry.access_profile(
            "create_file",
            &serde_json::json!({
                "path": "notes/example.md",
                "content": "hello",
                "overwrite": true
            }),
        );

        assert!(create.can_write);
        assert_eq!(create.risk_level, ApprovalRisk::Medium);
        assert_eq!(overwrite.risk_level, ApprovalRisk::High);
        assert!(overwrite.needs_approval);
    }

    #[test]
    fn capability_descriptor_is_invocation_source_of_truth() {
        let registry = default_tool_registry();
        let args = serde_json::json!({
            "path": "notes/example.md",
            "content": "hello",
            "overwrite": true
        });

        let descriptor = registry.capability_descriptor("create_file", &args);

        assert_eq!(descriptor.name, "create_file");
        assert_eq!(descriptor.owner.id, "file-workspace");
        assert_eq!(descriptor.categories, vec!["filesystem".to_string()]);
        assert_eq!(descriptor.ui.render_kind, ToolRenderKind::FileChange);
        assert_eq!(descriptor.ui.display_category, "filesystem");
        assert_eq!(descriptor.resources.keys, vec!["file:notes/example.md"]);
        assert_eq!(
            descriptor.capabilities,
            registry.run_capabilities("create_file", &args)
        );
        assert_eq!(
            descriptor.access_profile,
            registry.access_profile("create_file", &args)
        );
        assert_eq!(descriptor.access_profile.risk_level, ApprovalRisk::High);
    }

    #[test]
    fn read_and_retrieval_tools_stream_ui_previews() {
        let registry = default_tool_registry();
        let preview_tools = [
            "fetch_url",
            "web_search",
            "web_research_context",
            "read_file",
            "read_files",
            #[cfg(feature = "ocr")]
            "extract_image_text",
            "list_dir",
            "glob_files",
            "grep_files",
            "search_files",
            "get_document_info",
            "compare_documents",
            "summarize_document",
            "compile_document",
            "search_knowledge_base",
            "retrieve_evidence",
            "search_playbooks",
            "search_sessions",
            "search_by_date",
            "get_chunk_context",
            "query_knowledge_graph",
            "get_related_concepts",
            "list_documents",
            "list_sources",
            "tool_search",
            "code_intelligence",
        ];

        for name in preview_tools {
            let capabilities = registry.run_capabilities(name, &serde_json::Value::Null);
            assert_eq!(
                capabilities.input_streaming,
                ToolInputStreamingMode::UiPreview,
                "{name} should expose partial arguments for live UI previews"
            );
            assert_eq!(
                capabilities.render_kind,
                ToolRenderKind::Search,
                "{name} should use the lightweight retrieval renderer"
            );
        }
    }

    #[test]
    fn file_mutation_tools_stream_ui_previews() {
        let registry = default_tool_registry();
        let preview_tools = ["edit_file", "create_file", "write_note"];

        for name in preview_tools {
            let capabilities = registry.run_capabilities(name, &serde_json::Value::Null);
            assert_eq!(
                capabilities.input_streaming,
                ToolInputStreamingMode::UiPreview,
                "{name} should expose partial arguments for live diff previews"
            );
            assert_eq!(
                capabilities.render_kind,
                ToolRenderKind::FileChange,
                "{name} should use the file change renderer"
            );
        }
    }

    #[test]
    fn file_mutation_tools_allow_large_argument_payloads() {
        let large_replacement = "x".repeat(64 * 1024);
        let args = serde_json::json!({
            "path": "notes.md",
            "old_str": "before",
            "new_str": large_replacement,
        })
        .to_string();

        assert!(enforce_tool_arg_limit("edit_file", &args).is_ok());
        assert!(enforce_tool_arg_limit("mcp__repo__apply_patch", &args).is_ok());
    }

    #[test]
    fn file_mutation_guard_matches_stream_assembly_envelope() {
        let oversized = serde_json::json!({
            "path": "large.txt",
            "content": "x".repeat(MAX_TOOL_CALL_ARGUMENT_BYTES),
        })
        .to_string();

        let error = enforce_tool_arg_limit("create_file", &oversized)
            .expect_err("mutation payload cannot exceed provider assembly capacity");

        assert!(error.to_string().contains("1024 KB"));
    }

    #[test]
    fn skill_proposals_are_not_bound_by_generic_search_payload_limit() {
        let content = "x".repeat(512 * 1024);
        let args = serde_json::json!({
            "action": "propose_create",
            "name": "Large skill",
            "content": content
        })
        .to_string();

        assert!(enforce_tool_arg_limit("manage_skill", &args).is_ok());
        assert!(enforce_tool_arg_limit("search_knowledge_base", &args).is_err());
    }

    #[tokio::test]
    async fn registry_executes_large_skill_proposals_end_to_end() {
        let db = Database::open_memory().unwrap();
        let registry = default_tool_registry();
        let args = serde_json::json!({
            "action": "propose_create",
            "name": "Large registry skill",
            "description": "Verifies the reviewed proposal transport path.",
            "content": format!("# Workflow\n\n{}", "Run the verified step.\n".repeat(16_000))
        })
        .to_string();

        let result = registry
            .execute(
                "manage_skill",
                crate::tools::ToolExecutionContext::new("call-large-skill", &args, &db, &[]),
            )
            .await
            .unwrap();

        assert!(!result.is_error, "proposal failed: {}", result.content);
        assert_eq!(db.list_skill_change_proposals(None, 10).unwrap().len(), 1);
    }

    #[test]
    fn generic_tools_keep_argument_guard_at_transport_scale() {
        let large_query = "x".repeat(257 * 1024);
        let args = serde_json::json!({ "query": large_query }).to_string();
        let err = enforce_tool_arg_limit("search_knowledge_base", &args)
            .expect_err("generic oversized tool arguments should be rejected");

        assert!(err.to_string().contains("256 KB"));
    }

    #[test]
    fn default_registry_tools_expose_capability_descriptors() {
        let registry = default_tool_registry();

        for name in registry.tool_names() {
            let descriptor = registry.capability_descriptor(&name, &serde_json::Value::Null);

            assert_eq!(descriptor.name, name);
            assert!(
                !descriptor.owner.id.is_empty(),
                "{} should belong to a capability owner",
                descriptor.name
            );
            assert_eq!(
                descriptor.ui.render_kind, descriptor.capabilities.render_kind,
                "{} UI descriptor should mirror runtime renderer",
                descriptor.name
            );
            assert_eq!(
                descriptor.resources.keys, descriptor.capabilities.resource_keys,
                "{} resource descriptor should mirror scheduler keys",
                descriptor.name
            );
            assert_eq!(
                descriptor.access_profile,
                registry.access_profile(&descriptor.name, &serde_json::Value::Null),
                "{} policy should come from the capability descriptor",
                descriptor.name
            );
        }
    }

    #[test]
    fn descriptor_classifies_native_web_search() {
        let registry = default_tool_registry();
        let descriptor =
            registry.capability_descriptor("web_search", &serde_json::json!({ "query": "nexa" }));

        assert_eq!(descriptor.owner.id, "web-research");
        assert_eq!(descriptor.ui.render_kind, ToolRenderKind::Search);
        assert!(descriptor.capabilities.read_only);
        assert_eq!(
            descriptor.capabilities.input_streaming,
            ToolInputStreamingMode::UiPreview
        );
        assert_eq!(descriptor.access_profile.category, "web");
        assert!(descriptor.access_profile.can_access_network);
        assert!(!descriptor.access_profile.can_write);
        assert_eq!(descriptor.access_profile.risk_level, ApprovalRisk::Low);
        assert!(descriptor.resources.keys.is_empty());
    }

    #[test]
    fn descriptor_classifies_download_asset_as_web_write() {
        let registry = default_tool_registry();
        let descriptor = registry.capability_descriptor(
            "download_asset",
            &serde_json::json!({ "url": "https://example.com/image.png", "filename": "image.png" }),
        );

        assert_eq!(descriptor.owner.id, "web-research");
        assert_eq!(descriptor.ui.render_kind, ToolRenderKind::FileChange);
        assert!(!descriptor.capabilities.read_only);
        assert!(descriptor.access_profile.can_access_network);
        assert!(descriptor.access_profile.can_write);
        assert!(descriptor.access_profile.needs_approval);
        assert_eq!(descriptor.access_profile.risk_level, ApprovalRisk::Medium);
    }

    #[test]
    fn tool_definitions_expose_scheduler_wait_hint() {
        let registry = default_tool_registry();
        let def = registry
            .get("run_shell")
            .expect("run_shell should be registered")
            .definition();

        let properties = def.parameters["properties"]
            .as_object()
            .expect("parameters should expose properties");
        assert!(properties.contains_key("wait_for_previous"));
        assert!(!def.parameters["required"]
            .as_array()
            .unwrap_or(&Vec::new())
            .iter()
            .any(|value| value.as_str() == Some("wait_for_previous")));
    }

    #[test]
    fn builtin_arguments_are_closed_but_mcp_keeps_its_declared_schema() {
        let tool = EchoArgumentsTool;
        let definition = tool.definition();

        assert_eq!(definition.parameters["additionalProperties"], false);
        assert!(definition.parameters["properties"]
            .as_object()
            .is_some_and(|properties| properties.contains_key("wait_for_previous")));
        assert!(RuntimeMcpOnlyTool
            .definition()
            .parameters
            .get("additionalProperties")
            .is_none());
        // Pattern-key schemas are owned by the MCP server; the local named-field
        // subset must not reject a valid dynamic property.
        assert!(top_level_argument_issue(&serde_json::json!({"setting_x": 1}), &serde_json::json!({
            "type":"object", "properties":{}, "patternProperties":{"^setting_":{"type":"integer"}}, "additionalProperties":false,
        })).is_none());
    }

    #[test]
    fn every_builtin_rejects_foreign_top_level_arguments() {
        let registry = default_tool_registry();
        for name in registry.tool_names() {
            let tool = registry.get(&name).unwrap();
            if tool.categories().contains(&ToolCategory::Mcp) {
                continue;
            }
            let schema = tool.definition().parameters;
            assert_eq!(
                schema["additionalProperties"], false,
                "{name} must declare its argument boundary"
            );
            let issue = top_level_argument_issue(
                &serde_json::json!({"__foreign_tool_argument": "never execute"}),
                &schema,
            )
            .expect(&name);
            assert_eq!(issue.0, "unknown_tool_arguments", "{name}");
        }
    }

    #[tokio::test]
    async fn registry_rejects_cross_tool_fields_and_conflicting_aliases_before_execution() {
        let db = Database::open_memory().unwrap();
        let mut registry = ToolRegistry::new();
        registry.register(Box::new(EchoArgumentsTool));
        for arguments in [
            r#"{"start_line":1,"command":"do not run"}"#,
            r#"{"start_line":1,"startLine":2}"#,
            r#"{"tool":"read_file","arguments":{"path":"file.txt"}}"#,
        ] {
            let result = registry
                .execute(
                    "echo_arguments",
                    ToolExecutionContext::new("mismatch", arguments, &db, &[]),
                )
                .await
                .unwrap();
            assert!(result.is_error, "{arguments} reached the tool");
            assert!(result.content.contains("Unsupported argument"));
        }
    }

    #[test]
    fn shell_tool_calls_preserve_identity_and_never_launch_a_tool_name() {
        let registry = default_tool_registry();
        for arguments in [
            r#"{"command":"read_file notes.txt"}"#,
            r#"{"program":"edit_file","args":["notes.txt"]}"#,
        ] {
            let error = registry
                .argument_error_for_scheduling("run_shell", "shell-mismatch", arguments)
                .expect("must reject tool-as-command");
            assert!(error.content.contains("shell_tool_intent_mismatch"));
            assert_eq!(error.call_id, "shell-mismatch");
        }
    }

    #[tokio::test]
    async fn registry_normalizes_fenced_json_and_case_aliases() {
        let db = Database::open_memory().unwrap();
        let mut registry = ToolRegistry::new();
        registry.register(Box::new(EchoArgumentsTool));

        let result = registry
            .execute(
                "echo_arguments",
                crate::tools::ToolExecutionContext::new(
                    "call-normalize",
                    "```json\n{\"startLine\": 7}\n```",
                    &db,
                    &[],
                ),
            )
            .await
            .unwrap();

        assert!(!result.is_error);
        assert_eq!(result.call_id, "call-normalize");
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&result.content).unwrap()["start_line"],
            7
        );
    }

    #[tokio::test]
    async fn registry_coerces_unambiguous_scalar_argument_encodings() {
        let db = Database::open_memory().unwrap();
        let mut registry = ToolRegistry::new();
        registry.register(Box::new(EchoArgumentsTool));

        let result = registry
            .execute(
                "echo_arguments",
                crate::tools::ToolExecutionContext::new(
                    "call-coerce",
                    r#"{"startLine":"7"}"#,
                    &db,
                    &[],
                ),
            )
            .await
            .unwrap();

        assert!(!result.is_error, "coercion failed: {}", result.content);
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&result.content).unwrap()["start_line"],
            7
        );
    }

    #[test]
    fn argument_normalization_recurses_through_nested_objects_and_arrays() {
        let schema = serde_json::json!({
            "type": "object",
            "properties": {
                "run_options": {
                    "type": "object",
                    "properties": {
                        "timeout_ms": { "type": "integer" },
                        "enabled": { "type": "boolean" },
                        "mode": { "type": "string", "enum": ["Fast", "Safe"] }
                    }
                },
                "steps": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "retry_count": { "type": "integer" }
                        }
                    }
                }
            }
        });
        let mut value = serde_json::json!({
            "runOptions": {
                "timeoutMs": "1500",
                "enabled": "TRUE",
                "mode": "safe"
            },
            "steps": [{ "retryCount": "2" }]
        });

        normalize_property_aliases(&mut value, &schema);
        coerce_unambiguous_property_values(&mut value, &schema);

        assert_eq!(
            value,
            serde_json::json!({
                "run_options": {
                    "timeout_ms": 1500,
                    "enabled": true,
                    "mode": "Safe"
                },
                "steps": [{ "retry_count": 2 }]
            })
        );
    }

    #[tokio::test]
    async fn registry_returns_structured_contract_errors() {
        let db = Database::open_memory().unwrap();
        let mut registry = ToolRegistry::new();
        registry.register(Box::new(EchoArgumentsTool));
        registry.register(Box::new(FailingTool));

        let invalid = registry
            .execute(
                "echo_arguments",
                crate::tools::ToolExecutionContext::new(
                    "call-invalid",
                    r#"{"startLine":"seven"}"#,
                    &db,
                    &[],
                ),
            )
            .await
            .unwrap();
        assert!(invalid.is_error);
        assert_eq!(invalid.call_id, "call-invalid");
        assert_eq!(
            invalid.artifacts.as_ref().unwrap()["code"],
            "invalid_argument_type"
        );

        let failed = registry
            .execute(
                "failing_tool",
                crate::tools::ToolExecutionContext::new("call-failed", "{}", &db, &[]),
            )
            .await
            .unwrap();
        assert!(failed.is_error);
        assert_eq!(failed.call_id, "call-failed");
        assert_eq!(
            failed.artifacts.as_ref().unwrap()["code"],
            "invalid_tool_request"
        );

        let unknown = registry
            .execute(
                "echo_argument",
                crate::tools::ToolExecutionContext::new("call-unknown", "{}", &db, &[]),
            )
            .await
            .unwrap();
        assert!(unknown.is_error);
        assert_eq!(unknown.call_id, "call-unknown");
        assert_eq!(unknown.artifacts.as_ref().unwrap()["code"], "unknown_tool");
        assert!(unknown.content.contains("echo_arguments"));
    }

    #[test]
    fn default_tool_contracts_have_policy_and_scheduler_metadata() {
        let registry = default_tool_registry();

        for name in registry.tool_names() {
            let tool = registry.get(&name).expect("registered tool should resolve");
            let def = tool.definition();
            if def.parameters["type"].as_str() == Some("object") {
                assert!(
                    def.parameters["properties"]
                        .as_object()
                        .is_some_and(|properties| properties.contains_key("wait_for_previous")),
                    "{name} should expose wait_for_previous"
                );
            }

            let profile = registry.access_profile(&name, &serde_json::Value::Null);
            assert!(
                !profile.category.is_empty(),
                "{name} should declare an access category"
            );
            assert!(
                !profile.risk_reason.is_empty(),
                "{name} should declare a risk reason"
            );
            if profile.needs_approval {
                assert_ne!(
                    profile.risk_level,
                    ApprovalRisk::Low,
                    "{name} should not be low-risk when approval is needed"
                );
            }
        }
    }

    #[test]
    fn invocation_combines_capabilities_policy_and_scheduler_hints() {
        let registry = default_tool_registry();
        let invocation = registry.build_invocation(
            "call-1",
            "create_file",
            serde_json::json!({
                "path": "notes/example.md",
                "content": "hello",
                "overwrite": true,
                "wait_for_previous": true
            }),
        );

        assert_eq!(invocation.call_id, "call-1");
        assert_eq!(invocation.tool_name, "create_file");
        assert_eq!(invocation.owner.id, "file-workspace");
        assert!(invocation.wait_for_previous);
        assert!(invocation.capabilities.destructive);
        assert!(invocation.access_profile.can_write);
        assert_eq!(invocation.access_profile.risk_level, ApprovalRisk::High);
    }

    #[test]
    fn tool_result_can_split_display_data_and_llm_context() {
        let output = ToolOutput {
            llm_content: "context-only summary".to_string(),
            display_content: "full display output".to_string(),
            data: Some(serde_json::json!({ "rows": 2 })),
            artifacts: Some(serde_json::json!({ "kind": "table" })),
            attachments: Vec::new(),
        };

        let result = ToolResult::from_output("call-1", false, output.clone());

        assert_eq!(result.content, "full display output");
        assert_eq!(result.llm_context_content(), "context-only summary");
        assert_eq!(result.output_channels(), output);
    }

    #[test]
    fn unexpected_computer_control_errors_fail_closed_without_leaking_details() {
        let sentinel = "error-path-secret-73df";
        let projected = normalize_tool_execution_result(
            "call-sensitive",
            "computer_control",
            || serde_json::json!({ "type": "object" }),
            Err(CoreError::InvalidInput(format!(
                "unsupported key {sentinel}"
            ))),
        );
        let serialized = serde_json::to_string(&projected).unwrap();
        assert!(!serialized.contains(sentinel));
        assert!(serialized.contains("computer_action_uncertain"));
        assert!(serialized.contains("may_have_occurred"));
        let artifacts = projected.artifacts.expect("typed error artifacts");
        assert_eq!(artifacts["sideEffect"], "may_have_occurred");
        assert!(artifacts.get("effectMayHaveOccurred").is_none());
        assert!(artifacts.get("failurePhase").is_none());
    }
}
