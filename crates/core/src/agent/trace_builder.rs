use serde::{Deserialize, Serialize};

use crate::agent_run::{AgentRunDisplayKind, AgentRunEventVisibility};
use crate::evidence_verifier::{EvidenceSignals, RuntimeVerificationSignals};
use crate::plugins::CapabilityOwner;
use crate::skills::Skill;
use crate::tool_visibility_policy::ToolVisibilityDecision;
use crate::tools::{ToolRegistry, ToolRenderKind, ToolRunCapabilities};

use super::route::AgentRouteKind;
use super::turn_events::TurnLoopEvent;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct PersistedTraceToolCall {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    result_id: Option<Box<str>>,
    call_id: String,
    tool_name: String,
    owner: CapabilityOwner,
    #[serde(default, rename = "providerExecuted")]
    provider_executed: bool,
    arguments: String,
    status: String,
    #[serde(rename = "renderKind")]
    render_kind: ToolRenderKind,
    capabilities: ToolRunCapabilities,
    #[serde(skip_serializing_if = "Option::is_none")]
    content: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    is_error: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    artifacts: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct PersistedTraceSkillRef {
    id: String,
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    display_name: Option<String>,
    builtin: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    source_path: Option<String>,
    #[serde(skip_serializing_if = "is_false")]
    activated: bool,
}

fn is_false(value: &bool) -> bool {
    !*value
}

impl PersistedTraceSkillRef {
    fn from_skill(skill: &Skill, activated: bool) -> Self {
        let display_name = skill.interface.display_name.trim();
        Self {
            id: skill.id.clone(),
            name: skill.name.clone(),
            display_name: (!display_name.is_empty()).then(|| display_name.to_string()),
            builtin: skill.builtin,
            source_path: skill.source_path.clone(),
            activated,
        }
    }
}

impl From<&Skill> for PersistedTraceSkillRef {
    fn from(skill: &Skill) -> Self {
        PersistedTraceSkillRef::from_skill(skill, false)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(super) enum PersistedTraceItem {
    Thinking {
        text: String,
    },
    Tool {
        #[serde(rename = "toolCall", alias = "tool_call")]
        tool_call: PersistedTraceToolCall,
    },
    SkillSelection {
        skills: Vec<PersistedTraceSkillRef>,
    },
    Status {
        text: String,
        tone: String,
        visibility: AgentRunEventVisibility,
        #[serde(rename = "displayKind")]
        display_kind: AgentRunDisplayKind,
        #[serde(
            default,
            rename = "advisorReview",
            skip_serializing_if = "Option::is_none"
        )]
        advisor_review: Option<crate::mixture_of_agents::AdvisorReview>,
    },
    Loop {
        event: TurnLoopEvent,
    },
    ToolVisibility {
        decision: ToolVisibilityDecision,
    },
    PromptCache {
        observation: serde_json::Value,
    },
}

pub(super) fn advisor_trace_item(
    review: crate::mixture_of_agents::AdvisorReview,
) -> PersistedTraceItem {
    PersistedTraceItem::Status {
        text: "Advisor review".into(),
        tone: "muted".into(),
        visibility: AgentRunEventVisibility::User,
        display_kind: AgentRunDisplayKind::Status,
        advisor_review: Some(review),
    }
}

pub(super) fn append_persisted_trace_thinking(items: &mut Vec<PersistedTraceItem>, text: &str) {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return;
    }

    items.push(PersistedTraceItem::Thinking {
        text: trimmed.to_string(),
    });
}

#[cfg(test)]
pub(super) fn append_persisted_trace_skill_selection(
    items: &mut Vec<PersistedTraceItem>,
    skills: &[Skill],
) {
    if skills.is_empty() {
        return;
    }

    items.push(PersistedTraceItem::SkillSelection {
        skills: skills.iter().map(PersistedTraceSkillRef::from).collect(),
    });
}

pub(super) fn append_persisted_trace_loaded_skills(
    items: &mut Vec<PersistedTraceItem>,
    skills: &[Skill],
) {
    if skills.is_empty() {
        return;
    }

    items.push(PersistedTraceItem::SkillSelection {
        skills: skills
            .iter()
            .map(|skill| PersistedTraceSkillRef::from_skill(skill, true))
            .collect(),
    });
}

#[allow(clippy::too_many_arguments)]
pub(super) fn append_persisted_trace_tool(
    items: &mut Vec<PersistedTraceItem>,
    tools: &ToolRegistry,
    tool_name: &str,
    arguments: &str,
    call_id: &str,
    status: &str,
    content: Option<String>,
    is_error: Option<bool>,
    artifacts: Option<serde_json::Value>,
) -> String {
    let result_id = uuid::Uuid::new_v4().to_string();
    let parsed_args = serde_json::from_str::<serde_json::Value>(arguments).ok();
    let descriptor = tools.capability_descriptor(
        tool_name,
        parsed_args.as_ref().unwrap_or(&serde_json::Value::Null),
    );
    let capabilities = descriptor.capabilities;
    items.push(PersistedTraceItem::Tool {
        tool_call: PersistedTraceToolCall {
            result_id: Some(result_id.clone().into_boxed_str()),
            call_id: call_id.to_string(),
            tool_name: tool_name.to_string(),
            owner: descriptor.owner,
            provider_executed: false,
            arguments: crate::tool_argument_projection::audit_safe_arguments_string(
                tool_name, arguments,
            ),
            status: status.to_string(),
            render_kind: capabilities.render_kind,
            capabilities,
            content,
            is_error,
            artifacts,
        },
    });
    result_id
}

pub(super) fn append_persisted_trace_tool_run(
    items: &mut Vec<PersistedTraceItem>,
    run: &super::ToolRunItem,
) {
    let tool_call = PersistedTraceToolCall {
        result_id: None,
        call_id: run.call_id.clone(),
        tool_name: run.tool_name.clone(),
        owner: run.owner.clone(),
        provider_executed: run.provider_executed,
        arguments: run.arguments.clone().unwrap_or_default(),
        status: run.status.as_str().to_string(),
        render_kind: run.render_kind,
        capabilities: run.capabilities.clone(),
        content: run.content.clone(),
        is_error: run.is_error,
        artifacts: run.artifacts.clone(),
    };
    if let Some(PersistedTraceItem::Tool {
        tool_call: existing,
    }) = items.iter_mut().rev().find(|item| {
        matches!(
            item,
            PersistedTraceItem::Tool { tool_call }
                if tool_call.call_id == run.call_id && tool_call.provider_executed
        )
    }) {
        *existing = tool_call;
        return;
    }
    items.push(PersistedTraceItem::Tool { tool_call });
}

pub(super) fn append_persisted_trace_status(
    items: &mut Vec<PersistedTraceItem>,
    text: &str,
    tone: &str,
) {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return;
    }

    items.push(PersistedTraceItem::Status {
        text: trimmed.to_string(),
        tone: tone.to_string(),
        visibility: AgentRunEventVisibility::User,
        display_kind: AgentRunDisplayKind::Status,
        advisor_review: None,
    });
}

pub(super) fn append_internal_persisted_trace_status(
    items: &mut Vec<PersistedTraceItem>,
    text: &str,
    tone: &str,
) {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return;
    }

    items.push(PersistedTraceItem::Status {
        text: trimmed.to_string(),
        tone: tone.to_string(),
        visibility: AgentRunEventVisibility::Internal,
        display_kind: AgentRunDisplayKind::Status,
        advisor_review: None,
    });
}

pub(super) fn append_developer_persisted_trace_status(
    items: &mut Vec<PersistedTraceItem>,
    text: &str,
    tone: &str,
) {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return;
    }

    items.push(PersistedTraceItem::Status {
        text: trimmed.to_string(),
        tone: tone.to_string(),
        visibility: AgentRunEventVisibility::Developer,
        display_kind: AgentRunDisplayKind::Status,
        advisor_review: None,
    });
}

pub(super) fn append_persisted_trace_loop_event(
    items: &mut Vec<PersistedTraceItem>,
    event: TurnLoopEvent,
) {
    items.push(PersistedTraceItem::Loop { event });
}

pub(super) fn append_persisted_trace_visibility(
    items: &mut Vec<PersistedTraceItem>,
    decision: &ToolVisibilityDecision,
) {
    items.push(PersistedTraceItem::ToolVisibility {
        decision: decision.clone(),
    });
}

pub(super) fn append_persisted_trace_prompt_cache(
    items: &mut Vec<PersistedTraceItem>,
    observation: serde_json::Value,
) {
    items.push(PersistedTraceItem::PromptCache { observation });
}

pub(super) fn build_trace_artifacts(items: &[PersistedTraceItem]) -> Option<serde_json::Value> {
    if items.is_empty() {
        return None;
    }

    Some(serde_json::json!({
        "kind": "traceTimeline",
        "version": 1,
        "items": items,
    }))
}

pub(super) fn build_turn_trace(
    route_kind: AgentRouteKind,
    items: &[PersistedTraceItem],
) -> serde_json::Value {
    build_turn_trace_with_verification(route_kind, items, None)
}

pub(super) fn build_turn_trace_with_verification(
    route_kind: AgentRouteKind,
    items: &[PersistedTraceItem],
    verification: Option<&serde_json::Value>,
) -> serde_json::Value {
    // A prompt-cache snapshot contains fingerprints for the entire request and
    // grows with every model step. Only the latest snapshot seeds the next turn;
    // retaining every cumulative snapshot made long tool runs quadratic on disk.
    let latest_prompt_cache = items
        .iter()
        .rposition(|item| matches!(item, PersistedTraceItem::PromptCache { .. }));
    let pending = crate::mixture_of_agents::pending_reviews()
        .into_iter()
        .map(advisor_trace_item)
        .collect::<Vec<_>>();
    let compact_items = items
        .iter()
        .enumerate()
        .filter_map(|(index, item)| {
            (!matches!(item, PersistedTraceItem::PromptCache { .. })
                || Some(index) == latest_prompt_cache)
                .then_some(item)
        })
        .chain(pending.iter())
        .collect::<Vec<_>>();
    let mut trace = serde_json::json!({
        "kind": "turnTrace",
        "routeKind": format!("{route_kind:?}"),
        "items": compact_items,
    });
    if let Some(verification) = verification {
        trace["verification"] = verification.clone();
    }
    trace
}

pub(super) fn evidence_signals_from_trace(items: &[PersistedTraceItem]) -> EvidenceSignals {
    let mut successful_evidence_tool_calls = 0usize;
    let mut verification_artifact_status: Option<String> = None;
    let mut runtime_verification_reasons: Vec<String> = Vec::new();

    for item in items {
        let PersistedTraceItem::Tool { tool_call } = item else {
            continue;
        };
        let ok = tool_call.status == "done" && tool_call.is_error != Some(true);
        let delivered = tool_call.tool_name != "search_sessions"
            || tool_call
                .artifacts
                .as_ref()
                .and_then(|a| a["results"].as_array())
                .is_some_and(|hits| {
                    hits.iter().any(|hit| {
                        hit["messageId"].as_str().is_some_and(|id| {
                            !id.is_empty()
                                && tool_call
                                    .content
                                    .as_deref()
                                    .is_some_and(|content| content.contains(id))
                        })
                    })
                });
        if ok && delivered && is_evidence_oriented_tool(&tool_call.tool_name) {
            successful_evidence_tool_calls += 1;
        }
        if ok && tool_call.tool_name == "record_verification" {
            // The call can succeed while the recorded checks fail. Never let
            // an incomplete receipt reuse the outcome of an earlier check.
            verification_artifact_status = Some(
                verification_status_from_artifacts(tool_call.artifacts.as_ref())
                    .unwrap_or("pending")
                    .to_owned(),
            );
        } else if let Some(reason) = runtime_verification_reason(tool_call, ok) {
            // Every mutation invalidates the previous result, including a
            // second write of the same kind whose reason is already listed.
            verification_artifact_status = None;
            if !runtime_verification_reasons.iter().any(|s| s == reason) {
                runtime_verification_reasons.push(reason.to_owned());
            }
        }
    }

    EvidenceSignals {
        successful_evidence_tool_calls,
        verification_tool_recorded: verification_artifact_status.is_some(),
        runtime_verification: RuntimeVerificationSignals {
            required: !runtime_verification_reasons.is_empty(),
            reasons: runtime_verification_reasons,
            verification_artifact_status,
        },
    }
}

fn runtime_verification_reason(
    tool_call: &PersistedTraceToolCall,
    ok: bool,
) -> Option<&'static str> {
    match tool_call.tool_name.as_str() {
        "edit_file" if ok => Some("edit_file modified source files"),
        "create_file" if ok => Some("create_file created or overwrote files"),
        "write_note" if ok => Some("write_note created or updated local files"),
        // A command can write files and then exit with a nonzero status.
        "run_shell" if artifact_has_file_changes(tool_call.artifacts.as_ref()) => {
            Some("run_shell changed files")
        }
        "run_shell"
            if ok
                && tool_call
                    .artifacts
                    .as_ref()
                    .and_then(|artifact| artifact.get("fileChangeTracking"))
                    .and_then(serde_json::Value::as_str)
                    == Some("untracked") =>
        {
            Some("run_shell executed without tracking filesystem changes")
        }
        _ => None,
    }
}

fn verification_status_from_artifacts(artifacts: Option<&serde_json::Value>) -> Option<&str> {
    let artifacts = artifacts?;
    if artifacts.get("kind").and_then(|value| value.as_str()) == Some("verification") {
        return artifacts
            .get("overallStatus")
            .and_then(|value| value.as_str());
    }
    artifacts
        .get("verification")
        .and_then(|value| value.get("overallStatus"))
        .and_then(|value| value.as_str())
}

fn artifact_has_file_changes(artifacts: Option<&serde_json::Value>) -> bool {
    let Some(artifacts) = artifacts else {
        return false;
    };
    artifacts.get("kind").and_then(|value| value.as_str()) == Some("fileChangeSet")
        || artifacts
            .get("fileChanges")
            .and_then(|value| value.as_array())
            .is_some_and(|changes| !changes.is_empty())
}

fn is_evidence_oriented_tool(tool_name: &str) -> bool {
    matches!(
        tool_name,
        "search_knowledge_base"
            | "retrieve_evidence"
            | "search_playbooks"
            | "compare_documents"
            | "summarize_document"
            | "query_knowledge_graph"
            | "web_search"
            | "web_research_context"
            | "fetch_url"
            | "read_file"
            | "read_files"
            | "glob_files"
            | "search_files"
            | "grep_files"
            | "code_intelligence"
            | "project_tool"
            | "get_document_info"
            | "search_sessions"
    )
}

pub(super) fn build_task_run_artifacts(
    previous_artifacts: Option<serde_json::Value>,
    verification: &serde_json::Value,
) -> serde_json::Value {
    let mut merged = match previous_artifacts {
        Some(serde_json::Value::Object(map)) => map,
        Some(previous) => {
            let mut map = serde_json::Map::new();
            map.insert("previous".to_string(), previous);
            map
        }
        None => serde_json::Map::new(),
    };
    merged.insert(
        "kind".to_string(),
        serde_json::Value::String("agentTaskArtifacts".to_string()),
    );
    merged.insert(
        "version".to_string(),
        serde_json::Value::Number(serde_json::Number::from(1)),
    );
    merged.insert("verification".to_string(), verification.clone());
    serde_json::Value::Object(merged)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::default_tool_registry;

    fn done_tool(tool_name: &str) -> PersistedTraceItem {
        done_tool_with_artifacts(tool_name, None)
    }

    fn done_tool_with_artifacts(
        tool_name: &str,
        artifacts: Option<serde_json::Value>,
    ) -> PersistedTraceItem {
        PersistedTraceItem::Tool {
            tool_call: PersistedTraceToolCall {
                result_id: None,
                call_id: format!("{tool_name}-1"),
                tool_name: tool_name.to_string(),
                owner: crate::plugins::capability_owner_for_tool(tool_name),
                provider_executed: false,
                arguments: "{}".to_string(),
                status: "done".to_string(),
                render_kind: ToolRenderKind::Generic,
                capabilities: ToolRunCapabilities {
                    input_streaming: crate::tools::ToolInputStreamingMode::None,
                    render_kind: ToolRenderKind::Generic,
                    read_only: true,
                    destructive: false,
                    concurrency_safe: true,
                    interrupt_behavior: crate::tools::ToolInterruptBehavior::Cancel,
                    resource_keys: Vec::new(),
                },
                content: Some("ok".to_string()),
                is_error: Some(false),
                artifacts,
            },
        }
    }

    #[test]
    fn local_results_keep_distinct_identity_through_trace_projection() {
        let tools = default_tool_registry();
        let mut items = Vec::new();
        let mut ids = Vec::new();
        for _ in 0..2 {
            append_persisted_trace_prompt_cache(&mut items, serde_json::json!({"snapshot":{}}));
            ids.push(append_persisted_trace_tool(
                &mut items,
                &tools,
                "read_file",
                "{}",
                "call_0",
                "done",
                Some("identical output".into()),
                Some(false),
                None,
            ));
        }
        assert_ne!(ids[0], ids[1]);
        let trace = build_turn_trace(AgentRouteKind::CodebaseOperation, &items);
        let calls = trace["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|item| item.get("toolCall"))
            .collect::<Vec<_>>();
        assert_eq!(calls.len(), 2);
        for (call, id) in calls.iter().zip(&ids) {
            assert_eq!(call["resultId"].as_str(), Some(id.as_str()));
        }
        let legacy = serde_json::to_value(done_tool("read_file")).unwrap();
        assert!(legacy["toolCall"].get("resultId").is_none());
        serde_json::from_value::<PersistedTraceItem>(legacy).unwrap();
    }

    #[test]
    fn persisted_tool_trace_uses_canonical_camel_case_contract() {
        let wire = serde_json::to_value(done_tool("web_search")).unwrap();
        assert!(wire.get("toolCall").is_some());
        assert!(wire.get("tool_call").is_none());
        assert_eq!(wire["toolCall"]["providerExecuted"], false);
        assert!(wire["toolCall"].get("owner").is_some());
    }

    #[test]
    fn provider_hosted_trace_completion_enrichment_replaces_the_same_card() {
        let capabilities = ToolRunCapabilities {
            input_streaming: crate::tools::ToolInputStreamingMode::None,
            render_kind: ToolRenderKind::Search,
            read_only: true,
            destructive: false,
            concurrency_safe: true,
            interrupt_behavior: crate::tools::ToolInterruptBehavior::Cancel,
            resource_keys: Vec::new(),
        };
        let mut run = super::super::ToolRunItem {
            call_id: "hosted-1".to_string(),
            tool_name: "web_search".to_string(),
            owner: crate::plugins::capability_owner_for_tool("web_search"),
            provider_executed: true,
            status: super::super::ToolRunStatus::Completed,
            arguments: None,
            render_kind: ToolRenderKind::Search,
            capabilities,
            content: None,
            is_error: Some(false),
            artifacts: None,
            progress_note: None,
            duration_ms: None,
        };
        let mut items = Vec::new();
        append_persisted_trace_tool_run(&mut items, &run);
        run.content = Some("authoritative result".to_string());
        append_persisted_trace_tool_run(&mut items, &run);

        assert_eq!(items.len(), 1);
        let PersistedTraceItem::Tool { tool_call } = &items[0] else {
            panic!("expected provider-hosted tool trace");
        };
        assert_eq!(tool_call.content.as_deref(), Some("authoritative result"));
    }

    #[test]
    fn persisted_browser_tool_trace_never_contains_sensitive_input() {
        let sentinel = "browser-trace-secret-438a";
        let arguments = serde_json::json!({
            "action": "select",
            "sessionId": "browser-a",
            "observationId": "observation-a",
            "targetRef": "e7",
            "value": sentinel,
            "key": format!("Control+{sentinel}")
        })
        .to_string();
        let mut items = Vec::new();

        append_persisted_trace_tool(
            &mut items,
            &default_tool_registry(),
            "browser_session",
            &arguments,
            "browser-sensitive",
            "done",
            Some("ok".to_string()),
            Some(false),
            None,
        );

        let serialized = serde_json::to_string(&items).unwrap();
        assert!(!serialized.contains(sentinel));
        assert!(serialized.contains("charCount"));
        assert!(serialized.contains("keyCount"));
    }

    #[test]
    fn turn_trace_retains_only_the_latest_prompt_cache_snapshot() {
        let items = vec![
            PersistedTraceItem::PromptCache {
                observation: serde_json::json!({ "snapshot": { "marker": "old" } }),
            },
            PersistedTraceItem::Thinking {
                text: "working".to_string(),
            },
            PersistedTraceItem::PromptCache {
                observation: serde_json::json!({ "snapshot": { "marker": "latest" } }),
            },
        ];

        let trace = build_turn_trace(AgentRouteKind::DirectResponse, &items);
        let prompt_cache = trace["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|item| item["kind"] == "promptCache")
            .collect::<Vec<_>>();

        assert_eq!(prompt_cache.len(), 1);
        assert_eq!(
            prompt_cache[0]["observation"]["snapshot"]["marker"],
            "latest"
        );
        assert!(trace["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["kind"] == "thinking"));
    }

    fn test_skill(id: &str, name: &str, display_name: &str) -> Skill {
        Skill {
            id: id.to_string(),
            canonical_name: crate::skills::derive_canonical_skill_name(name).unwrap(),
            name: name.to_string(),
            description: "Use for test work".to_string(),
            content: "Do test work.".to_string(),
            enabled: true,
            created_at: String::new(),
            updated_at: String::new(),
            builtin: true,
            interface: crate::skills::SkillInterfaceMetadata {
                display_name: display_name.to_string(),
                short_description: String::new(),
                icon_small: None,
                icon_large: None,
                default_prompt: None,
            },
            dependencies: crate::skills::SkillDependencies::default(),
            policy: crate::skills::SkillPolicy::default(),
            source_path: Some("bundled/test/SKILL.md".to_string()),
            resources: Vec::new(),
            resource_bundle: Vec::new(),
        }
    }

    #[test]
    fn skill_selection_trace_serializes_selected_skill_refs() {
        let mut items = Vec::new();
        append_persisted_trace_skill_selection(
            &mut items,
            &[test_skill(
                "builtin-fiction-writing",
                "fiction-writing",
                "Fiction Writing",
            )],
        );

        let artifacts = build_trace_artifacts(&items).expect("trace artifacts");

        assert_eq!(artifacts["items"][0]["kind"], "skillSelection");
        assert_eq!(
            artifacts["items"][0]["skills"][0]["id"],
            "builtin-fiction-writing"
        );
        assert_eq!(
            artifacts["items"][0]["skills"][0]["displayName"],
            "Fiction Writing"
        );
        assert!(
            artifacts["items"][0]["skills"][0]
                .get("activated")
                .is_none(),
            "plain skill index selections are not activation records"
        );
    }

    #[test]
    fn loaded_skill_trace_marks_skill_refs_activated() {
        let mut items = Vec::new();
        append_persisted_trace_loaded_skills(
            &mut items,
            &[test_skill(
                "builtin-fiction-writing",
                "fiction-writing",
                "Fiction Writing",
            )],
        );

        let artifacts = build_trace_artifacts(&items).expect("trace artifacts");

        assert_eq!(artifacts["items"][0]["kind"], "skillSelection");
        assert_eq!(
            artifacts["items"][0]["skills"][0]["id"],
            "builtin-fiction-writing"
        );
        assert_eq!(artifacts["items"][0]["skills"][0]["activated"], true);
    }

    #[test]
    fn persisted_statuses_carry_semantic_presentation() {
        let mut items = Vec::new();
        append_persisted_trace_status(&mut items, "Visible status", "info");
        append_developer_persisted_trace_status(&mut items, "Developer status", "muted");
        append_internal_persisted_trace_status(&mut items, "Internal status", "muted");

        let artifacts = build_trace_artifacts(&items).expect("trace artifacts");

        assert_eq!(artifacts["items"][0]["visibility"], "user");
        assert_eq!(artifacts["items"][0]["displayKind"], "status");
        assert_eq!(artifacts["items"][1]["visibility"], "developer");
        assert_eq!(artifacts["items"][1]["displayKind"], "status");
        assert_eq!(artifacts["items"][2]["visibility"], "internal");
        assert_eq!(artifacts["items"][2]["displayKind"], "status");
    }

    #[test]
    fn task_run_artifacts_preserve_selected_skills_when_adding_verification() {
        let previous = serde_json::json!({
            "kind": "agentTaskArtifacts",
            "version": 1,
            "selectedSkills": {
                "kind": "selectedSkills",
                "skills": [{ "id": "builtin-fiction-writing", "name": "fiction-writing" }]
            }
        });
        let verification = serde_json::json!({
            "kind": "verification",
            "overallStatus": "passed",
            "checks": []
        });

        let merged = build_task_run_artifacts(Some(previous), &verification);

        assert_eq!(merged["kind"], "agentTaskArtifacts");
        assert_eq!(
            merged["selectedSkills"]["skills"][0]["id"],
            "builtin-fiction-writing"
        );
        assert_eq!(merged["verification"]["overallStatus"], "passed");
    }

    #[test]
    fn session_search_requires_a_delivered_hit_for_evidence() {
        let mut hit = done_tool_with_artifacts(
            "search_sessions",
            Some(serde_json::json!({"results":[{"messageId":"marker1"}]})),
        );
        assert_eq!(
            evidence_signals_from_trace(&[done_tool("search_sessions"), hit.clone()])
                .successful_evidence_tool_calls,
            0
        );
        if let PersistedTraceItem::Tool { tool_call } = &mut hit {
            tool_call.content = Some("excerpt from marker1".into());
        }
        assert_eq!(
            evidence_signals_from_trace(&[hit]).successful_evidence_tool_calls,
            1
        );
    }

    #[test]
    fn evidence_signals_count_codebase_discovery_and_project_tools() {
        let items = vec![
            done_tool("code_intelligence"),
            done_tool("search_files"),
            done_tool("project_tool"),
        ];

        let signals = evidence_signals_from_trace(&items);

        assert_eq!(signals.successful_evidence_tool_calls, 3);
        assert!(!signals.verification_tool_recorded);
        assert!(!signals.runtime_verification.required);
    }

    #[test]
    fn evidence_signals_require_runtime_verification_for_file_mutations() {
        let items = vec![done_tool("edit_file")];

        let signals = evidence_signals_from_trace(&items);

        assert!(signals.runtime_verification.required);
        assert!(signals
            .runtime_verification
            .reasons
            .iter()
            .any(|reason| reason.contains("edit_file")));
    }

    #[test]
    fn evidence_signals_require_runtime_verification_for_shell_file_changes() {
        let items = vec![done_tool_with_artifacts(
            "run_shell",
            Some(serde_json::json!({
                "kind": "fileChangeSet",
                "fileChanges": [{ "path": "deck.pptx", "operation": "create" }]
            })),
        )];

        let signals = evidence_signals_from_trace(&items);

        assert!(signals.runtime_verification.required);
        assert_eq!(
            signals.runtime_verification.reasons,
            vec!["run_shell changed files".to_string()]
        );
    }

    #[test]
    fn untracked_shell_effects_cannot_be_reported_as_verified_by_absence_of_a_diff() {
        let items = vec![done_tool_with_artifacts(
            "run_shell",
            Some(serde_json::json!({
                "kind": "managedService", "fileChangeTracking": "untracked",
                "execution": {"exitCode": 0}
            })),
        )];
        let signals = evidence_signals_from_trace(&items);
        assert!(signals.runtime_verification.required);
        assert_eq!(
            signals.runtime_verification.verification_artifact_status,
            None
        );
        assert_eq!(
            signals.runtime_verification.reasons,
            vec!["run_shell executed without tracking filesystem changes"]
        );
    }

    #[test]
    fn evidence_signals_only_accept_verification_after_the_latest_mutation() {
        let verify = |status| {
            done_tool_with_artifacts(
                "record_verification",
                Some(serde_json::json!({"kind":"verification", "overallStatus":status})),
            )
        };
        let mut items = vec![
            done_tool("edit_file"),
            verify("passed"),
            done_tool("read_file"),
        ];
        let status = |items: &[PersistedTraceItem]| {
            let signals = evidence_signals_from_trace(items);
            assert!(signals.runtime_verification.required);
            let result = signals.runtime_verification.verification_artifact_status;
            assert_eq!(signals.verification_tool_recorded, result.is_some());
            result
        };
        assert_eq!(status(&items).as_deref(), Some("passed"));
        items.push(done_tool("edit_file"));
        assert_eq!(status(&items), None);
        items.push(verify("failed"));
        assert_eq!(status(&items).as_deref(), Some("failed"));
        items.push(verify("passed"));
        assert_eq!(status(&items).as_deref(), Some("passed"));
        let mut command = done_tool_with_artifacts(
            "run_shell",
            Some(serde_json::json!({"fileChanges":[{"path":"result.txt"}]})),
        );
        if let PersistedTraceItem::Tool { tool_call } = &mut command {
            tool_call.is_error = Some(true);
        }
        items.push(command);
        assert_eq!(status(&items), None);
    }
}
