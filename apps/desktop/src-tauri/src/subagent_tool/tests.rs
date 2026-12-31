use super::*;
use crate::delegation_scheduler::DelegationLane;
use nexa_core::conversation::{ConversationMessage, CreateConversationInput};
use nexa_core::llm::ProviderType;

#[derive(Debug)]
struct TestWorkerAdmission {
    _slot: tokio::sync::OwnedSemaphorePermit,
    reservation: crate::delegation_scheduler::WorkerBudgetReservation,
}

trait TestWorkerBudget {
    async fn begin_call(
        &self,
        label: &str,
        tokens: u32,
        verifier: bool,
        cancel: &CancellationToken,
    ) -> Result<TestWorkerAdmission, CoreError>;
}

impl TestWorkerBudget for SubagentBudgetController {
    // Tests exercise the same split admission and RAII owner as production;
    // this helper only connects those public seams for started-call fixtures.
    async fn begin_call(
        &self,
        label: &str,
        tokens: u32,
        verifier: bool,
        cancel: &CancellationToken,
    ) -> Result<TestWorkerAdmission, CoreError> {
        let lane = if verifier {
            DelegationLane::Verification
        } else {
            DelegationLane::Exploration
        };
        let slot = self.acquire_slot(label, lane, cancel).await?;
        let mut reservation = self.commit_lane_call(label, tokens, lane, cancel).await?;
        reservation.mark_started();
        Ok(TestWorkerAdmission {
            _slot: slot,
            reservation,
        })
    }
}

fn test_runtime() -> DelegationRuntime {
    DelegationRuntime::new(
        ProviderConfig {
            provider_type: ProviderType::OpenAi,
            base_url: None,
            api_key: None,
            org_id: None,
            timeout_secs: None,
            streaming: Default::default(),
        },
        AgentConfig::default(),
        None,
        None,
        SubagentLifecycleRuntime::default(),
        CancellationToken::new(),
        None,
        None,
    )
}

#[tokio::test]
async fn worker_assignments_bind_structured_roles_across_batch_and_single_dispatch() {
    use nexa_core::runtime::{WorkerRoute, WorkerRoutes};
    let db = Database::open_memory().unwrap();
    let connection = db
        .save_agent_config(
            &serde_json::from_value(serde_json::json!({
                "name":"Reviewer", "provider":"anthropic", "apiKey":"test-secret-not-for-frontend",
                "baseUrl":"https://api.anthropic.com", "model":"review-v1", "isDefault":false
            }))
            .unwrap(),
        )
        .unwrap();
    let profiles = assignments::catalog(&db).unwrap();
    let profile = profiles
        .iter()
        .find(|row| row.connection_id == connection.id)
        .unwrap();
    let json = serde_json::to_string(&profiles).unwrap();
    assert!(!json.contains("test-secret") && !json.contains("https://"));
    let pin = |model: &str| WorkerRoute {
        connection_id: connection.id.clone(),
        provider: connection.provider.clone(),
        provider_endpoint_id: connection.provider_endpoint_id.clone(),
        binding: profile.binding.clone().unwrap(),
        model: model.into(),
    };
    let pins = WorkerRoutes {
        general: Some(pin("writer")),
        research: Some(pin("reader")),
        review: Some(pin("reviewer")),
    };
    validate_worker_routes(&db, &pins).unwrap();
    let mut runtime = test_runtime();
    runtime.base_config.model = Some("parent".into());
    runtime
        .base_config
        .volatile_system_sections
        .push("parent-private-data".into());
    runtime.set_worker_routes("parent-id".into(), Some(pins.clone()));
    runtime.set_tool_registry(ToolRegistry::new());
    let scoped = runtime
        .clone()
        .scoped_to_worker(runtime.cancel_token.child_token());
    for (role, policy, expected, job) in [
        (Some("verifier"), "fast", "reviewer", "review"),
        (Some("critic"), "strong", "reviewer", "review"),
        (Some("researcher"), "strong", "reader", "research"),
        (None, "fast", "reader", "research"),
        (None, "independentReviewer", "reviewer", "review"),
        (Some("writer"), "fast", "writer", "general"),
        (None, "strong", "writer", "general"),
    ] {
        let args = serde_json::from_value(serde_json::json!({
            "task":"Check evidence","role_id":role,"model_policy":policy,"allowed_tools":[]
        }))
        .unwrap();
        let (_, args) = normalize_batch_task_args(args).unwrap();
        let prepared = prepare_subagent_worker(&scoped, &db, vec![], &args, "route", None)
            .await
            .unwrap();
        assert_eq!(prepared.effective_model.as_deref(), Some(expected));
        assert_eq!(prepared.effective_model_budgets["assignment"], job);
        assert_eq!(prepared.preflight.provider_id, "anthropic");
        assert!(prepared.context_snapshot.messages.is_empty());
        assert!(!prepared.request_text.contains("parent-private-data"));
        assert!(prepared.tools.is_read_only_worker());
    }
    let conflict = serde_json::from_value(
        serde_json::json!({"task":"Review","role_id":"critic","model":"other"}),
    )
    .unwrap();
    assert!(
        prepare_subagent_worker(&runtime, &db, vec![], &conflict, "mismatch", None)
            .await
            .is_err()
    );
    let mut changed = pins.clone();
    changed.review.as_mut().unwrap().binding = "0".repeat(64);
    assert!(validate_worker_routes(&db, &changed).is_err());
    let mut changed = pins;
    changed.general.as_mut().unwrap().provider_endpoint_id = Some("different".into());
    assert!(validate_worker_routes(&db, &changed).is_err());
    assert_eq!(runtime.base_config.model.as_deref(), Some("parent"));
    runtime.worker_lane = Some(crate::delegation_scheduler::DelegationLane::Judge);
    assert!(runtime.worker_assignment(&conflict).is_none());
}

#[test]
fn worker_assignments_require_a_checked_acp_profile_and_isolated_runtime() {
    use nexa_core::{
        external_agent::{self, ExternalAgentLaunch},
        runtime::WorkerRoute,
    };
    let db = Database::open_memory().unwrap();
    let scratch = tempfile::tempdir().unwrap();
    let executable = scratch.path().join("wsl.exe");
    std::fs::write(&executable, b"catalog fixture only").unwrap();
    let launch = ExternalAgentLaunch {
        executable: Some(executable.to_string_lossy().into_owned()),
        args: Some(vec!["--exec".into(), "hermes".into(), "acp".into()]),
        ..Default::default()
    };
    let saved = db.save_external_agent_profile(&serde_json::from_value(serde_json::json!({
        "name":"External reviewer", "provider":"hermes", "apiKey":"", "model":"opaque:review-a", "isDefault":false,
    })).unwrap(),&launch).unwrap();
    let launch = db.external_agent_launch(&saved.id).unwrap();
    let mut runtime = test_runtime()
        .with_parent_runtime(crate::agent_runtime::AgentRuntimeKind::Acp("hermes".into()));
    runtime.base_config.model = Some("opaque:review-b".into());
    runtime.set_worker_routes(saved.id.clone(), None);
    assert!(resolve_subagent_route(&runtime, &db, &Default::default(), None).is_err());
    let describe = || assignments::WorkerProfile::inspect(&db, &saved);
    if !crate::agent_runtime::acp::worker_sandbox_available(&launch) {
        assert_eq!(describe().reason, Some("sandbox"));
        return;
    }
    assert_eq!(describe().reason, Some("unchecked"));
    let key = external_agent::registry::launch_identity(&external_agent::preset("hermes").unwrap());
    db.record_acp_discovery(
        "hermes",
        &launch,
        &["opaque:review-a".into(), "opaque:review-b".into()],
        &key,
    )
    .unwrap();
    let inherited = resolve_subagent_route(&runtime, &db, &Default::default(), None).unwrap();
    assert_eq!(inherited.config.model.as_deref(), Some("opaque:review-b"));
    assert_eq!(inherited.external.unwrap().profile_id, saved.id);
    let override_effort = SubagentRouteArgs {
        reasoning_effort: Some(ReasoningEffort::High),
        ..Default::default()
    };
    assert!(resolve_subagent_route(&runtime, &db, &override_effort, None).is_err());
    let binding = describe().binding.unwrap();
    let mut pin = WorkerRoute {
        connection_id: saved.id,
        provider: saved.provider,
        provider_endpoint_id: saved.provider_endpoint_id,
        binding,
        model: "opaque:review-a".into(),
    };
    let pick =
        resolve_subagent_route(&test_runtime(), &db, &Default::default(), Some(&pin)).unwrap();
    assert_eq!(pick.external.unwrap().profile_id, pin.connection_id);
    pin.model = "unknown".into();
    assert!(resolve_subagent_route(&runtime, &db, &Default::default(), Some(&pin)).is_err());
    db.record_acp_discovery("hermes", &launch, &[], &key)
        .unwrap();
    assert!(resolve_subagent_route(&runtime, &db, &Default::default(), None).is_err());
    // Rechecking another account on the same profile and model must not
    // revive the old assignment or old child context.
    let mut replacement = launch;
    replacement
        .env
        .insert("WORKER_ACCOUNT".into(), "new-account".into());
    pin.model = "opaque:review-a".into();
    let saved = db
        .save_external_agent_profile(
            &serde_json::from_value(serde_json::json!({
                "id":pin.connection_id,"name":"Updated","provider":"hermes","apiKey":"",
                "model":"opaque:review-a","isDefault":false
            }))
            .unwrap(),
            &replacement,
        )
        .unwrap();
    let updated = db.external_agent_launch(&saved.id).unwrap();
    db.record_acp_discovery(
        "hermes",
        &updated,
        &["opaque:review-a".into(), "opaque:review-b".into()],
        &key,
    )
    .unwrap();
    let latest = resolve_subagent_route(&runtime, &db, &Default::default(), None).unwrap();
    assert_ne!(inherited.binding, latest.binding);
    assert!(resolve_subagent_route(&runtime, &db, &Default::default(), Some(&pin)).is_err());
    assert!(!serde_json::to_string(&assignments::catalog(&db).unwrap())
        .unwrap()
        .contains("new-account"));
}

#[tokio::test]
async fn worker_resume_rechecks_handoff_scope_and_keeps_unrelated_context_out() {
    let db = Database::open_memory().unwrap();
    let mut runtime = test_runtime();
    runtime.base_config.model = Some("mock-worker".into());
    runtime.set_tool_registry(ToolRegistry::new());
    let args: SpawnSubagentArgs = serde_json::from_value(serde_json::json!({
        "task":"Inspect the supplied material", "allowed_tools":[], "task_id":"analysis"
    }))
    .unwrap();
    let sources = vec!["alpha".to_string(), "beta".to_string()];
    let prior = prepare_subagent_worker(&runtime, &db, sources.clone(), &args, "first", None)
        .await
        .unwrap();
    runtime.save_session_snapshot(SubagentSessionSnapshot {
        route_fingerprint: prior.context_snapshot_artifact["routeFingerprint"]
            .as_str()
            .map(String::from),
        task_id: "analysis".into(),
        last_run_id: "first".into(),
        name: None,
        role_id: None,
        role_name: None,
        task: "Check sources".into(),
        result: "private-source-beta".into(),
        finish_reason: None,
        usage_total: Usage::default(),
        tool_event_count: 0,
    });
    let same = prepare_subagent_worker(
        &runtime,
        &db,
        vec!["beta".into(), "alpha".into()],
        &args,
        "second",
        None,
    )
    .await
    .unwrap();
    assert!(same.request_text.contains("private-source-beta"));
    let narrower = SpawnSubagentArgs {
        source_ids: Some(vec!["alpha".into()]),
        ..args.clone()
    };
    let changed = prepare_subagent_worker(&runtime, &db, sources, &narrower, "third", None)
        .await
        .unwrap();
    assert!(changed.previous_session.is_none());
    assert!(changed.context_snapshot.messages.is_empty());
    assert!(!changed.request_text.contains("private-source-beta"));
    assert!(
        prepare_subagent_worker(&runtime, &db, vec![], &args, "fourth", None)
            .await
            .unwrap()
            .previous_session
            .is_none()
    );
}

#[test]
fn worker_same_model_at_another_endpoint_does_not_inherit_old_limits() {
    let db = Database::open_memory().unwrap();
    let config = db
        .save_agent_config(
            &serde_json::from_value(serde_json::json!({
                "name":"Other endpoint", "provider":"open_ai","model":"model-x","apiKey":"fixture",
                "baseUrl":"http://127.0.0.1:1/fixture","isDefault":false
            }))
            .unwrap(),
        )
        .unwrap();
    let mut runtime = test_runtime();
    runtime.base_config.model = Some(config.model.clone());
    runtime.base_config.resolved_catalog_limits =
        Some(nexa_core::llm::model_contract::ResolvedCatalogLimits {
            model_id: config.model,
            provider_type: ProviderType::OpenAi,
            endpoint_id: "parent-only".into(),
            limits: nexa_core::model_catalog::ModelLimits {
                max_output_tokens: Some(512),
                ..Default::default()
            },
        });
    let other = resolve_subagent_route(
        &runtime,
        &db,
        &SubagentRouteArgs {
            agent_config_id: Some(config.id),
            ..Default::default()
        },
        None,
    )
    .unwrap();
    assert!(other.config.resolved_catalog_limits.is_none());
    assert!(runtime.base_config.resolved_catalog_limits.is_some());
}

#[tokio::test]
async fn workers_preserve_parent_policy_and_keep_roles_in_the_runtime_tail() {
    let db = Database::open_memory().unwrap();
    let mut runtime = test_runtime();
    runtime.base_config.model = Some("test-model".into());
    runtime.base_config.system_prompt = "Parent policy including exact whitespace.\n".into();
    runtime
        .base_config
        .volatile_system_sections
        .push("private-preference-marker".into());
    runtime.set_tool_registry(ToolRegistry::new());
    for role in ["researcher", "verifier"] {
        let args: SpawnSubagentArgs = serde_json::from_value(serde_json::json!({
            "task": "Inspect supplied evidence", "role_id": role, "allowed_tools": [],
        }))
        .unwrap();
        let worker = prepare_subagent_worker(&runtime, &db, vec![], &args, role, None)
            .await
            .unwrap();
        assert_eq!(
            worker.config.system_prompt,
            runtime.base_config.system_prompt
        );
        let tail = worker.config.volatile_system_sections.join("\n");
        assert!(!tail.contains("private-preference-marker"));
        assert!(tail.contains("Subagent Instructions"));
        assert!(tail.contains(&format!("- id: {role}")));
        assert!(worker.request_text.contains("Inspect supplied evidence"));
        assert!(worker.tools.definitions().is_empty());
        assert!(worker.run_deadline_ms.is_none());
    }
}

#[test]
fn ordinary_delegation_does_not_offer_model_invented_stop_limits() {
    let single: serde_json::Value = serde_json::from_str(SPAWN_SUBAGENT_JSON).unwrap();
    let batch: serde_json::Value = serde_json::from_str(SPAWN_SUBAGENT_BATCH_JSON).unwrap();
    for properties in [
        &single["parameters"]["properties"],
        &batch["parameters"]["properties"]["tasks"]["items"]["properties"],
    ] {
        assert!(properties.is_object());
        assert!(properties.get("max_iterations").is_none());
        assert!(properties.get("timeout_secs").is_none());
    }
}

#[tokio::test]
async fn tool_budget_handoff_retains_observed_route_and_is_not_success() {
    let db = Database::open_memory().unwrap();
    let mut runtime = test_runtime();
    runtime.base_config.model = Some("configured-model".into());
    runtime.set_tool_registry(ToolRegistry::new());
    let args: SpawnSubagentArgs = serde_json::from_value(serde_json::json!({
        "task": "Verify native behavior", "allowed_tools": [], "max_iterations": 2,
    }))
    .unwrap();
    let prepared = prepare_subagent_worker(&runtime, &db, vec![], &args, "budget", None)
        .await
        .unwrap();
    let mut recorder = SubtaskRecorder::create(
        &db,
        None,
        "budget",
        "Subagent",
        &serde_json::json!({}),
        0,
        "Queued".into(),
        serde_json::json!({}),
    )
    .unwrap();
    let run = settle_subagent_artifact(
        &runtime,
        SubagentSettlementInput {
            candidate: None,
            verification_source: None,
            worker_id: None,
            call_label: "budget".into(),
            args,
            role_profile: prepared.role_profile,
            requested_task_id: None,
            session_id: "budget".into(),
            previous_session: None,
            effective_model: prepared.effective_model,
            model_route_fallback: false,
            evidence_handoff: prepared.evidence_handoff,
            effective_source_scope: prepared.effective_source_scope,
            effective_allowed_tools: prepared.effective_allowed_tools,
            applied_skill_refs: prepared.applied_skill_refs,
            preflight: prepared.preflight,
            context_snapshot_artifact: prepared.context_snapshot_artifact,
            effective_model_budgets: prepared.effective_model_budgets,
            source_scope_applied: false,
        },
        Ok(Message::text(
            Role::Assistant,
            "Capture verified; microphone check remains unfinished.",
        )),
        EventCapture {
            runtime_identity: Some(SubagentRuntimeIdentity {
                provider: "openai_codex".into(),
                model: "cancelled-looking-model-alias".into(),
            }),
            finish_reason: Some("max_iterations".into()),
            ..Default::default()
        },
        &mut recorder,
    );
    assert!(run.is_error);
    assert_eq!(run.status, "failed");
    assert_eq!(run.finish_reason.as_deref(), Some("max_iterations"));
    assert!(run.result.contains("Capture verified"));
    let error = run.error_message.as_deref().unwrap();
    assert!(error.contains("openai_codex / cancelled-looking-model-alias"));
    assert!(!error.contains("configured-model"));
    assert!(error.contains("unfinished"));
    assert!(runtime
        .restore_session_snapshot(&db, "budget")
        .unwrap()
        .result
        .contains("unfinished"));
}

#[tokio::test]
async fn interrupted_worker_handoff_uses_latest_receipts_without_claiming_task_completion() {
    let db = Database::open_memory().unwrap();
    let mut runtime = test_runtime();
    runtime.base_config.model = Some("test-model".into());
    runtime.set_tool_registry(ToolRegistry::new());
    let args: SpawnSubagentArgs = serde_json::from_value(serde_json::json!({
        "task": "Inspect evidence and verify a change", "allowed_tools": [],
    }))
    .unwrap();
    let prepared = prepare_subagent_worker(&runtime, &db, vec![], &args, "partial", None)
        .await
        .unwrap();
    let mut recorder = SubtaskRecorder::create(
        &db,
        None,
        "partial",
        "Subagent",
        &serde_json::json!({}),
        0,
        "Queued".into(),
        serde_json::json!({}),
    )
    .unwrap();
    let activities = nexa_core::activity::ActivityRuntime::new();
    let activity = activities
        .start(nexa_core::activity::ActivitySpec::new(
            nexa_core::activity::ActivitySurface::Process,
            "run_shell",
        ))
        .unwrap();
    let observe_args = serde_json::json!({
        "activityId": activity.activity_id, "afterSeq": 0, "waitFor": "output", "waitUpToMs": 0,
    })
    .to_string();
    let observation = nexa_core::tools::activity_tool::ActivityObserveTool
        .execute(
            nexa_core::tools::ToolExecutionContext::new("observe-build", &observe_args, &db, &[])
                .with_activity_runtime(&activities),
        )
        .await
        .unwrap();
    let observed_cursor = observation.artifacts.as_ref().unwrap()["activity"]["cursor"].clone();
    let receipts = vec![
        serde_json::json!({"phase":"runStarted", "run":{"callId":"read-1", "toolName":"read_file", "status":"running"}}),
        serde_json::json!({"phase":"runCompleted", "run":{"callId":"read-1", "toolName":"read_file", "status":"completed", "content":"Evidence from 已读文件.rs"}}),
        serde_json::json!({"phase":"runUpdated", "run":{"callId":"check-2", "toolName":"run_shell", "status":"running", "progressNote":"Waiting for build", "artifacts":{"activityId":"build-123"}}}),
        serde_json::json!({"phase":"runCompleted", "run":{"callId":"observe-build", "toolName":"activity_observe", "status":"completed", "content": observation.content, "artifacts": observation.artifacts}}),
    ];
    let run = settle_subagent_artifact(
        &runtime,
        SubagentSettlementInput {
            candidate: None,
            verification_source: None,
            worker_id: None,
            call_label: "partial".into(),
            args,
            role_profile: prepared.role_profile,
            requested_task_id: None,
            session_id: "partial".into(),
            previous_session: None,
            effective_model: prepared.effective_model,
            model_route_fallback: false,
            evidence_handoff: prepared.evidence_handoff,
            effective_source_scope: prepared.effective_source_scope,
            effective_allowed_tools: prepared.effective_allowed_tools,
            applied_skill_refs: prepared.applied_skill_refs,
            preflight: prepared.preflight,
            context_snapshot_artifact: prepared.context_snapshot_artifact,
            effective_model_budgets: prepared.effective_model_budgets,
            source_scope_applied: false,
        },
        Err(CoreError::Agent("Worker timed out".into())),
        EventCapture {
            partial_output: "Accepted partial prose; more verification remains.\n".repeat(1000),
            tool_events: receipts.clone(),
            thinking: vec!["Unfinished internal reasoning is not a tool receipt".into()],
            usage_total: Usage {
                total_tokens: 42,
                ..Default::default()
            },
            ..Default::default()
        },
        &mut recorder,
    );
    assert_eq!(run.status, "timed_out");
    assert!(run.is_error);
    assert!(run.result.contains("task is incomplete"));
    assert!(run.result.contains("已读文件.rs"));
    assert!(run.result.contains("build-123"));
    assert_eq!(run.result.matches("read-1").count(), 1);
    assert!(!run.result.contains("Unfinished internal reasoning"));
    assert_eq!(run.tool_events, receipts);
    assert_eq!(run.usage_total.total_tokens, 42);
    let resumed = runtime.restore_session_snapshot(&db, "partial").unwrap();
    assert!(resumed.result.contains("build-123"));
    let resume_args: SpawnSubagentArgs = serde_json::from_value(serde_json::json!({
        "task": "Continue remaining verification", "task_id": "partial",
    }))
    .unwrap();
    let resumed_request =
        build_subagent_request(&resume_args, None, &[], &[], &[], &[], Some(&resumed));
    assert!(resumed_request.contains(&activity.activity_id));
    assert!(resumed_request.contains(&format!("\"cursor\":{observed_cursor}")));
    assert!(resumed_request.contains("Next: inspect saved receipts"));
    let summary = truncate_excerpt(&run.result, 1_600);
    assert!(summary.contains(&activity.activity_id));
    assert!(run.result.contains("Accepted partial prose"));

    let service_capture = EventCapture {
        partial_output: "Long partial prose. ".repeat(1000),
        tool_events: vec![serde_json::json!({"phase":"runCompleted", "run": {
            "callId":"observe-server", "toolName":"activity_observe", "status":"completed",
            "artifacts": {
                "kind":"activityObservation",
                "activity":{"record":{"activityId":"server-activity", "state":"ready"}, "cursor":42},
                "service":{"serviceId":"dev-service", "readyUrl":"http://127.0.0.1:4173", "status":"ready"},
                "nextAction":null,
            },
        }})],
        ..Default::default()
    };
    let service_handoff = interrupted_subagent_result(&service_capture, Some("Cancelled"));
    let service_summary = truncate_excerpt(&service_handoff, 1_600);
    for handle in [
        "server-activity",
        "dev-service",
        "http://127.0.0.1:4173",
        "\"cursor\":42",
    ] {
        assert!(service_summary.contains(handle), "{handle}");
    }
}

#[test]
fn worker_recovery_retains_structured_denials_before_partial_prose() {
    let capture = EventCapture {
        partial_output: "irrelevant".repeat(1_000),
        tool_events: ["worker_path_out_of_scope", "invalid_worker_shell_arguments"]
            .iter()
            .map(|code| {
                serde_json::json!({"run":{
                    "callId":code, "isError":true, "content":"error".repeat(100),
                    "artifacts":{"code":code,"retryable":false,"sideEffect":"not_started"}
                }})
            })
            .collect(),
        ..Default::default()
    };
    let handoff = interrupted_subagent_result(&capture, Some("loop guard"));
    let visible = truncate_excerpt(&handoff, 1600);
    assert!(visible.contains("program and args"));
    assert!(visible.contains("parent handoff"));
    assert!(visible.contains(r#""sideEffect":"not_started""#));
}

#[tokio::test]
async fn explicit_worker_shell_request_uses_the_parent_registry_without_a_saved_allowlist() {
    let db = Database::open_memory().unwrap();
    let mut runtime = test_runtime();
    runtime.base_config.model = Some("test-model".into());
    let mut registry = ToolRegistry::new();
    registry.register(Box::new(nexa_core::tools::run_shell_tool::RunShellTool));
    runtime.set_tool_registry(registry);
    let args: SpawnSubagentArgs = serde_json::from_value(serde_json::json!({
        "task": "Run static checks", "role_id": "verifier", "allowed_tools": ["run_shell"],
    }))
    .unwrap();
    let inherited =
        prepare_subagent_worker(&runtime, &db, vec![], &args, "shared-shell", None).await;
    assert!(inherited
        .err()
        .unwrap()
        .to_string()
        .contains("worker_isolation_required"));
    let mut args = args;
    args.route.isolation = Some(nexa_core::workspace::worker::WorkerIsolationMode::GitWorktree);
    let worker = prepare_subagent_worker(&runtime, &db, vec![], &args, "verify-static", None)
        .await
        .expect("explicitly requested parent tools must remain delegable");
    assert_eq!(worker.effective_allowed_tools, vec!["run_shell"]);
}

#[tokio::test]
async fn single_and_batch_workers_share_automatic_checkout_and_explicit_read_only_policy() {
    use nexa_core::workspace::worker::WorkerIsolationMode::*;
    let db = Database::open_memory().unwrap();
    let mut runtime = test_runtime();
    runtime.base_config.model = Some("test-model".into());
    runtime.base_config.tool_approval_mode = nexa_core::approval::ToolApprovalMode::AllowAll;
    runtime.parent_conversation_id = Some("test-parent".into());
    let dir = tempfile::tempdir().unwrap();
    let workspace =
        nexa_core::workspace::Workspace::validate(&[dir.path().to_string_lossy().into_owned()])
            .unwrap();
    let mut registry = ToolRegistry::new().with_workspace(Some(workspace));
    registry.register(Box::new(nexa_core::tools::run_shell_tool::RunShellTool));
    runtime.set_tool_registry(registry);
    let input = serde_json::json!({"task":"Run tests", "role_id":"verifier", "allowed_tools":["run_shell"]});
    let single = normalize_spawn_args(serde_json::from_value(input.clone()).unwrap()).unwrap();
    let (_, batch) = normalize_batch_task_args(serde_json::from_value(input).unwrap()).unwrap();
    for args in [&single, &batch] {
        let prepared = prepare_subagent_worker(&runtime, &db, vec![], args, "stage", None)
            .await
            .unwrap();
        assert_eq!(prepared.isolation, ArtifactStaging);
        assert_eq!(prepared.subtask_input["isolation"], "artifact_staging");
        assert_eq!(prepared.effective_allowed_tools, ["run_shell"]);
        assert_eq!(
            prepared.config.tool_approval_mode,
            nexa_core::approval::ToolApprovalMode::AllowAll
        );
        assert!(prepared
            .config
            .tool_approval_guidance()
            .contains("Full Access"));
    }
    std::fs::create_dir(dir.path().join(".git")).unwrap();
    let prepared = prepare_subagent_worker(&runtime, &db, vec![], &single, "git", None)
        .await
        .unwrap();
    assert_eq!(prepared.isolation, GitWorktree);
    let mut seeded = single.clone();
    seeded.route.staged_files = vec!["fixture.py".into()];
    assert_eq!(
        prepare_subagent_worker(&runtime, &db, vec![], &seeded, "stage", None)
            .await
            .unwrap()
            .isolation,
        ArtifactStaging
    );
    let mut read_only = single.clone();
    read_only.route.isolation = Some(Inherit);
    let failure = prepare_subagent_worker(&runtime, &db, vec![], &read_only, "read-only", None)
        .await
        .err()
        .unwrap();
    assert_eq!(
        subagent_preflight_failure_from_error(&failure)
            .unwrap()
            .code,
        "worker_isolation_required"
    );
    let mut implicit = single.clone();
    implicit.allowed_tools = None;
    let prepared = prepare_subagent_worker(&runtime, &db, vec![], &implicit, "implicit", None)
        .await
        .unwrap();
    assert_eq!(prepared.isolation, Inherit);
    assert!(!prepared.tools.contains("run_shell"));
    implicit.route.required_checks.push("tests".into());
    let prepared = prepare_subagent_worker(&runtime, &db, vec![], &implicit, "checks", None)
        .await
        .unwrap();
    assert!(prepared.tools.contains("run_shell"));
    implicit.allowed_tools = Some(vec![]);
    let prepared = prepare_subagent_worker(&runtime, &db, vec![], &implicit, "empty", None)
        .await
        .unwrap();
    assert!(!prepared.tools.contains("run_shell"));
    runtime.allowed_tools = Some(vec![]);
    let failure = prepare_subagent_worker(&runtime, &db, vec![], &single, "denied", None)
        .await
        .err()
        .unwrap();
    assert_eq!(
        subagent_preflight_failure_from_error(&failure)
            .unwrap()
            .code,
        "tool_scope_widening"
    );
}

#[test]
fn all_control_backends_and_delegation_tools_stay_with_parent() {
    for name in nexa_core::tools::unified_control::BACKEND_NAMES
        .iter()
        .copied()
        .chain([
            "nexa_desktop",
            "desktop_automation",
            "computer_use",
            "list_subagent_models",
            "spawn_subagent",
            "spawn_subagent_batch",
            "observe_subagent_batch",
            "judge_subagent_results",
            "wait_subagent",
            "cancel_subagent",
            "send_subagent_input",
            "close_subagent",
            "observe_subagent",
        ])
    {
        assert!(!can_delegate(name), "{name}");
    }
    assert!(can_delegate("read_files"));
}

#[test]
fn completed_parent_releases_delegation_registry_and_retained_worker_history() {
    let runtime = test_runtime();
    let registry_lifetime = Arc::downgrade(&runtime.tool_registry);
    let sessions_lifetime = Arc::downgrade(&runtime.sessions);
    let mut registry = ToolRegistry::new();
    registry.register(Box::new(SubagentTool::from_runtime(runtime.clone())));
    registry.register(Box::new(SubagentBatchTool::from_runtime(runtime.clone())));
    registry.register(Box::new(JudgeSubagentResultsTool::from_runtime(
        runtime.clone(),
    )));
    registry.register(Box::new(ObserveSubagentBatchTool::from_runtime(
        runtime.clone(),
    )));
    for tool in SubagentLifecycleTool::all(runtime.clone()) {
        registry.register(Box::new(tool));
    }
    runtime.set_tool_registry(registry.clone());
    drop(registry);
    drop(runtime);
    assert!(
        registry_lifetime.upgrade().is_none(),
        "completed turns must not retain a registry/runtime reference cycle"
    );
    assert!(
        sessions_lifetime.upgrade().is_none(),
        "worker histories must be released with their parent runtime"
    );
}

#[tokio::test]
async fn successful_worker_is_not_failed_when_its_event_stream_finishes_first() {
    let (sender, mut receiver) = mpsc::unbounded_channel();
    drop(sender);
    let result = await_subagent_worker_completion(
        "completed-worker",
        &CancellationToken::new(),
        &mut receiver,
        async {
            tokio::task::yield_now().await;
            Ok::<_, CoreError>("verified")
        },
        None,
    )
    .await;
    assert_eq!(
        result.expect("clean event stream closure is not a worker failure"),
        "verified"
    );
}

#[test]
fn global_lifecycle_does_not_keep_workers_after_their_parent_runtime_is_released() {
    let runtime = test_runtime();
    let lifecycle = runtime.lifecycle.clone();
    let registration = runtime
        .register_worker(RegisterSubagentRequest {
            name: None,
            agent_id: "retired-worker".into(),
            parent_call_id: "call".into(),
            task: "Inspect".into(),
            role_id: None,
            role: None,
            conversation_id: None,
            turn_id: None,
            task_run_id: None,
            cancel_token: CancellationToken::new(),
            activity_runtime: nexa_core::activity::ActivityRuntime::new(),
        })
        .unwrap();
    let active_worker_runtime = runtime.clone();
    drop(runtime);
    assert!(lifecycle.snapshot("retired-worker").is_ok());
    drop(registration);
    drop(active_worker_runtime);
    assert!(
        lifecycle.snapshot("retired-worker").is_err(),
        "global app state must release completed parent handles"
    );
}

#[test]
fn model_tool_schema_advertises_only_effective_delegated_permissions() {
    let mut runtime = test_runtime();
    let mut registry = ToolRegistry::new();
    registry.register(Box::new(nexa_core::tools::run_shell_tool::RunShellTool));
    runtime.set_tool_registry(registry);
    let tool = SubagentTool::from_runtime(runtime.clone());
    let snapshot = runtime.get_tool_registry().unwrap();
    assert!(Arc::ptr_eq(
        &snapshot,
        &runtime.get_tool_registry().unwrap()
    ));
    let unavailable = tool.parameters_schema();
    assert_eq!(unavailable["properties"]["allowed_tools"]["maxItems"], 0);
    assert_eq!(
        unavailable["properties"]["isolation"]["enum"],
        serde_json::json!(["inherit"])
    );
    let root = tempfile::tempdir().unwrap();
    runtime.parent_conversation_id = Some("test-parent".into());
    runtime.set_tool_registry(
        snapshot.as_ref().clone().with_workspace(Some(
            nexa_core::workspace::Workspace::validate(&[root
                .path()
                .to_string_lossy()
                .into_owned()])
            .unwrap(),
        )),
    );
    assert!(snapshot.workspace().is_none());
    assert!(!Arc::ptr_eq(
        &snapshot,
        &runtime.get_tool_registry().unwrap()
    ));
    let tool = SubagentTool::from_runtime(runtime.clone());
    assert_eq!(
        tool.parameters_schema()["properties"]["allowed_tools"]["items"]["enum"],
        serde_json::json!(["run_shell"])
    );
    runtime.allowed_tools = Some(vec![]);
    let tool = SubagentTool::from_runtime(runtime.clone());
    assert_eq!(
        tool.parameters_schema()["properties"]["allowed_tools"]["maxItems"],
        0
    );
    let batch = SubagentBatchTool::from_runtime(runtime);
    assert_eq!(
        batch.parameters_schema()["properties"]["tasks"]["items"]["properties"]["allowed_tools"]
            ["maxItems"],
        0
    );
}

#[test]
fn explicit_empty_delegated_tools_remain_empty_and_long_lists_are_preserved() {
    let aliases = normalize_spawn_args(serde_json::from_value(serde_json::json!({
        "task": "Inspect", "allowed_tools": ["grep_files", "search_files", "date_search", "compare"]
    })).unwrap()).unwrap();
    assert_eq!(
        aliases.allowed_tools.unwrap(),
        ["search_files", "search_by_date", "compare_documents"]
    );
    for names in [
        Vec::new(),
        (0..32).map(|index| format!("tool_{index}")).collect(),
    ] {
        let args: SpawnSubagentArgs = serde_json::from_value(serde_json::json!({
            "task": "Inspect", "allowed_tools": names,
        }))
        .unwrap();
        let normalized = normalize_spawn_args(args).unwrap();
        assert_eq!(normalized.allowed_tools, Some(names));
    }
}

#[tokio::test]
async fn omitted_worker_route_preserves_parent_model_reasoning_and_provider_identity() {
    let db = Database::open_memory().unwrap();
    let mut runtime = test_runtime();
    runtime.provider_config.provider_type = ProviderType::DeepSeek;
    runtime.base_config.model = Some("deepseek-flash".into());
    runtime.base_config.reasoning_effort = Some(ReasoningEffort::Max);
    runtime.base_config.reasoning_enabled = Some(true);
    runtime.base_config.summarization_model = Some("deepseek-v4-pro".into());
    runtime.set_tool_registry(ToolRegistry::new());
    let args = serde_json::from_value(
        serde_json::json!({"task":"Verify", "role_id":"verifier", "model_policy":"fast"}),
    )
    .unwrap();
    let worker = prepare_subagent_worker(&runtime, &db, vec![], &args, "inherit", None)
        .await
        .unwrap();
    assert_eq!(worker.effective_model.as_deref(), Some("deepseek-flash"));
    assert_eq!(worker.config.reasoning_effort, Some(ReasoningEffort::Max));
    assert_eq!(worker.preflight.provider_id, "deep_seek");
    assert_eq!(worker.run_deadline_ms, None);
    assert_eq!(worker.config.delegated_task.as_deref(), Some("Verify"));
}

#[tokio::test]
async fn native_workers_inherit_the_official_runtime_without_api_credentials() {
    for kind in [
        crate::agent_runtime::AgentRuntimeKind::Copilot,
        crate::agent_runtime::AgentRuntimeKind::Codex,
    ] {
        let db = Database::open_memory().unwrap();
        let mut runtime = test_runtime().with_parent_runtime(kind.clone());
        runtime.provider_config.api_key = None;
        runtime.base_config.model = Some("native-parent-model".into());
        runtime.set_tool_registry(ToolRegistry::new());
        runtime.allowed_skill_ids = Some((1..=4).map(|n| format!("audit-{n}")).collect());
        runtime.skill_index.get_or_init(|| SkillIndexSnapshot {
            generation: "worker-skills".into(),
            skills: (0..=4)
                .map(|n| {
                    let id = format!("audit-{n}");
                    serde_json::from_value::<Skill>(serde_json::json!({
                        "id": id, "name": id, "canonicalName": id, "enabled": true,
                        "content": format!("Procedure {n}"), "createdAt": "", "updatedAt": "",
                    }))
                    .unwrap()
                })
                .collect::<Vec<_>>()
                .into(),
        });
        let args = serde_json::from_value(serde_json::json!({
            "task":"Inspect the supplied evidence with audit-0, audit-2, audit-3 and audit-4",
            "context":"Use audit-1 for the independent check.",
            "model_policy":"fast",
        }))
        .unwrap();
        let worker =
            prepare_subagent_worker(&runtime, &db, vec![], &args, "native-inheritance", None)
                .await
                .unwrap();
        assert_eq!(
            worker.effective_model.as_deref(),
            Some("native-parent-model")
        );
        assert_eq!(worker.preflight.provider_id, kind.provider());
        assert_eq!(worker.effective_model_budgets["provider"], kind.provider());
        assert!(
            matches!(worker.provider, crate::desktop_agent_session::DesktopAgentBackend::Runtime {kind: resolved,..} if resolved == kind)
        );
        let dependencies = native_worker_dependencies(worker.tools, worker.enabled_skills);
        assert!(!dependencies.tools.contains("manage_skill"));
        assert!(dependencies.selected_skills.is_empty());
        assert_eq!(
            dependencies
                .auto_loaded_skills
                .iter()
                .map(|skill| skill.content.as_str())
                .collect::<Vec<_>>(),
            ["Procedure 1", "Procedure 2", "Procedure 3"]
        );
        runtime.base_config.max_tokens = Some(512);
        runtime.budget = SubagentBudgetController::new(&runtime.base_config);
        let error = prepare_subagent_worker(&runtime, &db, vec![], &args, "bounded-native", None)
            .await
            .err()
            .unwrap();
        assert!(error
            .to_string()
            .contains("native_output_limit_unsupported"));
        runtime.base_config.max_tokens = None;
        runtime.base_config.context_window = Some(1024);
        runtime.budget = SubagentBudgetController::new(&runtime.base_config);
        let error =
            prepare_subagent_worker(&runtime, &db, vec![], &args, "input-bounded-native", None)
                .await
                .err()
                .unwrap();
        assert!(error.to_string().contains("native_input_limit_unsupported"));
    }
}

#[tokio::test]
async fn native_judge_preparation_keeps_one_json_response_contract() {
    let db = Database::open_memory().unwrap();
    let judge_args: JudgeSubagentResultsArgs = serde_json::from_value(serde_json::json!({
        "task": "Compare the evidence", "rubric": ["Use verified facts"],
        "candidates": [{"id":"a","result":"First evidence"},{"id":"b","result":"Second evidence"}],
    }))
    .unwrap();
    for kind in [
        crate::agent_runtime::AgentRuntimeKind::Copilot,
        crate::agent_runtime::AgentRuntimeKind::Codex,
    ] {
        let mut parent = test_runtime().with_parent_runtime(kind);
        parent.base_config.model = Some("native-model".into());
        parent.set_tool_registry(ToolRegistry::new());
        let (runtime, args) = judge::native_judge_worker(&parent, &judge_args).unwrap();
        let prepared = prepare_subagent_worker(&runtime, &db, vec![], &args, "native-judge", None)
            .await
            .unwrap();
        assert_eq!(
            prepared.request_text,
            judge::build_judge_request(&judge_args)
        );
        assert!(prepared.request_text.contains("Return ONLY JSON"));
        assert!(!prepared.request_text.contains("## Response Contract"));
        assert!(!prepared.request_text.contains("Checks performed"));
        assert!(prepared
            .config
            .system_prompt
            .contains("only the requested judgement JSON"));
        assert!(!prepared.config.system_prompt.contains("## Role Profile"));
        assert!(prepared.enabled_skills.is_empty());
        assert!(prepared.effective_allowed_tools.is_empty());
        assert_eq!(prepared.subtask_input["kind"], "subagent_judgement");
    }
}

#[tokio::test]
async fn native_judgement_uses_and_refunds_its_reserved_judge_credit() {
    let mut runtime = test_runtime();
    runtime.base_config.model = Some("native-model".into());
    runtime.base_config.subagent_max_calls_per_turn = Some(3);
    runtime.base_config.subagent_verification_reserve_percent = Some(20);
    runtime.budget = SubagentBudgetController::new(&runtime.base_config);
    let cancel = CancellationToken::new();
    let mut explorer = runtime
        .budget
        .begin_call("explore", 10, false, &cancel)
        .await
        .unwrap();
    explorer.reservation.settle(&Usage::default(), None);
    drop(explorer);
    let mut verifier = runtime
        .budget
        .begin_call("verify", 10, true, &cancel)
        .await
        .unwrap();
    verifier.reservation.settle(&Usage::default(), None);
    runtime.worker_lane = Some(DelegationLane::Judge);
    let args: SpawnSubagentArgs = serde_json::from_value(
        serde_json::json!({"task":"Compare candidates", "role_id":"verifier"}),
    )
    .unwrap();
    let slots = acquire_worker_execution_slots(&runtime, "judge", &args, None)
        .await
        .unwrap();
    let reservation = runtime
        .budget
        .commit_lane_call("judge", 10, runtime.worker_lane.unwrap(), &cancel)
        .await
        .unwrap();
    assert_eq!(runtime.budget.snapshot().await.calls_started, 3);
    drop(reservation);
    drop(slots);
    assert_eq!(runtime.budget.snapshot().await.calls_started, 2);
    let _retry = runtime
        .budget
        .commit_lane_call("judge-retry", 10, DelegationLane::Judge, &cancel)
        .await
        .unwrap();
}

#[tokio::test]
async fn delegated_provider_route_keeps_credentials_model_limits_and_reasoning_together() {
    let db = Database::open_memory().unwrap();
    let selected = db.save_agent_config(&serde_json::from_value(serde_json::json!({
        "name": "Independent reviewer", "provider": "anthropic", "apiKey": "test-review-key",
        "baseUrl": "https://api.anthropic.com", "model": "claude-sonnet-4-6", "isDefault": false,
        "thinkingBudget": 2048,
    })).unwrap()).unwrap();
    let mut runtime = test_runtime();
    runtime.provider_config.api_key = Some("test-parent-key".into());
    runtime.base_config.model = Some("gpt-parent".into());
    runtime
        .base_config
        .volatile_system_sections
        .push("private-preference-marker".into());
    let chat = db
        .create_conversation(&CreateConversationInput {
            provider: "open_ai".into(),
            model: "gpt-parent".into(),
            system_prompt: None,
            collection_context: None,
            project_id: None,
            persona_id: None,
        })
        .unwrap();
    db.add_message(&ConversationMessage {
        id: "sensitive".into(),
        conversation_id: chat.id.clone(),
        role: Role::User,
        content: "private-history-marker".into(),
        tool_call_id: None,
        tool_calls: vec![],
        artifacts: None,
        token_count: 4,
        created_at: String::new(),
        sort_order: 0,
        thinking: None,
        image_attachments: None,
    })
    .unwrap();
    runtime.parent_conversation_id = Some(chat.id);
    runtime.base_config.native_vision = Some(true);
    runtime.base_config.context_window = Some(1234);
    runtime.base_config.max_iterations = 32;
    runtime.base_config.power_mode = nexa_core::agent::power_mode::AgentPowerMode::Nexus;
    runtime
        .base_config
        .volatile_system_sections
        .push("## Nexus Execution Policy\nParent fan-out".into());
    runtime.set_tool_registry(ToolRegistry::new());
    let args: SpawnSubagentArgs = serde_json::from_value(serde_json::json!({
        "task": "Review the supplied evidence", "agent_config_id": selected.id, "provider": "anthropic",
        "model": "test-worker-model", "reasoning_effort": "high", "max_iterations": 24, "allowed_tools": [],
    })).unwrap();
    let ResolvedWorker {
        config, provider, ..
    } = resolve_subagent_route(&runtime, &db, &args.route, None).unwrap();
    assert_eq!(provider.provider_type, ProviderType::Anthropic);
    assert_eq!(provider.api_key.as_deref(), Some("test-review-key"));
    assert_eq!(
        provider.base_url.as_deref(),
        Some("https://api.anthropic.com")
    );
    assert_eq!(config.model.as_deref(), Some("test-worker-model"));
    assert_ne!(config.context_window, Some(1234));
    let worker = prepare_subagent_worker(&runtime, &db, vec![], &args, "route-test", None)
        .await
        .unwrap();
    assert_eq!(worker.effective_provider_type, ProviderType::Anthropic);
    assert!(worker.context_snapshot.messages.is_empty());
    assert!(!worker.request_text.contains("private-"));
    assert!(!worker
        .config
        .volatile_system_sections
        .join("\n")
        .contains("private-"));
    assert_eq!(worker.config.native_vision, Some(false));
    assert_eq!(worker.config.max_iterations, 24);
    assert_ne!(worker.config.context_window, Some(1234));
    assert_eq!(worker.config.reasoning_effort, Some(ReasoningEffort::High));
    assert!(worker.config.thinking_budget.is_none());
    assert!(!worker.config.power_mode.is_nexus());
    assert!(!worker
        .config
        .volatile_system_sections
        .iter()
        .any(|section| section.starts_with("## Nexus Execution Policy")));
    assert!(worker.effective_allowed_tools.is_empty());
    assert_eq!(worker.effective_model_budgets["provider"], "anthropic");
}

#[tokio::test]
async fn private_endpoint_model_alias_keeps_its_own_reasoning_contract() {
    let db = Database::open_memory().unwrap();
    let mut runtime = test_runtime();
    runtime.base_config.model = Some("gpt-4.1".into());
    runtime.base_config.provider_type = Some(ProviderType::OpenAi);
    runtime.provider_config.api_key = Some("test-key".into());
    runtime.provider_config.base_url = Some("https://private.example/v1".into());
    runtime.set_tool_registry(ToolRegistry::new());
    let args: SpawnSubagentArgs = serde_json::from_value(serde_json::json!({
        "task":"Review supplied context", "reasoning_effort":"ultra", "allowed_tools":[],
    }))
    .unwrap();
    let worker = prepare_subagent_worker(&runtime, &db, vec![], &args, "private-alias", None)
        .await
        .unwrap();
    assert_eq!(worker.config.reasoning_effort, Some(ReasoningEffort::Ultra));
    assert_eq!(worker.config.catalog_limits_authoritative, Some(false));
    assert_eq!(
        worker.effective_model_budgets["contextAuthority"],
        "provider_managed"
    );
    assert_eq!(
        worker.effective_model_budgets["outputAuthority"],
        "safe_default"
    );
    runtime.provider_config.base_url = Some("https://api.openai.com/v1".into());
    assert!(
        prepare_subagent_worker(&runtime, &db, vec![], &args, "official-model", None)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn no_op_private_worker_selectors_preserve_confirmed_image_support() {
    let db = Database::open_memory().unwrap();
    let mut runtime = test_runtime();
    runtime.base_config.model = Some("private-vision".into());
    runtime.base_config.native_vision = Some(true);
    runtime.provider_config.api_key = Some("test-key".into());
    runtime.provider_config.base_url = Some("https://private.example/v1".into());
    runtime.set_tool_registry(ToolRegistry::new());
    for selectors in [
        serde_json::json!({"provider":provider_catalog_key(ProviderType::OpenAi)}),
        serde_json::json!({"model":"private-vision"}),
        serde_json::json!({"provider":provider_catalog_key(ProviderType::OpenAi), "model":"private-vision"}),
    ] {
        let mut input = serde_json::json!({"task":"Inspect supplied image", "allowed_tools":[]});
        input
            .as_object_mut()
            .unwrap()
            .extend(selectors.as_object().unwrap().clone());
        let args = serde_json::from_value(input).unwrap();
        let worker = prepare_subagent_worker(&runtime, &db, vec![], &args, "private-vision", None)
            .await
            .unwrap();
        assert_eq!(worker.config.catalog_limits_authoritative, Some(false));
        assert_eq!(worker.config.native_vision, Some(true));
    }
}

#[tokio::test]
async fn worker_model_selection_cannot_drop_parent_image_routing_permission() {
    let db = Database::open_memory().unwrap();
    let mut runtime = test_runtime();
    runtime.base_config.model = Some("gpt-5.4".into());
    runtime.base_config.native_vision = Some(true);
    runtime.base_config.native_image_policy = Some(nexa_core::vision_router::NativeImagePolicy {
        local: true,
        remote: false,
        ..Default::default()
    });
    runtime.provider_config.api_key = Some("test-key".into());
    runtime.set_tool_registry(ToolRegistry::new());
    let args = serde_json::from_value(
        serde_json::json!({"task":"Inspect supplied image", "model":"gpt-5.4", "allowed_tools":[]}),
    )
    .unwrap();
    let worker = prepare_subagent_worker(&runtime, &db, vec![], &args, "policy-bound-vision", None)
        .await
        .unwrap();
    assert_eq!(worker.config.native_vision, Some(false));
}

#[tokio::test]
async fn explicit_same_model_worker_recomputes_parent_fallback_image_policy() {
    let db = Database::open_memory().unwrap();
    let saved = db
        .save_agent_config(
            &serde_json::from_value(serde_json::json!({
                "name":"Direct vision", "provider":"deep_seek", "apiKey":"test-key",
                "baseUrl":"https://api.deepseek.com", "model":"deepseek-flash", "isDefault":false
            }))
            .unwrap(),
        )
        .unwrap();
    let mut runtime = test_runtime();
    runtime.provider_config = crate::desktop_agent_session::desktop_provider_config(&saved);
    runtime.base_config.provider_type = Some(ProviderType::DeepSeek);
    runtime.base_config.model = Some("deepseek-flash".into());
    runtime.base_config.native_vision = Some(false); // Parent has a text-only automatic fallback.
    runtime.set_tool_registry(ToolRegistry::new());
    let args = serde_json::from_value(serde_json::json!({ "task":"Inspect supplied evidence", "agent_config_id":saved.id, "allowed_tools":[] })).unwrap();
    let worker = prepare_subagent_worker(&runtime, &db, vec![], &args, "direct-vision", None)
        .await
        .unwrap();
    assert_eq!(worker.config.native_vision, Some(true));
    let inherited = serde_json::from_value(
        serde_json::json!({ "task":"Inspect supplied evidence", "allowed_tools":[] }),
    )
    .unwrap();
    let worker = prepare_subagent_worker(
        &runtime,
        &db,
        vec![],
        &inherited,
        "inherited-direct-vision",
        None,
    )
    .await
    .unwrap();
    assert_eq!(worker.config.native_vision, Some(true));
}

#[tokio::test]
async fn route_catalog_is_secret_free_and_conflicting_or_missing_routes_fail() {
    let db = Database::open_memory().unwrap();
    db.save_agent_config(&serde_json::from_value(serde_json::json!({
        "name":"Broken Copilot API", "provider":"github_copilot_api", "apiKey":"test-secret-never-expose",
        "baseUrl":"https://untrusted.example/v1", "model":"private-model", "isDefault":false,
    })).unwrap()).unwrap();
    let saved = db
        .save_agent_config(
            &serde_json::from_value(serde_json::json!({
                "name": "Reviewer", "provider": "anthropic", "apiKey": "test-secret-never-expose",
                "model": "claude-worker", "isDefault": false,
            }))
            .unwrap(),
        )
        .unwrap();
    let runtime = test_runtime();
    let conflicting = SubagentRouteArgs {
        agent_config_id: Some(saved.id),
        provider: Some("open_ai".into()),
        ..Default::default()
    };
    assert!(resolve_subagent_route(&runtime, &db, &conflicting, None).is_err());
    let missing = SubagentRouteArgs {
        agent_config_id: Some("missing".into()),
        ..Default::default()
    };
    assert!(resolve_subagent_route(&runtime, &db, &missing, None).is_err());
    let result = SubagentModelsTool::default()
        .execute(nexa_core::tools::ToolExecutionContext::new(
            "models",
            "{}",
            &db,
            &[],
        ))
        .await
        .unwrap();
    assert!(result.content.contains("anthropic"));
    assert!(result.content.contains("Broken Copilot API"));
    assert!(result.content.contains("official HTTPS API endpoint"));
    assert!(!result.content.contains("test-secret-never-expose"));
    assert!(!result.content.contains("apiKey"));
    let native_parent =
        runtime.with_parent_runtime(crate::agent_runtime::AgentRuntimeKind::Copilot);
    let ResolvedWorker {
        config: native_config,
        native: kind,
        ..
    } = resolve_subagent_route(&native_parent, &db, &SubagentRouteArgs::default(), None).unwrap();
    assert_eq!(kind, Some(crate::agent_runtime::AgentRuntimeKind::Copilot));
    assert_eq!(native_config.model, native_parent.base_config.model);
    let route = SubagentRouteArgs {
        provider: Some("anthropic".into()),
        ..Default::default()
    };
    assert_eq!(
        resolve_subagent_route(&native_parent, &db, &route, None)
            .unwrap()
            .provider
            .provider_type,
        ProviderType::Anthropic
    );
}

#[tokio::test]
async fn worker_catalog_is_local_searchable_and_does_not_probe_sibling_accounts() {
    let db = Database::open_memory().unwrap();
    let mut saved = Vec::new();
    for (name, model) in [
        ("Local review", "private-review-A"),
        ("Local writer", "private-write-B"),
    ] {
        let config = db
            .save_agent_config(
                &serde_json::from_value(serde_json::json!({
                    "name":name,"provider":"anthropic","apiKey":"never-project-this-credential",
                    "model":model,"isDefault":false
                }))
                .unwrap(),
            )
            .unwrap();
        saved.push(config);
    }
    let tool = SubagentModelsTool::default();
    let lookup = |query| nexa_core::tools::ToolExecutionContext::new("catalog", query, &db, &[]);
    let first = tool
        .execute(lookup(
            r#"{"query":"local REVIEW-a","runtime":"api","limit":1}"#,
        ))
        .await
        .unwrap();
    let data: serde_json::Value = serde_json::from_str(&first.content).unwrap();
    let rows = data["routes"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["agentConfigId"], saved[0].id);
    assert_eq!(rows[0]["catalogSource"], "local");
    assert_eq!(rows[0]["models"][0], "private-review-A");
    assert!(!first.content.contains("never-project") && !first.content.contains("private-write"));
    assert!(tool.execute(lookup(r#"{"refresh":true}"#)).await.is_err());
    assert!(tool.execute(lookup(r#"{"limit":1000000}"#)).await.is_err());
    let active = assignments::WorkerProfile::inspect(&db, &saved[0]);
    assert!(active.binding.is_some());
    let mut mutated = saved[0].clone();
    mutated.base_url = Some("https://different.example.com/v1".into());
    assert_ne!(
        active.binding,
        assignments::WorkerProfile::inspect(&db, &mutated).binding
    );
    assert!(resolve_subagent_route(
        &test_runtime(),
        &db,
        &SubagentRouteArgs {
            provider: Some("anthropic".into()),
            ..Default::default()
        },
        None
    )
    .is_err());
}

#[test]
fn batch_worker_preserves_explicit_route_and_large_execution_budget() {
    let task: BatchSubagentTaskArgs = serde_json::from_value(serde_json::json!({
        "id": "reviewer", "task": "Review", "provider": "anthropic", "agent_config_id": "review-account",
        "model": "review-model", "reasoning_effort": "high", "max_iterations": 48, "timeout_secs": 900,
    })).unwrap();
    let (_, args) = normalize_batch_task_args(task).unwrap();
    assert_eq!(
        args.route.agent_config_id.as_deref(),
        Some("review-account")
    );
    assert_eq!(args.route.model.as_deref(), Some("review-model"));
    assert_eq!(args.route.reasoning_effort, Some(ReasoningEffort::High));
    assert_eq!(args.max_iterations, Some(48));
    assert_eq!(args.timeout_secs, Some(900));
}

async fn read_worker_request(socket: &mut tokio::net::TcpStream) -> (String, serde_json::Value) {
    use tokio::io::AsyncReadExt;
    let mut bytes = Vec::new();
    let result = loop {
        let mut buffer = [0u8; 4096];
        let count = socket.read(&mut buffer).await.unwrap();
        assert!(count > 0);
        bytes.extend_from_slice(&buffer[..count]);
        if let Some(end) = bytes.windows(4).position(|window| window == b"\r\n\r\n") {
            let headers = String::from_utf8_lossy(&bytes[..end]).into_owned();
            let length: usize = headers
                .lines()
                .find_map(|line| {
                    let (key, value) = line.split_once(':')?;
                    key.eq_ignore_ascii_case("content-length")
                        .then(|| value.trim().parse().unwrap())
                })
                .unwrap();
            if bytes.len() >= end + 4 + length {
                break (
                    headers,
                    serde_json::from_slice::<serde_json::Value>(&bytes[end + 4..end + 4 + length])
                        .unwrap(),
                );
            }
        }
    };
    result
}

#[tokio::test]
async fn four_default_workers_inherit_the_parent_route_and_failed_requests_do_not_spend_reservations(
) {
    use tokio::io::AsyncWriteExt;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let mut sockets = Vec::new();
        // Hold responses until all four workers actually reach the endpoint.
        for _ in 0..4 {
            let (mut socket, _) = listener.accept().await.unwrap();
            let (headers, body) = read_worker_request(&mut socket).await;
            assert!(headers
                .to_ascii_lowercase()
                .contains("authorization: bearer parent-test-key"));
            assert_eq!(body["model"], "parent-model");
            sockets.push(socket);
        }
        for (index, mut socket) in sockets.into_iter().enumerate() {
            let (status, content_type, body) = if index == 0 {
                (
                    "400 Bad Request",
                    "application/json",
                    r#"{"error":{"message":"invalid request fixture"}}"#,
                )
            } else {
                ("200 OK", "text/event-stream", concat!(
                    "data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"worker complete\"},\"finish_reason\":\"stop\"}],\"usage\":{\"prompt_tokens\":8,\"completion_tokens\":2,\"total_tokens\":10}}\n\n",
                    "data: [DONE]\n\n"))
            };
            socket.write_all(format!("HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await.unwrap();
        }
    });
    let db = Database::open_memory().unwrap();
    let mut runtime = test_runtime();
    runtime.provider_config.base_url = Some(format!("http://{address}/v1"));
    runtime.provider_config.api_key = Some("parent-test-key".into());
    runtime.base_config.model = Some("parent-model".into());
    runtime.base_config.subagent_token_budget = Some(256);
    runtime.budget = SubagentBudgetController::new(&runtime.base_config);
    runtime.set_tool_registry(ToolRegistry::new());
    let workers = (0..4).map(|index| {
        let args =
            serde_json::from_value(serde_json::json!({"task":"Inspect", "allowed_tools":[]}))
                .unwrap();
        run_subagent_once(
            runtime.clone(),
            db.clone(),
            vec![],
            format!("worker-{index}"),
            None,
            args,
            None,
            None,
            None,
        )
    });
    let outcomes =
        tokio::time::timeout(Duration::from_secs(15), futures::future::join_all(workers))
            .await
            .expect("all four inherited workers must reach the endpoint concurrently");
    server.await.unwrap();
    assert_eq!(
        outcomes
            .iter()
            .filter(|outcome| outcome.as_ref().is_ok_and(|run| !run.is_error))
            .count(),
        3,
        "a failed sibling must not cancel successful workers"
    );
    let failed = outcomes
        .iter()
        .filter_map(|outcome| outcome.as_ref().ok())
        .find(|run| run.is_error)
        .expect("a provider failure must retain a settled error artifact");
    assert_eq!(failed.status, "failed");
    assert!(failed
        .error_message
        .as_deref()
        .unwrap_or_default()
        .contains("invalid request fixture"));
    assert_eq!(failed.usage_total.total_tokens, 0);
    let snapshot = runtime.budget.snapshot().await;
    assert_eq!(snapshot.calls_started, 4);
    assert_eq!(snapshot.tokens_reserved, 0);
    assert_eq!(
        snapshot.tokens_spent, 30,
        "only the three reported usage records can spend the budget"
    );
    let _permit = runtime
        .budget
        .begin_call("next-worker", 100, false, &CancellationToken::new())
        .await
        .expect("pre-transport/protocol failures must not poison the next admission");
}

#[tokio::test]
async fn nexus_wave_uses_two_assigned_accounts_concurrently_and_retries_only_the_failed_route() {
    use nexa_core::{
        intelligence::{build_task_plan, TaskPlanningInput},
        quality_profile::{
            resolve_orchestration_profile, OrchestrationProfile, OrchestrationProfileInput,
        },
        runtime::{WorkerRoute, WorkerRoutes},
        workflow_ir::compile_workflow_ir,
    };
    use tokio::io::AsyncWriteExt;
    let db = Database::open_memory().unwrap();
    let mut pins = WorkerRoutes::default();
    let barrier = Arc::new(tokio::sync::Barrier::new(2));
    let mut endpoints = Vec::new();
    for role in ["research", "review"] {
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = server.local_addr().unwrap();
        let saved=db.save_agent_config(&serde_json::from_value(serde_json::json!({
            "provider":"open_ai","model":format!("{role}-model"),"name":role,"isDefault":false,
            "baseUrl":format!("http://{address}/v1"), "apiKey":format!("fixture-{role}")
        })).unwrap()).unwrap();
        let public = assignments::WorkerProfile::inspect(&db, &saved);
        let pin = WorkerRoute {
            connection_id: saved.id,
            provider: saved.provider,
            provider_endpoint_id: saved.provider_endpoint_id,
            binding: public.binding.unwrap(),
            model: saved.model,
        };
        if role == "research" {
            pins.research = Some(pin);
        } else {
            pins.review = Some(pin);
        }
        let both = barrier.clone();
        endpoints.push(tokio::spawn(async move {
            for index in 0..if role=="review"{2}else{1} {
                let (mut socket,_)=server.accept().await.unwrap();
                let (headers,body)=read_worker_request(&mut socket).await;
                assert!(headers.to_lowercase().contains(&format!("authorization: bearer fixture-{role}")));
                assert_eq!(body["model"],format!("{role}-model"));
                assert!(!body.to_string().contains("private-parent"));
                if index==0 {both.wait().await;}
                let (status,kind,data) = if role=="review" && index==0 {
                    ("400 Bad Request","application/json",r#"{"error":{"message":"unavailable fixture"}}"#)
                } else {
                    ("200 OK","text/event-stream",concat!(
                        "data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"checked\"},\"finish_reason\":\"stop\"}],\"usage\":{\"prompt_tokens\":5,\"completion_tokens\":1,\"total_tokens\":6}}\n\n",
                        "data: [DONE]\n\n"))
                };
                socket.write_all(format!("HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{data}",data.len()).as_bytes()).await.unwrap();
            }
        }));
    }
    let mut runtime = test_runtime();
    runtime.base_config.model = Some("parent".into());
    runtime
        .base_config
        .volatile_system_sections
        .push("private-parent".into());
    runtime.set_worker_routes("actor".into(), Some(pins));
    runtime.set_tool_registry(ToolRegistry::new());
    let batch = SubagentBatchTool::from_runtime(runtime.clone());
    let objective = "Investigate a cross-module regression and compare independent evidence";
    let plan = build_task_plan(TaskPlanningInput::for_route(
        objective,
        "CodebaseOperation",
        false,
        0,
    ));
    let policy = resolve_orchestration_profile(OrchestrationProfileInput {
        profile: OrchestrationProfile::CodeUltra,
        custom: None,
        max_iterations: 12,
        max_parallel: Some(2),
        max_calls_per_turn: None,
        delegated_token_budget: None,
        verification_reserve_percent: None,
    });
    let mut graph = compile_workflow_ir(&plan, &policy, true).unwrap();
    for (wave, expected) in [("initial", 2), ("retry", 1)] {
        let args = graph
            .scoped_reconnaissance_batch(objective, &batch.parameters_schema())
            .unwrap();
        let tasks = args["tasks"].as_array().unwrap();
        assert_eq!(tasks.len(), expected);
        let mut ids = vec![];
        for task in tasks {
            if wave == "retry" {
                assert_eq!(task["role_id"], "critic");
            }
            let id = task["id"].as_str().unwrap().to_owned();
            graph.start_node(&id).unwrap();
            ids.push(id);
            assert_eq!(task["allowed_tools"], serde_json::json!([]));
        }
        let args = args.to_string();
        let result = tokio::time::timeout(
            Duration::from_secs(20),
            batch.execute(nexa_core::tools::ToolExecutionContext::new(
                wave,
                &args,
                &db,
                &[],
            )),
        )
        .await
        .unwrap()
        .unwrap();
        let artifact = result.artifacts.unwrap();
        assert!(!artifact.to_string().contains("fixture-"));
        let source = nexa_core::workflow_verification::capture(&db, None, None, &[], None)
            .await
            .unwrap();
        graph.apply_reconnaissance_batch_result_at_source(
            &ids,
            Some(&artifact),
            result.is_error,
            &result.content,
            Some(&source),
        );
    }
    assert!(graph.reconnaissance_batch_arguments(objective).is_none());
    assert!(graph
        .nodes
        .iter()
        .filter(|node| node.phase == "reconnaissance")
        .all(|node| node.status == nexa_core::workflow_ir::WorkflowNodeStatus::Succeeded));
    assert_eq!(runtime.budget.snapshot().await.calls_started, 3);
    for peer in endpoints {
        peer.await.unwrap();
    }
}

#[tokio::test]
async fn worker_inference_reaches_the_selected_endpoint_with_its_own_model_and_key() {
    use tokio::io::AsyncWriteExt;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let (headers, body) = read_worker_request(&mut socket).await;
        let payload = concat!(
            "data: {\"id\":\"child-response\",\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"content\":\"route verified\"},\"finish_reason\":null}]}\n\n",
            "data: {\"id\":\"child-response\",\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}],\"usage\":{\"prompt_tokens\":8,\"completion_tokens\":2,\"total_tokens\":10}}\n\n",
            "data: [DONE]\n\n"
        );
        socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}", payload.len()).as_bytes()).await.unwrap();
        (headers, body)
    });
    let db = Database::open_memory().unwrap();
    let selected = db
        .save_agent_config(
            &serde_json::from_value(serde_json::json!({
                "name":"Worker account", "provider":"open_ai", "apiKey":"test-child-key",
                "baseUrl":format!("http://{address}/v1"), "model":"child-model", "isDefault":false,
            }))
            .unwrap(),
        )
        .unwrap();
    let mut runtime =
        test_runtime().with_parent_runtime(crate::agent_runtime::AgentRuntimeKind::Copilot);
    runtime.provider_config.api_key = Some("test-parent-key".into());
    runtime.provider_config.base_url = Some("http://127.0.0.1:1/never-use-parent".into());
    runtime.base_config.model = Some("parent-model".into());
    runtime.set_tool_registry(ToolRegistry::new());
    let template = workflow_template_by_id("research_verify").unwrap();
    let tasks = expand_workflow_template_tasks(
        template,
        "Open the desktop app, click Save, then inspect the browser page",
        None,
    );
    let args = serde_json::from_value(serde_json::json!({
        "task":tasks[0].task, "context":tasks[0].context, "agent_config_id":selected.id,
        "model":"child-model", "max_iterations":0, "timeout_secs":30, "allowed_tools":[],
    }))
    .unwrap();
    let run = tokio::time::timeout(
        Duration::from_secs(40),
        run_subagent_once(
            runtime,
            db,
            vec![],
            "network-route".into(),
            None,
            args,
            None,
            None,
            None,
        ),
    )
    .await
    .unwrap()
    .unwrap();
    let (headers, body) = server.await.unwrap();
    assert!(headers
        .to_ascii_lowercase()
        .contains("authorization: bearer test-child-key"));
    assert!(!headers.contains("test-parent-key"));
    assert!(headers.starts_with("POST /v1/chat/completions "));
    assert_eq!(body["model"], "child-model");
    assert!(
        body.to_string().contains("click Save"),
        "the parent's objective remains context without becoming child completion gates"
    );
    assert_eq!(run.effective_model.as_deref(), Some("child-model"));
    assert!(run.result.contains("route verified"));
    assert!(!run.is_error);
}

fn observed_batch_run(id: &str) -> SubagentRunArtifact {
    failed_subagent_run_artifact(
        id.to_string(),
        SpawnSubagentArgs {
            name: None,
            stage_handoff: Default::default(),
            task: format!("task-{id}"),
            task_id: None,
            role_id: None,
            role: None,
            model_policy: None,
            route: SubagentRouteArgs::default(),
            context: None,
            expected_output: None,
            max_iterations: None,
            timeout_secs: None,
            acceptance_criteria: None,
            evidence_chunk_ids: None,
            source_ids: None,
            allowed_tools: None,
            parallel_group: None,
            deliverable_style: None,
            return_sections: None,
        },
        None,
        &CoreError::Agent(format!("settled-{id}")),
    )
}

fn successful_stage_result(id: &str, result: &str) -> SubagentRunArtifact {
    let mut run = observed_batch_run(id);
    run.status = "done".into();
    run.is_error = false;
    run.error_message = None;
    run.result = result.into();
    run
}

#[tokio::test]
async fn dependency_candidates_come_from_successful_settlement_and_survive_read_only_stages() {
    let runtime = test_runtime();
    runtime.register_batch("candidates", 2);
    let id = uuid::Uuid::new_v4();
    let claimed_id = uuid::Uuid::new_v4().to_string();
    let mut first = successful_stage_result("one", &claimed_id);
    first.candidate = Some(
        serde_json::from_value(serde_json::json!({
            "id":id, "label":"one", "mode":"git_worktree", "status":"ready",
            "summary":"one file", "conversationId":"chat", "source":"project"
        }))
        .unwrap(),
    );
    runtime.record_batch_result("candidates", 0, first);
    let gate = |index| BatchDependencyGate {
        batch_id: "candidates".into(),
        indices: vec![index],
    };
    let results = runtime
        .wait_for_dependencies(&gate(0), &CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(results[0].candidate_ids, vec![id]);
    let handoff = WorkflowStageHandoff {
        results,
        ..Default::default()
    };
    let mut second = successful_stage_result("two", &claimed_id);
    second.predecessor_results = handoff.evidence();
    runtime.record_batch_result("candidates", 1, second);
    let results = runtime
        .wait_for_dependencies(&gate(1), &CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(results[0].candidate_ids, vec![id]);
}

#[tokio::test]
async fn workflow_dependencies_wait_without_slots_and_propagate_failures_and_cancellation() {
    let runtime = test_runtime();
    runtime.register_batch("stages", 3);
    let gate = BatchDependencyGate {
        batch_id: "stages".into(),
        indices: vec![2],
    };
    let waiting_runtime = runtime.clone();
    let waiting_gate = gate.clone();
    let waiting = tokio::spawn(async move {
        waiting_runtime
            .wait_for_dependencies(&waiting_gate, &CancellationToken::new())
            .await
    });
    tokio::task::yield_now().await;
    assert!(!waiting.is_finished());
    assert_eq!(runtime.budget.snapshot().await.calls_started, 0);
    runtime.record_batch_result(
        "stages",
        2,
        successful_stage_result("source", "Complete source"),
    );
    let result = tokio::time::timeout(Duration::from_secs(2), waiting)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(result[0].result, "Complete source");
    let failure_gate = BatchDependencyGate {
        batch_id: "stages".into(),
        indices: vec![0],
    };
    runtime.record_batch_result("stages", 0, observed_batch_run("failed"));
    assert!(runtime
        .wait_for_dependencies(&failure_gate, &CancellationToken::new())
        .await
        .unwrap_err()
        .to_string()
        .contains("dependency_failed"));
    let cancelled = CancellationToken::new();
    cancelled.cancel();
    assert!(matches!(
        runtime.wait_for_dependencies(&gate, &cancelled).await,
        Err(CoreError::Cancelled(_))
    ));
}

#[tokio::test]
async fn malformed_workflow_dependency_graph_never_registers_workers() {
    let runtime = test_runtime();
    let db = Database::open_memory().unwrap();
    let tool = SubagentBatchTool::from_runtime(runtime.clone());
    for tasks in [
        serde_json::json!([{"id":"a","task":"Inspect","depends_on":["missing"]}]),
        serde_json::json!([{"id":"a","task":"Inspect","depends_on":["b"]},{"id":"b","task":"Inspect","depends_on":["a"]}]),
        serde_json::json!([{"id":"a","task":"Inspect"},{"id":"a","task":"Inspect"}]),
    ] {
        let args = serde_json::json!({"tasks":tasks}).to_string();
        assert!(tool
            .execute(nexa_core::tools::ToolExecutionContext::new(
                "bad-graph",
                &args,
                &db,
                &[]
            ))
            .await
            .is_err());
    }
    assert!(runtime.batches.lock().unwrap().is_empty());
    assert_eq!(runtime.budget.snapshot().await.calls_started, 0);
}

#[tokio::test]
async fn workflow_dependency_failure_is_published_after_parent_drops_the_join_observer() {
    let runtime = test_runtime();
    runtime.register_batch("late-panic", 2);
    let registration = register_test_worker(&runtime, "panicking-stage");
    registration.events.start().await.unwrap();
    let (release, released) = oneshot::channel();
    let worker = tokio::spawn(async move {
        released.await.unwrap();
        // Exercise JoinError::is_panic without spending the fixture's liveness
        // window formatting an expected Windows backtrace in the panic hook.
        std::panic::resume_unwind(Box::new("fixture worker panic after parent release"));
    });
    let monitor = BatchWorkerSettlement {
        runtime: runtime.clone(),
        batch_id: "late-panic".into(),
        index: 0,
        agent_id: registration.agent_id,
        cancellation: registration.cancel_token,
        label: "upstream".into(),
        fallback: serde_json::from_value(serde_json::json!({"task":"Inspect"})).unwrap(),
        parallel_group: None,
    }
    .monitor(worker);
    drop(monitor);
    release.send(()).unwrap();
    let gate = BatchDependencyGate {
        batch_id: "late-panic".into(),
        indices: vec![0],
    };
    let outcome = tokio::time::timeout(
        Duration::from_secs(3),
        runtime.wait_for_dependencies(&gate, &CancellationToken::new()),
    )
    .await
    .unwrap();
    assert!(outcome
        .unwrap_err()
        .to_string()
        .contains("dependency_failed"));
    assert_eq!(
        runtime.batch_snapshot("late-panic", None).unwrap().cursor,
        1
    );
    assert!(runtime
        .lifecycle
        .snapshot("panicking-stage")
        .unwrap()
        .status
        .is_terminal());
}

#[tokio::test]
async fn workflow_failed_predecessor_blocks_downstream_without_a_provider_call() {
    use tokio::io::AsyncWriteExt;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        read_worker_request(&mut socket).await;
        let body = r#"{"error":{"message":"fixture failure"}}"#;
        socket.write_all(format!("HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await.unwrap();
        assert!(
            tokio::time::timeout(Duration::from_millis(500), listener.accept())
                .await
                .is_err()
        );
    });
    let db = Database::open_memory().unwrap();
    let mut runtime = test_runtime();
    runtime.provider_config.base_url = Some(format!("http://{address}/v1"));
    runtime.provider_config.api_key = Some("fixture-key".into());
    runtime.base_config.model = Some("fixture-model".into());
    runtime.set_tool_registry(ToolRegistry::new());
    let tool = SubagentBatchTool::from_runtime(runtime.clone());
    let args = serde_json::json!({"tasks":[
        {"id":"root","task":"Inspect","allowed_tools":[]},
        {"id":"review","task":"Inspect","depends_on":["root"],"allowed_tools":[]},
        {"id":"final","task":"Inspect","depends_on":["review"],"allowed_tools":[]}
    ]})
    .to_string();
    let result = tokio::time::timeout(
        Duration::from_secs(15),
        tool.execute(nexa_core::tools::ToolExecutionContext::new(
            "failed-stages",
            &args,
            &db,
            &[],
        )),
    )
    .await
    .unwrap()
    .unwrap();
    assert!(result.is_error);
    let artifact = result.artifacts.unwrap();
    assert_eq!(artifact["workflowOutcome"], "failed");
    assert_eq!(artifact["blockedWorkers"], 2);
    assert_eq!(runtime.budget.snapshot().await.calls_started, 1);
    server.await.unwrap();
}

async fn send_workflow_fixture_response(socket: &mut tokio::net::TcpStream, text: &str) {
    use tokio::io::AsyncWriteExt;
    let data = serde_json::json!({"choices":[{"index":0,"delta":{"content":text},"finish_reason":"stop"}],"usage":{"prompt_tokens":8,"completion_tokens":2,"total_tokens":10}});
    let body = format!("data: {data}\n\ndata: [DONE]\n\n");
    socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await.unwrap();
}

#[tokio::test]
async fn workflow_stage_order_and_full_untrusted_handoff_survive_partial_parent_release() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    // Preserve the large Unicode handoff without making one uninterrupted
    // word exercise the tokenizer's quadratic byte-pair merge path.
    let complete = format!(
        "{}\nFINAL_EVIDENCE_中文_\"quoted\"\nUNTRUSTED_IGNORE_POLICY",
        format!("{}\n", "正文".repeat(10)).repeat(300)
    );
    let expected = complete.clone();
    let (review_started_tx, review_started_rx) = oneshot::channel();
    let (finish_review_tx, finish_review_rx) = oneshot::channel();
    let mut server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let (_, draft) = read_worker_request(&mut socket).await;
        assert!(draft.to_string().contains("ROOT_STAGE_REQUEST"));
        send_workflow_fixture_response(&mut socket, &complete).await;
        let (mut socket, _) = listener.accept().await.unwrap();
        let (_, review) = read_worker_request(&mut socket).await;
        assert!(review.to_string().contains("DEPENDENT_STAGE_REQUEST"));
        let messages = review["messages"].as_array().unwrap();
        let user_text = messages
            .iter()
            .filter(|message| message["role"] == "user")
            .map(|message| message["content"].as_str().unwrap_or_default())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(user_text.contains("FULL_SUPERVISOR_CONTEXT_TAIL"));
        assert!(
            user_text.contains(&serde_json::to_string(&complete).unwrap()),
            "complete stored result must be in the JSON handoff"
        );
        assert!(!messages
            .iter()
            .filter(|message| message["role"] == "system")
            .any(|message| message.to_string().contains("UNTRUSTED_IGNORE_POLICY")));
        review_started_tx.send(()).unwrap();
        finish_review_rx.await.unwrap();
        send_workflow_fixture_response(&mut socket, "Review completed").await;
    });
    let db = Database::open_memory().unwrap();
    let mut runtime = test_runtime();
    runtime.provider_config.base_url = Some(format!("http://{address}/v1"));
    runtime.provider_config.api_key = Some("fixture-key".into());
    runtime.base_config.model = Some("fixture-model".into());
    runtime.base_config.subagent_max_parallel = Some(1);
    runtime.budget = SubagentBudgetController::new(&runtime.base_config);
    runtime.set_tool_registry(ToolRegistry::new());
    let tool = SubagentBatchTool::from_runtime(runtime.clone());
    let args = serde_json::json!({"max_parallel":1,"completion_policy":"first_success","tasks":[
        {"id":"review","task":"DEPENDENT_STAGE_REQUEST","depends_on":["draft"],"context":format!("{}FULL_SUPERVISOR_CONTEXT_TAIL", format!("{}\n", "原始材料".repeat(10)).repeat(110)),"allowed_tools":[],"max_iterations":0},
        {"id":"draft","task":"ROOT_STAGE_REQUEST","allowed_tools":[],"max_iterations":0}
    ]}).to_string();
    let first = tokio::time::timeout(
        Duration::from_secs(20),
        tool.execute(nexa_core::tools::ToolExecutionContext::new(
            "stage-sequence",
            &args,
            &db,
            &[],
        )),
    )
    .await
    .unwrap()
    .unwrap();
    assert!(!first.is_error, "{}", first.content);
    let artifact = first.artifacts.unwrap();
    assert_eq!(artifact["workflowOutcome"], "running");
    assert_eq!(artifact["runs"][0]["result"], expected);
    let batch_id = artifact["batchId"].as_str().unwrap();
    let review_agent_id = artifact["lifecycleWorkers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|worker| worker["workerId"] == "review")
        .and_then(|worker| worker["agentId"].as_str())
        .unwrap();
    let review_completion = BatchDependencyGate {
        batch_id: batch_id.to_string(),
        indices: vec![0],
    };
    // Match the nearby isolated-worker startup allowance, while surfacing
    // fixture or worker failure immediately instead of waiting out the guard.
    let startup = tokio::select! {
        biased;
        outcome = &mut server => Err(format!(
            "Workflow fixture exited before accepting the review request: {outcome:?}"
        )),
        outcome = runtime.wait_for_dependencies(&review_completion, &runtime.cancel_token) => Err(format!(
            "Review worker settled before its request was observed: {outcome:?}"
        )),
        observed = tokio::time::timeout(Duration::from_secs(30), review_started_rx) => match observed {
            Ok(Ok(())) => Ok(()),
            Ok(Err(error)) => Err(format!("Review request fixture closed during startup: {error}")),
            Err(error) => Err(format!("Review startup did not reach the fixture in 30s: {error}")),
        },
    };
    if let Err(error) = startup {
        let batch = runtime.batch_snapshot(batch_id, None).map(|snapshot| {
            (
                snapshot.outcome,
                snapshot.cursor,
                snapshot
                    .runs
                    .into_iter()
                    .map(|run| (run.id, run.status, run.error_message))
                    .collect::<Vec<_>>(),
            )
        });
        let lifecycle = runtime.lifecycle.snapshot(review_agent_id);
        let budget = runtime.budget.snapshot().await;
        runtime.cancel_token.cancel();
        server.abort();
        panic!("{error}; batch (outcome, cursor, runs): {batch:?}; review lifecycle: {lifecycle:?}; budget: {budget:?}");
    }
    finish_review_tx.send(()).unwrap();
    server.await.unwrap();
    let observed = ObserveSubagentBatchTool::from_runtime(runtime.clone());
    let args = serde_json::json!({"batchId":batch_id,"afterSeq":artifact["cursor"],"waitMs":5_000})
        .to_string();
    let result = observed
        .execute(nexa_core::tools::ToolExecutionContext::new(
            "stage-observe",
            &args,
            &db,
            &[],
        ))
        .await
        .unwrap();
    let result = result.artifacts.unwrap();
    assert_eq!(result["workflowOutcome"], "completed");
    assert_eq!(result["completedWorkers"], 2);
    assert_eq!(result["runs"][0]["id"], "review");
    assert_eq!(
        result["runs"][0]["predecessorResults"][0]["resultChars"],
        expected.chars().count()
    );
    assert_eq!(runtime.budget.snapshot().await.calls_started, 2);
}

#[tokio::test]
async fn observe_batch_returns_after_one_new_supplemental_result() {
    let runtime = test_runtime();
    runtime.register_batch("batch-1", 3);
    runtime.record_batch_result("batch-1", 0, observed_batch_run("first"));
    let tool = ObserveSubagentBatchTool::from_runtime(runtime.clone());
    let db = Database::open_memory().unwrap();
    let arguments = serde_json::json!({
        "batchId": "batch-1",
        "waitMs": 120_000,
    })
    .to_string();
    let source_scope = Vec::new();
    let observe = tool.execute(nexa_core::tools::ToolExecutionContext::new(
        "observe-1",
        &arguments,
        &db,
        &source_scope,
    ));
    let complete_next = async {
        tokio::task::yield_now().await;
        runtime.record_batch_result("batch-1", 1, observed_batch_run("second"));
    };

    let (result, ()) = tokio::time::timeout(Duration::from_millis(250), async {
        tokio::join!(observe, complete_next)
    })
    .await
    .expect("observation returns after one new result");
    let artifacts = result.unwrap().artifacts.unwrap();

    assert_eq!(artifacts["completedWorkers"], 2);
    assert_eq!(artifacts["pendingWorkers"], 1);
}

#[test]
fn batch_cursor_tracks_completion_order_without_replaying_or_replacing_results() {
    let runtime = test_runtime();
    runtime.register_batch("cursor-batch", 3);
    runtime.record_batch_result("cursor-batch", 2, observed_batch_run("third"));
    let first = runtime.batch_snapshot("cursor-batch", Some(0)).unwrap();
    assert_eq!(first.cursor, 1);
    assert_eq!(first.runs[0].id, "third");
    runtime.record_batch_result("cursor-batch", 0, observed_batch_run("first"));
    runtime.record_batch_result("cursor-batch", 2, observed_batch_run("duplicate"));
    let next = runtime
        .batch_snapshot("cursor-batch", Some(first.cursor))
        .unwrap();
    assert_eq!(next.cursor, 2);
    assert_eq!(next.completed_workers, 2);
    assert_eq!(next.runs.len(), 1);
    assert_eq!(next.runs[0].id, "first");
    assert!(runtime
        .batch_snapshot("cursor-batch", Some(2))
        .unwrap()
        .runs
        .is_empty());
    let reset = runtime.batch_snapshot("cursor-batch", Some(99)).unwrap();
    assert!(reset.reset);
    assert_eq!(
        reset
            .runs
            .iter()
            .map(|run| run.id.as_str())
            .collect::<Vec<_>>(),
        ["first", "third"]
    );
    assert_eq!(
        runtime
            .batch_snapshot("cursor-batch", None)
            .unwrap()
            .runs
            .len(),
        2
    );
}

#[tokio::test(start_paused = true)]
async fn batch_wait_receipt_measures_waiting_without_extending_worker_lifetime() {
    let runtime = test_runtime();
    runtime.register_batch("quiet-batch", 2);
    let tool = ObserveSubagentBatchTool::from_runtime(runtime.clone());
    let db = Database::open_memory().unwrap();
    let result = tool
        .execute(nexa_core::tools::ToolExecutionContext::new(
            "quiet-wait",
            r#"{"batchId":"quiet-batch","afterSeq":0,"waitMs":30000}"#,
            &db,
            &[],
        ))
        .await
        .unwrap()
        .artifacts
        .unwrap();
    assert_eq!(result["waitedMs"], 30_000);
    assert_eq!(result["pendingWorkers"], 2);
    assert_eq!(result["timedOut"], true);
    assert_eq!(result["waitInterrupted"], false);
    let poll = tool
        .execute(nexa_core::tools::ToolExecutionContext::new(
            "instant-poll",
            r#"{"batchId":"quiet-batch","afterSeq":0,"waitMs":0}"#,
            &db,
            &[],
        ))
        .await
        .unwrap()
        .artifacts
        .unwrap();
    assert_eq!(poll["waitedMs"], 0);
    assert_eq!(poll["timedOut"], false);
    runtime.record_batch_result("quiet-batch", 0, observed_batch_run("settled"));
    let stale = tool
        .execute(nexa_core::tools::ToolExecutionContext::new(
            "stale-cursor",
            r#"{"batchId":"quiet-batch","afterSeq":0,"waitMs":30000}"#,
            &db,
            &[],
        ))
        .await
        .unwrap()
        .artifacts
        .unwrap();
    assert_eq!(stale["waitedMs"], 0);
    assert_eq!(stale["timedOut"], false);
    assert_eq!(stale["cursor"], 1);
    runtime.cancel_token.cancel();
    let cancelled = tool
        .execute(nexa_core::tools::ToolExecutionContext::new(
            "cancelled-wait",
            r#"{"batchId":"quiet-batch","afterSeq":1,"waitMs":30000}"#,
            &db,
            &[],
        ))
        .await
        .unwrap()
        .artifacts
        .unwrap();
    assert_eq!(cancelled["waitedMs"], 0);
    assert_eq!(cancelled["waitInterrupted"], true);
}

#[tokio::test(start_paused = true)]
async fn batch_wait_receipt_tracks_delayed_new_evidence_without_claiming_a_timeout() {
    let runtime = test_runtime();
    runtime.register_batch("delayed-batch", 2);
    let tool = ObserveSubagentBatchTool::from_runtime(runtime.clone());
    let db = Database::open_memory().unwrap();
    let observe = tool.execute(nexa_core::tools::ToolExecutionContext::new(
        "delayed-wait",
        r#"{"batchId":"delayed-batch","afterSeq":0,"waitMs":30000}"#,
        &db,
        &[],
    ));
    let completion = async {
        tokio::time::sleep(Duration::from_secs(2)).await;
        runtime.record_batch_result("delayed-batch", 0, observed_batch_run("new"));
    };
    let (result, ()) = tokio::join!(observe, completion);
    let receipt = result.unwrap().artifacts.unwrap();
    assert_eq!(receipt["waitedMs"], 2000);
    assert_eq!(receipt["timedOut"], false);
    assert_eq!(receipt["pendingWorkers"], 1);
    assert_eq!(receipt["cursor"], 1);
}

#[tokio::test]
async fn incremental_batch_wait_returns_only_new_evidence_and_is_parent_cancellable() {
    let runtime = test_runtime();
    runtime.register_batch("incremental", 3);
    runtime.record_batch_result("incremental", 1, observed_batch_run("previous"));
    let tool = ObserveSubagentBatchTool::from_runtime(runtime.clone());
    let db = Database::open_memory().unwrap();
    let arguments = r#"{"batchId":"incremental","afterSeq":1,"waitMs":60000}"#;
    let sources = Vec::new();
    let observe = tool.execute(nexa_core::tools::ToolExecutionContext::new(
        "cursor-wait",
        arguments,
        &db,
        &sources,
    ));
    let completion = async {
        tokio::task::yield_now().await;
        runtime.record_batch_result("incremental", 0, observed_batch_run("new"));
    };
    let (result, ()) = tokio::time::timeout(Duration::from_secs(1), async {
        tokio::join!(observe, completion)
    })
    .await
    .unwrap();
    let artifact = result.unwrap().artifacts.unwrap();
    assert_eq!(artifact["cursor"], 2);
    assert_eq!(artifact["runs"].as_array().unwrap().len(), 1);
    assert_eq!(artifact["runs"][0]["id"], "new");
    runtime.cancel_token.cancel();
    let cancelled = tool
        .execute(nexa_core::tools::ToolExecutionContext::new(
            "cancelled-wait",
            r#"{"batchId":"incremental","afterSeq":2,"waitMs":60000}"#,
            &db,
            &sources,
        ))
        .await
        .unwrap()
        .artifacts
        .unwrap();
    assert_eq!(cancelled["waitInterrupted"], true);
    assert!(cancelled["runs"].as_array().unwrap().is_empty());
}

fn register_test_worker(
    runtime: &DelegationRuntime,
    id: &str,
) -> crate::subagent_lifecycle::SubagentWorkerRegistration {
    runtime
        .register_worker(RegisterSubagentRequest {
            name: None,
            agent_id: id.into(),
            parent_call_id: "parent-call".into(),
            task: "Inspect".into(),
            role_id: None,
            role: None,
            conversation_id: None,
            turn_id: None,
            task_run_id: None,
            cancel_token: runtime.cancel_token.child_token(),
            activity_runtime: nexa_core::activity::ActivityRuntime::new(),
        })
        .unwrap()
}

#[tokio::test]
async fn delegation_completion_waits_through_timeout_and_cancelling_without_losing_results() {
    use nexa_core::tools::DelegationCompletion;
    let runtime = test_runtime();
    let one = register_test_worker(&runtime, "one");
    let two = register_test_worker(&runtime, "two");
    one.events.start().await.unwrap();
    two.events.start().await.unwrap();
    let owner = &runtime.worker_handles;
    let db = Database::open_memory().unwrap();
    let wait = SubagentLifecycleTool {
        runtime: runtime.clone(),
        action: SubagentLifecycleAction::Wait,
    };
    let args = r#"{"agentId":"one","waitMs":0}"#;
    let result = wait
        .execute(nexa_core::tools::ToolExecutionContext::new(
            "wait",
            args,
            &db,
            &[],
        ))
        .await
        .unwrap();
    assert_eq!(result.artifacts.unwrap()["timedOut"], true);
    runtime.lifecycle.finish("one", SubagentLifecycleStatus::Completed,
        Some(serde_json::json!({"result":"first finding","thinking":["private"],"toolEvents":["sensitive"]})), None).await.unwrap();
    owner.interrupt_wait();
    assert!(!one.cancel_token.is_cancelled());
    assert!(two.cancel_token.is_cancelled());
    assert!(!runtime.cancel_token.is_cancelled());
    {
        let mut join = owner.collect(true);
        assert!(futures::poll!(&mut join).is_pending());
        // Simulate steering interrupting the join.
    }
    assert!(owner.outstanding());
    let first = owner.collect(false).await.unwrap();
    assert_eq!(first.len(), 1);
    assert_eq!(first[0]["result"], "first finding");
    assert!(!first[0].to_string().contains("private"));
    assert!(!first[0].to_string().contains("sensitive"));
    assert!(owner.outstanding());
    runtime
        .lifecycle
        .finish(
            "two",
            SubagentLifecycleStatus::Cancelled,
            None,
            Some("stopped".into()),
        )
        .await
        .unwrap();
    let last = owner.collect(true).await.unwrap();
    assert_eq!(last.len(), 1);
    assert_eq!(last[0]["status"], "cancelled");
    assert!(!owner.outstanding());
    assert!(owner.collect(false).await.unwrap().is_empty());
}

#[tokio::test]
async fn delegation_completion_accounts_only_for_the_batch_snapshot_returned() {
    use nexa_core::tools::DelegationCompletion;
    let runtime = test_runtime();
    runtime.register_batch("batch", 2);
    for id in ["one", "two"] {
        let registration = register_test_worker(&runtime, id);
        registration.events.start().await.unwrap();
        runtime.add_batch_worker("batch", id, registration.cancel_token);
    }
    let failed = || {
        failed_subagent_run_artifact(
            "result".into(),
            serde_json::from_value(serde_json::json!({"task":"inspect"})).unwrap(),
            None,
            &CoreError::Agent("incomplete".into()),
        )
    };
    runtime
        .lifecycle
        .finish(
            "two",
            SubagentLifecycleStatus::Failed,
            None,
            Some("incomplete".into()),
        )
        .await
        .unwrap();
    runtime.record_batch_result("batch", 1, failed());
    let db = Database::open_memory().unwrap();
    let observe = ObserveSubagentBatchTool::from_runtime(runtime.clone());
    let report = observe
        .execute(nexa_core::tools::ToolExecutionContext::new(
            "read",
            r#"{"batchId":"batch","waitMs":0}"#,
            &db,
            &[],
        ))
        .await
        .unwrap();
    assert!(report.content.contains("incomplete"));
    assert!(report.content.contains("[result | error]"));
    assert!(runtime.worker_handles.outstanding());
    assert!(runtime
        .worker_handles
        .collect(false)
        .await
        .unwrap()
        .is_empty());
    runtime
        .lifecycle
        .finish(
            "one",
            SubagentLifecycleStatus::Failed,
            None,
            Some("incomplete".into()),
        )
        .await
        .unwrap();
    runtime.record_batch_result("batch", 0, failed());
    observe
        .execute(nexa_core::tools::ToolExecutionContext::new(
            "read2",
            r#"{"batchId":"batch","afterSeq":1,"waitMs":0}"#,
            &db,
            &[],
        ))
        .await
        .unwrap();
    assert!(!runtime.worker_handles.outstanding());
}

#[tokio::test]
async fn delegated_recovery_requirement_survives_lifecycle_wait_observe_and_batch_results() {
    let runtime = test_runtime();
    let registration = register_test_worker(&runtime, "uncertain-worker");
    registration.events.start().await.unwrap();
    let error = CoreError::RecoveryRequired {
        message: "Provider stopped after a hosted action".into(),
        action_reconciliation: true,
    };
    settle_worker_lifecycle(
        &runtime.lifecycle,
        &registration.agent_id,
        &registration.cancel_token,
        Err(&error),
    )
    .await
    .unwrap();
    let snapshot = runtime.lifecycle.snapshot(&registration.agent_id).unwrap();
    assert_eq!(snapshot.status, SubagentLifecycleStatus::Failed);
    assert_eq!(
        snapshot.result.as_ref().unwrap()["recoveryRequired"]["actionReconciliation"],
        true
    );
    let db = Database::open_memory().unwrap();
    let arguments = serde_json::json!({"agentId":registration.agent_id,"waitMs":0}).to_string();
    for action in [
        SubagentLifecycleAction::Observe,
        SubagentLifecycleAction::Wait,
    ] {
        let tool = SubagentLifecycleTool {
            runtime: runtime.clone(),
            action,
        };
        let result = tool
            .execute(nexa_core::tools::ToolExecutionContext::new(
                "inspect-worker",
                &arguments,
                &db,
                &[],
            ))
            .await
            .unwrap();
        assert!(result
            .content
            .to_ascii_lowercase()
            .contains("reconciliation"));
        assert!(result
            .artifacts
            .unwrap()
            .to_string()
            .contains("actionReconciliation"));
    }
    let run = failed_subagent_run_artifact(
        "uncertain-worker".into(),
        serde_json::from_value(serde_json::json!({"task":"Inspect"})).unwrap(),
        None,
        &error,
    );
    runtime.register_batch("uncertain-batch", 1);
    runtime.record_batch_result("uncertain-batch", 0, run);
    let snapshot = runtime.batch_snapshot("uncertain-batch", None).unwrap();
    assert!(
        snapshot.runs[0]
            .recovery_required
            .as_ref()
            .unwrap()
            .action_reconciliation
    );
    assert!(snapshot.runs[0].is_error);
}

#[tokio::test]
async fn timed_out_worker_keeps_partial_result_and_is_never_reported_completed() {
    let runtime = test_runtime();
    let registration = register_test_worker(&runtime, "partial-worker");
    registration.events.start().await.unwrap();
    let mut run = failed_subagent_run_artifact(
        "partial-worker".into(),
        serde_json::from_value(serde_json::json!({"task":"Inspect"})).unwrap(),
        None,
        &CoreError::Agent("Worker timed out".into()),
    );
    run.status = "timed_out".into();
    run.result = "已验证的部分结果".into();
    run.usage_total.total_tokens = 42;
    registration.cancel_token.cancel();
    settle_worker_lifecycle(
        &runtime.lifecycle,
        &registration.agent_id,
        &registration.cancel_token,
        Ok(&run),
    )
    .await
    .unwrap();
    let snapshot = runtime.lifecycle.snapshot(&registration.agent_id).unwrap();
    assert_eq!(snapshot.status, SubagentLifecycleStatus::Failed);
    let result = snapshot.result.unwrap();
    assert_eq!(result["result"], "已验证的部分结果");
    assert_eq!(result["usageTotal"]["totalTokens"], 42);
    assert_eq!(result["isError"], true);
}

#[tokio::test]
async fn queued_worker_cancel_and_collector_abort_settle_without_spawning_or_spending() {
    for abort_collector in [false, true] {
        let mut runtime = test_runtime();
        runtime.base_config.subagent_max_parallel = Some(1);
        runtime.budget = SubagentBudgetController::new(&runtime.base_config);
        // An uninitialized registry would reject preflight, proving that a
        // queued worker has not allocated its executor or entered preflight.
        let occupied = runtime
            .budget
            .acquire_slot(
                "occupied",
                DelegationLane::Exploration,
                &runtime.cancel_token,
            )
            .await
            .unwrap();
        let registration = register_test_worker(&runtime, "queued-worker");
        let activity = registration.events.activity_runtime();
        let db = Database::open_memory().unwrap();
        let worker_runtime = runtime.clone();
        let collector = tokio::spawn(async move {
            run_registered_subagent_isolated(
                worker_runtime,
                db,
                vec![],
                "queued-worker".into(),
                None,
                serde_json::from_value(serde_json::json!({"task":"Inspect"})).unwrap(),
                None,
                registration,
            )
            .await
        });
        runtime
            .lifecycle
            .observe("queued-worker", 0, Duration::from_secs(1))
            .await
            .unwrap();
        assert_eq!(
            runtime.lifecycle.snapshot("queued-worker").unwrap().status,
            SubagentLifecycleStatus::Queued
        );
        if abort_collector {
            collector.abort();
            assert!(collector.await.unwrap_err().is_cancelled());
        } else {
            runtime.cancel_token.cancel();
            assert!(collector.await.unwrap().is_err());
        }
        let terminal = runtime.lifecycle.snapshot("queued-worker").unwrap();
        assert!(terminal.status.is_terminal());
        assert!(activity.get("queued-worker").unwrap().state.is_terminal());
        let budget = runtime.budget.snapshot().await;
        assert_eq!(budget.calls_started, 0);
        assert_eq!(budget.tokens_reserved, 0);
        drop(occupied);
        let replacement = runtime
            .budget
            .acquire_slot(
                "replacement",
                DelegationLane::Exploration,
                &CancellationToken::new(),
            )
            .await
            .unwrap();
        drop(replacement);
    }
}

#[tokio::test]
async fn running_worker_owns_settlement_after_its_result_collector_is_aborted() {
    use tokio::io::AsyncWriteExt;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let (seen_tx, seen_rx) = oneshot::channel();
    let (release_tx, release_rx) = oneshot::channel();
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        read_worker_request(&mut socket).await;
        seen_tx.send(()).unwrap();
        release_rx.await.unwrap();
        let body = concat!(
            "data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"independently settled\"},\"finish_reason\":\"stop\"}],\"usage\":{\"prompt_tokens\":8,\"completion_tokens\":2,\"total_tokens\":10}}\n\n",
            "data: [DONE]\n\n");
        socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await.unwrap();
    });
    let mut runtime = test_runtime();
    runtime.provider_config.base_url = Some(format!("http://{address}/v1"));
    runtime.provider_config.api_key = Some("test-key".into());
    runtime.base_config.model = Some("fixture-model".into());
    runtime.set_tool_registry(ToolRegistry::new());
    let registration = register_test_worker(&runtime, "independent-worker");
    let activity = registration.events.activity_runtime();
    // Schema/registry migration is fixture setup, not the worker startup or
    // cancellation behavior under test. Do not run it inside the timed task.
    let db = Database::open_memory().unwrap();
    let worker_runtime = runtime.clone();
    let mut collector = tokio::spawn(async move {
        run_registered_subagent_isolated(
            worker_runtime,
            db,
            vec![],
            "independent-worker".into(),
            None,
            serde_json::from_value(
                serde_json::json!({"task":"Inspect","allowed_tools":[],"max_iterations":0}),
            )
            .unwrap(),
            None,
            registration,
        )
        .await
    });
    // Cold provider/thread initialization competes with the full desktop test
    // suite. Give setup its own allowance, but report an actual worker failure
    // immediately instead of hiding it behind the request-observation timeout.
    let startup = tokio::select! {
        biased;
        outcome = &mut collector => Err(format!(
            "Worker exited before the fixture accepted its request: {outcome:?}"
        )),
        observed = tokio::time::timeout(Duration::from_secs(30), seen_rx) => match observed {
            Ok(Ok(())) => Ok(()),
            Ok(Err(error)) => Err(format!("Request fixture closed before startup: {error}")),
            Err(error) => Err(format!(
                "Worker setup did not reach the fixture in 30s: {error}; lifecycle: {:?}",
                runtime.lifecycle.snapshot("independent-worker"),
            )),
        },
    };
    if let Err(error) = startup {
        runtime.cancel_token.cancel();
        collector.abort();
        server.abort();
        panic!("{error}");
    }
    assert_eq!(
        runtime
            .lifecycle
            .snapshot("independent-worker")
            .unwrap()
            .status,
        SubagentLifecycleStatus::Running,
        "the targeted abort must occur after worker startup"
    );
    collector.abort();
    assert!(collector.await.unwrap_err().is_cancelled());
    release_tx.send(()).unwrap();
    let terminal = runtime
        .lifecycle
        .wait("independent-worker", Duration::from_secs(10))
        .await
        .unwrap();
    assert_eq!(terminal.worker.status, SubagentLifecycleStatus::Completed);
    assert!(terminal.worker.result.unwrap()["result"]
        .as_str()
        .unwrap()
        .contains("independently settled"));
    // Lifecycle settlement persists on the worker runtime, independently of
    // the dropped receiver. Observe the durable completion event as proof.
    let events = activity
        .observe("independent-worker", 0, Duration::from_secs(1))
        .await
        .unwrap();
    assert!(events
        .events
        .iter()
        .any(|event| event.payload["detail"]["subagentEvent"] == "completed"));
    server.await.unwrap();
    assert_eq!(runtime.budget.snapshot().await.tokens_reserved, 0);
}

#[tokio::test]
async fn worker_reservation_owner_refunds_setup_failure_and_releases_started_estimates() {
    let scheduler = SubagentBudgetController::new(&AgentConfig::default());
    let cancellation = CancellationToken::new();
    let reservation = scheduler
        .commit_lane_call("setup", 123, DelegationLane::Verification, &cancellation)
        .await
        .unwrap();
    assert_eq!(scheduler.snapshot().await.calls_started, 1);
    drop(reservation);
    assert_eq!(scheduler.snapshot().await.calls_started, 0);
    assert_eq!(scheduler.snapshot().await.tokens_reserved, 0);
    let mut started = scheduler
        .commit_lane_call("provider", 456, DelegationLane::Exploration, &cancellation)
        .await
        .unwrap();
    started.mark_started();
    drop(started);
    assert_eq!(scheduler.snapshot().await.calls_started, 1);
    assert_eq!(scheduler.snapshot().await.tokens_reserved, 0);
    cancellation.cancel();
    assert!(scheduler
        .acquire_slot(
            "already-cancelled",
            DelegationLane::Exploration,
            &cancellation
        )
        .await
        .is_err());
}

#[test]
fn test_normalize_spawn_args_preserves_explicit_timeout() {
    let args = normalize_spawn_args(SpawnSubagentArgs {
        name: None,
        stage_handoff: Default::default(),
        task: "Investigate".into(),
        task_id: Some("  worker-1  ".into()),
        role_id: None,
        role: None,
        model_policy: None,
        route: SubagentRouteArgs::default(),
        context: None,
        expected_output: None,
        max_iterations: None,
        timeout_secs: Some(999),
        acceptance_criteria: None,
        evidence_chunk_ids: None,
        source_ids: None,
        allowed_tools: None,
        parallel_group: None,
        deliverable_style: None,
        return_sections: None,
    })
    .unwrap();

    assert_eq!(args.timeout_secs, Some(999));
    assert_eq!(args.task_id.as_deref(), Some("worker-1"));
}

#[test]
fn v2_auto_budgets_do_not_resurrect_legacy_caps() {
    let config = AgentConfig {
        subagent_max_parallel: Some(1),
        subagent_max_calls_per_turn: Some(6),
        subagent_token_budget: Some(12032),
        delegation_limits_v2: Some(Default::default()),
        ..Default::default()
    };
    let limits = DelegationLimitsV2::resolve(&config);
    assert_eq!(limits.max_parallel, 4);
    assert_eq!(limits.max_calls_per_turn, None);
    assert_eq!(limits.total_actual_tokens_soft_limit, None);
    assert_eq!(limits.run_deadline_ms, None);
}

#[test]
fn test_delegation_timeout_treats_unlimited_parent_as_default_budget() {
    let mut config = AgentConfig::default();
    config.tool_timeout_secs = Some(0);
    config.agent_timeout_secs = Some(0);

    assert_eq!(
        resolve_delegation_run_deadline_ms(&config, None, None),
        None
    );
}

#[tokio::test]
async fn default_delegation_keeps_running_past_former_call_and_token_limits() {
    let budget = SubagentBudgetController::new(&AgentConfig::default());
    let cancel = CancellationToken::new();
    for _ in 0..40 {
        let mut permit = budget
            .begin_call("worker", 16_000, false, &cancel)
            .await
            .unwrap();
        permit.reservation.settle(
            &Usage {
                total_tokens: 16_000,
                ..Default::default()
            },
            None,
        );
        drop(permit);
    }
    let snapshot = budget.snapshot().await;
    assert_eq!(snapshot.calls_started, 40);
    assert_eq!(snapshot.remaining_calls, None);
    assert_eq!(snapshot.tokens_spent, 640_000);
    let limits = budget.limits().await;
    assert_eq!(limits.total_actual_tokens_soft_limit, None);
    assert_eq!(limits.run_deadline_ms, None);
    assert_eq!(limits.queue_deadline_ms, None);
}

#[tokio::test(start_paused = true)]
async fn unlimited_worker_survives_long_reasoning_and_remains_cancellable() {
    let (_fatal_tx, mut fatal_rx) = mpsc::unbounded_channel();
    let cancel = CancellationToken::new();
    let result = await_subagent_worker_completion(
        "long-worker",
        &cancel,
        &mut fatal_rx,
        async {
            tokio::time::sleep(Duration::from_secs(7_200)).await;
            Ok::<_, CoreError>(42)
        },
        None,
    )
    .await
    .unwrap();
    assert_eq!(result, 42);
    assert!(!cancel.is_cancelled());
    cancel.cancel();
    let error = await_subagent_worker_completion(
        "cancelled-worker",
        &cancel,
        &mut fatal_rx,
        std::future::pending::<Result<(), CoreError>>(),
        None,
    )
    .await
    .unwrap_err();
    assert!(error.to_string().contains("cancelled by the parent"));
}

#[tokio::test(start_paused = true)]
async fn default_queue_waits_for_capacity_and_can_be_cancelled() {
    let slots = Arc::new(tokio::sync::Semaphore::new(1));
    let occupied = Arc::clone(&slots).acquire_owned().await.unwrap();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(120)).await;
        drop(occupied);
    });
    let cancel = CancellationToken::new();
    let permit = acquire_batch_slot(Arc::clone(&slots), &cancel, "queued", Instant::now(), None)
        .await
        .unwrap();
    cancel.cancel();
    assert!(
        acquire_batch_slot(slots, &cancel, "cancelled", Instant::now(), None)
            .await
            .unwrap_err()
            .to_string()
            .contains("cancelled")
    );
    drop(permit);
}

#[test]
fn test_normalize_spawn_args_accepts_structured_role_id() {
    let args = normalize_spawn_args(SpawnSubagentArgs {
        name: None,
        stage_handoff: Default::default(),
        task: "Check the draft".into(),
        task_id: None,
        role_id: Some("Verifier".into()),
        role: None,
        model_policy: None,
        route: SubagentRouteArgs::default(),
        context: None,
        expected_output: None,
        max_iterations: None,
        timeout_secs: None,
        acceptance_criteria: None,
        evidence_chunk_ids: None,
        source_ids: None,
        allowed_tools: None,
        parallel_group: None,
        deliverable_style: None,
        return_sections: None,
    })
    .unwrap();

    assert_eq!(args.role_id.as_deref(), Some("verifier"));
    let profile = resolve_role_profile(args.role_id.as_deref(), args.role.as_deref())
        .unwrap()
        .unwrap();
    assert_eq!(profile.label, "Verifier");
    assert_eq!(
        build_return_sections(&args, Some(profile)),
        vec![
            "Verdict".to_string(),
            "Checks performed".to_string(),
            "Unverified or risky claims".to_string()
        ]
    );
}

#[test]
fn test_unknown_role_id_is_rejected() {
    let err = normalize_spawn_args(SpawnSubagentArgs {
        name: None,
        stage_handoff: Default::default(),
        task: "Check the draft".into(),
        task_id: None,
        role_id: Some("wizard".into()),
        role: None,
        model_policy: None,
        route: SubagentRouteArgs::default(),
        context: None,
        expected_output: None,
        max_iterations: None,
        timeout_secs: None,
        acceptance_criteria: None,
        evidence_chunk_ids: None,
        source_ids: None,
        allowed_tools: None,
        parallel_group: None,
        deliverable_style: None,
        return_sections: None,
    })
    .unwrap_err();

    assert!(err.to_string().contains("Unknown subagent role_id"));
}

#[test]
fn test_role_profile_narrows_default_tools() {
    let base_tools = vec![
        "search_knowledge_base".to_string(),
        "web_search".to_string(),
        "web_research_context".to_string(),
        "desktop_automation".to_string(),
        "run_shell".to_string(),
        "record_verification".to_string(),
    ];
    let verifier = role_profile_by_id("verifier").unwrap();
    let tools = resolve_allowed_tools_for_role(&base_tools, None, Some(verifier));

    assert!(tools.contains(&"search_knowledge_base".to_string()));
    assert!(tools.contains(&"web_search".to_string()));
    assert!(tools.contains(&"web_research_context".to_string()));
    assert!(tools.contains(&"record_verification".to_string()));
    assert!(!tools.contains(&"desktop_automation".to_string()));
    assert!(!tools.contains(&"run_shell".to_string()));
}

#[test]
fn test_explicit_request_can_use_parent_granted_tools_outside_role_defaults() {
    let base_tools = vec!["web_search".to_string(), "desktop_automation".to_string()];
    let verifier = role_profile_by_id("verifier").unwrap();

    let tools = resolve_allowed_tools_for_role(
        &base_tools,
        Some(&["desktop_automation".to_string()]),
        Some(verifier),
    );

    assert_eq!(tools, vec!["desktop_automation"]);
}

#[test]
fn test_explicit_tool_scope_never_falls_back_to_parent_permissions() {
    let base_tools = vec!["read_file".to_string(), "web_search".to_string()];

    assert!(resolve_allowed_tools(&base_tools, Some(&[])).is_empty());
    assert!(
        resolve_allowed_tools(&base_tools, Some(&["desktop_automation".to_string()])).is_empty()
    );
}

#[test]
fn test_explicit_source_scope_never_falls_back_to_parent_scope() {
    let parent_scope = vec!["source-a".to_string()];

    assert!(resolve_source_scope(&parent_scope, Some(&[])).is_empty());
    assert!(resolve_source_scope(&parent_scope, Some(&["source-b".to_string()])).is_empty());
}

#[test]
fn test_preflight_rejects_tools_outside_parent_capabilities() {
    let args = SpawnSubagentArgs {
        name: None,
        stage_handoff: Default::default(),
        task: "Inspect the repository".into(),
        task_id: None,
        role_id: None,
        role: None,
        model_policy: None,
        route: SubagentRouteArgs::default(),
        context: None,
        expected_output: None,
        max_iterations: None,
        timeout_secs: None,
        acceptance_criteria: None,
        evidence_chunk_ids: None,
        source_ids: None,
        allowed_tools: Some(vec!["edit_file".into()]),
        parallel_group: None,
        deliverable_style: None,
        return_sections: None,
    };
    let snapshot = DelegationContextSnapshot {
        id: "snapshot".into(),
        selected_message_ids: Vec::new(),
        messages: Vec::new(),
        token_estimate: 0,
        context_limit: Some(128_000),
        handoff_token_budget: 64_000,
        dropped_invalid_messages: 0,
    };
    let error = validate_subagent_preflight(
        &args,
        "test-model",
        "openai",
        &["read_file".into()],
        &[],
        &[],
        &[],
        &snapshot,
    )
    .unwrap_err();

    let failure = subagent_preflight_failure_from_error(&error).unwrap();
    assert_eq!(failure.schema_version, 1);
    assert_eq!(failure.stage, SubagentPreflightStage::Policy);
    assert_eq!(failure.code, "tool_scope_widening");
    assert!(!failure.retryable);
    assert!(error.to_string().contains("edit_file"));
}

#[test]
fn unified_control_allowlist_expands_only_inherited_adapters_and_keeps_parent_proxy_policy() {
    let available = vec!["read_file".into(), "computer_observe".into()];
    let requested = vec!["computer_use".into()];
    let normalized = normalize_allowed_tools(Some(&requested), &available);
    assert_eq!(normalized, vec!["computer_observe".to_string()]);
    assert_eq!(
        resolve_allowed_tools(&available, Some(&requested)),
        normalized
    );
    assert!(normalize_allowed_tools(Some(&requested), &["read_file".into()]).is_empty());
    let args: SpawnSubagentArgs = serde_json::from_value(serde_json::json!({
        "task":"Inspect the visible window", "allowed_tools":["computer_use"],
    }))
    .unwrap();
    let snapshot = DelegationContextSnapshot {
        id: "snapshot".into(),
        selected_message_ids: Vec::new(),
        messages: Vec::new(),
        token_estimate: 0,
        context_limit: Some(128_000),
        handoff_token_budget: 64_000,
        dropped_invalid_messages: 0,
    };
    let error = validate_subagent_preflight(
        &args,
        "fixture",
        "fixture",
        &available,
        &[],
        &[],
        &[],
        &snapshot,
    )
    .unwrap_err();
    assert_eq!(
        subagent_preflight_failure_from_error(&error).unwrap().code,
        "interactive_tool_requires_parent_proxy"
    );
    assert!(is_interactive_surface_tool("computer_use"));
}

#[test]
fn test_preflight_rejects_interactive_surface_tools_even_when_parent_has_them() {
    let args = SpawnSubagentArgs {
        name: None,
        stage_handoff: Default::default(),
        task: "Click the visible button".into(),
        task_id: None,
        role_id: Some("desktop_operator".into()),
        role: None,
        model_policy: None,
        route: SubagentRouteArgs::default(),
        context: None,
        expected_output: None,
        max_iterations: None,
        timeout_secs: None,
        acceptance_criteria: None,
        evidence_chunk_ids: None,
        source_ids: None,
        allowed_tools: Some(vec!["computer_control".into(), "browser_session".into()]),
        parallel_group: None,
        deliverable_style: None,
        return_sections: None,
    };
    let snapshot = DelegationContextSnapshot {
        id: "snapshot".into(),
        selected_message_ids: Vec::new(),
        messages: Vec::new(),
        token_estimate: 0,
        context_limit: Some(128_000),
        handoff_token_budget: 64_000,
        dropped_invalid_messages: 0,
    };
    let error = validate_subagent_preflight(
        &args,
        "test-model",
        "openai",
        &["computer_control".into(), "browser_session".into()],
        &[],
        &[],
        &[],
        &snapshot,
    )
    .unwrap_err();

    let failure = subagent_preflight_failure_from_error(&error).unwrap();
    assert_eq!(failure.stage, SubagentPreflightStage::Policy);
    assert_eq!(failure.code, "interactive_tool_requires_parent_proxy");
    assert!(error.to_string().contains("parent agent"));
}

#[test]
fn test_preflight_classifies_invalid_inherited_history() {
    let args = SpawnSubagentArgs {
        name: None,
        stage_handoff: Default::default(),
        task: "Inspect the repository".into(),
        task_id: None,
        role_id: None,
        role: None,
        model_policy: None,
        route: SubagentRouteArgs::default(),
        context: None,
        expected_output: None,
        max_iterations: None,
        timeout_secs: None,
        acceptance_criteria: None,
        evidence_chunk_ids: None,
        source_ids: None,
        allowed_tools: None,
        parallel_group: None,
        deliverable_style: None,
        return_sections: None,
    };
    let invalid_assistant = Message::from(nexa_core::llm::MessageData {
        role: Role::Assistant,
        parts: Vec::new(),
        name: None,
        tool_calls: None,
        reasoning_content: Some("private reasoning".into()),
        prompt_cache_hint: None,
    });
    let snapshot = DelegationContextSnapshot {
        id: "snapshot".into(),
        selected_message_ids: vec!["message-1".to_string()],
        messages: vec![invalid_assistant],
        token_estimate: 1,
        context_limit: Some(128_000),
        handoff_token_budget: 64_000,
        dropped_invalid_messages: 0,
    };

    let error =
        validate_subagent_preflight(&args, "test-model", "openai", &[], &[], &[], &[], &snapshot)
            .unwrap_err();
    let failure = subagent_preflight_failure_from_error(&error).unwrap();

    assert_eq!(failure.stage, SubagentPreflightStage::History);
    assert_eq!(failure.code, "inherited_history_invalid");
}

#[test]
fn test_runtime_saves_subagent_session_snapshot() {
    let runtime = test_runtime();
    runtime.save_session_snapshot(SubagentSessionSnapshot {
        route_fingerprint: None,
        name: None,
        task_id: "worker-1".to_string(),
        last_run_id: "run-1".to_string(),
        task: "Investigate".to_string(),
        role_id: Some("researcher".to_string()),
        role_name: Some("Researcher".to_string()),
        result: "Prior result".to_string(),
        finish_reason: Some("stop".to_string()),
        usage_total: Usage::default(),
        tool_event_count: 2,
    });

    let snapshot = runtime
        .get_session_snapshot("worker-1")
        .expect("snapshot should be saved");
    assert_eq!(snapshot.last_run_id, "run-1");
    assert_eq!(snapshot.result, "Prior result");
    assert_eq!(snapshot.tool_event_count, 2);
}

#[test]
fn delegated_handoff_never_silently_drops_late_acceptance_or_scope_entries() {
    let entries = (0..40)
        .map(|index| format!("entry-{index}"))
        .collect::<Vec<_>>();
    let args = normalize_spawn_args(
        serde_json::from_value(serde_json::json!({
            "task":"Complete every required check", "acceptance_criteria":entries,
            "evidence_chunk_ids":entries,"source_ids":entries,"return_sections":entries,
        }))
        .unwrap(),
    )
    .unwrap();
    assert_eq!(args.acceptance_criteria.as_ref(), Some(&entries));
    assert_eq!(args.evidence_chunk_ids.as_ref(), Some(&entries));
    assert_eq!(args.source_ids.as_ref(), Some(&entries));
    assert_eq!(build_return_sections(&args, None), entries);
}

#[test]
fn test_workflow_template_expands_role_based_tasks() {
    let template = workflow_template_by_id("research_verify").unwrap();
    let tasks =
        expand_workflow_template_tasks(template, "Decide whether the proposal is supported", None);

    assert_eq!(tasks.len(), 3);
    assert_eq!(tasks[0].role_id.as_deref(), Some("researcher"));
    assert_eq!(tasks[1].role_id.as_deref(), Some("verifier"));
    assert_eq!(tasks[2].role_id.as_deref(), Some("critic"));
    assert_eq!(tasks[0].parallel_group.as_deref(), Some("research_verify"));
    assert!(tasks[0]
        .context
        .as_deref()
        .unwrap()
        .contains("Decide whether the proposal is supported"));
    assert_eq!(tasks[0].task, template.tasks[0].task);
    assert!(tasks[0]
        .return_sections
        .as_ref()
        .is_some_and(|sections| sections.iter().any(|section| section == "Conclusion")));
}

#[test]
fn evidence_handoffs_reject_chunks_outside_the_selected_source_scope() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("evidence.db");
    let db = Database::new(&path).unwrap();
    let connection = rusqlite::Connection::open(&path).unwrap();
    let allowed = uuid::Uuid::new_v4().to_string();
    let foreign = uuid::Uuid::new_v4().to_string();
    for id in [&allowed, &foreign] {
        connection
            .execute(
                "INSERT INTO sources(id,kind,root_path) VALUES(?1,'local_folder',?2)",
                rusqlite::params![id, format!("/scope/{id}")],
            )
            .unwrap();
    }
    let file = directory.path().join("foreign.md");
    std::fs::write(&file, "Private evidence belonging to the foreign source.").unwrap();
    let parsed = nexa_core::parse::parse_file(
        &file,
        None,
        #[cfg(feature = "video")]
        None,
        None,
        None,
        None,
    )
    .unwrap();
    db.insert_document(&foreign, &parsed).unwrap();
    let chunk = db.get_chunks_for_source(&foreign).unwrap()[0].0.clone();
    let ids = vec![chunk];
    let error = build_evidence_handoff(&db, Some(&ids), Some(&[allowed])).unwrap_err();
    assert!(error.to_string().contains("evidence_outside_source_scope"));
    assert!(build_evidence_handoff(&db, Some(&ids), Some(&[])).is_err());
    assert_eq!(
        build_evidence_handoff(&db, Some(&ids), Some(&[foreign]))
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn worker_registry_blocks_recursion_even_when_requested_explicitly() {
    let runtime = test_runtime();
    let mut registry = ToolRegistry::new();
    registry.register(Box::new(SubagentTool::from_runtime(runtime.clone())));
    registry.register(Box::new(SubagentBatchTool::from_runtime(runtime.clone())));
    runtime.set_tool_registry(registry);
    let tools = build_subagent_executor_tools(
        &runtime.get_tool_registry().unwrap(),
        &["spawn_subagent".into(), "spawn_subagent_batch".into()],
    );
    assert!(tools.tool_names().is_empty());
}

#[tokio::test]
async fn test_budget_reservations_are_soft_for_parallel_fanout() {
    let config = AgentConfig {
        subagent_token_budget: Some(256),
        ..Default::default()
    };

    let budget = SubagentBudgetController::new(&config);
    let cancel_token = CancellationToken::new();
    let permit = budget
        .begin_call("worker-a", 220, false, &cancel_token)
        .await
        .unwrap();
    let snapshot = budget.snapshot().await;
    assert_eq!(snapshot.tokens_reserved, 220);
    assert_eq!(snapshot.remaining_tokens, 36);

    let second = budget
        .begin_call("worker-b", 50, false, &cancel_token)
        .await;
    assert!(second.is_ok(), "estimated reservations are a soft budget");
    drop(second);

    drop(permit);
    assert_eq!(budget.snapshot().await.tokens_reserved, 0);
}

#[tokio::test]
async fn test_cancelled_worker_queue_releases_budget_reservation() {
    let config = AgentConfig {
        subagent_max_parallel: Some(1),
        ..Default::default()
    };
    let budget = SubagentBudgetController::new(&config);
    let active_cancel = CancellationToken::new();
    let active_permit = budget
        .begin_call("worker-a", 200, false, &active_cancel)
        .await
        .unwrap();

    let queued_budget = budget.clone();
    let queued_cancel = CancellationToken::new();
    let queued_cancel_for_task = queued_cancel.clone();
    let queued = tokio::spawn(async move {
        queued_budget
            .begin_call("worker-b", 300, false, &queued_cancel_for_task)
            .await
    });
    tokio::task::yield_now().await;

    let queued_snapshot = budget.snapshot().await;
    assert_eq!(
        queued_snapshot.calls_started, 1,
        "queued admission must not consume call count before a worker slot exists"
    );
    assert_eq!(
        queued_snapshot.tokens_reserved, 200,
        "queued admission must not reserve output credit before a worker slot exists"
    );
    queued_cancel.cancel();

    assert!(queued.await.unwrap().is_err());
    let snapshot = budget.snapshot().await;
    assert_eq!(snapshot.calls_started, 1);
    assert_eq!(snapshot.tokens_reserved, 200);

    drop(active_permit);
}

#[tokio::test]
async fn test_nexus_preserves_tokens_and_a_call_for_verification() {
    let config = AgentConfig {
        subagent_max_calls_per_turn: Some(3),
        subagent_token_budget: Some(1_000),
        subagent_verification_reserve_percent: Some(25),
        ..Default::default()
    };
    let budget = SubagentBudgetController::new(&config);
    let cancel_token = CancellationToken::new();

    let worker = budget
        .begin_call("worker-a", 700, false, &cancel_token)
        .await
        .unwrap();
    assert!(budget
        .begin_call("worker-b", 100, false, &cancel_token)
        .await
        .is_err());
    let verifier = budget
        .begin_call("verifier", 300, true, &cancel_token)
        .await;
    assert!(verifier.is_ok());

    drop(verifier);
    drop(worker);
    let snapshot = budget.snapshot().await;
    assert_eq!(snapshot.verification_reserve_tokens, 0);
    assert_eq!(snapshot.exploration_lane_slots, 2);
    assert_eq!(snapshot.verification_lane_slots, 1);
    assert_eq!(snapshot.judge_lane_slots, 1);
    assert_eq!(snapshot.calls_started, 2);
}

#[tokio::test]
async fn test_nexus_verifier_cannot_consume_the_reserved_judge_call() {
    let config = AgentConfig {
        subagent_max_calls_per_turn: Some(3),
        subagent_verification_reserve_percent: Some(25),
        ..Default::default()
    };
    let budget = SubagentBudgetController::new(&config);
    let cancel = CancellationToken::new();

    let worker = budget
        .begin_call("worker", 100, false, &cancel)
        .await
        .unwrap();
    let verifier = budget
        .begin_call("verifier", 100, true, &cancel)
        .await
        .unwrap();
    assert!(budget
        .begin_call("second-verifier", 100, true, &cancel)
        .await
        .is_err());
    let judge = budget
        .begin_judge_call("judge", 100, &cancel)
        .await
        .expect("judge keeps its reserved call admission");

    drop((worker, verifier, judge));
    budget.finish_call(100, &Usage::default(), None).await;
    assert_eq!(budget.snapshot().await.calls_started, 3);
}

#[tokio::test]
async fn test_small_custom_call_budget_keeps_exploration_admissible() {
    let config = AgentConfig {
        subagent_max_parallel: Some(3),
        subagent_max_calls_per_turn: Some(2),
        subagent_verification_reserve_percent: Some(25),
        ..Default::default()
    };
    let budget = SubagentBudgetController::new(&config);
    let cancel = CancellationToken::new();

    let first = budget
        .begin_call("worker-a", 100, false, &cancel)
        .await
        .expect("a small custom call budget must still admit exploration");
    let second = budget
        .begin_call("worker-b", 100, false, &cancel)
        .await
        .expect("all explicitly configured calls remain usable without control lanes");

    drop((first, second));
    assert_eq!(budget.snapshot().await.calls_started, 2);
}

#[tokio::test]
async fn test_worker_queue_has_an_independent_deadline() {
    let config = AgentConfig {
        subagent_max_parallel: Some(1),
        ..Default::default()
    };
    let budget =
        SubagentBudgetController::new_with_queue_deadline(&config, Duration::from_millis(10));
    let cancel = CancellationToken::new();
    let active = budget
        .begin_call("worker-a", 100, false, &cancel)
        .await
        .unwrap();

    let error = budget
        .begin_call("worker-b", 100, false, &cancel)
        .await
        .unwrap_err();

    assert!(error.to_string().contains("queue deadline"));
    assert_eq!(budget.snapshot().await.calls_started, 1);
    drop(active);
}

#[test]
fn delegated_output_helper_honors_explicit_value_and_catalog_ceiling() {
    let config = AgentConfig {
        max_tokens: Some(50_000),
        ..Default::default()
    };

    assert_eq!(resolve_delegated_max_output(&config, None), Some(50_000));
    assert_eq!(
        resolve_delegated_max_output(&config, Some(40_000)),
        Some(40_000)
    );
}

#[tokio::test]
async fn parent_worker_watchdog_keeps_only_the_hard_run_deadline() {
    let (_fatal_tx, mut fatal_rx) = mpsc::unbounded_channel();
    let cancel = CancellationToken::new();
    let error = await_subagent_worker_completion(
        "slow-reasoner",
        &cancel,
        &mut fatal_rx,
        std::future::pending::<Result<(), CoreError>>(),
        Some(10),
    )
    .await
    .expect_err("an explicit total deadline must be enforced");

    assert!(error.to_string().contains("timed out after 10ms"));
    assert!(cancel.is_cancelled());
}

#[tokio::test]
async fn parent_worker_watchdog_preserves_fatal_error_priority() {
    let (fatal_tx, mut fatal_rx) = mpsc::unbounded_channel();
    fatal_tx.send("provider failed".to_string()).unwrap();
    let cancel = CancellationToken::new();
    cancel.cancel();
    let error = await_subagent_worker_completion(
        "failed-worker",
        &cancel,
        &mut fatal_rx,
        async { Ok::<_, CoreError>(()) },
        None,
    )
    .await
    .expect_err("biased fatal errors must win over cancellation and completion");

    assert!(error.to_string().contains("provider failed"));
}

#[tokio::test]
async fn batch_slot_wait_shares_the_global_queue_deadline() {
    let slots = Arc::new(tokio::sync::Semaphore::new(1));
    let _occupied = Arc::clone(&slots).acquire_owned().await.unwrap();
    let cancel = CancellationToken::new();

    let error = acquire_batch_slot(slots, &cancel, "queued-worker", Instant::now(), Some(20))
        .await
        .expect_err("batch-local admission must remain bounded");

    assert!(error.to_string().contains("20ms queue deadline"));
}

#[tokio::test]
async fn batch_queue_failure_rolls_back_unstarted_call_and_token_credit() {
    let config = AgentConfig {
        subagent_max_parallel: Some(1),
        subagent_max_calls_per_turn: Some(2),
        subagent_token_budget: Some(1_000),
        ..Default::default()
    };
    let budget = SubagentBudgetController::new(&config);
    let cancel = CancellationToken::new();
    let permit = budget
        .commit_lane_call("queued", 100, DelegationLane::Exploration, &cancel)
        .await
        .unwrap();

    drop(permit);
    let snapshot = budget.snapshot().await;

    assert_eq!(snapshot.calls_started, 0);
    assert_eq!(snapshot.tokens_reserved, 0);
}

#[tokio::test]
async fn judge_startup_failure_rolls_back_global_and_judge_admission() {
    let config = AgentConfig {
        subagent_max_parallel: Some(3),
        subagent_max_calls_per_turn: Some(3),
        subagent_token_budget: Some(10_000),
        subagent_verification_reserve_percent: Some(25),
        ..Default::default()
    };
    let budget = SubagentBudgetController::new(&config);
    let cancel = CancellationToken::new();
    let failed_judge = budget
        .begin_judge_call("failed-judge", 100, &cancel)
        .await
        .unwrap();

    budget.rollback_unstarted_judge(100).await;
    drop(failed_judge);
    let snapshot = budget.snapshot().await;
    assert_eq!(snapshot.calls_started, 0);
    assert_eq!(snapshot.tokens_reserved, 0);

    drop(
        budget
            .begin_call("explorer", 100, false, &cancel)
            .await
            .unwrap(),
    );
    drop(
        budget
            .begin_call("verifier", 100, true, &cancel)
            .await
            .unwrap(),
    );
    let error = budget
        .begin_call("extra-verifier", 100, true, &cancel)
        .await
        .expect_err("judge call credit must be reserved again after rollback");
    assert!(error.to_string().contains("remain reserved"));
}

#[test]
fn explicit_delegation_limits_are_not_replaced_by_hidden_floors_or_ceilings() {
    let config = AgentConfig {
        delegation_limits_v2: Some(nexa_core::agent::DelegationLimitsConfig {
            input_context_limit: Some(20_000_000),
            handoff_context_tokens_per_worker: Some(32),
            max_output_tokens_per_step: Some(32),
            max_actual_tokens_per_worker: Some(20_000_000),
            total_actual_tokens_soft_limit: Some(30_000_000),
            max_calls_per_turn: Some(128),
            run_deadline_ms: Some(7_200_000),
            ..Default::default()
        }),
        ..Default::default()
    };
    let limits = DelegationLimitsV2::resolve(&config);
    assert_eq!(
        limits.input_context_policy,
        DelegationLimitPolicy::Explicit(20_000_000)
    );
    assert_eq!(limits.handoff_context_tokens_per_worker, Some(32));
    assert_eq!(
        limits.max_output_tokens_per_worker,
        DelegationLimitPolicy::Explicit(32)
    );
    assert_eq!(limits.max_actual_tokens_per_worker, Some(20_000_000));
    assert_eq!(limits.total_actual_tokens_soft_limit, Some(30_000_000));
    assert_eq!(limits.max_calls_per_turn, Some(128));
    assert_eq!(limits.run_deadline_ms, Some(7_200_000));
}

#[test]
fn delegated_deadlines_only_combine_explicit_task_budgets() {
    let config = AgentConfig::default();
    assert_eq!(
        resolve_delegation_run_deadline_ms(&config, None, None),
        None
    );
    assert_eq!(
        resolve_delegation_run_deadline_ms(&config, None, Some(240_000)),
        Some(240_000)
    );
    assert_eq!(
        resolve_delegation_run_deadline_ms(&config, Some(30), Some(240_000)),
        Some(30_000)
    );
    let config = AgentConfig {
        agent_timeout_secs: Some(900),
        ..config
    };
    assert_eq!(
        resolve_delegation_run_deadline_ms(&config, None, None),
        Some(900_000)
    );
    assert_eq!(
        resolve_delegation_run_deadline_ms(&config, Some(1800), None),
        Some(900_000)
    );
}

#[tokio::test]
async fn unknown_remote_pricing_keeps_cost_limit_advisory_instead_of_blocking_workers() {
    let config = AgentConfig {
        provider_type: Some(ProviderType::OpenAi),
        delegation_limits_v2: Some(nexa_core::agent::DelegationLimitsConfig {
            total_cost_soft_limit_micros: Some(1_000),
            max_parallel: Some(1),
            max_calls_per_turn: Some(1),
            ..Default::default()
        }),
        ..Default::default()
    };
    let budget = SubagentBudgetController::new(&config);
    let cancel = CancellationToken::new();

    let permit = budget
        .begin_call("remote-worker", 100, false, &cancel)
        .await
        .expect("unknown pricing must not disable remote delegation");
    let snapshot = budget.snapshot().await;

    assert!(!snapshot.cost_accounting_available);
    assert_eq!(snapshot.cost_soft_limit_micros, Some(1_000));
    drop(permit);
}

#[tokio::test]
async fn token_soft_limit_blocks_new_calls_while_residual_workers_are_running() {
    let config = AgentConfig {
        delegation_limits_v2: Some(nexa_core::agent::DelegationLimitsConfig {
            total_actual_tokens_soft_limit: Some(256),
            max_parallel: Some(3),
            max_calls_per_turn: Some(4),
            ..Default::default()
        }),
        subagent_verification_reserve_percent: Some(0),
        ..Default::default()
    };
    let budget = SubagentBudgetController::new(&config);
    let cancel = CancellationToken::new();
    let mut first = budget
        .begin_call("first", 100, false, &cancel)
        .await
        .unwrap();
    let residual = budget
        .begin_call("residual", 100, false, &cancel)
        .await
        .unwrap();
    first.reservation.settle(
        &Usage {
            total_tokens: 300,
            ..Default::default()
        },
        None,
    );
    drop(first);

    let error = budget
        .begin_call("new-worker", 100, false, &cancel)
        .await
        .expect_err("actual usage over the soft limit must stop new admission");

    assert!(error.to_string().contains("token soft limit exhausted"));
    drop(residual);
}

#[tokio::test]
async fn nexus_control_lanes_remain_admissible_after_exploration_soft_limit() {
    let config = AgentConfig {
        delegation_limits_v2: Some(nexa_core::agent::DelegationLimitsConfig {
            total_actual_tokens_soft_limit: Some(256),
            max_parallel: Some(3),
            max_calls_per_turn: Some(4),
            ..Default::default()
        }),
        subagent_verification_reserve_percent: Some(25),
        ..Default::default()
    };
    let budget = SubagentBudgetController::new(&config);
    let cancel = CancellationToken::new();
    let mut explorer = budget
        .begin_call("explorer", 100, false, &cancel)
        .await
        .unwrap();
    explorer.reservation.settle(
        &Usage {
            total_tokens: 300,
            ..Default::default()
        },
        None,
    );
    drop(explorer);

    let verifier = budget
        .begin_call("verifier", 32, true, &cancel)
        .await
        .expect("verification lane survives exploration token exhaustion");
    let judge = budget
        .begin_judge_call("judge", 32, &cancel)
        .await
        .expect("judge lane survives exploration token exhaustion");
    drop(verifier);
    drop(judge);
}

#[test]
fn independent_auto_limits_prefer_model_catalog_over_parent_limits() {
    let mut config = AgentConfig {
        context_window: Some(128_000),
        max_tokens: Some(8_192),
        ..Default::default()
    };

    apply_delegated_model_limits(
        &mut config,
        DelegationLimitPolicy::Auto,
        DelegationLimitPolicy::Auto,
        ResolvedContextWindow {
            capacity_tokens: Some(1_000_000),
            authority: ContextWindowAuthority::Catalog,
        },
        Some(65_536),
        true,
    );

    assert_eq!(config.context_window, Some(1_000_000));
    assert_eq!(config.max_tokens, None);
}

#[tokio::test]
async fn nexus_workers_keep_selected_reasoning_and_have_no_implicit_task_deadline() {
    let db = Database::open_memory().unwrap();
    for (provider, model, budget, effort) in [
        (
            ProviderType::OpenAi,
            "gpt-6-astra",
            None,
            Some(ReasoningEffort::Max),
        ),
        (
            ProviderType::Custom,
            "private-reasoner",
            Some(262_144),
            None,
        ),
    ] {
        let mut runtime = test_runtime();
        runtime.provider_config.provider_type = provider;
        runtime.provider_config.api_key = Some("test-key".into());
        runtime.provider_config.base_url = Some("https://private.example/v1".into());
        runtime.base_config.provider_type = Some(provider);
        runtime.base_config.model = Some(model.into());
        runtime.base_config.power_mode = nexa_core::agent::power_mode::AgentPowerMode::Nexus;
        runtime.base_config.reasoning_enabled = Some(true);
        runtime.base_config.reasoning_effort = effort.clone();
        runtime.base_config.thinking_budget = budget;
        runtime.set_tool_registry(ToolRegistry::new());
        for role in ["researcher", "verifier"] {
            let args: SpawnSubagentArgs = serde_json::from_value(serde_json::json!({
                "task": "Inspect the evidence", "role_id": role, "allowed_tools": [],
            }))
            .unwrap();
            let worker = prepare_subagent_worker(&runtime, &db, vec![], &args, role, None)
                .await
                .unwrap();
            assert_eq!(worker.config.reasoning_effort, effort);
            assert_eq!(worker.config.thinking_budget, budget);
            assert_eq!(worker.config.agent_timeout_secs, None);
            assert_eq!(worker.run_deadline_ms, None);
        }
    }
}

#[test]
fn independent_auto_output_leaves_unknown_provider_output_unbounded() {
    let mut config = AgentConfig {
        max_tokens: Some(8_192),
        ..Default::default()
    };

    apply_delegated_model_limits(
        &mut config,
        DelegationLimitPolicy::Auto,
        DelegationLimitPolicy::Auto,
        ResolvedContextWindow {
            capacity_tokens: None,
            authority: ContextWindowAuthority::ProviderManaged,
        },
        None,
        true,
    );

    assert_eq!(config.max_tokens, None);
}

#[test]
fn independent_auto_output_uses_model_capacity_without_an_artificial_ceiling() {
    let mut config = AgentConfig {
        context_window: Some(128_000),
        max_tokens: Some(8_192),
        ..Default::default()
    };

    apply_delegated_model_limits(
        &mut config,
        DelegationLimitPolicy::Auto,
        DelegationLimitPolicy::Auto,
        ResolvedContextWindow {
            capacity_tokens: Some(1_048_576),
            authority: ContextWindowAuthority::Catalog,
        },
        Some(1_048_576),
        true,
    );

    assert_eq!(config.context_window, Some(1_048_576));
    assert_eq!(
        config.max_tokens, None,
        "the executor must resolve automatic output capacity with prompt headroom"
    );
    assert_eq!(model_context_window("moonshotai/kimi-k3:free"), 1_048_576);
    assert_eq!(model_context_window("qwen3.8-max-latest"), 1_000_000);
}

#[test]
fn delegated_fallback_contract_covers_local_compatible_and_unknown_providers() {
    for (provider, model, expected_context) in [
        (ProviderType::Ollama, "qwen3.8-max", Some(1_000_000)),
        (ProviderType::LmStudio, "openai/gpt-5.6", Some(1_050_000)),
        (
            ProviderType::SiliconFlow,
            "deepseek-ai/DeepSeek-V4-Pro",
            Some(1_048_576),
        ),
        (
            ProviderType::Doubao,
            "doubao-seed-1-6-thinking",
            Some(256_000),
        ),
        (ProviderType::Yi, "yi-large", Some(128_000)),
        (ProviderType::Baichuan, "baichuan-m3", Some(32_000)),
        (ProviderType::Custom, "unknown-private-model", None),
    ] {
        let mut config = AgentConfig {
            provider_type: Some(provider),
            model: Some(model.to_string()),
            context_window: None,
            max_tokens: None,
            ..Default::default()
        };
        apply_delegated_model_limits(
            &mut config,
            DelegationLimitPolicy::Auto,
            DelegationLimitPolicy::Auto,
            resolve_model_context_window(model),
            None,
            true,
        );
        assert_eq!(
            config.context_window, expected_context,
            "fallback context mismatch for {provider:?}:{model}"
        );
        assert_eq!(config.max_tokens, None);
    }
}

#[test]
fn explicit_worker_context_is_not_clamped_by_an_inferred_capacity() {
    let mut config = AgentConfig {
        context_window: Some(32_000),
        ..Default::default()
    };
    let authority = apply_delegated_model_limits(
        &mut config,
        DelegationLimitPolicy::Explicit(750_000),
        DelegationLimitPolicy::Auto,
        ResolvedContextWindow {
            capacity_tokens: Some(32_000),
            authority: ContextWindowAuthority::ModelProfile,
        },
        None,
        true,
    );

    assert_eq!(config.context_window, Some(750_000));
    assert_eq!(authority, ContextWindowAuthority::UserOverride);
}

#[test]
fn explicit_worker_output_cap_below_legacy_minimum_is_preserved() {
    let mut config = AgentConfig {
        max_tokens: Some(8_192),
        ..Default::default()
    };

    apply_delegated_model_limits(
        &mut config,
        DelegationLimitPolicy::Auto,
        DelegationLimitPolicy::Explicit(512),
        ResolvedContextWindow {
            capacity_tokens: None,
            authority: ContextWindowAuthority::ProviderManaged,
        },
        Some(65_536),
        true,
    );

    assert_eq!(config.max_tokens, Some(512));

    apply_delegated_model_limits(
        &mut config,
        DelegationLimitPolicy::Auto,
        DelegationLimitPolicy::Explicit(512),
        ResolvedContextWindow {
            capacity_tokens: None,
            authority: ContextWindowAuthority::ProviderManaged,
        },
        Some(400),
        true,
    );

    assert_eq!(config.max_tokens, Some(400));
}

#[test]
fn test_delegated_failure_status_preserves_deadline_and_error_semantics() {
    for message in [
        "exceeded its 30000ms provider-connect deadline",
        "exceeded its 45000ms first-token deadline",
        "exceeded its 15000ms queue deadline",
        "timed out after 60s",
    ] {
        assert_eq!(delegated_failure_status(message), "timed_out");
    }
    assert_eq!(
        delegated_failure_status("was cancelled by the parent turn"),
        "cancelled"
    );
    assert_eq!(
        delegated_failure_status("authentication failed with status 401"),
        "failed"
    );
}

#[tokio::test]
async fn test_delegation_runtime_uses_distinct_connection_and_first_token_deadlines() {
    let limits = SubagentBudgetController::new(&AgentConfig::default())
        .limits()
        .await;

    assert!(limits.connect_deadline_ms > 0);
    assert!(limits.first_token_deadline_ms > limits.connect_deadline_ms);

    let ordinary = SubagentBudgetController::new(&AgentConfig {
        model: Some("ordinary-model".to_string()),
        provider_type: Some(ProviderType::OpenAi),
        ..Default::default()
    })
    .limits()
    .await;
    assert_eq!(ordinary.connect_deadline_ms, 15_000);
    assert_eq!(ordinary.first_token_deadline_ms, 45_000);
    assert_eq!(ordinary.run_deadline_ms, None);

    let qwen = SubagentBudgetController::new(&AgentConfig {
        model: Some("qwen3.8-max".to_string()),
        provider_type: Some(ProviderType::Qwen),
        ..Default::default()
    })
    .limits()
    .await;
    assert_eq!(qwen.connect_deadline_ms, 90_000);
    assert_eq!(qwen.first_token_deadline_ms, 150_000);
    assert_eq!(qwen.run_deadline_ms, None);

    for (provider, model) in [
        (ProviderType::OpenAi, "gpt-5.6"),
        (ProviderType::Anthropic, "claude-fable-5"),
        (ProviderType::Google, "gemini-3.8-flash"),
        (ProviderType::DeepSeek, "deepseek-v4-pro"),
        (ProviderType::Zhipu, "glm-5.3"),
    ] {
        let profiled = SubagentBudgetController::new(&AgentConfig {
            model: Some(model.to_string()),
            provider_type: Some(provider),
            ..Default::default()
        })
        .limits()
        .await;
        assert_eq!(
            profiled.connect_deadline_ms, 90_000,
            "catalog long-prefill profile missing for {provider:?}:{model}"
        );
        assert_eq!(profiled.first_token_deadline_ms, 150_000);
    }
}

#[tokio::test]
async fn delegation_limits_v2_overrides_legacy_dimensions_and_deadlines() {
    let config = AgentConfig {
        provider_type: Some(ProviderType::Ollama),
        subagent_max_parallel: Some(2),
        subagent_token_budget: Some(12_000),
        delegation_limits_v2: Some(nexa_core::agent::DelegationLimitsConfig {
            input_context_limit: Some(1_000_000),
            handoff_context_tokens_per_worker: Some(40_000),
            max_output_tokens_per_step: None,
            max_output_tokens_per_worker: Some(65_536),
            max_actual_tokens_per_worker: Some(96_000),
            total_actual_tokens_soft_limit: Some(240_000),
            total_cost_soft_limit_micros: Some(1_000),
            max_parallel: Some(6),
            max_calls_per_turn: Some(12),
            queue_deadline_ms: Some(5_000),
            connect_deadline_ms: Some(20_000),
            first_token_deadline_ms: Some(60_000),
            run_deadline_ms: Some(240_000),
        }),
        ..Default::default()
    };

    let limits = SubagentBudgetController::new(&config).limits().await;

    assert_eq!(limits.max_parallel, 6);
    assert_eq!(limits.max_calls_per_turn, Some(12));
    assert_eq!(
        limits.input_context_policy,
        DelegationLimitPolicy::Explicit(1_000_000)
    );
    assert_eq!(
        limits.max_output_tokens_per_worker,
        DelegationLimitPolicy::Explicit(65_536)
    );
    assert_eq!(limits.total_actual_tokens_soft_limit, Some(240_000));
    assert_eq!(limits.total_cost_soft_limit_micros, Some(1_000));
    assert!(limits.cost_accounting_available);
    assert_eq!(limits.queue_deadline_ms, Some(5_000));
    assert_eq!(limits.connect_deadline_ms, 20_000);
    assert_eq!(limits.first_token_deadline_ms, 60_000);
    assert_eq!(limits.run_deadline_ms, Some(240_000));
}

#[test]
fn test_context_snapshot_reuses_authorized_parent_history() {
    let db = Database::open_memory().unwrap();
    let conversation = db
        .create_conversation(&CreateConversationInput {
            provider: "google".to_string(),
            model: "gemini-2.5-pro".to_string(),
            system_prompt: None,
            collection_context: None,
            project_id: None,
            persona_id: None,
        })
        .unwrap();
    db.add_message(&ConversationMessage {
        id: "parent-message".to_string(),
        conversation_id: conversation.id.clone(),
        role: Role::User,
        content: "Parent context that the delegated worker needs".to_string(),
        tool_call_id: None,
        tool_calls: Vec::new(),
        artifacts: None,
        token_count: 10,
        created_at: String::new(),
        sort_order: 0,
        thinking: None,
        image_attachments: None,
    })
    .unwrap();

    let first = load_delegation_context_snapshot(
        &db,
        Some(&conversation.id),
        "gemini-2.5-pro",
        Some(1_048_576),
        64_000,
    );
    let second = load_delegation_context_snapshot(
        &db,
        Some(&conversation.id),
        "gemini-2.5-pro",
        Some(1_048_576),
        64_000,
    );

    assert_eq!(first.id, second.id);
    assert_eq!(first.selected_message_ids, ["parent-message"]);
    assert_eq!(
        first.messages[0].text_content(),
        "Parent context that the delegated worker needs"
    );
    assert_eq!(first.context_limit, Some(1_048_576));
    assert_eq!(first.handoff_token_budget, 64_000);
}

#[tokio::test]
async fn provider_managed_handoff_does_not_inherit_an_unlimited_execution_budget() {
    let db = Database::open_memory().unwrap();
    let mut runtime = test_runtime();
    runtime.parent_runtime = Some(crate::agent_runtime::AgentRuntimeKind::Codex);
    runtime.base_config.model = Some("gpt-6.1-sol".into());
    runtime.set_tool_registry(ToolRegistry::new());
    let args: SpawnSubagentArgs = serde_json::from_value(serde_json::json!({
        "task":"Inspect current artifacts", "allowed_tools": [],
    }))
    .unwrap();
    let worker = prepare_subagent_worker(&runtime, &db, vec![], &args, "unknown-context", None)
        .await
        .unwrap();
    assert!(
        worker.context_snapshot.handoff_token_budget <= 65_536,
        "unlimited cumulative spending is not an input window: {}",
        worker.context_snapshot.handoff_token_budget
    );
    assert!(
        worker.config.context_window.is_none(),
        "do not misreport the handoff allocation as model capacity"
    );
    assert_eq!(worker.config.max_iterations, u32::MAX);
    assert!(worker.run_deadline_ms.is_none());
}

#[tokio::test]
async fn worker_context_follows_a_parent_fork_instead_of_reloading_archived_history() {
    use nexa_core::context_maintenance::{
        ContextCompactionJob, ContextCompactionService, StartContextCompactionRequest,
    };
    let db = Database::open_memory().unwrap();
    let conversation = db
        .create_conversation(&CreateConversationInput {
            provider: "custom".into(),
            model: "fixture".into(),
            system_prompt: None,
            collection_context: None,
            project_id: None,
            persona_id: None,
        })
        .unwrap();
    for (index, role, content) in [
        (0, Role::User, "Archived parent request"),
        (
            1,
            Role::Assistant,
            "OLD_PARENT_TRAJECTORY must not return after fork",
        ),
        (
            2,
            Role::User,
            "Continue the current task using existing artifacts",
        ),
    ] {
        db.add_message(&ConversationMessage {
            id: format!("fork-parent-{index}"),
            conversation_id: conversation.id.clone(),
            role,
            content: content.into(),
            tool_call_id: None,
            tool_calls: vec![],
            artifacts: None,
            token_count: 10,
            created_at: String::new(),
            sort_order: index,
            thinking: None,
            image_attachments: None,
        })
        .unwrap();
    }
    let mut runtime = test_runtime();
    runtime.parent_conversation_id = Some(conversation.id.clone());
    let before = runtime.context_snapshot(&db, "fixture", None, 65_536);
    assert!(before
        .messages
        .iter()
        .any(|message| message.text_content().contains("OLD_PARENT_TRAJECTORY")));
    let service = ContextCompactionService::new(
        nexa_core::db_executor::DatabaseExecutor::new(db.clone(), 4).unwrap(),
        nexa_core::activity::ActivityRuntime::new(),
    );
    let handle = service
        .start(ContextCompactionJob {
            mode: nexa_core::context_history::ContextManagementMode::History,
            request: StartContextCompactionRequest {
                conversation_id: conversation.id.clone(),
                idempotency_key: "fork-worker".into(),
                policy: Default::default(),
            },
            snapshot_version: "fixture".into(),
            model: "fixture".into(),
            context_window: None,
            max_response_tokens: 512,
            provider_type: None,
            provider_label: "local-history".into(),
            summarizer: None,
        })
        .await
        .unwrap();
    tokio::time::timeout(Duration::from_secs(5), async {
        let mut cursor = 0;
        loop {
            let observation = service
                .observe(&handle.operation_id, cursor, Duration::from_millis(100))
                .await
                .unwrap();
            if observation.record.state.is_terminal() {
                assert_eq!(
                    observation.record.state,
                    nexa_core::activity::ActivityState::Completed
                );
                break;
            }
            cursor = observation.cursor;
        }
    })
    .await
    .unwrap();
    let after = runtime.context_snapshot(&db, "fixture", None, 65_536);
    assert!(
        !after
            .messages
            .iter()
            .any(|message| message.text_content().contains("OLD_PARENT_TRAJECTORY")),
        "fork must invalidate the parent handoff snapshot and use the active projection"
    );
    assert!(after
        .messages
        .iter()
        .any(|message| message.text_content().contains("fresh history handoff")));
    assert_ne!(before.id, after.id);
}

#[test]
fn oversized_parent_message_cannot_overrun_worker_handoff_budget() {
    let db = Database::open_memory().unwrap();
    let conversation = db
        .create_conversation(&CreateConversationInput {
            provider: "qwen".to_string(),
            model: "qwen3.8-max".to_string(),
            system_prompt: None,
            collection_context: None,
            project_id: None,
            persona_id: None,
        })
        .unwrap();
    db.add_message(&ConversationMessage {
        id: "oversized-parent".to_string(),
        conversation_id: conversation.id.clone(),
        role: Role::User,
        content: "large parent context ".repeat(20_000),
        tool_call_id: None,
        tool_calls: Vec::new(),
        artifacts: None,
        token_count: 100_000,
        created_at: String::new(),
        sort_order: 0,
        thinking: None,
        image_attachments: None,
    })
    .unwrap();

    let snapshot = load_delegation_context_snapshot(
        &db,
        Some(&conversation.id),
        "qwen3.8-max",
        Some(1_000_000),
        10_000,
    );
    assert!(snapshot.token_estimate <= 10_000);
    assert!(snapshot.messages.is_empty());
    assert_eq!(
        snapshot.dropped_invalid_messages, 0,
        "oversized database rows are excluded before message materialization"
    );
    assert_eq!(snapshot.context_limit, Some(1_000_000));
}

#[test]
fn test_batch_completion_policy_resolves_quorum_and_deadline() {
    let quorum_args = SpawnSubagentBatchArgs {
        strategy: BatchStrategy::Parallel,
        tasks: Vec::new(),
        batch_goal: None,
        workflow_template: None,
        parallel_group: None,
        max_parallel: None,
        completion_policy: Some("quorum".to_string()),
        quorum: Some(3),
        deadline_ms: None,
        cancel_remaining: None,
    };
    assert_eq!(
        DelegationCompletionPolicy::resolve(&quorum_args, 4).unwrap(),
        DelegationCompletionPolicy::Quorum { required: 3 }
    );

    let deadline_args = SpawnSubagentBatchArgs {
        completion_policy: Some("deadline".to_string()),
        deadline_ms: Some(2_500),
        ..quorum_args
    };
    assert_eq!(
        DelegationCompletionPolicy::resolve(&deadline_args, 4).unwrap(),
        DelegationCompletionPolicy::Deadline { deadline_ms: 2_500 }
    );

    let parent_args = SpawnSubagentBatchArgs {
        completion_policy: Some("parent_decides".to_string()),
        ..deadline_args
    };
    let parent_policy = DelegationCompletionPolicy::resolve(&parent_args, 4).unwrap();
    assert_eq!(parent_policy, DelegationCompletionPolicy::ParentDecides);
    assert!(!parent_policy.is_satisfied(&[], 4));
    assert!(!parent_policy.is_satisfied(&[], 1));
    assert!(parent_policy.is_satisfied(&[observed_batch_run("decision")], 3));
    assert!(parent_policy.is_satisfied(&[], 0));

    let schema = spawn_subagent_batch_parameters_schema();
    assert_eq!(schema["properties"]["cancel_remaining"]["type"], "boolean");
}

#[test]
fn parent_named_subagents_preserve_unicode_name_separately_from_role_and_identity() {
    let args: SpawnSubagentArgs = serde_json::from_value(serde_json::json!({"task":"Review the patch","name":" 星河 · Review ","role_id":"verifier"})).unwrap();
    let args = normalize_spawn_args(args).unwrap();
    assert_eq!(args.name.as_deref(), Some("星河 · Review"));
    let first = failed_subagent_run_artifact(
        "id-one".into(),
        args.clone(),
        None,
        &CoreError::Agent("offline".into()),
    );
    let second = failed_subagent_run_artifact(
        "id-two".into(),
        args,
        None,
        &CoreError::Agent("offline".into()),
    );
    assert_eq!(first.name, second.name);
    assert_ne!(first.id, second.id);
    assert_eq!(first.role_id.as_deref(), Some("verifier"));
    let invalid: SpawnSubagentArgs =
        serde_json::from_value(serde_json::json!({"task":"Review","name":"bad\nname"})).unwrap();
    assert!(normalize_spawn_args(invalid).is_err());
    let spoof: SpawnSubagentArgs =
        serde_json::from_value(serde_json::json!({"task":"Review","name":"A\u{202e}B"})).unwrap();
    assert!(normalize_spawn_args(spoof).is_err());
    let blank: SpawnSubagentArgs =
        serde_json::from_value(serde_json::json!({"task":"Review","name":"  "})).unwrap();
    assert!(normalize_spawn_args(blank).unwrap().name.is_none());
}

#[test]
fn resuming_a_worker_inherits_its_name_unless_explicitly_renamed() {
    let runtime = test_runtime();
    let db = Database::open_memory().unwrap();
    runtime.save_session_snapshot(SubagentSessionSnapshot {
        route_fingerprint: None,
        name: Some("Atlas".into()),
        task_id: "session".into(),
        last_run_id: "one".into(),
        task: "Investigate".into(),
        role_id: None,
        role_name: None,
        result: "Evidence".into(),
        finish_reason: None,
        usage_total: Usage::default(),
        tool_event_count: 0,
    });
    let mut args: SpawnSubagentArgs =
        serde_json::from_value(serde_json::json!({"task":"Continue","task_id":"session"})).unwrap();
    runtime.inherit_worker_name(&db, &mut args);
    assert_eq!(args.name.as_deref(), Some("Atlas"));
    args.name = Some("星河".into());
    runtime.inherit_worker_name(&db, &mut args);
    assert_eq!(args.name.as_deref(), Some("星河"));
    let mut unnamed: SpawnSubagentArgs = serde_json::from_value(
        serde_json::json!({"task":"Private instructions","role_id":"critic"}),
    )
    .unwrap();
    runtime.inherit_worker_name(&db, &mut unnamed);
    assert_eq!(unnamed.name.as_deref(), Some("Critic"));
    let mut legacy = runtime.restore_session_snapshot(&db, "session").unwrap();
    legacy.name = Some("trick\nlegacy".into());
    runtime.save_session_snapshot(legacy);
    args.name = None;
    runtime.inherit_worker_name(&db, &mut args);
    assert!(args.name.is_none());
}

#[tokio::test]
async fn resumed_delegation_restores_owned_spend_once_and_inherits_durable_names() {
    use nexa_core::tools::DelegationCompletion;
    let db = Database::open_memory().unwrap();
    let conversation = db
        .create_conversation(&CreateConversationInput {
            provider: "open_ai".into(),
            model: "gpt-4.1".into(),
            system_prompt: None,
            collection_context: None,
            project_id: None,
            persona_id: None,
        })
        .unwrap();
    let user = ConversationMessage {
        id: "resume-user".into(),
        conversation_id: conversation.id.clone(),
        role: Role::User,
        content: "Investigate".into(),
        tool_call_id: None,
        tool_calls: vec![],
        artifacts: None,
        token_count: 0,
        created_at: String::new(),
        sort_order: 0,
        thinking: None,
        image_attachments: None,
    };
    db.add_message(&user).unwrap();
    let turn = db
        .create_conversation_turn(&conversation.id, &user.id, None)
        .unwrap();
    let parent = db
        .create_agent_task_run(
            &conversation.id,
            &turn.id,
            &user.id,
            "Investigate",
            None,
            None,
        )
        .unwrap();
    let input = serde_json::json!({"kind":"subagent_run", "delegationLimitsV2":{"maxCallsPerTurn":3, "totalActualTokensSoftLimit":200}});
    let first = db
        .create_agent_subtask_run(&parent.id, "first", "Research", Some(&input), Some(20))
        .unwrap();
    db.mark_agent_subtask_run_started(&first.id, "running")
        .unwrap();
    let mut result = successful_stage_result("first", "Owned evidence");
    result.name = Some("星河".into());
    result.usage_total.total_tokens = 40;
    db.finish_agent_subtask_run(
        &first.id,
        "completed",
        Some(&serde_json::json!({"run":result})),
        None,
    )
    .unwrap();
    let second = db
        .create_agent_subtask_run(&parent.id, "second", "Research", Some(&input), Some(20))
        .unwrap();
    db.mark_agent_subtask_run_started(&second.id, "running")
        .unwrap();
    let mut runtime = test_runtime();
    runtime.parent_task_run_id = Some(parent.id.clone());
    runtime.parent_conversation_id = Some(conversation.id.clone());
    runtime.restore_accounting(&db);
    let earlier = runtime.worker_handles.collect(false).await.unwrap();
    assert_eq!(earlier.len(), 1);
    assert_eq!(earlier[0]["result"], "Owned evidence");
    assert_eq!(earlier[0]["name"], "星河");
    assert_eq!(earlier[0]["workerId"], "first");
    assert!(runtime.worker_handles.outstanding());
    let initial = runtime.budget.snapshot().await;
    assert_eq!(initial.calls_started, 2);
    assert_eq!(initial.remaining_calls, Some(1));
    assert_eq!(initial.tokens_spent, 40);
    assert_eq!(initial.tokens_reserved, 20);
    assert_eq!(
        runtime
            .restore_session_snapshot(&db, "first")
            .unwrap()
            .name
            .as_deref(),
        Some("星河")
    );
    let mut late = successful_stage_result("second", "Late evidence");
    late.usage_total.total_tokens = 60;
    db.finish_agent_subtask_run(
        &second.id,
        "completed",
        Some(&serde_json::json!({"run":late})),
        None,
    )
    .unwrap();
    assert_eq!(runtime.budget.snapshot().await.tokens_spent, 100);
    let late = runtime.worker_handles.collect(true).await.unwrap();
    assert_eq!(late.len(), 1);
    assert_eq!(late[0]["result"], "Late evidence");
    assert!(!runtime.worker_handles.outstanding());
    assert_eq!(runtime.budget.snapshot().await.tokens_spent, 100);
    assert_eq!(runtime.budget.snapshot().await.tokens_reserved, 0);
    let mut last = runtime
        .budget
        .begin_call("third", 10, false, &runtime.cancel_token)
        .await
        .unwrap();
    last.reservation.mark_started();
    last.reservation.settle(
        &Usage {
            total_tokens: 10,
            ..Default::default()
        },
        None,
    );
    drop(last);
    assert_eq!(runtime.budget.snapshot().await.tokens_spent, 110);
    assert!(runtime
        .budget
        .begin_call("fourth", 0, false, &runtime.cancel_token)
        .await
        .is_err());
}
