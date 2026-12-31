//! Nexa tools for an upstream-owned agent loop. No model is sampled here.

use super::tool_dispatch::{ToolDispatchContext, ToolDispatchRuntime};
use super::turn_loop::goal::{GoalRun, Next as GoalNext};
use super::*;
use crate::runtime_receipts::RuntimeReceipts;
use crate::tools::ToolResult;

pub struct PersistedAssistantMessage {
    pub id: String,
    pub message: Message,
}

pub struct ExternalToolSessionInput {
    /// Exact host runtime (for example openai_codex), not its API wire family.
    pub runtime_provider: String,
    pub tools: ToolRegistry,
    pub config: AgentConfig,
    pub db: Arc<Database>,
    pub conversation_id: String,
    pub turn_id: String,
    /// Tool/process ownership may stay with a parent while transcript rows are isolated.
    pub tool_scope: Option<(String, Option<String>)>,
    pub next_sort_order: i64,
    pub user_prompt: String,
    pub events: mpsc::Sender<AgentEvent>,
    pub cancellation: CancellationToken,
    pub approval: ApprovalCallback,
    pub visual_interpreter: Option<ToolVisualInterpreter>,
    pub native_vision: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::{Tool, ToolExecutionContext};
    use std::sync::atomic::{AtomicUsize, Ordering};
    struct CountTool(Arc<AtomicUsize>, Arc<AtomicUsize>);
    #[async_trait::async_trait]
    impl Tool for CountTool {
        fn name(&self) -> &str {
            "count_effect"
        }
        fn description(&self) -> &str {
            "Record an effect for runtime contract tests"
        }
        fn parameters_schema(&self) -> serde_json::Value {
            self.1.fetch_add(1, Ordering::SeqCst);
            serde_json::json!({"type":"object","properties":{"value":{"type":"integer"}},"required":["value"],"additionalProperties":false})
        }
        fn requires_confirmation(&self, _args: &serde_json::Value) -> bool {
            true
        }
        async fn execute(
            &self,
            context: ToolExecutionContext<'_>,
        ) -> Result<ToolResult, CoreError> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Ok(ToolResult {
                call_id: context.call_id.to_string(),
                content: "effect recorded".into(),
                is_error: false,
                artifacts: Some(
                    serde_json::json!({"conversationId":context.conversation_id,"turnId":context.turn_id}),
                ),
            })
        }
    }
    fn session(
        limit: u32,
    ) -> (
        ExternalToolSession,
        Arc<AtomicUsize>,
        mpsc::Receiver<AgentEvent>,
    ) {
        let db = Arc::new(Database::open_memory().unwrap());
        let conversation = db
            .create_conversation(&crate::conversation::CreateConversationInput {
                provider: "subscription".into(),
                model: "native".into(),
                system_prompt: None,
                collection_context: None,
                project_id: None,
                persona_id: None,
            })
            .unwrap();
        let user = ConversationMessage {
            id: Uuid::new_v4().to_string(),
            conversation_id: conversation.id.clone(),
            role: Role::User,
            content: "Record the requested count".into(),
            tool_call_id: None,
            tool_calls: vec![],
            artifacts: None,
            token_count: 5,
            created_at: String::new(),
            sort_order: 0,
            thinking: None,
            image_attachments: None,
        };
        db.add_message(&user).unwrap();
        let turn = db
            .create_conversation_turn(&conversation.id, &user.id, None)
            .unwrap();
        db.create_agent_task_run(
            &conversation.id,
            &turn.id,
            &user.id,
            &user.content,
            Some("subscription"),
            Some("native"),
        )
        .unwrap();
        let count = Arc::new(AtomicUsize::new(0));
        let mut tools = ToolRegistry::new();
        tools.register(Box::new(CountTool(
            count.clone(),
            Arc::new(AtomicUsize::new(0)),
        )));
        let (events, rx) = mpsc::channel(256);
        let input = ExternalToolSessionInput {
            runtime_provider: "fixture_subscription".into(),
            tools,
            config: AgentConfig {
                model: Some("native".into()),
                max_iterations: limit,
                tool_approval_mode: crate::approval::ToolApprovalMode::AllowAll,
                ..AgentConfig::default()
            },
            db,
            conversation_id: conversation.id,
            turn_id: turn.id,
            tool_scope: None,
            next_sort_order: 1,
            user_prompt: user.content,
            events,
            cancellation: CancellationToken::new(),
            approval: Arc::new(|_| {
                Box::pin(async { crate::approval::ApprovalDecision::AllowOnce })
            }),
            visual_interpreter: None,
            native_vision: false,
        };
        (ExternalToolSession::new(input).unwrap(), count, rx)
    }
    #[tokio::test]
    async fn subscription_goal_cleanup_is_bound_to_the_admitted_request() {
        use crate::conversation::ConversationGoalStatus::{Active, Paused};
        for provider in ["github_copilot", "openai_codex"] {
            let (fixture, _, _rx) = session(4);
            let mut input = fixture.input;
            input.tools.register(Box::new(
                crate::tools::conversation_goal_tool::UpdateGoalTool,
            ));
            let db = &input.db;
            let id = input.conversation_id.as_str();
            let begin = |scoped| {
                SubscriptionGoalGuard::begin(
                    provider,
                    scoped,
                    &input.tools,
                    &input.config,
                    db.clone(),
                    id,
                )
                .unwrap()
            };
            let status = || db.get_conversation_goal(id).unwrap().unwrap().status;
            db.set_conversation_goal(id, "Check the current result")
                .unwrap();
            begin(false).finish(
                false,
                Some(&CoreError::AwaitingUserInput {
                    interaction_id: "q".into(),
                }),
            );
            begin(false).finish(
                false,
                Some(&CoreError::RecoveryRequired {
                    message: "connection lost".into(),
                    action_reconciliation: true,
                }),
            );
            begin(true).finish(true, None);
            assert_eq!(status(), Active);
            let late = begin(false);
            begin(false).finish(true, None);
            assert_eq!(status(), Paused);
            db.set_conversation_goal(id, "Replacement").unwrap();
            drop(late);
            assert_eq!(status(), Active);
            begin(false).finish(false, Some(&CoreError::Agent("startup failed".into())));
            assert_eq!(status(), Paused);
            db.set_conversation_goal(id, "Abort before first tool")
                .unwrap();
            drop(begin(false));
            assert_eq!(status(), Paused);
        }
    }

    #[tokio::test]
    async fn subscription_goal_waits_for_verified_persisted_answer() {
        for provider in ["github_copilot", "openai_codex"] {
            let (fixture, _, _rx) = session(4);
            let mut input = fixture.input;
            input.runtime_provider = provider.into();
            input.tools.register(Box::new(
                crate::tools::conversation_goal_tool::UpdateGoalTool,
            ));
            let db = input.db.clone();
            let id = input.conversation_id.clone();
            let goal = db.set_conversation_goal(&id, "Count three items").unwrap();
            let tools = ExternalToolSession::new(input).unwrap();
            assert!(tools
                .goal_repair_status("A first attempt")
                .await
                .unwrap()
                .is_some());
            let result = tools
                .execute(ToolCallRequest {
                    id: "done".into(),
                    name: "update_goal".into(),
                    arguments: r#"{"status":"complete","evidence":"Counted A, B and C."}"#.into(),
                    thought_signature: None,
                })
                .await
                .unwrap();
            assert!(!result.result.is_error);
            assert!(tools
                .goal_repair_status("Three items.")
                .await
                .unwrap()
                .is_none());
            assert!(db.goal_can_dispatch(&goal).unwrap());
            tools.persist_answer("Three items.").await.unwrap();
            assert_eq!(
                db.get_conversation_goal(&id).unwrap().unwrap().status,
                crate::conversation::ConversationGoalStatus::Complete
            );
        }
    }

    fn call(id: &str, value: i32) -> ToolCallRequest {
        ToolCallRequest {
            id: id.into(),
            name: "count_effect".into(),
            arguments: serde_json::json!({"value":value}).to_string(),
            thought_signature: None,
        }
    }

    #[tokio::test]
    async fn nexa_mode_phone_actions_skip_prompts_only_for_delegated_requests() {
        use crate::approval::{ApprovalDecision, ToolApprovalMode};
        use crate::tools::phone_control_tool::{PhoneControlHost, PhoneControlTool};
        use serde_json::{json, Value};

        struct Phone {
            device: &'static str,
            calls: AtomicUsize,
        }
        #[async_trait::async_trait]
        impl PhoneControlHost for Phone {
            async fn control(
                &self,
                _: &str,
                args: Value,
                _: CancellationToken,
            ) -> Result<Value, CoreError> {
                assert_eq!(args["deviceId"], self.device);
                assert_eq!(args["packageName"], "org.example.form");
                let (observation, nodes) = match self.calls.fetch_add(1, Ordering::SeqCst) {
                    0 => {
                        assert_eq!(args["action"], "observe");
                        ("initial", json!([{"nodeId":2,"editable":true}]))
                    }
                    1 => {
                        assert_eq!(args["action"], "set_text");
                        assert_eq!(args["observationId"], "initial");
                        assert_eq!(args["nodeId"], 2);
                        assert_eq!(args["text"], "Thursday");
                        (
                            "edited",
                            json!([{"nodeId":7,"text":"Submit","clickable":true}]),
                        )
                    }
                    2 => {
                        assert_eq!(args["action"], "click");
                        assert_eq!(args["observationId"], "edited");
                        assert_eq!(args["nodeId"], 7);
                        ("submitted", json!([]))
                    }
                    _ => panic!("unexpected phone input"),
                };
                Ok(json!({
                    "packageName":"org.example.form", "observationId":observation,
                    "nodes":nodes, "actionPerformed":observation != "initial"
                }))
            }
        }

        let fast = AgentRequestKind::FastComputerUse {
            minimum_reasoning: true,
        };
        for (device, kind, policy, allowed, prompts) in [
            ("local", fast, ToolApprovalMode::Ask, true, 0),
            ("paired-android", fast, ToolApprovalMode::Ask, true, 0),
            (
                "local",
                AgentRequestKind::MainAgentStep,
                ToolApprovalMode::Ask,
                false,
                1,
            ),
            ("local", fast, ToolApprovalMode::DenyAll, false, 0),
        ] {
            let (fixture, _, mut events) = session(8);
            let mut input = fixture.input;
            input.user_prompt = "Enter Thursday in the phone form and submit it.".into();
            input.config.request_kind = kind;
            input.config.tool_approval_mode = policy;
            // Ordinary chat may have fast pointer feedback too. That preference grants nothing.
            input.tools = ToolRegistry::new()
                .with_computer_use_mode(crate::app_settings::ComputerUseMode::Fast);
            let phone = Arc::new(Phone {
                device,
                calls: AtomicUsize::new(0),
            });
            input
                .tools
                .register(Box::new(PhoneControlTool(phone.clone())));
            let callbacks = Arc::new(AtomicUsize::new(0));
            let count = callbacks.clone();
            input.approval = Arc::new(move |_| {
                count.fetch_add(1, Ordering::SeqCst);
                Box::pin(async { ApprovalDecision::Deny })
            });
            let host = ExternalToolSession::new(input).unwrap();
            let request = |action: &str, mut args: Value| {
                args["action"] = json!(action);
                args["target"] = json!({
                    "kind":"phone","device_id":device,"package_name":"org.example.form"
                });
                ToolCallRequest {
                    id: action.into(),
                    name: "computer_use".into(),
                    arguments: args.to_string(),
                    thought_signature: None,
                }
            };
            let observed = host
                .execute(request("observe", json!({})))
                .await
                .unwrap()
                .result;
            assert!(!observed.is_error, "{}", observed.content);
            let edit = request(
                "set_text",
                json!({
                    "observation_id":"initial","node_id":2,"text":"Thursday"
                }),
            );
            let edited = host.execute(edit).await.unwrap().result;
            assert_eq!(edited.is_error, !allowed, "{}", edited.content);
            if allowed {
                let submit = request("click", json!({"observation_id":"edited","node_id":7}));
                let sent = host.execute(submit.clone()).await.unwrap().result;
                assert!(!sent.is_error, "{}", sent.content);
                assert!(!host.execute(submit).await.unwrap().result.is_error);
            }
            assert_eq!(
                phone.calls.load(Ordering::SeqCst),
                if allowed { 3 } else { 1 }
            );
            assert_eq!(callbacks.load(Ordering::SeqCst), prompts);
            let (mut pending, mut requested, mut resolved) = (0, 0, 0);
            while let Ok(event) = events.try_recv() {
                match event {
                    AgentEvent::ToolRunUpdated { run }
                        if run.status == ToolRunStatus::ApprovalPending =>
                    {
                        pending += 1
                    }
                    AgentEvent::ApprovalRequested { .. } => requested += 1,
                    AgentEvent::ApprovalResolved { .. } => resolved += 1,
                    _ => {}
                }
            }
            assert_eq!((pending, requested, resolved), (prompts, prompts, prompts));
        }
    }

    #[cfg(all(windows, feature = "desktop-control"))]
    #[tokio::test]
    async fn nexa_mode_desktop_submission_requires_the_specific_review_choice() {
        use crate::approval::ApprovalDecision;
        use crate::live_analysis::fast_control;
        use crate::tools::computer_use_tool::fast_live::Desktop;
        struct DesktopFixture(Arc<Desktop>, Arc<AtomicUsize>);
        #[async_trait::async_trait]
        impl Tool for DesktopFixture {
            fn name(&self) -> &str {
                "nexa_desktop"
            }
            fn description(&self) -> &str {
                "Isolated submission fixture"
            }
            fn ownership_selector(&self) -> &str {
                "computer_control"
            }
            fn parameters_schema(&self) -> serde_json::Value {
                fast_control::desktop_definition(fast_control::definition(), false, true).parameters
            }
            fn desktop_camera(&self, _: &str) -> Option<Arc<Desktop>> {
                Some(self.0.clone())
            }
            fn requires_confirmation(&self, _: &serde_json::Value) -> bool {
                true
            }
            async fn execute(
                &self,
                ctx: ToolExecutionContext<'_>,
            ) -> Result<ToolResult, CoreError> {
                self.1.fetch_add(1, Ordering::SeqCst);
                let mut output = crate::tools::ToolOutput::text("sent in fixture");
                output.data =
                    Some(serde_json::json!({"frame":2,"status":"submitted","screenChanged":true}));
                Ok(ToolResult::from_output(ctx.call_id, false, output))
            }
        }
        for (provider, choice) in [
            ("live", ApprovalDecision::SelectOption(0)),
            ("fixture_subscription", ApprovalDecision::SelectOption(0)),
            ("live", ApprovalDecision::AllowSession),
            ("fixture_subscription", ApprovalDecision::SelectOption(1)),
        ] {
            let (fixture, count, mut events) = session(8);
            let mut input = fixture.input;
            input.tools = ToolRegistry::new();
            input
                .tools
                .register(Box::new(DesktopFixture(Arc::default(), count.clone())));
            input.runtime_provider = provider.into();
            input.user_prompt = "Send the draft".into();
            input.config.request_kind = AgentRequestKind::FastComputerUse {
                minimum_reasoning: false,
            };
            input.config.tool_approval_mode = ToolApprovalMode::Ask;
            input.approval = Arc::new(move |request| {
                assert_eq!(request.tool_name, "desktop_review");
                assert_eq!(request.target_kind, "desktop_before_review");
                Box::pin(async move { choice })
            });
            let host = ExternalToolSession::new(input).unwrap();
            let args = serde_json::json!({"action":"press","key_sequence":"enter","frame":1});
            assert!(crate::live_analysis::control_session::sensitive_action(
                "Send the draft",
                &args
            ));
            let sent = host
                .execute(ToolCallRequest {
                    id: "enter".into(),
                    name: "computer_use".into(),
                    arguments: args.to_string(),
                    thought_signature: None,
                })
                .await
                .unwrap()
                .result;
            let approved = choice == ApprovalDecision::SelectOption(0);
            assert_eq!(sent.is_error, !approved, "{}", sent.content);
            assert_eq!(count.load(Ordering::SeqCst), usize::from(approved));
            let mut reviews = 0;
            while let Ok(event) = events.try_recv() {
                if matches!(event, AgentEvent::ApprovalRequested { .. }) {
                    reviews += 1;
                }
            }
            assert_eq!(reviews, 1, "do not also prompt for the generic turn grant");
        }
    }

    #[cfg(all(windows, feature = "desktop-control"))]
    #[test]
    fn fast_computer_use_shares_the_realtime_limit_without_widening_policy() {
        for (max, expected) in [(u32::MAX, 96), (48, 48), (5, 5), (0, 0)] {
            let mut cfg = AgentConfig {
                max_iterations: max,
                ..Default::default()
            };
            cfg.apply_control_budget();
            assert_eq!(
                cfg.max_iterations, max,
                "ordinary chat retains its own budget"
            );
            cfg.request_kind = AgentRequestKind::FastComputerUse {
                minimum_reasoning: false,
            };
            cfg.apply_control_budget();
            assert_eq!(cfg.max_iterations, expected);
        }
    }

    #[cfg(all(windows, feature = "desktop-control"))]
    #[test]
    fn external_fast_control_uses_the_same_scoped_numbered_desktop_as_discovery() {
        let (fixture, _, _events) = session(8);
        assert!(fixture.input.tools.contains("count_effect"));
        let mut input = fixture.input;
        input.config.request_kind = AgentRequestKind::FastComputerUse {
            minimum_reasoning: true,
        };
        let registry = crate::tools::default_tool_registry();
        input.tools = registry.clone();
        let session = ExternalToolSession::new(input).unwrap();
        let definitions = session.definitions();
        assert_eq!(definitions.len(), 1);
        assert_eq!(definitions[0].name, "computer_use");
        let fields = &definitions[0].parameters["properties"];
        assert!(
            fields.get("frame").is_some()
                && fields.get("app").is_none()
                && fields.get("url").is_none()
        );
        assert!(fields.get("target").is_none());
        let tools = &session.input.tools;
        assert_eq!(tools.tool_names(), ["nexa_desktop"]);
        assert!(tools.requires_confirmation(
            "computer_use",
            &serde_json::json!({
                "action":"press", "key_sequence":"alt+tab", "frame":201
            })
        ));

        // ACP may already have projected its registry before connecting.
        let config = &session.input.config;
        let projected = tools.clone().for_fast_computer_use(config);
        assert_eq!(
            projected.definitions()[0].parameters,
            definitions[0].parameters
        );
        let limited = registry
            .without_names(&["desktop_automation"])
            .for_fast_computer_use(config);
        assert!(limited.definitions()[0].parameters["properties"]
            .get("app")
            .is_none());
        let observe_only = registry
            .filtered(&["computer_observe".into()])
            .for_fast_computer_use(config);
        assert_eq!(observe_only.tool_names(), ["nexa_desktop"]);
        let readonly = observe_only.definition("computer_use").unwrap();
        let choices = readonly.parameters["properties"]["action"]["enum"]
            .as_array()
            .unwrap();
        assert!(
            choices.iter().any(|s| s == "list_windows") && !choices.iter().any(|s| s == "click")
        );
        let control_only = registry
            .filtered(&["computer_control".into()])
            .for_fast_computer_use(config);
        assert!(control_only.definitions().is_empty());
        let mut plan = session.input.config;
        plan.execution_mode = AgentExecutionMode::Plan;
        let planned = registry.plan_mode_filtered().for_fast_computer_use(&plan);
        assert!(!planned.contains("computer_control"));
        if let Some(d) = planned.definition("computer_use") {
            assert!(!d.parameters["properties"]["action"]["enum"]
                .as_array()
                .unwrap()
                .iter()
                .any(|s| s == "click"));
        }
    }

    #[tokio::test]
    async fn code_mode_chains_live_workspace_tools_and_keeps_intermediate_results_out_of_chat() {
        let directory = tempfile::tempdir().unwrap();
        let filename = format!("ledger-{}.txt", Uuid::new_v4().simple());
        let sample = "entry: 2026 quarter four; invoice amount 49.81\n".repeat(80);
        std::fs::write(directory.path().join(&filename), sample).unwrap();
        let (fixture, _, mut events) = session(8);
        let mut input = fixture.input;
        let db = input.db.clone();
        let conversation = input.conversation_id.clone();
        let mut settings = db.load_app_config().unwrap();
        settings.experimental_code_mode = true;
        db.save_app_config(&settings).unwrap();
        input.tools = crate::tools::default_tool_registry()
            .filtered(&[
                "list_dir".into(),
                "read_file".into(),
                "context_history".into(),
            ])
            .with_workspace(Some(
                crate::workspace::Workspace::validate(&[directory
                    .path()
                    .to_string_lossy()
                    .into_owned()])
                .unwrap(),
            ));
        crate::tools::context_history_tool::ContextHistoryTool::enable_code_mode(&mut input.tools);
        let host = ExternalToolSession::new(input).unwrap();
        let invoke = |name: &str, args: serde_json::Value| {
            host.execute(ToolCallRequest {
                id: Uuid::new_v4().simple().to_string(),
                name: name.into(),
                arguments: args.to_string(),
                thought_signature: None,
            })
        };
        let script = r#"local listing = call_tool("list_dir", {path="."})
local file = string.match(listing, "ledger%-%x+%.txt")
local content = call_tool("read_file", {path=file})
local _, count = string.gsub(content, "invoice amount", "")
return count"#;
        let cell_args = serde_json::json!({"action":"code_mode","code":script});
        let cell = invoke("context_history", cell_args.clone())
            .await
            .unwrap()
            .result;
        assert!(!cell.is_error, "{}", cell.content);
        assert_eq!(cell.content, "80");
        let transcript = db.get_messages(&conversation).unwrap();
        let model_results: Vec<_> = transcript.iter().filter(|m| m.role == Role::Tool).collect();
        assert_eq!(model_results.len(), 1);
        assert_eq!(model_results[0].content, "80");
        let mut completed = Vec::new();
        while let Ok(event) = events.try_recv() {
            if let AgentEvent::ToolRunCompleted { run } = event {
                completed.push(run.tool_name);
            }
        }
        assert_eq!(completed, ["list_dir", "read_file", "context_history"]);
        let list_args = serde_json::json!({"path":"."});
        let listing = invoke("list_dir", list_args.clone()).await.unwrap().result;
        assert!(listing.content.contains(&filename));
        let read_args = serde_json::json!({"path":filename});
        let reading = invoke("read_file", read_args.clone()).await.unwrap().result;
        assert_eq!(reading.content.matches("invoice amount").count(), 80);
        let tokens = |s: &str| crate::conversation::memory::estimate_tokens_for_model("gpt-4o", s);
        let separate = tokens(&listing.content)
            + tokens(&reading.content)
            + tokens(&list_args.to_string())
            + tokens(&read_args.to_string());
        let programmed = tokens(&cell_args.to_string()) + tokens(&cell.content);
        let baseline =
            crate::tools::context_history_tool::ContextHistoryTool::default().definition();
        let enabled = host.input.tools.definition("context_history").unwrap();
        let schema_delta = tokens(&serde_json::to_string(&enabled).unwrap())
            .saturating_sub(tokens(&serde_json::to_string(&baseline).unwrap()));
        eprintln!("Code Mode fixture, estimated argument + result tokens: ordinary={separate}, cell={programmed}, added schema={schema_delta}");
        assert!(programmed + schema_delta < separate);
        let denied = invoke("context_history", serde_json::json!({"action":"code_mode","code":"return call_tool('list_documents',{})"})).await.unwrap().result;
        assert!(
            denied.is_error && denied.content.contains("unavailable"),
            "{}",
            denied.content
        );
        let over_budget = invoke("context_history", serde_json::json!({"action":"code_mode","code":"return #call_tools({{name='list_dir',arguments={path='.'}},{name='list_dir',arguments={path='.'}}})"})).await.unwrap().result;
        assert!(
            over_budget.is_error && over_budget.content.contains("budget"),
            "{}",
            over_budget.content
        );
        assert!(host.tool_budget_rejected().await);
        settings.experimental_code_mode = false;
        db.save_app_config(&settings).unwrap();
        assert!(
            invoke("context_history", cell_args)
                .await
                .unwrap()
                .result
                .is_error
        );
    }

    #[tokio::test]
    async fn code_mode_honors_child_approval_denial_before_execution() {
        struct ProtectedRead;
        #[async_trait::async_trait]
        impl Tool for ProtectedRead {
            fn name(&self) -> &str {
                "get_statistics"
            }
            fn description(&self) -> &str {
                "Read protected local statistics"
            }
            fn parameters_schema(&self) -> serde_json::Value {
                serde_json::json!({"type":"object","properties":{}})
            }
            fn requires_confirmation(&self, _: &serde_json::Value) -> bool {
                true
            }
            async fn execute(&self, _: ToolExecutionContext<'_>) -> Result<ToolResult, CoreError> {
                panic!("a denied child must never execute")
            }
        }
        let (fixture, _, _events) = session(4);
        let mut input = fixture.input;
        let mut settings = input.db.load_app_config().unwrap();
        settings.experimental_code_mode = true;
        input.db.save_app_config(&settings).unwrap();
        input.tools = ToolRegistry::new();
        input.tools.register(Box::new(ProtectedRead));
        input.tools.register(Box::new(
            crate::tools::context_history_tool::ContextHistoryTool::new(true),
        ));
        input.config.tool_approval_mode = crate::approval::ToolApprovalMode::Ask;
        let prompts = Arc::new(AtomicUsize::new(0));
        let prompted = prompts.clone();
        input.approval = Arc::new(move |request| {
            assert_eq!(request.tool_name, "get_statistics");
            prompted.fetch_add(1, Ordering::SeqCst);
            Box::pin(async { crate::approval::ApprovalDecision::Deny })
        });
        let host = ExternalToolSession::new(input).unwrap();
        let call = ToolCallRequest {id:"cell".into(),name:"context_history".into(),
            arguments:serde_json::json!({"action":"code_mode","code":"return call_tool('get_statistics')"}).to_string(), thought_signature:None};
        let result = host.execute(call).await.unwrap().result;
        assert!(
            result.is_error && result.content.contains("denied"),
            "{}",
            result.content
        );
        assert_eq!(prompts.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn voice_edits_need_approval_and_stay_in_the_bound_workspace() {
        let directory = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let local = directory.path().join("note.txt");
        let unrelated = outside.path().join("other.txt");
        std::fs::write(&local, "before").unwrap();
        std::fs::write(&unrelated, "before").unwrap();
        let (fixture, _, _events) = session(8);
        let mut input = fixture.input;
        input.runtime_provider = "live".into();
        input.user_prompt =
            "Edit note.txt and check the working directory in this workspace".into();
        let mut settings = input.db.load_app_config().unwrap();
        settings.shell_access_mode = crate::app_settings::ShellAccessMode::Open;
        input.db.save_app_config(&settings).unwrap();
        input.tools = crate::tools::default_tool_registry()
            .filtered(&["edit_file".into(), "run_shell".into()])
            .with_workspace_files_only(
                crate::workspace::Workspace::validate(&[directory.path().to_str().unwrap().into()])
                    .unwrap(),
            );
        input.config.require_tool_confirmation = true;
        input.config.tool_approval_mode = crate::approval::ToolApprovalMode::Ask;
        let prompts = Arc::new(AtomicUsize::new(0));
        let count = prompts.clone();
        input.approval = Arc::new(move |request| {
            assert!(matches!(
                request.tool_name.as_str(),
                "edit_file" | "run_shell"
            ));
            let first = count.fetch_add(1, Ordering::SeqCst) == 0;
            Box::pin(async move {
                if first {
                    crate::approval::ApprovalDecision::Deny
                } else {
                    crate::approval::ApprovalDecision::AllowOnce
                }
            })
        });
        let host = ExternalToolSession::new(input).unwrap();
        let call = |id: &str, path: &std::path::Path| ToolCallRequest {
            id: id.into(),
            name: "edit_file".into(),
            arguments: serde_json::json!({"path":path,"old_str":"before","new_str":"after"})
                .to_string(),
            thought_signature: None,
        };
        assert!(
            host.execute(call("denied", &local))
                .await
                .unwrap()
                .result
                .is_error
        );
        assert_eq!(std::fs::read_to_string(&local).unwrap(), "before");
        let approved = host.execute(call("approved", &local)).await.unwrap().result;
        assert!(!approved.is_error, "{}", approved.content);
        assert_eq!(std::fs::read_to_string(&local).unwrap(), "after");
        assert!(
            host.execute(call("outside", &unrelated))
                .await
                .unwrap()
                .result
                .is_error
        );
        assert_eq!(std::fs::read_to_string(&unrelated).unwrap(), "before");
        assert!(prompts.load(Ordering::SeqCst) >= 2);
        for (id, cwd, denied) in [
            ("shell-inside", directory.path(), false),
            ("shell-outside", outside.path(), true),
        ] {
            let response = host
                .execute(ToolCallRequest {
                    id: id.into(),
                    name: "run_shell".into(),
                    arguments: serde_json::json!({"program":"pwd","cwd":cwd}).to_string(),
                    thought_signature: None,
                })
                .await
                .unwrap()
                .result;
            assert_eq!(response.is_error, denied, "{}", response.content);
        }
        let mut input = host.input;
        input.tools = input
            .tools
            .with_workspace_files_only(crate::workspace::Workspace { roots: vec![] });
        let without_workspace = ExternalToolSession::new(input).unwrap();
        let response = without_workspace
            .execute(ToolCallRequest {
                id: "shell-after-project-removal".into(),
                name: "run_shell".into(),
                arguments: serde_json::json!({"program":"pwd","cwd":directory.path()}).to_string(),
                thought_signature: None,
            })
            .await
            .unwrap()
            .result;
        assert!(
            response.is_error && response.content.contains("No sources registered"),
            "{}",
            response.content
        );
    }

    #[tokio::test]
    async fn codex_host_callbacks_read_edit_and_verify_the_selected_workspace() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().to_str().unwrap();
        let path = directory.path().join("sample.txt");
        std::fs::write(&path, "before\n").unwrap();

        let (fixture, _, _events) = session(6);
        let mut input = fixture.input;
        input.runtime_provider = "openai_codex".into();
        input.tools = crate::tools::default_tool_registry().with_workspace(Some(
            crate::workspace::Workspace::validate(&[root.to_string()]).unwrap(),
        ));
        let host = ExternalToolSession::new(input).unwrap();
        let definitions = host.definitions();
        for name in [
            "list_dir",
            "read_file",
            "edit_file",
            "run_shell",
            #[cfg(all(target_os = "windows", feature = "desktop-control"))]
            "computer_use",
        ] {
            assert!(definitions.iter().any(|tool| tool.name == name), "{name}");
        }
        let operations = [
            ("list_dir", serde_json::json!({"path":"."}), "sample.txt"),
            (
                "read_file",
                serde_json::json!({"path":"sample.txt"}),
                "before",
            ),
            (
                "edit_file",
                serde_json::json!({"path":"sample.txt","old_str":"before","new_str":"after"}),
                "",
            ),
            (
                "run_shell",
                serde_json::json!({"program":"pwd","cwd":root}),
                directory.path().file_name().unwrap().to_str().unwrap(),
            ),
        ];
        for (name, args, expected) in operations {
            let result = host
                .execute(ToolCallRequest {
                    id: format!("test-{name}"),
                    name: name.to_string(),
                    arguments: args.to_string(),
                    thought_signature: None,
                })
                .await
                .unwrap()
                .result;
            assert!(!result.is_error, "{name}: {}", result.content);
            assert!(
                result.content.contains(expected),
                "{name}: {}",
                result.content
            );
        }
        assert_eq!(std::fs::read_to_string(path).unwrap(), "after\n");
    }

    #[tokio::test]
    async fn opaque_action_recovery_survives_completion_and_unrelated_screenshots() {
        let (session, _, _rx) = session(3);
        let action = ToolCallRequest { id:"navigate".into(), name:"browser_session".into(),
            arguments:serde_json::json!({"action":"navigate","sessionId":"session","tabId":"tab","url":"https://example.test"}).to_string(), thought_signature:None };
        session.state.lock().await.action_reconciliation.observe_tool_results(&[action], &[tool_dispatch::ToolDispatchSummary {
            call_id:"navigate".into(), content:String::new(), is_error:true,
            artifacts:Some(serde_json::json!({"code":"browser_action_uncertain","sideEffect":"may_have_occurred"})),
        }]);
        let recovery = session
            .completion_recovery_error()
            .await
            .unwrap()
            .recovery_requirement()
            .unwrap();
        assert!(recovery.action_reconciliation);
        assert!(!recovery.has_bound_local_targets());
        assert!(matches!(
            session.completion_repair_status().await,
            Err(CoreError::RecoveryRequired {
                action_reconciliation: true,
                ..
            })
        ));
        assert!(matches!(
            session.persist_answer("Complete").await,
            Err(CoreError::RecoveryRequired {
                action_reconciliation: true,
                ..
            })
        ));
        session.state.lock().await.action_reconciliation.observe_tool_results(&[ToolCallRequest {
            id:"observe".into(), name:"browser_session".into(), arguments:r#"{"action":"observe","sessionId":"other","tabId":"other"}"#.into(), thought_signature:None,
        }], &[tool_dispatch::ToolDispatchSummary {
            call_id:"observe".into(), content:String::new(), is_error:false,
            artifacts:Some(serde_json::json!({"kind":"browserObservation","data":{"sessionId":"other","tabId":"other","observationId":"new","screenshotHash":"pixels"}})),
        }]);
        assert!(
            session
                .completion_recovery_error()
                .await
                .unwrap()
                .recovery_requirement()
                .unwrap()
                .action_reconciliation
        );
    }

    #[tokio::test]
    async fn native_worker_tools_keep_parent_ownership_and_child_transcript() {
        let (mut session, _, _rx) = session(3);
        session.input.tool_scope = Some(("parent-conversation".into(), Some("parent-turn".into())));
        let result = session
            .execute(call("parent-owned-effect", 1))
            .await
            .unwrap();
        assert_eq!(
            result.result.artifacts.as_ref().unwrap()["conversationId"],
            "parent-conversation"
        );
        assert_eq!(
            result.result.artifacts.as_ref().unwrap()["turnId"],
            "parent-turn"
        );
        let history = session
            .input
            .db
            .get_messages(&session.input.conversation_id)
            .unwrap();
        assert!(history.iter().any(|message| message.role == Role::Tool
            && message.tool_call_id.as_deref() == Some("parent-owned-effect")));
        assert!(history
            .iter()
            .all(|message| message.conversation_id == session.input.conversation_id));
    }

    fn uncertain_worker(session: &ExternalToolSession, name: &str) -> String {
        let worker = session
            .input
            .db
            .create_agent_subtask_run(
                session.parent_run_id.as_deref().unwrap(),
                name,
                name,
                None,
                None,
            )
            .unwrap();
        settle_uncertain_worker(&session.input.db, &worker.id);
        worker.id
    }

    fn settle_uncertain_worker(db: &Database, id: &str) {
        db.finish_agent_subtask_run(id, "failed", Some(&serde_json::json!({
            // Successful settlement can still contain a failed worker result.
            // This is the durable shape emitted by settle_subagent_artifact.
            "kind": "subagent_run",
            "run": {"isError": true, "status": "failed", "result": "Accepted partial work",
                "recoveryRequired": {"actionReconciliation": true, "message": "Hosted action outcome is uncertain"}}
        })), None).unwrap();
    }

    #[tokio::test]
    async fn external_delegated_recovery_resumes_inspection_without_fabricating_completion() {
        let (session, effects, _rx) = session(6);
        let worker = uncertain_worker(&session, "worker-1");
        assert!(matches!(
            session.execute(call("blocked", 1)).await,
            Err(CoreError::RecoveryRequired {
                action_reconciliation: true,
                ..
            })
        ));
        assert_eq!(effects.load(Ordering::SeqCst), 0);
        assert!(matches!(
            session.persist_answer("Unsafe completion").await,
            Err(CoreError::RecoveryRequired {
                action_reconciliation: true,
                ..
            })
        ));
        session
            .persist_intermediate("Retained progress")
            .await
            .unwrap();
        create_task_checkpoint_for_turn_with_state(
            &session.input.db,
            Some(&session.input.turn_id),
            "delegated action recovery",
            None,
        )
        .unwrap();
        let checkpoint = session
            .input
            .db
            .latest_task_resume_checkpoint(session.parent_run_id.as_deref().unwrap())
            .unwrap()
            .unwrap();
        assert_eq!(
            checkpoint.state["subtaskActionReconciliations"][&worker]["actionReconciliation"],
            true
        );
        assert!(session.checkpointed_subtask_recoveries.is_empty());
        let session = ExternalToolSession::new(session.input).unwrap();
        assert!(matches!(
            session.ensure_delegated_recovery_clear(),
            Err(CoreError::RecoveryRequired {
                action_reconciliation: true,
                ..
            })
        ));
        session
            .input
            .db
            .update_agent_task_run_progress(
                session.parent_run_id.as_deref().unwrap(),
                Some("paused"),
                Some("paused"),
                None,
                None,
                None,
                None,
            )
            .unwrap();
        let response = ConversationMessage {
            id: Uuid::new_v4().to_string(),
            conversation_id: session.input.conversation_id.clone(),
            role: Role::User,
            content: checkpoint.resume_prompt.clone(),
            tool_call_id: None,
            tool_calls: vec![],
            artifacts: None,
            token_count: 1,
            created_at: String::new(),
            sort_order: 0,
            thinking: None,
            image_attachments: None,
        };
        let launch = session
            .input
            .db
            .resume_agent_turn_from_checkpoint(
                &response,
                None,
                None,
                "external-delegated-resume",
                &checkpoint.id,
            )
            .unwrap();
        let mut input = session.input;
        input.user_prompt = checkpoint.resume_prompt;
        input.next_sort_order = launch.user_message_sort_order + 1;
        let resumed = ExternalToolSession::new(input).unwrap();
        assert!(resumed.checkpointed_subtask_recoveries.contains(&worker));
        assert!(resumed
            .state
            .lock()
            .await
            .action_reconciliation
            .blocks_interactive_input());
        resumed.execute(call("resumed", 1)).await.unwrap();
        assert!(matches!(
            resumed.persist_answer("Reconciled completion").await,
            Err(CoreError::RecoveryRequired {
                action_reconciliation: true,
                ..
            })
        ));
        resumed
            .persist_intermediate("Retained inspection; hosted action remains uncertain")
            .await
            .unwrap();
        assert_eq!(effects.load(Ordering::SeqCst), 1);
        uncertain_worker(&resumed, "worker-2");
        assert!(matches!(
            resumed.persist_answer("New uncertainty").await,
            Err(CoreError::RecoveryRequired {
                action_reconciliation: true,
                ..
            })
        ));
        assert!(resumed
            .input
            .db
            .agent_subtask_action_reconciliations(resumed.parent_run_id.as_deref().unwrap(),)
            .unwrap()
            .contains_key(&worker));
    }

    #[tokio::test]
    async fn external_delegated_recovery_during_approval_blocks_the_effect() {
        let (mut session, effects, _rx) = session(6);
        let worker = session
            .input
            .db
            .create_agent_subtask_run(
                session.parent_run_id.as_deref().unwrap(),
                "worker",
                "worker",
                None,
                None,
            )
            .unwrap();
        let db = session.input.db.clone();
        session.input.config.tool_approval_mode = crate::approval::ToolApprovalMode::Ask;
        session.input.approval = Arc::new(move |_| {
            settle_uncertain_worker(&db, &worker.id);
            Box::pin(async { crate::approval::ApprovalDecision::AllowOnce })
        });
        assert!(matches!(
            session.execute(call("approval-race", 1)).await,
            Err(CoreError::RecoveryRequired {
                action_reconciliation: true,
                ..
            })
        ));
        assert_eq!(effects.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn external_delegated_recovery_after_answer_wait_prevents_commit() {
        let (session, _, _rx) = session(6);
        let state = session.state.lock().await;
        let answer = session.persist_answer("Must not commit");
        tokio::pin!(answer);
        assert!(futures::poll!(&mut answer).is_pending());
        uncertain_worker(&session, "late-worker");
        drop(state);
        assert!(matches!(
            answer.await,
            Err(CoreError::RecoveryRequired {
                action_reconciliation: true,
                ..
            })
        ));
        assert!(!session
            .input
            .db
            .get_messages(&session.input.conversation_id)
            .unwrap()
            .iter()
            .any(|message| message.content == "Must not commit"));
    }

    #[tokio::test]
    async fn advisor_text_is_bound_to_the_current_turn_and_privacy_lease() {
        let (mut actor, _, _rx) = session(5);
        actor.input.user_prompt = "private document text".into();
        assert_eq!(
            actor.advisor_message_text().unwrap(),
            "Record the requested count"
        );
        let other = actor
            .input
            .db
            .create_conversation(&crate::conversation::CreateConversationInput {
                provider: "subscription".into(),
                model: "native".into(),
                system_prompt: None,
                collection_context: None,
                project_id: None,
                persona_id: None,
            })
            .unwrap();
        let original = std::mem::replace(&mut actor.input.conversation_id, other.id);
        assert!(actor.advisor_message_text().is_err());
        actor.input.conversation_id = original;
        let mut policy = actor.input.db.load_privacy_config().unwrap();
        policy.redact_patterns.push(crate::privacy::RedactRule {
            name: "private token".into(),
            pattern: "requested count".into(),
            replacement: "[PRIVATE]".into(),
        });
        actor.input.db.save_privacy_config(&policy).unwrap();
        assert!(matches!(
            actor.advisor_message_text(),
            Err(CoreError::Cancelled(_))
        ));
    }

    #[tokio::test]
    async fn privacy_revocation_invalidates_external_tool_receipts_before_replay() {
        let (session, effects, _events) = session(5);
        session.execute(call("cached-call", 1)).await.unwrap();
        assert_eq!(effects.load(Ordering::SeqCst), 1);
        let mut policy = session.input.db.load_privacy_config().unwrap();
        policy.redact_patterns.push(crate::privacy::RedactRule {
            name: "recorded source".into(),
            pattern: "effect recorded".into(),
            replacement: "[PRIVATE]".into(),
        });
        session.input.db.save_privacy_config(&policy).unwrap();
        assert!(matches!(
            session.execute(call("cached-call", 1)).await,
            Err(CoreError::Cancelled(_))
        ));
        assert_eq!(effects.load(Ordering::SeqCst), 1);
        for message in session
            .input
            .db
            .get_messages(&session.input.conversation_id)
            .unwrap()
        {
            assert!(!message.content.contains("effect recorded"));
        }
    }

    struct DesktopEvidenceFixture(bool);
    #[async_trait::async_trait]
    impl Tool for DesktopEvidenceFixture {
        fn name(&self) -> &str {
            if self.0 {
                "computer_control"
            } else {
                "computer_observe"
            }
        }
        fn description(&self) -> &str {
            "Host desktop receipt fixture"
        }
        fn parameters_schema(&self) -> serde_json::Value {
            let actions = if self.0 {
                &["invoke"][..]
            } else {
                &["capture_window", "capture_desktop"][..]
            };
            serde_json::json!({"type":"object","properties":{"action":{"type":"string","enum":actions},"window_id":{"type":"integer"},"observation_id":{"type":"string"}},"required":["action"],"additionalProperties":false})
        }
        fn requires_confirmation(&self, _: &serde_json::Value) -> bool {
            false
        }
        async fn execute(
            &self,
            context: ToolExecutionContext<'_>,
        ) -> Result<ToolResult, CoreError> {
            let args: serde_json::Value = serde_json::from_str(context.arguments)?;
            let window = args["window_id"].as_u64().ok_or_else(|| {
                CoreError::InvalidInput("This fixture expects a window-scoped call".into())
            })?;
            if self.0 {
                let mut result = crate::tools::structured_tool_error_result_with_side_effect(
                    context.call_id,
                    "computer_action_uncertain",
                    "Input delivered without a verified capture",
                    serde_json::json!({}),
                    false,
                    crate::tools::ToolSideEffect::MayHaveOccurred,
                    None,
                );
                let artifacts = result.artifacts.as_mut().unwrap();
                artifacts["windowId"] = serde_json::json!(window);
                artifacts["targetIdentity"] = serde_json::json!(format!("target-{window}"));
                Ok(result)
            } else {
                Ok(ToolResult::from_output(
                    context.call_id,
                    false,
                    crate::tools::ToolOutput {
                        llm_content: "Fresh target capture with scoped editor e7".into(),
                        display_content: "Fresh target capture".into(),
                        data: Some(
                            serde_json::json!({"windowId":window,"targetIdentity":format!("target-{window}"),"observationId":format!("after-{window}"),"screenshotHash":"host-capture"}),
                        ),
                        artifacts: Some(serde_json::json!({"kind":"computerObservation"})),
                        attachments: vec![ToolOutputAttachment {
                            name: "window.png".into(),
                            mime_type: "image/png".into(),
                            data: serde_json::json!({"base64":"aGVsbG8="}),
                        }],
                    },
                ))
            }
        }
    }

    fn desktop_call(id: &str, control: bool, window: u64) -> ToolCallRequest {
        ToolCallRequest { id: id.into(), name: if control {"computer_control"} else {"computer_observe"}.into(),
            arguments: serde_json::json!({"action":if control {"invoke"} else {"capture_window"},"window_id":window,"observation_id":format!("before-{window}")}).to_string(), thought_signature: None }
    }

    fn unified_window_call(id: &str, action: &str, window: u64) -> ToolCallRequest {
        ToolCallRequest {
            id: id.into(), name: "computer_use".into(),
            arguments: serde_json::json!({"action":action,"target":{"kind":"window","window_id":window},"observation_id":format!("before-{window}")}).to_string(),
            thought_signature: None,
        }
    }

    struct ProgressDesktopFixture;
    #[async_trait::async_trait]
    impl Tool for ProgressDesktopFixture {
        fn name(&self) -> &str {
            "computer_control"
        }
        fn description(&self) -> &str {
            "Native activity and heartbeat fixture"
        }
        fn parameters_schema(&self) -> serde_json::Value {
            DesktopEvidenceFixture(true).parameters_schema()
        }
        async fn execute(
            &self,
            context: ToolExecutionContext<'_>,
        ) -> Result<ToolResult, CoreError> {
            use crate::activity::{
                ActivityEventKind, ActivitySpec, ActivityState, ActivitySurface,
            };
            let runtime = context.activity_runtime.unwrap();
            let record = runtime.start(
                ActivitySpec::new(ActivitySurface::Desktop, "computer_control")
                    .with_conversation_id(context.conversation_id.unwrap())
                    .with_turn_id(context.turn_id.unwrap()),
            )?;
            runtime.append(
                &record.activity_id,
                ActivityEventKind::Progress,
                serde_json::json!({"phase":"moving"}),
            )?;
            tokio::time::sleep(Duration::from_secs(6)).await;
            runtime.transition(
                &record.activity_id,
                ActivityState::Completed,
                serde_json::json!({"phase":"completed"}),
            )?;
            DesktopEvidenceFixture(true).execute(context).await
        }
    }

    #[tokio::test(start_paused = true)]
    async fn unified_control_activity_and_heartbeat_keep_public_arguments_and_capabilities() {
        let (mut session, _, mut events) = session(2);
        session
            .input
            .tools
            .register(Box::new(ProgressDesktopFixture));
        let call = unified_window_call("progress", "invoke", 42);
        let expected = session.input.tools.build_invocation(
            &call.id,
            &call.name,
            serde_json::from_str(&call.arguments).unwrap(),
        );
        session.execute(call).await.unwrap();
        let mut activity = false;
        let mut heartbeat = false;
        while let Ok(event) = events.try_recv() {
            if let AgentEvent::ToolRunUpdated { run } = event {
                if run.tool_name != "computer_use" || run.status != ToolRunStatus::Running {
                    continue;
                }
                let Some(note) = run.progress_note.as_deref() else {
                    continue;
                };
                activity |= note.contains(" activity ");
                heartbeat |= note.starts_with("running computer_use");
                let args: serde_json::Value =
                    serde_json::from_str(run.arguments.as_deref().unwrap()).unwrap();
                assert_eq!(args["target"]["kind"], "window");
                assert_eq!(args["target"]["window_id"], 42);
                assert_eq!(run.owner, expected.owner);
                assert_eq!(run.capabilities, expected.capabilities);
                assert!(args.get("invalidShape").is_none());
            }
        }
        assert!(
            activity && heartbeat,
            "exercise both native activity and the five-second heartbeat"
        );
    }

    #[tokio::test]
    async fn unified_control_keeps_public_ledger_and_exact_recovery_targets() {
        let (mut session, _, mut events) = session(8);
        session
            .input
            .tools
            .register(Box::new(DesktopEvidenceFixture(true)));
        session
            .input
            .tools
            .register(Box::new(DesktopEvidenceFixture(false)));
        let control = unified_window_call("unified-control", "invoke", 42);
        assert!(session.execute(control).await.unwrap().result.is_error);
        assert!(
            session
                .execute(unified_window_call("blocked", "invoke", 43))
                .await
                .unwrap()
                .result
                .is_error
        );
        assert!(
            !session
                .execute(unified_window_call("wrong-window", "observe", 43))
                .await
                .unwrap()
                .result
                .is_error
        );
        assert!(matches!(session.persist_answer("Premature success").await,
            Err(CoreError::LocalVerificationRequired { targets, .. }) if targets[0].window_id == 42));
        let observed = unified_window_call("right-window", "observe", 42);
        let first = session.execute(observed.clone()).await.unwrap().result;
        assert!(!first.is_error);
        assert!(first.content.contains("scoped editor e7"));
        // Replay carries the receipt only; it cannot present old evidence as fresh.
        assert!(!session
            .execute(observed)
            .await
            .unwrap()
            .result
            .content
            .contains("scoped editor e7"));
        session
            .persist_answer("Exact target observed; requested work can continue.")
            .await
            .unwrap();
        let messages = session
            .input
            .db
            .get_messages(&session.input.conversation_id)
            .unwrap();
        assert!(messages
            .iter()
            .all(|message| !message.content.contains("scoped editor e7")));
        let calls = messages
            .iter()
            .flat_map(|message| &message.tool_calls)
            .collect::<Vec<_>>();
        assert_eq!(calls.len(), 4);
        assert!(calls.iter().all(|call| call.name == "computer_use"));
        let mut completed = 0;
        let mut captures = 0;
        while let Ok(event) = events.try_recv() {
            match event {
                AgentEvent::ToolRunCompleted { run } => {
                    assert_eq!(run.tool_name, "computer_use");
                    completed += 1;
                }
                AgentEvent::ToolRunUpdated { run }
                    if run.progress_note.as_deref()
                        == Some("Current-turn visual evidence captured") =>
                {
                    let args: serde_json::Value =
                        serde_json::from_str(run.arguments.as_deref().unwrap()).unwrap();
                    let original = unified_window_call(
                        &run.call_id,
                        "observe",
                        args["target"]["window_id"].as_u64().unwrap(),
                    );
                    let expected = session.input.tools.build_invocation(
                        &run.call_id,
                        "computer_use",
                        serde_json::from_str(&original.arguments).unwrap(),
                    );
                    assert_eq!(args["target"]["kind"], "window");
                    assert_eq!(args["action"], "observe");
                    assert_eq!(run.owner, expected.owner);
                    assert_eq!(run.capabilities, expected.capabilities);
                    captures += 1;
                }
                _ => {}
            }
        }
        assert_eq!(completed, 4);
        assert_eq!(captures, 2);
    }

    #[tokio::test]
    async fn unified_control_cannot_skip_native_observation_validation() {
        let (mut session, _, _events) = session(2);
        session.input.tools.register(Box::new(
            crate::tools::computer_use_tool::ComputerControlTool,
        ));
        let result = session
            .execute(unified_window_call(
                "missing-observation",
                "focus_window",
                42,
            ))
            .await
            .unwrap()
            .result;
        assert!(result.is_error);
        assert_eq!(
            result.artifacts.as_ref().unwrap()["code"],
            "computer_approval_target_stale"
        );
        assert_eq!(
            result.artifacts.as_ref().unwrap()["sideEffect"],
            "not_started"
        );
    }

    #[tokio::test]
    async fn fresh_external_desktop_control_persists_target_gate_before_accepting_an_answer() {
        let (mut session, _, _rx) = session(6);
        session
            .input
            .tools
            .register(Box::new(DesktopEvidenceFixture(true)));
        session
            .input
            .tools
            .register(Box::new(DesktopEvidenceFixture(false)));
        assert!(
            session
                .execute(desktop_call("control", true, 42))
                .await
                .unwrap()
                .result
                .is_error
        );
        assert!(matches!(
            session.persist_answer("Premature success").await,
            Err(CoreError::LocalVerificationRequired { targets, .. }) if targets.len() == 1 && targets[0].window_id == 42
        ));
        assert!(session
            .completion_repair_guidance()
            .await
            .unwrap()
            .contains("window_id values: 42"));
        let run = session
            .input
            .db
            .get_agent_task_run_by_turn(&session.input.turn_id)
            .unwrap()
            .unwrap();
        assert_eq!(
            run.plan.as_ref().unwrap()["workflowIr"]["checkpoint"]["desktopObservationTargets"][0]
                ["windowId"],
            42
        );
        session
            .execute(desktop_call("wrong-window", false, 43))
            .await
            .unwrap();
        assert!(session
            .persist_answer("Wrong-window success")
            .await
            .is_err());
        session
            .execute(desktop_call("right-window", false, 42))
            .await
            .unwrap();
        session.persist_answer("Verified target 42").await.unwrap();
        assert!(session.completion_repair_guidance().await.is_none());
        let history = session
            .input
            .db
            .get_messages(&session.input.conversation_id)
            .unwrap();
        assert!(!history
            .iter()
            .any(|message| message.content == "Premature success"
                || message.content == "Wrong-window success"));
    }

    #[tokio::test]
    async fn a_worker_without_observation_tools_returns_an_immediate_verification_handoff() {
        let (mut session, _, _rx) = session(6);
        session
            .input
            .tools
            .register(Box::new(DesktopEvidenceFixture(true)));
        session
            .execute(desktop_call("control", true, 42))
            .await
            .unwrap();
        let error = session.completion_repair_status().await.unwrap_err();
        let receipt = error.recovery_requirement().unwrap();
        assert!(receipt.has_bound_desktop_targets());
        assert!(receipt
            .message
            .contains("does not include computer_observe"));
        assert_eq!(receipt.desktop_observation_targets[0].window_id, 42);
        assert_eq!(
            session.state.lock().await.rounds,
            1,
            "impossible verification must not spend repair turns"
        );
    }

    #[tokio::test]
    async fn scoped_code_worker_does_not_require_unavailable_desktop_verification() {
        let (session, _, _rx) = session(64);
        let mut input = session.input;
        input.config.request_kind = AgentRequestKind::SubagentWorker;
        let task = "Open Calculator";
        assert!(
            route_user_turn(task, "", false)
                .requirements
                .interaction
                .requires_desktop_observation(),
            "fixture must reproduce the original wording-triggered gate"
        );
        input.config.delegated_task = Some(task.into());
        let worker = ExternalToolSession::new(input).unwrap();
        assert!(
            worker.completion_repair_status().await.unwrap().is_none(),
            "task wording must not give a code worker an impossible desktop gate"
        );
        worker
            .persist_answer("Implementation complete; parent must verify the native window.")
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn external_checkpoint_continuation_restores_and_discharges_the_original_target() {
        let (mut session, _, _rx) = session(6);
        session
            .input
            .tools
            .register(Box::new(DesktopEvidenceFixture(true)));
        session
            .input
            .tools
            .register(Box::new(DesktopEvidenceFixture(false)));
        session
            .execute(desktop_call("before-pause", true, 42))
            .await
            .unwrap();
        let run = session
            .input
            .db
            .get_agent_task_run_by_turn(&session.input.turn_id)
            .unwrap()
            .unwrap();
        let checkpoint = session
            .input
            .db
            .create_task_resume_checkpoint(&run.id, "user_pause")
            .unwrap();
        session
            .input
            .db
            .update_agent_task_run_progress(
                &run.id,
                Some("paused"),
                Some("paused"),
                None,
                None,
                None,
                None,
            )
            .unwrap();
        let response = ConversationMessage {
            id: Uuid::new_v4().to_string(),
            conversation_id: run.conversation_id.clone(),
            role: Role::User,
            content: checkpoint.resume_prompt.clone(),
            tool_call_id: None,
            tool_calls: vec![],
            artifacts: None,
            token_count: 0,
            created_at: String::new(),
            sort_order: 0,
            thinking: None,
            image_attachments: None,
        };
        let launch = session
            .input
            .db
            .resume_agent_turn_from_checkpoint(
                &response,
                None,
                None,
                "external-resume",
                &checkpoint.id,
            )
            .unwrap();
        let mut input = session.input;
        let original_objective = input.user_prompt.clone();
        input.user_prompt = checkpoint.resume_prompt;
        input.next_sort_order = launch.user_message_sort_order + 1;
        let resumed = ExternalToolSession::new(input).unwrap();
        assert_eq!(
            resumed.state.lock().await.plan.objective,
            original_objective
        );
        assert!(resumed
            .persist_answer("Skipped resumed evidence")
            .await
            .is_err());
        resumed
            .execute(desktop_call("resumed-wrong", false, 43))
            .await
            .unwrap();
        assert!(resumed
            .persist_answer("Skipped original target")
            .await
            .is_err());
        resumed
            .execute(desktop_call("resumed-right", false, 42))
            .await
            .unwrap();
        resumed
            .persist_answer("Resumed target verified")
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn callback_delivers_and_caches_guard_advice_without_persisting_controller_text() {
        let (session, count, _rx) = session(3);
        session.execute(call("first", 1)).await.unwrap();
        session.execute(call("second", 1)).await.unwrap();
        let result = session.execute(call("third", 1)).await.unwrap();
        assert!(result.result.is_error);
        assert!(result
            .result
            .content
            .contains("Do not retry the same calls"));
        let replay = session.execute(call("third", 1)).await.unwrap();
        assert_eq!(replay.result.content, result.result.content);
        assert_eq!(count.load(Ordering::SeqCst), 2);
        assert!(
            !session
                .execute(call("changed-strategy", 2))
                .await
                .unwrap()
                .result
                .is_error
        );
        assert_eq!(count.load(Ordering::SeqCst), 3);
        let messages = session
            .input
            .db
            .get_messages(&session.input.conversation_id)
            .unwrap();
        assert!(!messages
            .iter()
            .any(|message| message.content.contains("## Loop Guard")));
    }

    #[tokio::test]
    async fn dispatch_does_not_rebuild_schemas_for_each_scheduling_consumer() {
        let (mut session, count, _rx) = session(4);
        let schemas = Arc::new(AtomicUsize::new(0));
        let mut tools = ToolRegistry::new();
        tools.register(Box::new(CountTool(count.clone(), schemas.clone())));
        session.input.tools = tools;
        let result = session
            .execute(call("schema-preparation", 1))
            .await
            .unwrap();
        assert!(!result.result.is_error);
        assert_eq!(count.load(Ordering::SeqCst), 1);
        let constructed = schemas.load(Ordering::SeqCst);
        eprintln!("tool_dispatch_schema_constructions={constructed}");
        // One provider surface, one shared scheduling preparation, one final
        // execution validation. Successful output needs no error schema.
        assert_eq!(constructed, 3);
    }

    #[tokio::test]
    async fn external_split_output_readback_and_cached_replay_keep_one_result_identity() {
        struct SplitOutput(Arc<AtomicUsize>);
        #[async_trait::async_trait]
        impl Tool for SplitOutput {
            fn name(&self) -> &str {
                "split_output"
            }
            fn description(&self) -> &str {
                "Read long model evidence"
            }
            fn parameters_schema(&self) -> serde_json::Value {
                serde_json::json!({"type":"object","properties":{},"additionalProperties":false})
            }
            async fn execute(
                &self,
                context: ToolExecutionContext<'_>,
            ) -> Result<ToolResult, CoreError> {
                self.0.fetch_add(1, Ordering::SeqCst);
                Ok(ToolResult::from_output(
                    context.call_id,
                    false,
                    crate::tools::ToolOutput {
                        llm_content: format!(
                            "{}EXTERNAL_MIDDLE{}",
                            "证据🙂".repeat(5000),
                            "后续🙂".repeat(5000)
                        ),
                        display_content: "Short display summary".into(),
                        data: None,
                        artifacts: None,
                        attachments: Vec::new(),
                    },
                ))
            }
        }
        let (mut session, _, _rx) = session(5);
        let executions = Arc::new(AtomicUsize::new(0));
        session
            .input
            .tools
            .register(Box::new(SplitOutput(executions.clone())));
        session.input.tools.register(Box::new(
            crate::tools::context_history_tool::ContextHistoryTool::default(),
        ));
        let original = ToolCallRequest {
            id: "split-call".into(),
            name: "split_output".into(),
            arguments: "{}".into(),
            thought_signature: None,
        };
        let first = session.execute(original.clone()).await.unwrap().result;
        let replay = session.execute(original).await.unwrap().result;
        assert_eq!(first.content, replay.content);
        assert_eq!(executions.load(Ordering::SeqCst), 1);
        assert!(first.content.starts_with("Short display summary"));
        let hint = first
            .content
            .split("Full persisted text is available through context_history with ")
            .nth(1)
            .unwrap();
        let mut args: serde_json::Value =
            serde_json::from_str(hint.split(". Follow nextOffset").next().unwrap()).unwrap();
        args["offset"] = serde_json::json!(14_000);
        args["max_chars"] = serde_json::json!(2000);
        let read = session
            .execute(ToolCallRequest {
                id: "read-page".into(),
                name: "context_history".into(),
                arguments: args.to_string(),
                thought_signature: None,
            })
            .await
            .unwrap()
            .result;
        assert!(!read.is_error, "{}", read.content);
        let page: serde_json::Value =
            serde_json::from_str(read.content.split_once('\n').unwrap().1).unwrap();
        assert_eq!(page["resultId"], args["result_id"]);
        assert!(page["text"].as_str().unwrap().contains("EXTERNAL_MIDDLE"));
        assert_eq!(executions.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn duplicate_call_id_executes_once_and_changed_reuse_fails() {
        let (session, count, _rx) = session(4);
        assert!(
            !session
                .execute(call("one", 1))
                .await
                .unwrap()
                .result
                .is_error
        );
        assert!(
            !session
                .execute(call("one", 1))
                .await
                .unwrap()
                .result
                .is_error
        );
        assert!(session.execute(call("one", 2)).await.is_err());
        assert_eq!(count.load(Ordering::SeqCst), 1);
        let history = session
            .input
            .db
            .get_messages(&session.input.conversation_id)
            .unwrap();
        assert_eq!(
            history
                .iter()
                .filter(|message| message.tool_call_id.as_deref() == Some("one"))
                .count(),
            1
        );
    }
    #[tokio::test]
    async fn automatic_tool_budget_continues_past_256_effects_and_preserves_idempotency() {
        let (session, count, mut rx) = session(u32::MAX);
        let drain = tokio::spawn(async move { while rx.recv().await.is_some() {} });
        for index in 0..300 {
            let result = session
                .execute(call(&format!("effect-{index}"), index))
                .await
                .unwrap();
            assert!(!result.result.is_error, "{}", result.result.content);
        }
        session.execute(call("effect-299", 299)).await.unwrap();
        assert_eq!(count.load(Ordering::SeqCst), 300);
        drop(session);
        drain.await.unwrap();
    }

    #[tokio::test]
    async fn cancellation_and_budget_stop_before_another_effect() {
        let (session, count, _rx) = session(1);
        session.execute(call("one", 1)).await.unwrap();
        assert!(
            !session.tool_budget_rejected().await,
            "using the final allowed call is not itself incomplete"
        );
        let rejected = session.execute(call("two", 2)).await.unwrap().result;
        assert!(session.tool_budget_rejected().await);
        assert!(rejected.is_error);
        assert!(rejected.content.contains("budget"));
        assert!(rejected.content.contains("native"));
        assert!(rejected.content.contains("fixture_subscription"));
        assert!(rejected.content.contains("1/1"));
        assert!(rejected.content.contains("unfinished"));
        let replay = session.execute(call("two", 2)).await.unwrap().result;
        assert_eq!(replay.content, rejected.content);
        // An upstream-owned loop must still be able to hand off partial work
        // after Nexa refuses a new effect at its explicit budget boundary.
        session
            .persist_answer("Recorded one effect; the second is unfinished.")
            .await
            .unwrap();
        session.input.cancellation.cancel();
        assert!(matches!(
            session.execute(call("three", 3)).await,
            Err(CoreError::Cancelled(_))
        ));
        assert_eq!(count.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn changing_call_ids_cannot_loop_past_an_exhausted_tool_budget() {
        let (session, count, mut rx) = session(1);
        let drain = tokio::spawn(async move { while rx.recv().await.is_some() {} });
        session.execute(call("accepted", 1)).await.unwrap();
        for index in 0..4 {
            let rejected = session
                .execute(call(&format!("rejected-{index}"), 100 + index))
                .await
                .unwrap();
            assert!(rejected.result.is_error);
            assert!(rejected.result.content.contains("budget"));
        }
        // A different signature is not progress: the existing consecutive-error
        // guard still stops an upstream loop that ignores the handoff guidance.
        let stopped = session
            .execute(call("rejected-final", 999))
            .await
            .unwrap_err();
        assert!(stopped.to_string().contains("consecutive tool errors"));
        assert_eq!(count.load(Ordering::SeqCst), 1);
        assert!(session.tool_budget_rejected().await);
        drop(session);
        drain.await.unwrap();
    }

    #[tokio::test]
    async fn malformed_callback_is_returned_to_the_runtime_for_repair_without_an_effect() {
        let (session, count, _rx) = session(4);
        let mut malformed = call("incomplete", 1);
        malformed.arguments = "{\"value\":".into();
        let rejected = session
            .execute(malformed)
            .await
            .expect("a malformed model call must not terminate its upstream loop");
        assert!(rejected.result.is_error);
        assert!(rejected.result.content.contains("JSON object"));
        assert_eq!(count.load(Ordering::SeqCst), 0);
        assert!(
            !session
                .execute(call("repaired", 1))
                .await
                .unwrap()
                .result
                .is_error
        );
        assert_eq!(count.load(Ordering::SeqCst), 1);
        let history = session
            .input
            .db
            .get_messages(&session.input.conversation_id)
            .unwrap();
        assert!(!history.iter().any(|message| message
            .tool_calls
            .iter()
            .any(|call| call.id == "incomplete")));
    }

    #[tokio::test]
    async fn wrapped_callback_arguments_are_normalized_before_persistence_and_replay() {
        let (session, count, _rx) = session(4);
        let mut wrapped = call("encoded", 1);
        wrapped.arguments = serde_json::to_string(&wrapped.arguments).unwrap();
        assert!(!session.execute(wrapped).await.unwrap().result.is_error);
        assert!(
            !session
                .execute(call("encoded", 1))
                .await
                .unwrap()
                .result
                .is_error
        );
        assert_eq!(count.load(Ordering::SeqCst), 1);
        let history = session
            .input
            .db
            .get_messages(&session.input.conversation_id)
            .unwrap();
        assert!(history
            .iter()
            .flat_map(|message| &message.tool_calls)
            .all(crate::llm::message_validation::is_complete_tool_call));
    }

    #[tokio::test]
    async fn invalid_schema_is_visible_but_does_not_execute() {
        let (session, count, _rx) = session(4);
        let mut invalid = call("one", 1);
        invalid.arguments = r#"{"value":"bad"}"#.into();
        let result = session.execute(invalid).await.unwrap().result;
        assert!(result.is_error);
        assert!(result.content.contains("value"));
        assert_eq!(count.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn steering_is_durable_between_tool_results_and_the_next_answer() {
        let (session, _, _rx) = session(4);
        let session = Arc::new(session);
        let inbox = crate::runtime::SteeringReadiness::starting();
        inbox.bind_external_tools(&session);
        inbox.mark_ready();
        let mut first = AgentSteeringMessage::text("Use the corrected scope");
        let mut repeated = AgentSteeringMessage::text(&first.content);
        inbox.track(&mut first);
        inbox.track(&mut repeated);
        session.execute(call("first", 1)).await.unwrap();
        session.persist_steering(&first).await.unwrap();
        session
            .persist_answer("Applied the corrected scope")
            .await
            .unwrap();
        // A hard stop sees only the second input, even when the text is
        // identical to an already persisted correction.
        let handle = crate::runtime::AgentTurnHandle::running(
            &session.input.conversation_id,
            session.parent_run_id.as_deref().unwrap(),
            &session.input.turn_id,
        );
        inbox
            .persist_after_stop(&session.input.db, &handle)
            .await
            .unwrap();
        inbox
            .persist_after_stop(&session.input.db, &handle)
            .await
            .unwrap();
        let history = session
            .input
            .db
            .get_messages(&session.input.conversation_id)
            .unwrap();
        let result = history
            .iter()
            .position(|message| message.tool_call_id.as_deref() == Some("first"))
            .unwrap();
        let steering = history
            .iter()
            .position(|message| message.content == "Use the corrected scope")
            .unwrap();
        assert!(result < steering);
        assert_eq!(history.len(), steering + 3);
        assert_eq!(history[steering].id, first.receipt.unwrap().id.to_string());
        assert_eq!(history[steering + 1].content, "Applied the corrected scope");
        assert_eq!(
            history[steering + 2].id,
            repeated.receipt.unwrap().id.to_string()
        );
        assert_eq!(history[steering + 2].content, history[steering].content);
        assert_eq!(
            history[steering].artifacts.as_ref().unwrap()["kind"],
            "steering"
        );
        assert!(history
            .windows(2)
            .all(|pair| pair[0].sort_order < pair[1].sort_order));
    }

    #[tokio::test]
    async fn steering_interrupts_pending_approval_and_keeps_subscription_tools_open() {
        let (mut session, count, mut rx) = session(4);
        session.input.config.tool_approval_mode = crate::approval::ToolApprovalMode::Ask;
        session.input.approval = Arc::new(|_| Box::pin(std::future::pending()));
        let (_, output) = tokio::time::timeout(Duration::from_secs(3), async {
            tokio::join!(
                async {
                    while let Some(event) = rx.recv().await {
                        if matches!(event, AgentEvent::ApprovalRequested { .. }) {
                            session.interrupt_tools_for_steering();
                            break;
                        }
                    }
                },
                session.execute(call("obsolete", 1))
            )
        })
        .await
        .unwrap();
        let result = output.unwrap().result;
        assert!(result.is_error);
        let artifacts = result.artifacts.unwrap();
        assert_eq!(artifacts["code"], "tool_steered");
        assert_eq!(artifacts["sideEffect"], "not_started");
        assert_eq!(count.load(Ordering::SeqCst), 0);
        session
            .persist_steering(&AgentSteeringMessage::text("new scope"))
            .await
            .unwrap();
        session.input.config.tool_approval_mode = crate::approval::ToolApprovalMode::AllowAll;
        let late = session.execute(call("late", 3)).await.unwrap().result;
        assert!(late.is_error);
        assert_eq!(late.artifacts.unwrap()["sideEffect"], "not_started");
        assert_eq!(count.load(Ordering::SeqCst), 0);
        let session = Arc::new(session);
        let inbox = crate::runtime::SteeringReadiness::starting();
        inbox.bind_external_tools(&session);
        let (tx, mut incoming) = tokio::sync::mpsc::unbounded_channel();
        inbox
            .enqueue(&tx, AgentSteeringMessage::text("second correction"))
            .unwrap();
        assert!(inbox
            .resume_external_tools(&session, &incoming)
            .is_cancelled());
        assert!(incoming.try_recv().is_ok());
        let scope = inbox.resume_external_tools(&session, &incoming);
        assert!(!scope.is_cancelled());
        assert!(
            session
                .execute(call("late", 3))
                .await
                .unwrap()
                .result
                .is_error
        );
        assert!(
            session
                .execute(call("obsolete", 1))
                .await
                .unwrap()
                .result
                .is_error
        );
        assert!(
            !session
                .execute(call("corrected", 2))
                .await
                .unwrap()
                .result
                .is_error
        );
        assert_eq!(count.load(Ordering::SeqCst), 1);
        let history = session
            .input
            .db
            .get_messages(&session.input.conversation_id)
            .unwrap();
        assert_eq!(history[2].tool_call_id.as_deref(), Some("obsolete"));
        assert_eq!(history[3].content, "new scope");
        inbox
            .enqueue(&tx, AgentSteeringMessage::text("stop the old scope"))
            .unwrap();
        assert!(scope.is_cancelled());
    }

    #[tokio::test]
    async fn denial_and_cancellation_while_awaiting_approval_have_no_effect() {
        let (mut session, count, _rx) = session(4);
        session.input.config.tool_approval_mode = crate::approval::ToolApprovalMode::Ask;
        session.input.approval =
            Arc::new(|_| Box::pin(async { crate::approval::ApprovalDecision::Deny }));
        assert!(
            session
                .execute(call("deny", 1))
                .await
                .unwrap()
                .result
                .is_error
        );
        assert_eq!(count.load(Ordering::SeqCst), 0);
        let cancel = session.input.cancellation.clone();
        session.input.approval = Arc::new(move |_| {
            cancel.cancel();
            Box::pin(std::future::pending())
        });
        let result = tokio::time::timeout(
            std::time::Duration::from_secs(2),
            session.execute(call("cancel", 2)),
        )
        .await
        .unwrap();
        assert!(
            matches!(result, Err(CoreError::Cancelled(_)))
                || result.is_ok_and(|output| output.result.is_error)
        );
        assert_eq!(count.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn structured_question_suspends_the_official_loop_and_preserves_resume_state() {
        let (mut session, effects, _rx) = session(4);
        session.input.tools.register(Box::new(
            crate::tools::request_user_input_tool::RequestUserInputTool,
        ));
        let question = ToolCallRequest {id:"question".into(),name:"request_user_input".into(),arguments:r#"{"questions":[{"id":"scope","header":"Scope","question":"Which scope?","type":"single_choice","options":[{"label":"App","description":"Only this app"},{"label":"Repo","description":"Entire repository"}]}]}"#.into(),thought_signature:None};
        assert!(matches!(
            session.execute(question).await,
            Err(CoreError::AwaitingUserInput { .. })
        ));
        assert_eq!(
            session
                .input
                .db
                .get_agent_task_run_by_turn(&session.input.turn_id)
                .unwrap()
                .unwrap()
                .status,
            "awaiting_user_input"
        );
        assert_eq!(
            session
                .input
                .db
                .list_interaction_requests(Some(&session.input.conversation_id), false)
                .unwrap()
                .len(),
            1
        );
        assert!(matches!(
            session.execute(call("after-question", 3)).await,
            Err(CoreError::AwaitingUserInput { .. })
        ));
        assert_eq!(effects.load(Ordering::SeqCst), 0);
        assert!(matches!(
            session.persist_answer("Premature answer").await,
            Err(CoreError::AwaitingUserInput { .. })
        ));
    }
}

/// Complete tool result plus current-call-only visual evidence. Pixels never
/// enter the durable conversation or the idempotency cache.
#[derive(Debug)]
pub struct ExternalToolOutput {
    pub result: ToolResult,
    pub visual_parts: Vec<ContentPart>,
}

// Only a main subscription driver with a verification callback may own
// the goal. A live session or a worker sharing tool scope cannot claim it.
fn subscription_goal(
    provider: &str,
    scoped: bool,
    tools: &ToolRegistry,
    config: &AgentConfig,
    db: &Database,
    conversation: &str,
) -> Result<Option<GoalRun>, CoreError> {
    if scoped
        || !matches!(provider, "github_copilot" | "openai_codex")
        || !tools.contains("update_goal")
    {
        return Ok(None);
    }
    GoalRun::load(config, db, Some(conversation))
}

/// Bind before connection setup. A driver can fail before preparing tools
/// or be dropped while waiting for a provider. Neither path necessarily
/// reaches the final answer hook. The database checks ID and generation.
#[must_use]
pub struct SubscriptionGoalGuard {
    db: Arc<Database>,
    run: Option<GoalRun>,
}

impl SubscriptionGoalGuard {
    pub fn begin(
        provider: &str,
        scoped: bool,
        tools: &ToolRegistry,
        config: &AgentConfig,
        db: Arc<Database>,
        conversation: &str,
    ) -> Result<Self, CoreError> {
        let run = subscription_goal(provider, scoped, tools, config, &db, conversation)?;
        Ok(Self { db, run })
    }

    pub fn finish(mut self, cancelled: bool, error: Option<&CoreError>) {
        if !GoalRun::should_pause(cancelled, error) {
            self.run = None;
        }
    }
}

impl Drop for SubscriptionGoalGuard {
    fn drop(&mut self) {
        if let Some(run) = self.run.take() {
            if let Err(error) = run.pause(&self.db) {
                tracing::warn!("Could not pause interrupted subscription goal: {error}");
            }
        }
    }
}

pub struct ExternalToolSession {
    pending_interaction: tokio::sync::watch::Sender<Option<String>>,
    tool_cancellation: CancellationToken,
    dispatch_cancellation: std::sync::Mutex<CancellationToken>,
    input: ExternalToolSessionInput,
    source_scope: Vec<String>,
    privacy: privacy::PrivacyConfig,
    privacy_lease: privacy::PrivacyLease,
    activity: crate::activity::ActivityRuntime,
    state: TokioMutex<ExternalToolState>,
    routing_prompt: String,
    parent_run_id: Option<String>,
    checkpointed_subtask_recoveries: HashSet<String>,
}

struct ExternalToolState {
    initial_delegation: bool,
    goal: Option<GoalRun>,
    needs_screen_pixels: bool,
    plan: AgentTaskPlan,
    recorder: TurnLoopRecorder,
    guard: AgentLoopGuard,
    trace_items: Vec<PersistedTraceItem>,
    next_sort_order: i64,
    rounds: u32,
    tool_budget_rejected: bool,
    completed: RuntimeReceipts,
    action_reconciliation: super::turn_loop::ActionReconciliationFence,
    desktop_progress: Option<super::turn_loop::desktop_progress::DesktopProgress>,
    desktop_resume_workflow: Option<crate::workflow_ir::WorkflowIr>,
    desktop_profile: crate::quality_profile::ResolvedOrchestrationProfile,
}

impl ExternalToolState {
    fn unbound_recovery_error(&self) -> Option<CoreError> {
        let (desktop, browser) = self
            .desktop_resume_workflow
            .as_ref()
            .map(|workflow| {
                (
                    !workflow.checkpoint.desktop_observation_targets.is_empty(),
                    !workflow.checkpoint.browser_observation_targets.is_empty(),
                )
            })
            .unwrap_or_default();
        self.action_reconciliation.has_unbound_actions(desktop, browser).then(|| CoreError::RecoveryRequired {
            message: "A previous action has no complete target-bound reconciliation receipt. Preserve its partial results and inspect the original host/provider action record before continuing; another tab or window screenshot cannot clear this uncertainty.".into(),
            action_reconciliation: true,
        })
    }
}

impl ExternalToolSession {
    pub fn new(mut input: ExternalToolSessionInput) -> Result<Self, CoreError> {
        input.config.apply_control_budget();
        if cfg!(all(windows, feature = "desktop-control")) {
            input.tools = input.tools.for_fast_computer_use(&input.config);
        }
        let privacy_lease = input.db.privacy_lease(&input.cancellation)?;
        let parent_run_id = input
            .db
            .get_agent_task_run_by_turn(&input.turn_id)?
            .map(|run| run.id);
        let resumed_execution = super::desktop_resume::load_execution_resume_state(
            &input.db,
            Some(&input.conversation_id),
            Some(&input.turn_id),
        )?;
        let checkpointed_subtask_recoveries = resumed_execution
            .as_ref()
            .map(|state| state.checkpointed_subtask_recoveries.clone())
            .unwrap_or_default();
        let source_scope = input
            .db
            .get_effective_conversation_source_scope(&input.conversation_id)?;
        let saved_plan = resumed_execution
            .as_ref()
            .and_then(|saved| saved.plan.as_ref());
        let goal = subscription_goal(
            &input.runtime_provider,
            input.tool_scope.is_some(),
            &input.tools,
            &input.config,
            &input.db,
            &input.conversation_id,
        )?;
        if goal.is_none() && input.tools.contains("update_goal") {
            input.tools = input.tools.without_names(&["update_goal"]);
        }
        let goal_objective = goal.as_ref().map(|run| {
            let text = run.routing_objective(&input.user_prompt);
            privacy_lease.policy.project_text(&text).into_owned()
        });
        let routing_objective = goal_objective
            .as_deref()
            .or_else(|| saved_plan.map(|plan| plan.objective.as_str()))
            .or_else(|| {
                (input.config.request_kind == AgentRequestKind::SubagentWorker)
                    .then_some(input.config.delegated_task.as_deref())
                    .flatten()
            })
            .unwrap_or(&input.user_prompt);
        let route = route_user_turn(
            routing_objective,
            &input.config.system_prompt,
            !source_scope.is_empty(),
        );
        let build_plan = || {
            build_task_plan(TaskPlanningInput::for_requirements(
                routing_objective,
                &route.requirements,
                !source_scope.is_empty(),
                source_scope.len(),
            ))
        };
        let plan = match saved_plan.cloned() {
            Some(mut saved) => {
                if goal.is_some() {
                    super::turn_loop::goal::refresh_plan(&mut saved, build_plan());
                }
                saved
            }
            None => build_plan(),
        };
        let privacy = privacy_lease.policy.config().clone();
        let activity = crate::activity::ActivityRuntime::with_database((*input.db).clone())?;
        let desktop_profile = resolve_orchestration_profile(OrchestrationProfileInput {
            profile: input.config.orchestration_profile,
            custom: input.config.custom_orchestration.clone(),
            max_iterations: input.config.max_iterations,
            max_parallel: input.config.subagent_max_parallel,
            max_calls_per_turn: input.config.subagent_max_calls_per_turn,
            delegated_token_budget: input.config.subagent_token_budget,
            verification_reserve_percent: input.config.subagent_verification_reserve_percent,
        });
        let mut desktop_resume_workflow =
            if plan.interaction_requirements.requires_desktop_observation() {
                Some(
                    crate::workflow_ir::compile_workflow_ir(&plan, &desktop_profile, false)
                        .map_err(CoreError::InvalidInput)?,
                )
            } else {
                None
            };
        super::desktop_resume::restore_pending_desktop_evidence(
            &input.db,
            Some(&input.conversation_id),
            Some(&input.turn_id),
            &mut desktop_resume_workflow,
            &plan,
            &desktop_profile,
            false,
        )?;
        if let Some(workflow) = desktop_resume_workflow.as_mut() {
            workflow.configure_desktop_overview_availability(&input.tools);
            if input.config.request_kind == AgentRequestKind::SubagentWorker {
                workflow.defer_unavailable_worker_interactions(&input.tools);
            }
        }
        let mut action_reconciliation =
            super::turn_loop::ActionReconciliationFence::from_resume_prompt(&input.user_prompt);
        if resumed_execution
            .as_ref()
            .is_some_and(|saved| saved.reconciled_legacy_host_scope)
        {
            action_reconciliation.reconcile_complete_host_callback_scope();
        }
        if resumed_execution
            .as_ref()
            .is_some_and(|saved| saved.has_opaque_subtask_recoveries)
        {
            action_reconciliation.retain_unknown_action();
        }
        let state = ExternalToolState {
            initial_delegation: resumed_execution.is_none()
                && input.runtime_provider != "live"
                && input.tool_scope.is_none()
                && input.config.request_kind == AgentRequestKind::MainAgentStep
                && !input.config.execution_mode.is_plan()
                && input.config.max_iterations > 0
                && input.config.tool_approval_mode != ToolApprovalMode::DenyAll
                && !input.tools.is_worker_workspace()
                && !input.tools.is_read_only_worker()
                && input
                    .tools
                    .get("spawn_subagent")
                    .is_some_and(|tool| tool.delegation_completion().is_some())
                && !action_reconciliation.blocks_interactive_input(),
            // Live sockets reserve in Floor. Upstream-owned Agent loops
            // must take the same reservation as the built-in actor.
            desktop_progress: (input.config.request_kind.is_fast_computer_use()
                && input.runtime_provider != "live"
                && input.tools.contains("nexa_desktop"))
            .then(|| {
                super::turn_loop::desktop_progress::DesktopProgress::for_request(
                    true,
                    &input.user_prompt,
                )
            }),
            goal,
            needs_screen_pixels: crate::vision_router::NativeImagePolicy::needs_screen_pixels(
                &input.user_prompt,
            ),
            plan,
            recorder: TurnLoopRecorder::new(route.kind, input.config.max_iterations),
            guard: AgentLoopGuard::new(),
            trace_items: Vec::new(),
            next_sort_order: input.next_sort_order,
            rounds: 0,
            tool_budget_rejected: false,
            completed: RuntimeReceipts::new()?,
            action_reconciliation,
            desktop_resume_workflow,
            desktop_profile,
        };
        let tool_cancellation = input.cancellation.child_token();
        Ok(Self {
            pending_interaction: tokio::sync::watch::channel(None).0,
            dispatch_cancellation: std::sync::Mutex::new(tool_cancellation.child_token()),
            tool_cancellation,
            input,
            source_scope,
            privacy,
            privacy_lease,
            activity,
            state: TokioMutex::new(state),
            routing_prompt: route.prompt_section,
            parent_run_id,
            checkpointed_subtask_recoveries,
        })
    }

    fn delegated_recovery(&self) -> Option<super::model_recovery::DelegatedRecoveryGuard<'_>> {
        self.parent_run_id
            .as_deref()
            .map(|run_id| super::model_recovery::DelegatedRecoveryGuard {
                db: &self.input.db,
                run_id,
                checkpointed: &self.checkpointed_subtask_recoveries,
            })
    }

    /// Recheck durable worker receipts at external-runtime action and answer boundaries.
    pub fn ensure_delegated_recovery_clear(&self) -> Result<(), CoreError> {
        if let Some(guard) = self.delegated_recovery() {
            guard.check()?;
        }
        Ok(())
    }

    pub fn routing_prompt(&self) -> &str {
        &self.routing_prompt
    }

    /// Native actors cannot enter the built-in turn loop. Prepare the same
    /// read-only assignments once, after negotiation, for ordinary execution
    /// through this session's approval, budget and receipt path.
    pub async fn take_initial_worker_calls(&self) -> Result<Vec<ToolCallRequest>, CoreError> {
        let mut state = self.state.lock().await;
        let workers = self.input.config.assigned_workers;
        if !std::mem::take(&mut state.initial_delegation)
            || state.rounds != 0
            || self.has_delegated_workers()
            || (!workers.any()
                && state.plan.delegation.mode != crate::intelligence::DelegationMode::Recommended)
        {
            return Ok(Vec::new());
        }
        // The prepared prompt may contain OCR, document extracts or host
        // instructions. Only the displayed user request can initiate or
        // scope a worker on another connection.
        let text = self.advisor_message_text()?;
        if text.trim().is_empty() || text.trim_start().starts_with('/') {
            return Ok(Vec::new());
        }
        let Some(spawn) = self.input.tools.definition("spawn_subagent") else {
            return Ok(Vec::new());
        };
        let user_plan;
        let plan = if text == self.input.user_prompt && state.goal.is_none() {
            &state.plan
        } else {
            let has_sources = !self.source_scope.is_empty();
            let route = route_user_turn(&text, &self.input.config.system_prompt, has_sources);
            user_plan = build_task_plan(TaskPlanningInput::for_requirements(
                &text,
                &route.requirements,
                has_sources,
                self.source_scope.len(),
            ));
            &user_plan
        };
        let mut calls = crate::workflow_ir::assigned_worker_calls(plan, workers, &spawn);
        let limit = self.input.config.max_iterations.saturating_sub(1);
        calls.truncate(
            state
                .desktop_profile
                .max_calls_per_turn
                .unwrap_or(limit)
                .min(limit) as usize,
        );
        Ok(calls)
    }

    /// Advisor review has a narrower disclosure boundary than the actor.
    /// Read only this turn's displayed user text. Neither replay artifacts
    /// nor document/OCR text from the prepared prompt belong to the advisor.
    pub fn advisor_message_text(&self) -> Result<String, CoreError> {
        self.privacy_lease.ensure_current()?;
        let chat = self.input.conversation_id.as_str();
        let text = self
            .input
            .db
            .displayed_turn_request(chat, &self.input.turn_id)?;
        self.privacy_lease.ensure_current()?;
        Ok(self.privacy_lease.policy.redact_text(&text))
    }

    pub fn has_uncollected_workers(&self) -> bool {
        delegation::outstanding(&self.input.tools)
    }

    pub fn has_delegated_workers(&self) -> bool {
        self.input
            .tools
            .delegation_completion()
            .is_some_and(|owner| owner.started())
    }

    /// A provider's end-of-turn event can precede its detached workers.
    /// Return fresh observations for a continuation on the same session.
    pub async fn join_delegated_results(&self) -> Result<Option<String>, CoreError> {
        let receipts = tokio::select! {
            biased;
            _ = self.input.cancellation.cancelled() => return Err(CoreError::Cancelled("Stopped while waiting for delegated work.".into())),
            result = delegation::collect(&self.input.tools, &self.input.events, true) => result?,
        };
        self.privacy_lease.ensure_current()?;
        self.ensure_delegated_recovery_clear()?;
        Ok(receipts.map(|text| self.privacy_lease.policy.project_text(&text).into_owned()))
    }

    pub fn definitions(&self) -> Vec<ToolDefinition> {
        if self.input.config.max_iterations == 0 {
            Vec::new()
        } else {
            self.input.tools.definitions()
        }
    }

    /// A refused callback is an incomplete task, even if upstream can still
    /// produce a useful final handoff. Reaching the cap exactly is not failure.
    pub async fn tool_budget_rejected(&self) -> bool {
        self.state.lock().await.tool_budget_rejected
    }

    /// An upstream loop with out-of-band tool callbacks must observe the same
    /// durable suspension as a runtime that awaits execute() directly.
    pub async fn wait_for_user_input_request(&self) -> CoreError {
        let mut receiver = self.pending_interaction.subscribe();
        let pending = receiver
            .wait_for(Option::is_some)
            .await
            .expect("session owns the sender");
        CoreError::AwaitingUserInput {
            interaction_id: pending
                .as_ref()
                .expect("waited for a pending interaction")
                .clone(),
        }
    }

    pub fn ensure_not_suspended(&self) -> Result<(), CoreError> {
        match self.pending_interaction.borrow().as_ref() {
            Some(id) => Err(CoreError::AwaitingUserInput {
                interaction_id: id.clone(),
            }),
            None => Ok(()),
        }
    }

    /// Close tool admissions without cancelling answer verification/hooks.
    pub fn cancel_tools(&self) {
        self.tool_cancellation.cancel();
    }

    // Keep the cancelled generation installed while the peer applies input.
    // Callbacks already waiting for the transcript keep their old token even
    // after a later acknowledgement reopens admission.
    pub(crate) fn dispatch_scope(&self, resume: bool) -> CancellationToken {
        let mut active = self
            .dispatch_cancellation
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if resume && active.is_cancelled() {
            *active = self.tool_cancellation.child_token();
        }
        active.clone()
    }

    pub fn interrupt_tools_for_steering(&self) {
        self.dispatch_scope(false).cancel();
        self.interrupt_delegated_wait();
    }

    pub fn interrupt_delegated_wait(&self) {
        if let Some(owner) = self.input.tools.delegation_completion() {
            owner.interrupt_wait();
        }
    }

    /// Only the realtime socket can mint this non-cloneable entry binding.
    /// All resulting operations still enter execute's privacy, approval,
    /// ledger, cancellation and post-dispatch checks.
    #[cfg(all(windows, feature = "desktop-control"))]
    pub async fn execute_spoken_opening(
        &self,
        mut call: ToolCallRequest,
        ticket: crate::live_analysis::fast_control::SpokenOpening,
    ) -> Result<ExternalToolOutput, CoreError> {
        use crate::tools::nexa_desktop::native::{self, LiveRoute};
        let words = &self.input.user_prompt;
        let invalid = || {
            CoreError::InvalidInput("The spoken application request is no longer current.".into())
        };
        if self.input.runtime_provider != "live"
            || !self.input.config.nexa_mode_control()
            || self.input.config.fast_instruction_only
            || self.input.config.execution_mode.is_plan()
            || self.input.tool_scope.is_some()
            || call.name != "computer_use"
            || crate::nexa_mode::restrict_gestures(words)
        {
            return Err(invalid());
        }
        let args = serde_json::from_str(&call.arguments).map_err(|_| invalid())?;
        let frame = ticket
            .validate(&call.id, words, &args)
            .ok_or_else(invalid)?;
        let route = tokio::select! {
            biased;
            _ = self.tool_cancellation.cancelled() => return Err(CoreError::Cancelled("Stopped by user".into())),
            route = native::live_route(&self.input.tools, &self.input.conversation_id, words, frame) => route,
        };
        match route {
            LiveRoute::Inspect => {
                call.arguments =
                    serde_json::json!({"action":"look","view":"desktop","frame":frame}).to_string();
                self.execute(call).await
            }
            LiveRoute::Installed(proposal) => {
                call.arguments =
                    serde_json::json!({"action":native::ACTION,"frame":frame}).to_string();
                native::PROPOSAL
                    .scope(Some(proposal), self.execute(call))
                    .await
            }
            LiveRoute::ExistingOrVisual => self.execute(call).await,
        }
    }

    pub async fn execute(&self, call: ToolCallRequest) -> Result<ExternalToolOutput, CoreError> {
        self.privacy_lease.ensure_current()?;
        let dispatch = self.dispatch_scope(false);
        tokio::select! {
            biased;
            _ = self.privacy_lease.cancelled() => Err(CoreError::Cancelled("Privacy settings changed before the tool result could be released".into())),
            _ = self.tool_cancellation.cancelled() => Err(CoreError::Cancelled("Nexa tool session is closed".into())),
            result = self.privacy_lease.scope(self.execute_current(call, &dispatch)) => result,
        }
    }

    async fn execute_current(
        &self,
        call: ToolCallRequest,
        dispatch_cancel: &CancellationToken,
    ) -> Result<ExternalToolOutput, CoreError> {
        let mut state = self.state.lock().await;
        self.ensure_not_suspended()?;
        if self.tool_cancellation.is_cancelled() {
            return Err(CoreError::Cancelled("Stopped by user".into()));
        }
        self.ensure_delegated_recovery_clear()?;
        let batch = match tool_protocol::VerifiedToolCallBatch::seal(
            vec![call.clone()],
            false,
            true,
        ) {
            Ok(batch) => batch,
            Err(_) => {
                // This is a completed callback from an upstream-owned loop,
                // not a model stream to replay. Return the validation failure
                // so that loop can repair it without executing or persisting
                // malformed arguments into Nexa's canonical transcript.
                return Ok(ExternalToolOutput {
                    result: ToolResult {
                        call_id: call.id,
                        content: "Tool call rejected before execution: provide a non-empty tool name and call ID with complete arguments as a JSON object within the tool's argument size limit. No action was performed; correct the arguments and try again.".into(),
                        is_error: true,
                        artifacts: None,
                    },
                    visual_parts: Vec::new(),
                });
            }
        };
        let call = &batch.as_slice()[0];
        let signature =
            blake3::hash(format!("{}:{}", call.name, call.arguments).as_bytes()).to_string();
        if let Some((previous, result)) = state.completed.get::<ToolResult>(&call.id)? {
            if previous != signature {
                return Err(CoreError::Agent(
                    "Upstream reused a tool call ID with different arguments".into(),
                ));
            }
            return Ok(ExternalToolOutput {
                result,
                visual_parts: Vec::new(),
            });
        }
        if dispatch_cancel.is_cancelled() {
            // Preserve a negative receipt across retries using the same call
            // ID. A rejected callback never consumes a tool round or approval.
            let result = ToolResult {
                call_id: call.id.clone(),
                content: "Skipped before execution because the user changed the task. Follow the corrected request.".into(),
                is_error: true,
                artifacts: Some(serde_json::json!({"code":"tool_steered","sideEffect":"not_started"})),
            };
            state.completed.insert(&call.id, &signature, &result)?;
            return Ok(ExternalToolOutput {
                result,
                visual_parts: Vec::new(),
            });
        }
        if let Some(run) = &state.goal {
            if !self.input.db.goal_can_dispatch(&run.goal)? {
                return Err(CoreError::Cancelled("Goal changed or suspended".into()));
            }
        }
        // The automatic/unlimited sentinel must remain unlimited. Converting it
        // into 256 callbacks terminated healthy long-running subscription work.
        let limit = self.input.config.max_iterations;
        let budget_reached = state.rounds >= limit;
        state.tool_budget_rejected |= budget_reached;
        let mut block = state.guard.observe_model_step("", batch.as_slice());
        if !budget_reached && block.is_none() {
            if let Some(progress) = state.desktop_progress.as_mut() {
                #[cfg(all(windows, feature = "desktop-control"))]
                {
                    let scope = self
                        .input
                        .tool_scope
                        .as_ref()
                        .map(|s| s.0.as_str())
                        .unwrap_or(&self.input.conversation_id);
                    progress.focus(serde_json::from_str(&call.arguments).ok().and_then(|args| {
                        self.input
                            .tools
                            .get("nexa_desktop")?
                            .desktop_camera(scope)?
                            .field_key(&args)
                    }));
                }
                block = progress.before_dispatch(batch.as_slice(), |_n| {
                    #[cfg(all(windows, feature = "desktop-control"))]
                    {
                        let scope = self
                            .input
                            .tool_scope
                            .as_ref()
                            .map(|s| s.0.as_str())
                            .unwrap_or(&self.input.conversation_id);
                        self.input
                            .tools
                            .get("nexa_desktop")?
                            .desktop_camera(scope)?
                            .published_fingerprint(_n)
                    }
                    #[cfg(not(all(windows, feature = "desktop-control")))]
                    None
                });
            }
        }
        if block
            .as_ref()
            .is_some_and(|block| block.action == LoopGuardAction::StopLoop)
        {
            return Err(CoreError::Agent(
                "External agent repeated an unproductive tool call".into(),
            ));
        }
        let model = self.input.config.model.as_deref().unwrap_or("subscription");
        let execution_batch_id = Uuid::new_v4().to_string();
        self.input.db.add_message(&ConversationMessage {
            id: execution_batch_id.clone(),
            conversation_id: self.input.conversation_id.clone(),
            role: Role::Assistant,
            content: String::new(),
            tool_call_id: None,
            tool_calls: vec![call.clone()],
            artifacts: Some(
                serde_json::json!({"turnId":self.input.turn_id,"runtime":"subscription"}),
            ),
            token_count: 0,
            created_at: String::new(),
            sort_order: state.next_sort_order,
            thinking: None,
            image_attachments: None,
        })?;
        state.next_sort_order += 1;
        let pre_tool_guidance = block.as_ref().map(|block| block.prompt.clone());
        let spends_tool_budget = block.is_none() && !budget_reached;
        let block = if budget_reached {
            Some(tool_dispatch::ToolDispatchBlock::ToolBudget {
                provider: self.input.runtime_provider.clone(),
                model: model.to_string(),
                used: state.rounds,
                limit,
            })
        } else {
            block.map(|block| tool_dispatch::ToolDispatchBlock::LoopGuard(block.reason))
        };
        let mut definitions = self.definitions();
        let mut messages = Vec::new();
        let mut trace = None;
        let mut started = HashSet::new();
        let approval = Some(self.input.approval.clone());
        let ExternalToolState {
            goal,
            needs_screen_pixels,
            plan,
            recorder,
            guard,
            trace_items,
            next_sort_order,
            rounds,
            tool_budget_rejected,
            desktop_progress,
            action_reconciliation,
            desktop_resume_workflow,
            desktop_profile,
            ..
        } = &mut *state;
        let runtime = ToolDispatchRuntime {
            native_vision: Some(self.input.native_vision),
            live_voice: self.input.runtime_provider == "live",
            steering_pending: &|| {
                dispatch_cancel.is_cancelled() && !self.tool_cancellation.is_cancelled()
            },
            #[cfg(all(windows, feature = "desktop-control"))]
            external_prompt: Some(&self.input.user_prompt),
            tools: &self.input.tools,
            config: &self.input.config,
            context_window_resolution: self.input.config.context_window_resolution,
            cancel_token: dispatch_cancel,
            hook_cancel_token: &self.tool_cancellation,
            confirmation_callback: &None,
            approval_callback: &approval,
            tool_visual_interpreter: &self.input.visual_interpreter,
            activity_runtime: &self.activity,
            tool_scope: self.input.tool_scope.as_ref(),
            anonymous_window_scope: &self.input.conversation_id,
        };
        let owner = goal
            .as_ref()
            .filter(|_| matches!(call.name.as_str(), "update_goal" | "update_scratchpad"))
            .map(|run| (run.goal.id.clone(), run.goal.generation));
        let dispatch = crate::tools::conversation_goal_tool::GOAL_OWNER.scope(
            owner,
            runtime.dispatch_tool_calls(
                ToolDispatchContext {
                    needs_screen_pixels: *needs_screen_pixels,
                    delegated_recovery: self.delegated_recovery(),
                    db: &self.input.db,
                    tx: &self.input.events,
                    conversation_id: Some(&self.input.conversation_id),
                    turn_id: Some(&self.input.turn_id),
                    source_scope: &self.source_scope,
                    model,
                    privacy_cfg: &self.privacy,
                    route_kind: AgentRouteKind::InteractionOperation,
                    tool_round_index: *rounds,
                    execution_batch_id: &execution_batch_id,
                    tool_defs: &mut definitions,
                    messages: &mut messages,
                    persisted_trace_items: trace_items,
                    task_plan: plan,
                    loop_recorder: recorder,
                    loop_guard: guard,
                    trace: &mut trace,
                    sort_order: next_sort_order,
                    pending_action_reconciliation: desktop_progress
                        .as_ref()
                        .is_some_and(|p| p.needs_observation())
                        || action_reconciliation.blocks_interactive_input()
                        || desktop_resume_workflow
                            .as_ref()
                            .is_some_and(|workflow| workflow.has_pending_local_targets()),
                    workspace_isolation: false,
                },
                &batch,
                block,
                &mut started,
                super::tool_dispatch::DispatchOrigin::Model {
                    child_budget: Some(limit.saturating_sub(*rounds).saturating_sub(1)),
                },
            ),
        );
        #[cfg(all(windows, feature = "desktop-control"))]
        let dispatch = crate::tools::nexa_desktop::EXPECTED_APP.scope(
            (self.input.config.nexa_mode_control()
                && !self.input.config.fast_instruction_only
                && !self.input.config.execution_mode.is_plan()
                && self.input.tools.contains("nexa_desktop")
                && (runtime.live_voice || self.input.native_vision))
                .then(|| {
                    super::turn_loop::requested_existing_app(
                        &self.input.user_prompt,
                        call.name == "computer_use"
                            && serde_json::from_str::<serde_json::Value>(&call.arguments)
                                .is_ok_and(|args| args["action"] == "click"),
                    )
                })
                .flatten(),
            dispatch,
        );
        let outcome = dispatch.await?;
        if let Some(progress) = desktop_progress.as_mut() {
            progress.update(batch.as_slice(), &outcome.summaries, &mut messages);
        }
        if let Some(run) = goal {
            run.observe(batch.as_slice(), &outcome.summaries);
        }
        if spends_tool_budget {
            *rounds = rounds.saturating_add(1).saturating_add(outcome.child_calls);
        }
        *tool_budget_rejected |= outcome.child_budget_rejected;
        let execution_calls: Vec<_> = batch
            .as_slice()
            .iter()
            .map(crate::tools::unified_control::effective_request)
            .collect();
        action_reconciliation.observe_tool_results(batch.as_slice(), &outcome.summaries);
        if outcome.summaries.iter().any(|summary| {
            execution_calls
                .iter()
                .find(|call| call.id == summary.call_id)
                .is_some_and(|call| {
                    crate::workflow_ir::tool_result_requires_desktop_observation(
                        &call.name,
                        summary.is_error,
                        summary.artifacts.as_ref(),
                    )
                })
        }) {
            crate::workflow_ir::ensure_runtime_desktop_observation_gate(
                desktop_resume_workflow,
                plan,
                desktop_profile,
                false,
            )
            .map_err(CoreError::InvalidInput)?;
        }
        if outcome.summaries.iter().any(|summary| {
            execution_calls
                .iter()
                .find(|call| call.id == summary.call_id)
                .is_some_and(|call| {
                    call.name == "browser_session"
                        && crate::workflow_ir::browser_control_target(
                            Some(&call.arguments),
                            summary.artifacts.as_ref(),
                        )
                        .is_some()
                })
        }) {
            crate::workflow_ir::ensure_runtime_local_recovery_workflow(
                desktop_resume_workflow,
                plan,
                desktop_profile,
                false,
            )
            .map_err(CoreError::InvalidInput)?;
        }
        if let Some(workflow) = desktop_resume_workflow.as_mut() {
            let had_browser_targets = !workflow.checkpoint.browser_observation_targets.is_empty();
            for call in execution_calls.iter().filter(|call| {
                matches!(
                    call.name.as_str(),
                    "computer_observe" | "computer_control" | "browser_session"
                )
            }) {
                if let Some(summary) = outcome
                    .summaries
                    .iter()
                    .find(|summary| summary.call_id == call.id)
                {
                    workflow.observe_tool_result_with_arguments(
                        &call.id,
                        &call.name,
                        Some(&call.arguments),
                        summary.is_error,
                        summary.artifacts.as_ref(),
                        &summary.content,
                    );
                }
            }
            if had_browser_targets && workflow.checkpoint.browser_observation_targets.is_empty() {
                action_reconciliation.reconcile_bound_browser_targets();
            }
            if let Some(run) = self
                .input
                .db
                .get_agent_task_run_by_turn(&self.input.turn_id)?
            {
                self.input.db.update_agent_task_run_progress(
                    &run.id,
                    None,
                    None,
                    None,
                    None,
                    Some(&workflow.task_plan_checkpoint(plan)),
                    None,
                )?;
            }
        }
        let awaiting_interaction =
            super::turn_loop::awaiting_user_input_interaction_id(&outcome.summaries);
        let summary = outcome
            .summaries
            .into_iter()
            .next()
            .ok_or_else(|| CoreError::Internal("Tool dispatcher returned no result".into()))?;
        // The summary is the redacted transcript/idempotency receipt. Only the
        // live callback gets the same approved, bounded evidence as a local model.
        let interactive_text = execution_calls
            .first()
            .filter(|c| crate::tools::unified_control::is_backend(&c.name))
            .and_then(|_| {
                messages
                    .iter()
                    .find(|m| m.role == Role::Tool && m.name.as_deref() == Some(call.id.as_str()))
            })
            .map(|m| m.text_content());
        let mut result = ToolResult {
            call_id: summary.call_id,
            content: summary.content,
            is_error: summary.is_error,
            artifacts: summary.artifacts,
        };
        let display_length = result.content.len();
        // Keep continuation advice in the callback result and idempotency
        // cache, but never turn internal controller state into chat history.
        if let Some(guidance) = outcome.continuation_guidance.or(pre_tool_guidance) {
            if !guidance.is_empty() {
                result.content.push_str("\n\n");
                result.content.push_str(&guidance);
            }
        }
        if spends_tool_budget && limit != u32::MAX && state.rounds >= limit.saturating_sub(2) {
            result.content.push_str(&format!(
                "\n\nTool budget: {}/{} calls used; {} remain. Reserve the final response for a concrete handoff of completed evidence and unfinished work.",
                state.rounds, limit, limit.saturating_sub(state.rounds),
            ));
        }
        state.completed.insert(&call.id, &signature, &result)?;
        if let Some(interaction_id) = awaiting_interaction {
            create_task_checkpoint_for_turn_with_state(
                &self.input.db,
                Some(&self.input.turn_id),
                &format!("awaiting_user_input:{interaction_id}"),
                None,
            )?;
            // Enqueue the waiting UI before waking the ACP driver, which will
            // revoke callbacks. A closed renderer cannot undo a durable question.
            let _ = self
                .input
                .events
                .send(AgentEvent::ControllerStatus {
                    code: "awaiting_user_input".into(),
                    content: "Waiting for your response".into(),
                    tone: Some("attention".into()),
                })
                .await;
            self.pending_interaction
                .send_replace(Some(interaction_id.clone()));
            return Err(CoreError::AwaitingUserInput { interaction_id });
        }
        if let Some(reason) = outcome.terminal_loop_guard_reason {
            return Err(CoreError::Agent(reason));
        }
        if let Some(mut evidence) = interactive_text {
            evidence.push_str(&result.content[display_length..]);
            result.content = evidence;
        }
        let visual_parts: Vec<ContentPart> = messages
            .into_iter()
            .filter(|message| message.role == Role::User)
            .flat_map(|message| message.into_data().parts)
            .collect();
        Ok(ExternalToolOutput {
            result,
            visual_parts,
        })
    }

    pub async fn persist_steering(&self, steering: &AgentSteeringMessage) -> Result<(), CoreError> {
        if steering.recovery_control.is_some() {
            return Err(CoreError::InvalidInput(
                "Recovery controls are not conversation messages".into(),
            ));
        }
        // The tool-state lock keeps accepted user input outside a pending
        // assistant-call/result pair and gives all messages one sort owner.
        let mut state = self.state.lock().await;
        self.input.db.add_message(&Self::steering_message(
            &self.input.conversation_id,
            &self.input.turn_id,
            self.input.config.model.as_deref(),
            state.next_sort_order,
            steering
                .receipt
                .as_ref()
                .map_or_else(Uuid::new_v4, |r| r.id),
            steering.content.clone(),
            steering.image_attachments.clone(),
        ))?;
        state.needs_screen_pixels |=
            crate::vision_router::NativeImagePolicy::needs_screen_pixels(&steering.content);
        if let Some(run) = &mut state.goal {
            run.invalidate_proposal();
        }
        // No suspension point between the commit and the receipt. A hard
        // stop joins the driver before recovering any remaining messages.
        if let Some(receipt) = &steering.receipt {
            receipt.release();
        }
        state.next_sort_order += 1;
        Ok(())
    }

    pub(crate) async fn persist_stopped_steering(
        db: &Database,
        handle: &crate::runtime::AgentTurnHandle,
        tools: Option<Arc<Self>>,
        pending: std::collections::VecDeque<(Uuid, String)>,
    ) -> Result<(), CoreError> {
        if let Some(tools) = tools {
            // An out-of-band MCP callback can briefly outlive the driver.
            // Fence it before taking over the transcript append position.
            tools.cancel_tools();
            drop(tools.state.lock().await);
        }
        let run = db.get_agent_task_run_presentation(&handle.run_id)?;
        if run.conversation_id != handle.session_id || run.turn_id != handle.turn_id {
            return Err(CoreError::Conflict("The stopped turn has changed.".into()));
        }
        let next = db.next_message_sort_order(&run.conversation_id)?;
        for (order, (id, content)) in (next..).zip(pending) {
            db.add_message(&Self::steering_message(
                &run.conversation_id,
                &run.turn_id,
                run.model.as_deref(),
                order,
                id,
                content,
                None,
            ))?;
        }
        Ok(())
    }

    fn steering_message(
        conversation_id: &str,
        turn_id: &str,
        model: Option<&str>,
        sort_order: i64,
        id: Uuid,
        content: String,
        image_attachments: Option<Vec<ImageAttachment>>,
    ) -> ConversationMessage {
        ConversationMessage {
            id: id.to_string(),
            conversation_id: conversation_id.to_owned(),
            role: Role::User,
            token_count: estimate_tokens_for_model(model.unwrap_or("subscription"), &content),
            content,
            tool_call_id: None,
            tool_calls: vec![],
            artifacts: Some(
                serde_json::json!({"kind":"steering","turnId":turn_id,"runtime":"subscription"}),
            ),
            created_at: String::new(),
            sort_order,
            thinking: None,
            image_attachments,
        }
    }

    pub async fn persist_answer(&self, text: &str) -> Result<PersistedAssistantMessage, CoreError> {
        self.persist_assistant(text, false).await
    }

    /// Let upstream loops repair host-owned evidence before attempting a final
    /// answer. This is controller guidance, never a synthetic user approval.
    pub async fn completion_repair_guidance(&self) -> Option<String> {
        match self.completion_repair_status().await {
            Ok(status) => status.map(|(guidance, _)| guidance),
            Err(error) => Some(error.to_string()),
        }
    }

    pub async fn completion_repair_status(
        &self,
    ) -> Result<Option<(String, Vec<String>)>, CoreError> {
        let state = self.state.lock().await;
        if let Some(error) = state.unbound_recovery_error() {
            return Err(error);
        }
        let workflow = state
            .desktop_resume_workflow
            .as_ref()
            .filter(|workflow| workflow.local_evidence_pending());
        if let Some(workflow) = workflow {
            let names = self.input.tools.tool_names();
            let mut missing = Vec::new();
            if workflow.desktop_evidence_pending()
                && !names.iter().any(|name| name == "computer_observe")
            {
                missing.push("computer_observe");
            }
            if workflow.browser_evidence_pending()
                && !names.iter().any(|name| name == "browser_session")
            {
                missing.push("browser_session");
            }
            if !missing.is_empty() {
                return Err(CoreError::LocalVerificationRequired {
                    message: format!("This worker's tool scope does not include {}. Return partial results to a parent with that capability for verification. {}", missing.join(", "), workflow.completion_repair_guidance()),
                    targets: workflow.checkpoint.desktop_observation_targets.clone(),
                    browser_targets: workflow.checkpoint.browser_observation_targets.clone(),
                });
            }
        }
        Ok(workflow.map(|workflow| {
            (
                workflow.completion_repair_guidance(),
                workflow.completion_progress_milestones(),
            )
        }))
    }

    pub async fn completion_recovery_error(&self) -> Option<CoreError> {
        let state = self.state.lock().await;
        if let Some(error) = state.unbound_recovery_error() {
            return Some(error);
        }
        state
            .desktop_resume_workflow
            .as_ref()
            .filter(|workflow| workflow.local_evidence_pending())
            .map(|workflow| CoreError::LocalVerificationRequired {
                message: workflow.completion_repair_guidance(),
                targets: workflow.checkpoint.desktop_observation_targets.clone(),
                browser_targets: workflow.checkpoint.browser_observation_targets.clone(),
            })
    }

    /// Subscription drivers already have a post-answer verification loop.
    /// Admit a continuation through that loop without queuing a second run.
    pub async fn goal_repair_status(
        &self,
        answer: &str,
    ) -> Result<Option<(String, Vec<String>)>, CoreError> {
        let mut state = self.state.lock().await;
        let ExternalToolState {
            goal,
            plan,
            trace_items,
            rounds,
            ..
        } = &mut *state;
        let Some(run) = goal else { return Ok(None) };
        self.privacy_lease.ensure_current()?;
        self.ensure_not_suspended()?;
        self.ensure_delegated_recovery_clear()?;
        if self.input.cancellation.is_cancelled() {
            return Err(CoreError::Cancelled("Stopped by user".into()));
        }
        match run.reconcile(
            &self.input.db,
            *rounds < self.input.config.max_iterations,
            plan,
            answer,
            trace_items,
        )? {
            GoalNext::Continue { prompt, .. } => Ok(Some((
                self.privacy_lease.policy.project_text(&prompt).into_owned(),
                vec![format!("goal-round-{rounds}")],
            ))),
            GoalNext::Paused(reason) => {
                append_persisted_trace_status(trace_items, reason, "warning");
                drop(state);
                let _ = self
                    .input
                    .events
                    .send(AgentEvent::ControllerStatus {
                        code: "goal_paused".into(),
                        content: reason.into(),
                        tone: Some("warning".into()),
                    })
                    .await;
                Ok(None)
            }
            GoalNext::Finish(_) | GoalNext::Done => Ok(None),
        }
    }

    /// Durable progress/partial output does not assert that final verification
    /// completed. Use the same sort owner as tools to preserve message ordering.
    pub async fn persist_intermediate(
        &self,
        text: &str,
    ) -> Result<PersistedAssistantMessage, CoreError> {
        self.persist_assistant(text, true).await
    }

    async fn persist_assistant(
        &self,
        text: &str,
        intermediate: bool,
    ) -> Result<PersistedAssistantMessage, CoreError> {
        self.privacy_lease.ensure_current()?;
        if !intermediate {
            self.ensure_not_suspended()?;
            delegation::ensure_collected(&self.input.tools)?;
            self.ensure_delegated_recovery_clear()?;
            let source_scope = self
                .input
                .db
                .get_effective_conversation_source_scope(&self.input.conversation_id)?;
            if let Some(blocker) =
                crate::project_hooks::completion_blocker(&crate::project_hooks::HookContext {
                    db: &self.input.db,
                    tools: &self.input.tools,
                    workspace: self.input.tools.workspace(),
                    source_scope: &source_scope,
                    conversation_id: Some(&self.input.conversation_id),
                    turn_id: Some(&self.input.turn_id),
                    cancel: &self.input.cancellation,
                    plan_mode: self.input.config.execution_mode.is_plan(),
                    isolated: false,
                    approval_mode: self.input.config.tool_approval_mode,
                })
                .await?
            {
                return Err(CoreError::Agent(blocker));
            }
        }
        let mut state = self.state.lock().await;
        self.privacy_lease.ensure_current()?;
        if !intermediate {
            self.ensure_not_suspended()?;
            delegation::ensure_collected(&self.input.tools)?;
            self.ensure_delegated_recovery_clear()?;
            if let Some(error) = state.unbound_recovery_error() {
                return Err(error);
            }
        }
        if !intermediate
            && state
                .desktop_resume_workflow
                .as_ref()
                .is_some_and(crate::workflow_ir::WorkflowIr::local_evidence_pending)
        {
            return Err(CoreError::LocalVerificationRequired {
                message: state
                    .desktop_resume_workflow
                    .as_ref()
                    .unwrap()
                    .completion_repair_guidance(),
                targets: state
                    .desktop_resume_workflow
                    .as_ref()
                    .unwrap()
                    .checkpoint
                    .desktop_observation_targets
                    .clone(),
                browser_targets: state
                    .desktop_resume_workflow
                    .as_ref()
                    .unwrap()
                    .checkpoint
                    .browser_observation_targets
                    .clone(),
            });
        }
        let message = Message::text(Role::Assistant, text.to_string());
        let id = Uuid::new_v4().to_string();
        self.input.db.add_message(&ConversationMessage {
            id: id.clone(),
            conversation_id: self.input.conversation_id.clone(),
            role: Role::Assistant,
            content: text.to_string(),
            tool_call_id: None,
            tool_calls: vec![],
            artifacts: Some(
                serde_json::json!({"turnId":self.input.turn_id,"runtime":"subscription","phase":if intermediate { "commentary" } else { "final_answer" }}),
            ),
            token_count: estimate_tokens_for_model(
                self.input.config.model.as_deref().unwrap_or("subscription"),
                text,
            ),
            created_at: String::new(),
            sort_order: state.next_sort_order,
            thinking: None,
            image_attachments: None,
        })?;
        state.next_sort_order += 1;
        if !intermediate && !self.input.cancellation.is_cancelled() {
            let ExternalToolState {
                goal,
                plan,
                trace_items,
                ..
            } = &mut *state;
            if let Some(run) = goal {
                // Recheck the final text after the hook, pending-action and
                // durable-message gates, using the same audit as API turns.
                if let GoalNext::Finish(evidence) =
                    run.reconcile(&self.input.db, false, plan, text, trace_items)?
                {
                    self.input.db.record_goal_state(
                        &run.goal,
                        crate::conversation::ConversationGoalStatus::Complete,
                        Some(&evidence),
                    )?;
                }
            }
        }
        Ok(PersistedAssistantMessage { id, message })
    }
}
