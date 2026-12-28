use super::*;

#[test]
fn desktop_completion_repairs_count_stalls_instead_of_verified_windows() {
    let mut repairs = CompletionRepairState::default();
    for window in 0..8 {
        assert!(repairs
            .next(
                "Capture remaining windows".into(),
                vec![format!("desktop-target:{window}")]
            )
            .is_ok());
    }
    assert!(repairs.next("pending".into(), vec![]).is_ok());
    assert!(repairs.next("pending".into(), vec![]).is_ok());
    assert!(matches!(
        repairs.next("pending".into(), vec![]),
        Err(CoreError::RecoveryRequired { .. })
    ));
}

#[tokio::test(start_paused = true)]
async fn external_connection_reuses_the_shared_retry_policy_and_stops_on_cancel() {
    let (events, mut receiver) = mpsc::channel(32);
    let cancellation = CancellationToken::new();
    let attempts = std::sync::atomic::AtomicUsize::new(0);
    let connected = connect_with_recovery(&events, &cancellation, || async {
        let attempt = attempts.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if attempt < 2 {
            Err(CoreError::StreamIncomplete("connection closed".into()))
        } else {
            Ok("connected")
        }
    })
    .await
    .unwrap();
    assert_eq!(connected, "connected");
    assert_eq!(attempts.load(std::sync::atomic::Ordering::SeqCst), 3);
    for _ in 0..2 {
        assert!(
            matches!(receiver.recv().await, Some(AgentEvent::ControllerStatus { code, .. }) if code == "external_agent_retrying")
        );
    }
    let cancelled = cancellation.clone();
    let result = connect_with_recovery::<(), _, _>(&events, &cancellation, || async {
        cancelled.cancel();
        Err(CoreError::StreamIncomplete("connection closed".into()))
    })
    .await;
    assert!(matches!(result, Err(CoreError::Cancelled(_))));
}

#[test]
fn native_transport_codes_are_recoverable_but_auth_and_configuration_are_not() {
    for code in [
        serde_json::json!("server_overloaded"),
        serde_json::json!({"responseStreamDisconnected":{"httpStatusCode":503}}),
    ] {
        assert!(matches!(
            runtime_failure("runtime", "provider failure", Some(&code)),
            CoreError::TransientLlm(_)
        ));
    }
    for code in [
        serde_json::json!("unauthorized"),
        serde_json::json!({"http_connection_failed":{"http_status_code":401}}),
    ] {
        assert!(matches!(
            runtime_failure("runtime", "stream disconnected", Some(&code)),
            CoreError::Agent(_)
        ));
    }
}
use nexa_core::{
    agent::ToolVisualObservation,
    approval::{ApprovalDecision, ToolApprovalMode},
    conversation::{ConversationMessage, CreateConversationInput},
    llm::Role,
    tools::{Tool, ToolExecutionContext, ToolRegistry, ToolResult},
};
use std::sync::atomic::{AtomicUsize, Ordering};

#[tokio::test]
async fn broken_result_pipe_preserves_a_reconcilable_runtime_checkpoint() {
    for runtime in ["Codex", "ACP"] {
        let (mut writer, reader) = tokio::io::duplex(64);
        drop(reader);
        let error = write_runtime_message(
            &mut writer,
            br#"{"id":1,"result":{"completed":true}}"#,
            std::time::Duration::from_secs(1),
            runtime,
        )
        .await
        .unwrap_err();
        assert!(matches!(
            recover_interrupted_runtime(error),
            CoreError::RecoveryRequired {
                action_reconciliation: true,
                ..
            }
        ));
    }
    assert!(matches!(
        recover_interrupted_runtime(protocol_error("invalid JSON")),
        CoreError::Agent(_)
    ));
}

#[tokio::test]
async fn partial_result_write_timeout_is_resumable_without_replaying_bytes() {
    use tokio::io::AsyncReadExt;
    let (mut writer, mut reader) = tokio::io::duplex(1);
    let error = write_runtime_message(
        &mut writer,
        b"result",
        std::time::Duration::from_millis(10),
        "ACP",
    )
    .await
    .unwrap_err();
    assert!(matches!(
        recover_interrupted_runtime(error),
        CoreError::RecoveryRequired {
            action_reconciliation: true,
            ..
        }
    ));
    drop(writer);
    let mut received = Vec::new();
    reader.read_to_end(&mut received).await.unwrap();
    assert_eq!(received, b"r");
}

struct NonceTool {
    name: &'static str,
    calls: Arc<AtomicUsize>,
    nonce: String,
}

/// Offer the real core schemas while making accidental live-probe calls inert.
struct CatalogOnlyTool(nexa_core::llm::ToolDefinition);
#[async_trait::async_trait]
impl Tool for CatalogOnlyTool {
    fn name(&self) -> &str {
        &self.0.name
    }
    fn description(&self) -> &str {
        &self.0.description
    }
    fn parameters_schema(&self) -> serde_json::Value {
        self.0.parameters.clone()
    }
    async fn execute(&self, _context: ToolExecutionContext<'_>) -> Result<ToolResult, CoreError> {
        Err(CoreError::InvalidInput(
            "Only read_test_nonce may execute in this integration probe".into(),
        ))
    }
}

#[test]
fn saved_subscription_configs_keep_the_native_route_and_reasoning_level() {
    let db = Database::open_memory().unwrap();
    for provider in ["github_copilot", "openai_codex"].into_iter().chain(
        nexa_core::external_agent::presets()
            .iter()
            .map(|preset| preset.provider.as_str()),
    ) {
        let input = serde_json::from_value(serde_json::json!({"name":provider,"provider":provider,"apiKey":"","model":"gpt-native-test","isDefault":true,"reasoningEffort":"ultra"})).unwrap();
        let saved = db.save_agent_config(&input).unwrap();
        let loaded = db.get_agent_config(&saved.id).unwrap();
        assert_eq!(loaded.provider, provider);
        assert_eq!(loaded.model, "gpt-native-test");
        assert_eq!(loaded.reasoning_effort.as_deref(), Some("ultra"));
        assert!(loaded.api_key.is_empty());
        assert!(loaded.base_url.is_none());
        assert!(AgentRuntimeKind::from_provider(&loaded.provider).is_some());
    }
}

#[test]
fn subscription_prompt_preserves_one_kernel_and_the_active_routing_guidance() {
    let (mut request, _rx, _, _) = fixture(AgentRuntimeKind::Copilot, "native-model");
    request.config.system_prompt =
        nexa_core::agent::build_system_prompt(Some("Project instruction sentinel"), &[]);
    request.user_parts = vec![ContentPart::Text {
        text: "Fix the Rust function in src/main.rs and test it".into(),
    }];
    let prepared = request.prepare(false).unwrap();
    assert_eq!(
        prepared
            .system_prompt
            .matches("## Evidence and Context Discipline")
            .count(),
        1
    );
    assert_eq!(
        prepared
            .system_prompt
            .matches("Project instruction sentinel")
            .count(),
        1
    );
    assert!(prepared.system_prompt.contains("## Active Routing Plan"));
    assert!(prepared.system_prompt.contains("read it directly"));
}

#[test]
fn subscription_input_and_history_obey_the_saved_privacy_policy() {
    for kind in [
        AgentRuntimeKind::Codex,
        AgentRuntimeKind::Copilot,
        AgentRuntimeKind::Acp("hermes".into()),
    ] {
        let (mut request, _rx, _, _) = fixture(kind, "test");
        let mut privacy = request.db.load_privacy_config().unwrap();
        privacy.enabled = true;
        privacy.redact_patterns = vec![nexa_core::privacy::RedactRule {
            name: "private marker".into(),
            pattern: "private-marker-123".into(),
            replacement: "[PRIVATE]".into(),
        }];
        request.db.save_privacy_config(&privacy).unwrap();
        request.config.system_prompt = "Stable policy private-marker-123".into();
        request.config.volatile_system_sections = vec!["Memory private-marker-123".into()];
        request.user_parts = vec![ContentPart::Text {
            text: "Inspect private-marker-123".into(),
        }];
        request.history = vec![
            Message::text(Role::User, "Earlier private-marker-123"),
            Message::text(Role::Assistant, "Source private-marker-123"),
            Message::text_with_name(Role::Tool, "private-marker-123", "stable-call-id"),
        ];
        let prepared = request.prepare(false).unwrap();
        assert_eq!(prepared.prompt, "Inspect [PRIVATE]");
        assert!(prepared.system_prompt.contains("Stable policy [PRIVATE]"));
        assert!(prepared.system_prompt.contains("Memory [PRIVATE]"));
        assert!(!prepared.system_prompt.contains("private-marker-123"));
        assert_eq!(
            redact_user_text("Steer private-marker-123", &prepared.privacy),
            "Steer [PRIVATE]"
        );
    }
}
#[async_trait::async_trait]
impl Tool for NonceTool {
    fn name(&self) -> &str {
        self.name
    }
    fn description(&self) -> &str {
        "Read the integration test nonce. This has no external effects."
    }
    fn parameters_schema(&self) -> serde_json::Value {
        serde_json::json!({"type":"object","properties":{},"additionalProperties":false})
    }
    async fn execute(&self, context: ToolExecutionContext<'_>) -> Result<ToolResult, CoreError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Ok(ToolResult {
            call_id: context.call_id.to_string(),
            content: self.nonce.clone(),
            is_error: false,
            artifacts: None,
        })
    }
}

pub(super) fn fixture(
    kind: AgentRuntimeKind,
    model: &str,
) -> (
    AgentRuntimeTurnRequest,
    mpsc::Receiver<AgentEvent>,
    Arc<AtomicUsize>,
    String,
) {
    fixture_with_database(
        kind.clone(),
        model,
        Arc::new(Database::open_memory().unwrap()),
    )
}

pub(super) fn fixture_with_database(
    kind: AgentRuntimeKind,
    model: &str,
    db: Arc<Database>,
) -> (
    AgentRuntimeTurnRequest,
    mpsc::Receiver<AgentEvent>,
    Arc<AtomicUsize>,
    String,
) {
    let conversation = db
        .create_conversation(&CreateConversationInput {
            provider: "subscription".into(),
            model: model.into(),
            system_prompt: None,
            collection_context: None,
            project_id: None,
            persona_id: None,
        })
        .unwrap();
    let (name, prompt) = if matches!(kind, AgentRuntimeKind::Codex) {
        ("mcp__audit__read_test_nonce", "Call the Nexa tool mcp__audit__read_test_nonce exactly once (it may have a protocol alias), then reply with the returned nonce and nothing else. Do not use any other tool.")
    } else {
        ("read_test_nonce", "Call read_test_nonce exactly once, then reply with the returned nonce and nothing else. Do not use any other tool.")
    };
    let user = ConversationMessage {
        id: uuid::Uuid::new_v4().to_string(),
        conversation_id: conversation.id.clone(),
        role: Role::User,
        content: prompt.into(),
        tool_call_id: None,
        tool_calls: vec![],
        artifacts: None,
        token_count: 30,
        created_at: String::new(),
        sort_order: 0,
        thinking: None,
        image_attachments: None,
    };
    db.add_message(&user).unwrap();
    let turn = db
        .create_conversation_turn(&conversation.id, &user.id, None)
        .unwrap();
    let calls = Arc::new(AtomicUsize::new(0));
    let nonce = uuid::Uuid::new_v4().to_string();
    let mut tools = ToolRegistry::new();
    tools.register(Box::new(NonceTool {
        name,
        calls: calls.clone(),
        nonce: nonce.clone(),
    }));
    let (events, rx) = mpsc::channel(512);
    let (_steer, steering) = mpsc::unbounded_channel();
    let request = AgentRuntimeTurnRequest {
        kind,
        advisors: None,
        external: None,
        config: AgentConfig {
            model: Some(model.into()),
            max_iterations: 3,
            tool_approval_mode: ToolApprovalMode::AllowAll,
            ..AgentConfig::default()
        },
        dependencies: DesktopAgentSessionDependencies {
            delegation_runtime: None,
            tools,
            selected_skills: vec![],
            auto_loaded_skills: vec![],
            metrics: Default::default(),
        },
        db,
        conversation_id: conversation.id,
        turn_id: turn.id,
        tool_scope: None,
        usage_owner: None,
        next_sort_order: 1,
        history: vec![],
        user_parts: vec![ContentPart::Text {
            text: prompt.into(),
        }],
        events,
        cancellation: CancellationToken::new(),
        steering,
        steering_readiness: SteeringReadiness::starting(),
        approval: Arc::new(|_| Box::pin(async { ApprovalDecision::AllowOnce })),
        visual_interpreter: Arc::new(|_| {
            Box::pin(async {
                ToolVisualObservation::unavailable("test", "no-images", "No test images")
            })
        }),
    };
    (request, rx, calls, nonce)
}

struct DurableProbeDelivery(nexa_core::db::Database);
impl nexa_core::run_event_outbox::AgentRunEventDelivery for DurableProbeDelivery {
    fn deliver_run_event(&self, _: &str, event: &nexa_core::agent_run::AgentRunEvent) {
        if event.closes_run() {
            let turn = self.0.get_conversation_turn(&event.turn_id).unwrap();
            assert_eq!(
                turn.status, "success",
                "turn must close before terminal delivery"
            );
            assert_eq!(
                turn.assistant_message_id.as_deref(),
                event.payload["assistantMessageId"].as_str()
            );
            assert!(turn.finished_at.is_some());
        }
    }
    fn deliver_task_run_snapshot(&self, _: &str, _: nexa_core::conversation::AgentTaskRun) {}
}

pub(super) async fn probe_run(
    request: &AgentRuntimeTurnRequest,
    provider: &str,
    model: &str,
) -> (
    nexa_core::conversation::AgentTaskRun,
    Arc<nexa_core::run_event_outbox::AgentRunEventOutbox>,
) {
    let db = &request.db;
    let turn = db.get_conversation_turn(&request.turn_id).unwrap();
    let task = db
        .get_agent_task_run_by_turn(&turn.id)
        .unwrap()
        .unwrap_or_else(|| {
            db.create_agent_task_run(
                &request.conversation_id,
                &request.turn_id,
                &turn.user_message_id,
                "Native protocol probe",
                Some(provider),
                Some(model),
            )
            .unwrap()
        });
    db.mark_agent_task_run_started(&task.id, "responding")
        .unwrap();
    let executor = nexa_core::db_executor::DatabaseExecutor::new(db.as_ref().clone(), 8).unwrap();
    let outboxes = nexa_core::run_event_outbox::AgentRunEventOutboxes::new(
        executor,
        Arc::new(DurableProbeDelivery(db.as_ref().clone())),
    );
    let outbox = outboxes
        .open(&request.conversation_id, &task.id)
        .await
        .unwrap();
    (task, outbox)
}

pub(super) async fn run_live(kind: AgentRuntimeKind, model: &str) {
    let (mut request, mut rx, calls, nonce) = fixture(kind.clone(), model);
    let assembler =
        nexa_core::package_host::PackageRuntimeAssembler::database_builtin(&request.db).unwrap();
    let catalog = assembler
        .assemble_tool_registry(assembler.builtin_tool_registry())
        .unwrap();
    for name in catalog.tools.tool_names() {
        let definition = catalog.tools.get(&name).unwrap().definition();
        request
            .dependencies
            .tools
            .register(Box::new(CatalogOnlyTool(definition)));
    }
    let db = request.db.clone();
    let conversation = request.conversation_id.clone();
    let turn_id = request.turn_id.clone();
    let (task, outbox) = probe_run(&request, "subscription", model).await;
    let (forward_tx, forward_rx) = mpsc::channel(512);
    let forwarder = crate::agent_stream_bridge::AgentStreamForwarder::new(
        conversation.clone(),
        task.id.clone(),
        turn_id.clone(),
        outbox.as_ref().clone(),
        std::time::Instant::now(),
    );
    let forwarding = tokio::spawn(forwarder.run(forward_rx));
    let (steering_tx, steering_rx) = mpsc::unbounded_channel();
    request.steering = steering_rx;
    let (probe_tool, correction) = if matches!(kind, AgentRuntimeKind::Codex) {
        ("mcp__audit__read_test_nonce", "Keep the current mcp__audit__read_test_nonce call, and do not call any tool again. After its result arrives, reply with STEERING_CONFIRMED followed by that nonce.")
    } else {
        ("read_test_nonce", "Keep the current read_test_nonce call, and do not call any tool again. After its result arrives, reply with STEERING_CONFIRMED followed by that nonce.")
    };
    let drain = tokio::spawn(async move {
        let mut done = 0;
        let mut deltas = 0;
        let mut steered = false;
        let mut applied = 0;
        let mut tool_events = Vec::new();
        while let Some(event) = rx.recv().await {
            match event {
                AgentEvent::Done { .. } => done += 1,
                AgentEvent::StreamBlockDelta { .. } => deltas += 1,
                AgentEvent::ToolRunStarted { ref run } | AgentEvent::ToolRunUpdated { ref run } => {
                    tool_events.push((run.tool_name.clone(), format!("{:?}", run.status)));
                    if run.tool_name == probe_tool && !steered {
                        steering_tx
                            .send(AgentSteeringMessage::text(correction))
                            .unwrap();
                        steered = true;
                    }
                }
                AgentEvent::Steering { .. } => applied += 1,
                _ => {}
            }
            forward_tx.send(event).await.unwrap();
        }
        (done, deltas, steered, applied, tool_events)
    });
    let result = tokio::time::timeout(std::time::Duration::from_secs(150), run(request))
        .await
        .expect("live runtime deadline")
        .expect("live runtime completion");
    assert!(
        result.text_content().contains(&nonce),
        "answer must use actual Nexa tool evidence: calls={}, answer={}",
        calls.load(Ordering::SeqCst),
        result.text_content()
    );
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    let (done, deltas, steered, applied, tool_events) = drain.await.unwrap();
    forwarding.await.unwrap();
    tokio::time::timeout(
        std::time::Duration::from_secs(5),
        outbox.wait_for_terminal_commit(),
    )
    .await
    .unwrap()
    .unwrap();
    let completed = db.get_conversation_turn(&turn_id).unwrap();
    assert_eq!(completed.status, "success");
    assert!(completed.finished_at.is_some());
    assert!(
        result.text_content().contains("STEERING_CONFIRMED"),
        "steered={steered}, applied={applied}, tools={tool_events:?}, synthetic answer={}",
        result.text_content()
    );
    assert_eq!(done, 1);
    assert!(deltas > 0);
    let history = db.get_messages(&conversation).unwrap();
    assert_eq!(
        history
            .iter()
            .filter(|message| message.content == correction
                && message
                    .artifacts
                    .as_ref()
                    .is_some_and(|artifact| artifact["kind"] == "steering"))
            .count(),
        1
    );
    assert_eq!(
        history
            .iter()
            .filter(|message| message.role == Role::Tool)
            .count(),
        1
    );
    assert!(history.last().unwrap().content.contains(&nonce));
    assert_eq!(
        completed.assistant_message_id.as_deref(),
        Some(history.last().unwrap().id.as_str())
    );
}

/// Exercise the real read/edit implementations in an isolated disposable folder
/// with the full production tool catalog present (including Copilot's >30 boundary).
pub(super) async fn run_live_edit(kind: AgentRuntimeKind, model: &str) {
    let probe_shell = kind == AgentRuntimeKind::Codex;
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("native-edit.txt");
    let prior_value = uuid::Uuid::new_v4().to_string();
    std::fs::write(&path, format!("{prior_value}\n")).unwrap();
    let (mut request, mut rx, _, nonce) = fixture(kind.clone(), model);
    request.config.max_iterations = 10;
    let assembler =
        nexa_core::package_host::PackageRuntimeAssembler::database_builtin(&request.db).unwrap();
    let catalog = assembler
        .assemble_tool_registry(assembler.builtin_tool_registry())
        .unwrap();
    for definition in catalog
        .tools
        .tool_names()
        .into_iter()
        .map(|name| catalog.tools.get(&name).unwrap().definition())
        .filter(|definition| !matches!(definition.name.as_str(), "read_file" | "edit_file"))
        .filter(|definition| {
            !probe_shell || !matches!(definition.name.as_str(), "list_dir" | "run_shell")
        })
    {
        request
            .dependencies
            .tools
            .register(Box::new(CatalogOnlyTool(definition)));
    }
    request
        .dependencies
        .tools
        .register(Box::new(nexa_core::tools::file_tool::FileTool));
    request
        .dependencies
        .tools
        .register(Box::new(nexa_core::tools::edit_file_tool::EditFileTool));
    if probe_shell {
        // Restricted mode's git subcommand allowlist excludes --version.
        // This test-only adapter enforces an exact argv before calling the real tool.
        let mut settings = request.db.load_app_config().unwrap();
        settings.shell_access_mode = nexa_core::app_settings::ShellAccessMode::ConfirmAll;
        request.db.save_app_config(&settings).unwrap();
        request
            .dependencies
            .tools
            .register(Box::new(nexa_core::tools::list_dir_tool::ListDirTool));
        request
            .dependencies
            .tools
            .register(Box::new(GitVersionOnly));
    }
    request.dependencies.tools =
        request
            .dependencies
            .tools
            .with_workspace(Some(nexa_core::workspace::Workspace {
                roots: vec![directory.path().to_string_lossy().into()],
            }));
    assert!(request.dependencies.tools.definitions().len() > 30);
    let instructions = if probe_shell {
        format!("List the contents of {}. Read native-edit.txt, replace its old value with {nonce} using edit_file, then read it again. Use run_shell with exactly program=git and args=[\"--version\"] to check the git version in this workspace. Reply EDIT_VERIFIED, the original value, the exact new value and the git version. Only list_dir, read_file, edit_file and run_shell are enabled for this disposable test.", directory.path().display())
    } else {
        format!("In this disposable integration-test workspace, use read_file to read {}, then edit_file to replace its contents with {}. Read it again to verify. Reply EDIT_VERIFIED and the exact new value. Use only read_file and edit_file; all other tools are unavailable in this test.", path.display(), nonce)
    };
    request.user_parts = vec![ContentPart::Text { text: instructions }];
    let db = request.db.clone();
    let conversation = request.conversation_id.clone();
    let drain = tokio::spawn(async move {
        let mut edits = 0;
        let mut done = 0;
        let mut native_capacity = None;
        let mut tool_receipts = Vec::new();
        while let Some(event) = rx.recv().await {
            match event {
                AgentEvent::ToolRunCompleted { run } if run.tool_name == "edit_file" => {
                    assert_eq!(
                        run.status,
                        nexa_core::agent::ToolRunStatus::Completed,
                        "{run:?}"
                    );
                    edits += 1;
                    tool_receipts.push(format!(
                        "{}: {:?} {}",
                        run.tool_name,
                        run.status,
                        run.content.unwrap_or_default()
                    ));
                }
                AgentEvent::ToolRunCompleted { run } => tool_receipts.push(format!(
                    "{}: {:?} {}",
                    run.tool_name,
                    run.status,
                    run.content
                        .unwrap_or_default()
                        .chars()
                        .take(1200)
                        .collect::<String>()
                )),
                AgentEvent::ControllerStatus { code, content, .. }
                    if code == "external_agent_warning" =>
                {
                    tool_receipts.push(format!("warning: {content}"))
                }
                AgentEvent::UsageUpdate {
                    context_breakdown: Some(breakdown),
                    ..
                } => {
                    native_capacity = breakdown.context_window.or(native_capacity);
                }
                AgentEvent::Done { .. } => done += 1,
                _ => {}
            }
        }
        (edits, done, native_capacity, tool_receipts)
    });
    let answer = tokio::time::timeout(std::time::Duration::from_secs(180), run(request))
        .await
        .expect("native edit deadline")
        .expect("native edit completion");
    let (edits, done, native_capacity, tool_receipts) = drain.await.unwrap();
    assert_eq!(
        std::fs::read_to_string(&path).unwrap().trim(),
        nonce,
        "model={model}, answer={}, tools={tool_receipts:?}",
        answer.text_content()
    );
    assert!(answer.text_content().contains("EDIT_VERIFIED"));
    assert!(answer.text_content().contains(&nonce));
    if probe_shell {
        for (tool, expected) in [
            ("list_dir", "native-edit.txt"),
            ("read_file", prior_value.as_str()),
            ("read_file", nonce.as_str()),
            ("run_shell", "git version "),
        ] {
            let prefix = format!("{tool}: Completed ");
            assert!(
                tool_receipts
                    .iter()
                    .any(|receipt| receipt.starts_with(&prefix) && receipt.contains(expected)),
                "Missing {tool} evidence: {tool_receipts:?}"
            );
        }
        assert!(answer.text_content().contains(&prior_value));
    }
    assert_eq!(edits, 1);
    assert_eq!(done, 1);
    assert_eq!(db.list_file_checkpoints(None).unwrap().len(), 1);
    assert!(db
        .get_messages(&conversation)
        .unwrap()
        .last()
        .unwrap()
        .content
        .contains(&nonce));
    eprintln!(
        "Live {kind:?} model={model}: real edit once; native context capacity={native_capacity:?}"
    );
}

/// Preserve the production run_shell schema and implementation, but never
/// execute arbitrary model-selected commands during a subscription smoke test.
struct GitVersionOnly;

#[async_trait::async_trait]
impl Tool for GitVersionOnly {
    fn name(&self) -> &str {
        "run_shell"
    }
    fn description(&self) -> &str {
        nexa_core::tools::run_shell_tool::RunShellTool.description()
    }
    fn parameters_schema(&self) -> serde_json::Value {
        nexa_core::tools::run_shell_tool::RunShellTool.parameters_schema()
    }
    async fn execute(&self, context: ToolExecutionContext<'_>) -> Result<ToolResult, CoreError> {
        let args: serde_json::Value = serde_json::from_str(context.arguments)?;
        if args != serde_json::json!({"program":"git","args":["--version"]}) {
            return Err(CoreError::InvalidInput("This probe only authorizes program=git and args=[\"--version\"] without additional arguments.".into()));
        }
        nexa_core::tools::run_shell_tool::RunShellTool
            .execute(context)
            .await
    }
}

#[tokio::test]
#[ignore = "one real ChatGPT subscription turn in a disposable workspace"]
async fn codex_sol_workspace_acceptance() {
    run_live_edit(AgentRuntimeKind::Codex, "gpt-6.1-sol").await;
}

#[tokio::test]
async fn codex_workspace_probe_only_executes_the_approved_git_command() {
    let (mut request, _events, _, _) = fixture(AgentRuntimeKind::Codex, "test");
    let directory = tempfile::tempdir().unwrap();
    let mut settings = request.db.load_app_config().unwrap();
    settings.shell_access_mode = nexa_core::app_settings::ShellAccessMode::ConfirmAll;
    request.db.save_app_config(&settings).unwrap();
    request
        .dependencies
        .tools
        .register(Box::new(GitVersionOnly));
    request.dependencies.tools =
        request
            .dependencies
            .tools
            .with_workspace(Some(nexa_core::workspace::Workspace {
                roots: vec![directory.path().to_string_lossy().into()],
            }));
    let tools = request
        .host_tools(false, request.cancellation.clone())
        .unwrap();
    let call = |args, id: &str| nexa_core::llm::ToolCallRequest {
        id: id.into(),
        name: "run_shell".into(),
        arguments: serde_json::to_string(&args).unwrap(),
        thought_signature: None,
    };
    let output = tools
        .execute(call(
            serde_json::json!({"program":"git","args":["--version"]}),
            "version",
        ))
        .await
        .unwrap()
        .result;
    assert!(
        !output.is_error && output.content.contains("git version "),
        "{}",
        output.content
    );
    let denied = tools
        .execute(call(
            serde_json::json!({"program":"git","args":["status"]}),
            "other",
        ))
        .await
        .unwrap()
        .result;
    assert!(denied.is_error && denied.content.contains("only authorizes"));
}

#[test]
fn native_document_subscription_preparation_keeps_extracted_evidence_without_file_protocol() {
    for kind in [AgentRuntimeKind::Copilot, AgentRuntimeKind::Codex] {
        let (mut request, _rx, _, _) = fixture(kind.clone(), "test");
        let document: nexa_core::llm::document::DocumentInput = serde_json::from_value(serde_json::json!({
            "name":"report.docx","mediaType":nexa_core::llm::document::DOCX,"digest":"fixture", "byteLength":100,
            "pages":null,"fallbackText":"Complete local document fallback sentinel", "estimatedTokens":1024
        })).unwrap();
        request.user_parts = vec![ContentPart::Document {
            document: Box::new(document),
        }];
        let prepared = request.prepare(false).unwrap();
        assert!(prepared
            .prompt
            .contains("Complete local document fallback sentinel"));
        assert!(prepared.images.is_empty());
    }
}
