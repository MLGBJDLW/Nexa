use super::*;
use crate::tools::ToolOutput;
use serde_json::{json, Value};

mod browser_readback;

#[cfg(all(windows, feature = "desktop-control"))]
mod continuity;

#[cfg(all(windows, feature = "desktop-control"))]
mod handoff;

#[cfg(all(windows, feature = "desktop-control"))]
mod projection;

#[cfg(all(windows, feature = "desktop-control"))]
#[tokio::test]
async fn hybrid_bar_reads_only_the_selected_project_and_revalidates_it() {
    let db = Database::open_memory().unwrap();
    let root = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("README.md"), "private fixture marker").unwrap();
    std::fs::write(root.path().join("AGENTS.md"), "unrequested rules fixture").unwrap();
    let sibling = other.path().join("elsewhere.txt");
    std::fs::write(&sibling, "out of scope").unwrap();
    let project = db
        .create_project(
            &serde_json::from_value(json!({"name":"test","workspaceRoots":[root.path()]})).unwrap(),
        )
        .unwrap();
    let words = "读取项目文件 README.md";
    let plan =
        crate::nexa_mode::hybrid::Plan::resolve(&db, words, "auto", Some(&project.id)).unwrap();
    let config = AgentConfig {
        model: Some("mock-model".into()),
        request_kind: AgentRequestKind::FastComputerUse {
            minimum_reasoning: true,
        },
        panel_plan: Some(plan),
        tool_approval_mode: ToolApprovalMode::AllowAll,
        system_prompt: FAST_COMPUTER_USE_PROMPT.into(),
        ..Default::default()
    };
    let registry = crate::tools::default_tool_registry().for_fast_computer_use(&config);
    assert!(registry.contains("read_file"));
    for denied in [
        "run_shell",
        "computer_use",
        "edit_file",
        "web_search",
        "desktop_automation",
        "search_sessions",
    ] {
        assert!(!registry.contains(denied));
    }
    let requests = Arc::new(Mutex::new(Vec::new()));
    let executor = AgentExecutor::new(
        Box::new(super::ToolSurfaceCapturingProvider {
            tool_names: requests.clone(),
            latest_user_texts: Default::default(),
        }),
        registry.clone(),
        config,
    );
    let chat = db
        .create_conversation(
            &serde_json::from_value(json!({"provider":"fixture","model":"mock-model"})).unwrap(),
        )
        .unwrap();
    let (tx, _rx) = mpsc::channel(256);
    executor
        .run(
            vec![],
            vec![ContentPart::Text { text: words.into() }],
            &db,
            Some(&chat.id),
            None,
            tx,
            0,
        )
        .await
        .unwrap();
    let saved = db.get_messages(&chat.id).unwrap();
    assert!(saved
        .iter()
        .any(|m| m.content.contains("private fixture marker")));
    assert!(!saved
        .iter()
        .any(|m| m.content.contains("unrequested rules fixture")));
    assert_eq!(requests.lock().unwrap().len(), 1);
    let args = json!({"path":sibling}).to_string();
    let result = registry
        .execute(
            "read_file",
            crate::tools::ToolExecutionContext::new("block", &args, &db, &[]),
        )
        .await;
    assert!(result.is_err() || result.unwrap().is_error);
    db.conn()
        .execute("UPDATE projects SET archived=1", [])
        .unwrap();
    let result = registry
        .execute(
            "read_file",
            crate::tools::ToolExecutionContext::new("revoke", r#"{"path":"README.md"}"#, &db, &[]),
        )
        .await;
    assert!(result.is_err());
}

#[cfg(all(windows, feature = "desktop-control"))]
#[tokio::test]
async fn hybrid_bar_mixed_chain_uses_the_direct_receipt_before_the_first_frame() {
    struct Fixture(&'static str, Arc<Mutex<Vec<String>>>);
    #[async_trait]
    impl Tool for Fixture {
        fn name(&self) -> &str {
            self.0
        }
        fn ownership_selector(&self) -> &str {
            if self.0 == "nexa_desktop" {
                "computer_control"
            } else {
                self.0
            }
        }
        fn description(&self) -> &str {
            "fixture"
        }
        fn parameters_schema(&self) -> Value {
            if self.0 == "nexa_desktop" {
                use crate::live_analysis::fast_control;
                fast_control::desktop_definition(fast_control::definition(), false, true).parameters
            } else {
                json!({"type":"object","properties":{"query":{"type":"string"}},"required":["query"]})
            }
        }
        fn is_read_only(&self, _: &Value) -> bool {
            true
        }
        async fn execute(
            &self,
            ctx: crate::tools::ToolExecutionContext<'_>,
        ) -> Result<ToolResult, CoreError> {
            let args: Value = serde_json::from_str(ctx.arguments).unwrap();
            self.1.lock().unwrap().push(self.0.into());
            let mut out = ToolOutput::text("host evidence");
            if self.0 == "nexa_desktop" {
                assert_eq!(args, json!({"action":"observe"}));
                out.data = Some(
                    json!({"status":"inspection","frame":12,"fullDesktop":true,"evidence":{"delivery":"not_sent","uncertain":false}}),
                );
            } else {
                assert_eq!(args, json!({"query":"北京天气"}));
                return Ok(ToolResult {
                    call_id: ctx.call_id.into(),
                    content: "Weather fixture".into(),
                    is_error: false,
                    artifacts: Some(
                        json!({"kind":"webSearchResults","search":{"results":[{"title":"Weather fixture"}]}}),
                    ),
                });
            }
            Ok(ToolResult::from_output(ctx.call_id, false, out))
        }
    }
    let db = Database::open_memory().unwrap();
    let mut tools =
        ToolRegistry::new().with_computer_use_mode(crate::app_settings::ComputerUseMode::Fast);
    let recorded = Arc::new(Mutex::new(vec![]));
    for name in ["nexa_desktop", "web_search"] {
        tools.register(Box::new(Fixture(name, recorded.clone())));
    }
    let words = "联网搜索北京天气，然后填进草稿";
    let executor = AgentExecutor::new(
        Box::new(super::ToolSurfaceCapturingProvider {
            tool_names: Default::default(),
            latest_user_texts: Default::default(),
        }),
        tools,
        AgentConfig {
            system_prompt: FAST_COMPUTER_USE_PROMPT.into(),
            model: Some("mock-model".into()),
            native_vision: Some(true),
            request_kind: AgentRequestKind::FastComputerUse {
                minimum_reasoning: true,
            },
            panel_plan: Some(
                crate::nexa_mode::hybrid::Plan::resolve(&db, words, "auto", None).unwrap(),
            ),
            tool_approval_mode: ToolApprovalMode::AllowAll,
            ..Default::default()
        },
    );
    let chat = db
        .create_conversation(
            &serde_json::from_value(json!({"provider":"fixture","model":"mock-model"})).unwrap(),
        )
        .unwrap();
    let (tx, _rx) = mpsc::channel(256);
    executor
        .run(
            vec![],
            vec![ContentPart::Text { text: words.into() }],
            &db,
            Some(&chat.id),
            None,
            tx,
            0,
        )
        .await
        .unwrap();
    assert_eq!(
        *recorded.lock().unwrap(),
        vec!["web_search", "nexa_desktop"]
    );
}

#[derive(Default)]
pub(super) struct Page(Arc<AtomicUsize>);

#[async_trait]
impl Tool for Page {
    fn name(&self) -> &str {
        "browser_session"
    }
    fn description(&self) -> &str {
        "Notebook fixture"
    }
    fn parameters_schema(&self) -> Value {
        crate::tools::browser_session_tool::browser_session_parameters_schema()
    }
    fn requires_confirmation(&self, args: &Value) -> bool {
        args["action"] == "click"
    }
    fn is_concurrency_safe(&self, _: &Value) -> bool {
        // Like the real browser, even a read replaces the tab's references.
        false
    }

    async fn execute(
        &self,
        call: crate::tools::ToolExecutionContext<'_>,
    ) -> Result<ToolResult, CoreError> {
        assert_ne!(
            call.call_id, "truncated",
            "a length-limited draft reached dispatch"
        );
        let args: Value = serde_json::from_str(call.arguments).unwrap();
        if args["action"] == "click" {
            assert_eq!(args["sessionId"], "s");
            assert_eq!(args["tabId"], "t");
            assert_eq!(args["targetRef"], "e_2");
            assert_eq!(args["observationId"], "page-A");
            assert!(args.get("control").is_none());
            self.0.fetch_add(1, Ordering::SeqCst);
            return Ok(ToolResult::from_output(
                call.call_id,
                false,
                ToolOutput::text("Opened Calendar"),
            ));
        }
        assert_eq!(args["action"], "observe");
        let mut page = json!({"sessionId":"s","tabId":"t","observationId":"page-A","elements":[
            {"name":"Contacts","role":"button","ref":"e_1"},
            {"name":"Calendar","role":"button","ref":"e_2"},
            {"name":"Settings","role":"button","ref":"e_3"}]});
        for element in page["elements"].as_array_mut().unwrap() {
            element["enabled"] = json!(true);
            element["visible"] = json!(true);
            element["inputType"] = Value::Null;
            element["href"] = Value::Null;
            element["tag"] = json!("button");
        }
        Ok(ToolResult::from_output(
            call.call_id,
            false,
            ToolOutput {
                llm_content: page.to_string(),
                display_content: "Observed tab".into(),
                data: Some(page.clone()),
                artifacts: Some(json!({"kind":"browserObservation","observation":page})),
                attachments: vec![crate::tools::ToolOutputAttachment {
                    name: "tab.png".into(),
                    mime_type: "image/png".into(),
                    data: json!({"base64":"aGVsbG8="}),
                }],
            },
        ))
    }
}

#[derive(Default)]
struct TextModel {
    samples: AtomicUsize,
    truncate_first: bool,
}

#[async_trait]
impl LlmProvider for TextModel {
    fn name(&self) -> &str {
        "text-model"
    }
    fn configured_model_contract(
        &self,
        model: &str,
    ) -> Option<Arc<crate::llm::model_contract::ResolvedModelContract>> {
        Some(
            crate::llm::model_contract::resolve_configured_model_contract(
                ProviderType::Qwen,
                Some("https://token-plan.cn-beijing.maas.aliyuncs.com/compatible-mode/v1"),
                model,
            ),
        )
    }
    async fn list_models(&self) -> Result<Vec<String>, CoreError> {
        Ok(vec!["mock-model".into()])
    }
    async fn complete(&self, _: &CompletionRequest) -> Result<CompletionResponse, CoreError> {
        unreachable!()
    }
    async fn health_check(&self) -> Result<(), CoreError> {
        Ok(())
    }
    async fn stream_events(
        &self,
        request: &CompletionRequest,
    ) -> Result<BoxStream<'_, crate::llm::ProviderStreamEvent>, CoreError> {
        let sample = self.samples.fetch_add(1, Ordering::SeqCst);
        let truncated = self.truncate_first && sample == 0;
        let step = sample.saturating_sub(usize::from(self.truncate_first));
        if request.model == "qwen4-max" {
            if truncated || (!self.truncate_first && step < 2) {
                assert_eq!(request.max_tokens, Some(1_024));
            } else {
                assert!(
                    request.max_tokens.is_some_and(|limit| limit > 4_096),
                    "recovery and final answers need the full automatic budget"
                );
            }
            assert_eq!(request.reasoning_enabled, Some(false));
            assert_eq!(request.reasoning_effort, None);
            assert_eq!(request.thinking_budget, None);
            assert!(!request.parallel_tool_calls);
            let tools = request.tools.as_ref().unwrap();
            assert_eq!(tools.len(), 1);
            assert_eq!(tools[0].name, "computer_use");
            assert!(!request
                .messages
                .iter()
                .any(|m| m.text_content().contains("nexa-followups")));
        }
        let original = match step {
            0 => Some(
                json!({"action":"observe","target":{"kind":"browser","session_id":"s","tab_id":"t"}}),
            ),
            1 => {
                let def = request
                    .tools
                    .as_ref()
                    .unwrap()
                    .iter()
                    .find(|tool| tool.name == "computer_use")
                    .unwrap();
                let standard = def.parameters["properties"].get("control").is_none();
                let data = request
                    .messages
                    .iter()
                    .rev()
                    .find(|m| m.role == Role::Tool)
                    .unwrap()
                    .text_content();
                let page: Value = serde_json::from_str(&data).unwrap();
                let control = page["elements"][1][if standard { "ref" } else { "control" }]
                    .as_str()
                    .unwrap();
                Some(if standard {
                    assert!(control.starts_with("@nexa:"));
                    assert_eq!(page["elements"][1]["fullRef"], "e_2");
                    assert!(
                        data.len() <= 433,
                        "three-control projection grew to {} bytes",
                        data.len()
                    );
                    json!({"action":"click","target":{"kind":"browser"},"target_ref":control})
                } else {
                    json!({"action":"click","control":control})
                })
            }
            _ => {
                let sampled = request
                    .messages
                    .iter()
                    .rev()
                    .find_map(|m| m.tool_calls.as_ref())
                    .unwrap();
                assert!(
                    sampled[0].arguments.contains("\"control\"")
                        || sampled[0].arguments.contains("@nexa:"),
                    "replay lost the model's exact choice"
                );
                None
            }
        };
        let chunk = StreamChunk {
            delta: if original.is_some() {
                String::new()
            } else {
                "Finished.".into()
            },
            tool_call_delta: original.map(|args| ToolCallDelta {
                id: if truncated {
                    "truncated".into()
                } else {
                    format!("call_{step}")
                },
                name: Some("computer_use".into()),
                arguments_delta: args.to_string().into(),
                index: Some(0),
                thought_signature: None,
            }),
            // A syntactically complete object can still be a truncated draft.
            finish_reason: Some(if truncated {
                FinishReason::Length
            } else {
                FinishReason::Stop
            }),
            usage: None,
            thinking_delta: None,
        };
        crate::llm::provider_events_from_chunk_stream(Box::pin(stream::iter(vec![Ok(chunk)])))
    }
}

#[tokio::test]
async fn fast_text_model_selects_one_control_and_still_requires_approval() {
    check_control_turn(false, false, true).await;
}

#[tokio::test]
async fn standard_chat_short_control_is_approved_once_and_saved_as_the_full_target() {
    check_control_turn(false, false, false).await;
}

#[tokio::test]
async fn fast_computer_use_skips_discovery_thinking_and_action_prompts() {
    check_control_turn(true, false, true).await;
}

#[tokio::test]
async fn fast_profile_rejects_truncated_gesture_and_restores_full_budget() {
    check_control_turn(true, true, true).await;
}

async fn check_control_turn(panel: bool, truncate_first: bool, fast: bool) {
    let clicks = Arc::new(AtomicUsize::new(0));
    let approvals = Arc::new(AtomicUsize::new(0));
    let requested = approvals.clone();
    let mut registry = ToolRegistry::new();
    if fast {
        registry = registry.with_computer_use_mode(crate::app_settings::ComputerUseMode::Fast);
    }
    registry.register(Box::new(Page(clicks.clone())));
    let mut config = AgentConfig {
        context_window: Some(65_536),
        model: Some("mock-model".into()),
        native_vision: Some(false),
        require_tool_confirmation: true,
        ..Default::default()
    };
    if panel {
        registry.register(Box::new(NamedMockTool("tool_search")));
        registry.register(Box::new(NamedMockTool("web_search")));
        config.request_kind = AgentRequestKind::FastComputerUse {
            minimum_reasoning: true,
        };
        config.provider_type = Some(ProviderType::Qwen);
        config.model = Some("qwen4-max".into());
        config.system_prompt = FAST_COMPUTER_USE_PROMPT.into();
        config.reasoning_effort = Some(ReasoningEffort::High);
        config.thinking_budget = Some(4096);
    }
    let model = TextModel {
        truncate_first,
        ..Default::default()
    };
    let executor = AgentExecutor::new(Box::new(model), registry, config)
        .with_tool_visual_interpreter(Arc::new(|_| {
            panic!("named controls must not start a second model or OCR")
        }))
        .with_approval_callback(Arc::new(move |_| {
            requested.fetch_add(1, Ordering::SeqCst);
            Box::pin(async { ApprovalDecision::AllowOnce })
        }));
    let db = Database::open_memory().unwrap();
    let conversation = db
        .create_conversation(&CreateConversationInput {
            provider: "mock".into(),
            model: "mock-model".into(),
            system_prompt: None,
            collection_context: None,
            project_id: None,
            persona_id: None,
        })
        .unwrap();
    let (tx, _rx) = mpsc::channel(256);
    executor
        .run(
            vec![],
            vec![ContentPart::Text {
                text: "Click the Calendar button once.".into(),
            }],
            &db,
            Some(&conversation.id),
            None,
            tx,
            0,
        )
        .await
        .unwrap();
    assert_eq!(approvals.load(Ordering::SeqCst), usize::from(!panel));
    assert_eq!(clicks.load(Ordering::SeqCst), 1);
    let messages = db.get_messages(&conversation.id).unwrap();
    assert!(!messages
        .iter()
        .flat_map(|m| &m.tool_calls)
        .any(|call| call.id == "truncated"));
    let saved = messages
        .iter()
        .flat_map(|m| m.tool_calls.iter())
        .find(|call| call.id == "call_1")
        .unwrap();
    let args: Value = serde_json::from_str(&saved.arguments).unwrap();
    assert_eq!(args["action"], "click");
    assert_eq!(args["target"]["kind"], "browser");
    assert!(args.get("control").is_none());
    assert!(saved.thought_signature.is_none());
}

#[test]
fn fast_panel_uses_visual_control_and_does_not_expose_a_second_execution_route() {
    let registry = crate::tools::default_tool_registry();
    #[cfg(not(any(
        feature = "headless-browser",
        all(windows, feature = "desktop-control")
    )))]
    let registry = {
        let mut registry = registry;
        registry.register(Box::new(Page::default()));
        registry
    };
    let executor = AgentExecutor::new(
        Box::new(TextModel::default()),
        registry,
        AgentConfig {
            request_kind: AgentRequestKind::FastComputerUse {
                minimum_reasoning: true,
            },
            ..Default::default()
        },
    );
    assert!(!executor.tools.contains("desktop_automation"));
    assert!(!executor.tools.contains("run_shell"));
    #[cfg(all(windows, feature = "desktop-control"))]
    assert!(executor.tools.contains("nexa_desktop"));
    #[cfg(not(all(windows, feature = "desktop-control")))]
    {
        assert!(executor.tools.contains("browser_session"));
        assert!(!executor.tools.contains("computer_control"));
    }
    let definitions = executor.tools.definitions();
    assert_eq!(definitions.len(), 1);
    assert_eq!(definitions[0].name, "computer_use");
}

#[cfg(all(windows, feature = "desktop-control"))]
#[tokio::test]
async fn fast_literal_open_observes_and_never_launches_behind_the_desktop() {
    check_literal_open(1).await;
}

#[cfg(all(windows, feature = "desktop-control"))]
#[tokio::test]
#[ignore = "local controller timing series, no application launch or external provider"]
async fn fast_literal_open_local_timing_series() {
    check_literal_open(30).await;
}

#[cfg(all(windows, feature = "desktop-control"))]
async fn check_literal_open(samples: usize) {
    use crate::tools::computer_use_tool::fast_live::Desktop;
    use std::time::Instant;
    struct Apps(
        Arc<AtomicUsize>,
        bool,
        Arc<Mutex<Option<Instant>>>,
        Arc<Desktop>,
    );
    #[async_trait]
    impl Tool for Apps {
        fn name(&self) -> &str {
            "nexa_desktop"
        }
        fn description(&self) -> &str {
            "Isolated app chooser"
        }
        // Native review binds even a frameless launch to a session id.
        // This fixture never samples the desktop or dispatches OS input.
        fn desktop_camera(&self, _scope: &str) -> Option<Arc<Desktop>> {
            Some(self.3.clone())
        }
        fn ownership_selector(&self) -> &str {
            "computer_control"
        }
        fn requires_confirmation(&self, _: &Value) -> bool {
            true
        }
        fn parameters_schema(&self) -> Value {
            use crate::live_analysis::fast_control;
            fast_control::desktop_definition(fast_control::definition(), true, true).parameters
        }
        fn is_read_only(&self, _: &Value) -> bool {
            false
        }
        async fn execute(
            &self,
            call: crate::tools::ToolExecutionContext<'_>,
        ) -> Result<ToolResult, CoreError> {
            let args: Value = serde_json::from_str(call.arguments).unwrap();
            let count = self.0.fetch_add(1, Ordering::SeqCst);
            let expected = match count {
                0 => json!({"action":"observe"}),
                1 => json!({"action":"press","frame":11,"key_sequence":"win"}),
                _ => panic!("A missing result cannot authorize another gesture"),
            };
            assert_eq!(args, expected);
            assert!(crate::tools::nexa_desktop::LOCAL_RECEIPT.with(|local| *local));
            *self.2.lock().unwrap() = Some(Instant::now());
            let mut output = ToolOutput::text("Isolated visible desktop");
            output.data = Some(if count == 0 {
                json!({"status":"inspection","frame":11,"fullDesktop":self.1,
                "evidence":{"delivery":"not_sent","uncertain":false}})
            } else {
                json!({"status":"input_delivered","frame":12,"sourceFrame":11,"baselineFrame":11,"fullDesktop":true,
                "inputEpochMatched":true,"startTransitionVerified":false,"screenChanged":false,
                "evidence":{"delivery":"delivered","effectObserved":false,"uncertain":true}})
            });
            Ok(ToolResult::from_output(call.call_id, false, output))
        }
    }
    let db = Database::open_memory().unwrap();
    for index in 0..samples + 3 {
        let follow_up = index == samples + 2;
        let allow = index != samples;
        let verified = index < samples || follow_up;
        let delivered = Arc::new(Mutex::new(None));
        let actions = Arc::new(AtomicUsize::new(0));
        let requests = Arc::new(Mutex::new(Vec::new()));
        let mut registry =
            ToolRegistry::new().with_computer_use_mode(crate::app_settings::ComputerUseMode::Fast);
        registry.register(Box::new(Apps(
            actions.clone(),
            verified,
            delivered.clone(),
            Arc::default(),
        )));
        let executor = AgentExecutor::new(
            Box::new(super::ToolSurfaceCapturingProvider {
                tool_names: requests.clone(),
                latest_user_texts: Default::default(),
            }),
            registry,
            AgentConfig {
                system_prompt: FAST_COMPUTER_USE_PROMPT.into(),
                model: Some("mock-model".into()),
                native_vision: Some(true),
                max_iterations: 5,
                require_tool_confirmation: true,
                tool_approval_mode: if allow {
                    ToolApprovalMode::Ask
                } else {
                    ToolApprovalMode::DenyAll
                },
                request_kind: AgentRequestKind::FastComputerUse {
                    minimum_reasoning: true,
                },
                ..Default::default()
            },
        )
        .with_approval_callback(Arc::new(|_| panic!("Nexa Mode must not wait for a prompt")));
        let conversation = db
            .create_conversation(&CreateConversationInput {
                provider: "fixture".into(),
                model: "mock-model".into(),
                system_prompt: None,
                collection_context: None,
                project_id: None,
                persona_id: None,
            })
            .unwrap();
        let (tx, mut rx) = mpsc::channel(256);
        let started = Instant::now();
        let outcome = executor
            .run(
                vec![],
                vec![ContentPart::Text {
                    text: if follow_up {
                        "打开计算器，看看当前结果"
                    } else {
                        "打开计算器"
                    }
                    .into(),
                }],
                &db,
                Some(&conversation.id),
                None,
                tx,
                0,
            )
            .await;
        let mut receipts = Vec::new();
        while let Ok(item) = rx.try_recv() {
            if let AgentEvent::ToolRunCompleted { run } = item {
                receipts.push((
                    run.status,
                    run.is_error,
                    run.artifacts.as_ref().map(|a| a["code"].clone()),
                    run.artifacts.as_ref().map(|a| a["data"]["status"].clone()),
                ));
            }
        }
        let count = actions.load(Ordering::SeqCst);
        assert_eq!(
            count,
            if !allow {
                0
            } else if verified {
                2
            } else {
                1
            },
            "{index}: {receipts:?}"
        );
        if let Ok(answer) = outcome {
            assert!(!answer.text_content().contains("切换到目标应用"));
        }
        if samples > 1 && allow {
            println!(
                "bar_fixture index={index} elapsed_ms={}",
                started.elapsed().as_millis()
            );
        }
    }
}

#[cfg(all(windows, feature = "desktop-control"))]
#[tokio::test]
async fn control_task_default_keeps_working_in_one_turn_after_verified_progress() {
    // No opt-in grant or external service. The scripted actor proposes
    // two premature answers after the first gesture. Both actions must complete
    // in the same run and against the latest native receipt.
    struct Actor(
        Arc<AtomicUsize>,
        Arc<AtomicUsize>,
        Arc<Mutex<Vec<String>>>,
        AtomicUsize,
    );
    #[async_trait]
    impl LlmProvider for Actor {
        fn name(&self) -> &str {
            "workflow-fixture"
        }
        async fn list_models(&self) -> Result<Vec<String>, CoreError> {
            Ok(vec!["mock-model".into()])
        }
        async fn health_check(&self) -> Result<(), CoreError> {
            Ok(())
        }
        async fn complete(&self, _: &CompletionRequest) -> Result<CompletionResponse, CoreError> {
            unreachable!()
        }
        async fn stream_events(
            &self,
            request: &CompletionRequest,
        ) -> Result<BoxStream<'_, crate::llm::ProviderStreamEvent>, CoreError> {
            let n = self.0.fetch_add(1, Ordering::SeqCst);
            let frame = self.1.load(Ordering::SeqCst);
            assert!(frame > 0, "a local read should precede the model");
            if n == 1 {
                self.3.store(frame, Ordering::SeqCst);
            }
            if n == 3 {
                assert!(
                    frame > self.3.swap(0, Ordering::SeqCst),
                    "refresh before resuming"
                );
                *self.2.lock().unwrap() = request
                    .messages
                    .iter()
                    .filter(|m| m.role == crate::llm::Role::User)
                    .map(|m| m.text_content())
                    .collect();
            }
            let args = match n {
                0 => Some(json!({"action":"scroll","frame":frame,"x":400,"y":500,"scroll_y":2})),
                3 => Some(json!({"action":"move","frame":frame,"x":450,"y":510})),
                _ => None,
            };
            let chunk = StreamChunk {
                delta: if args.is_some() {
                    String::new()
                } else if matches!(n, 1 | 2) {
                    "First step only.".into()
                } else {
                    "All requested navigation completed.".into()
                },
                tool_call_delta: args.map(|a| ToolCallDelta {
                    id: format!("nav-{n}"),
                    name: Some("computer_use".into()),
                    arguments_delta: a.to_string().into(),
                    index: Some(0),
                    thought_signature: None,
                }),
                finish_reason: Some(FinishReason::Stop),
                thinking_delta: None,
                usage: None,
            };
            crate::llm::provider_events_from_chunk_stream(Box::pin(stream::iter(vec![Ok(chunk)])))
        }
    }
    struct Screen(Arc<AtomicUsize>, Arc<Mutex<Vec<String>>>);
    #[async_trait]
    impl Tool for Screen {
        fn name(&self) -> &str {
            "nexa_desktop"
        }
        fn description(&self) -> &str {
            "Isolated test desktop"
        }
        fn ownership_selector(&self) -> &str {
            "computer_control"
        }
        fn parameters_schema(&self) -> Value {
            use crate::live_analysis::fast_control;
            fast_control::desktop_definition(fast_control::definition(), false, true).parameters
        }
        fn is_read_only(&self, a: &Value) -> bool {
            a["action"] == "observe"
        }
        async fn execute(
            &self,
            ctx: crate::tools::ToolExecutionContext<'_>,
        ) -> Result<ToolResult, CoreError> {
            let a: Value = serde_json::from_str(ctx.arguments).unwrap();
            let old = self.0.fetch_add(1, Ordering::SeqCst);
            let action = a["action"].as_str().unwrap();
            let inspect = action == "observe";
            if !inspect {
                assert_eq!(a["frame"], old);
                self.1.lock().unwrap().push(action.into());
            }
            let mut out = ToolOutput::text("fixture receipt");
            out.data = Some(
                json!({"status":if inspect{"inspection"}else{"input_delivered"},
                "frame":old+1,"sourceFrame":old,"baselineFrame":old,"captureMs":1,"fullDesktop":true,
                "screenChanged":action!="move","targetRegionChanged":action=="scroll","inputEpochMatched":true,"sameReceiver":true,
                "sameView":true,"foregroundChanged":false,
                "taskCheck":if action=="move"{Some("cursor_at_target")}else{None},
                "pointerDispatch":{"action":action,"requestedDelivered":!inspect,"incompleteBatch":false},
                "evidence":{"delivery":if inspect{"not_sent"}else{"delivered"},"uncertain":false,
                    "effectObserved":!inspect,"effectVerified":false}}),
            );
            out.llm_content = format!("FRAME {}", old + 1);
            out.attachments.push(crate::tools::ToolOutputAttachment {
                name:format!("desktop-{}.png",old+1),mime_type:"image/png".into(),
                data:json!({"base64":"iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII="})
            });
            Ok(ToolResult::from_output(ctx.call_id, false, out))
        }
    }
    let db = Database::open_memory().unwrap();
    let chat = "fast-control-nav";
    db.conn().execute_batch("INSERT INTO conversations(id,provider,model) VALUES('fast-control-nav','fixture','mock-model');
        INSERT INTO messages(id,conversation_id,role,content,artifacts_json,sort_order)
        VALUES('u','fast-control-nav','user','scroll down then move to May','{\"kind\":\"fastComputerUse\"}',0);
        INSERT INTO conversation_turns(id,conversation_id,user_message_id) VALUES('t','fast-control-nav','u');
        INSERT INTO agent_task_runs(id,turn_id,conversation_id,user_message_id,model,provider,status)
        VALUES('r','t','fast-control-nav','u','mock-model','fixture','running');").unwrap();
    let frame = Arc::new(AtomicUsize::new(0));
    let gestures = Arc::new(Mutex::new(Vec::new()));
    let samples = Arc::new(AtomicUsize::new(0));
    let mut tools =
        ToolRegistry::new().with_computer_use_mode(crate::app_settings::ComputerUseMode::Fast);
    tools.register(Box::new(Screen(frame.clone(), gestures.clone())));
    let user_context = Arc::new(Mutex::new(Vec::new()));
    let executor = AgentExecutor::new(
        Box::new(Actor(
            samples.clone(),
            frame.clone(),
            user_context.clone(),
            AtomicUsize::new(0),
        )),
        tools,
        AgentConfig {
            model: Some("mock-model".into()),
            system_prompt: FAST_COMPUTER_USE_PROMPT.into(),
            native_vision: Some(true),
            request_kind: AgentRequestKind::FastComputerUse {
                minimum_reasoning: false,
            },
            tool_approval_mode: ToolApprovalMode::AllowAll,
            max_iterations: 10,
            ..Default::default()
        },
    );
    let (tx, _rx) = mpsc::channel(512);
    let reply = executor
        .run(
            vec![],
            vec![ContentPart::Text {
                text: "scroll down then move to May".into(),
            }],
            &db,
            Some(chat),
            Some("t"),
            tx,
            1,
        )
        .await
        .unwrap();
    assert_eq!(*gestures.lock().unwrap(), ["scroll", "move"]);
    assert!(!reply.text_content().contains("First step only."));
    assert_eq!(
        db.control_note(chat, "t").unwrap().unwrap().task.position(),
        2
    );
    assert_eq!(
        db.conn()
            .query_row("SELECT count(*) FROM control_workflows", [], |r| r
                .get::<_, i64>(0))
            .unwrap(),
        0
    );
    println!("control_task_default steps=2 requests=1 workflow_grants=0 early_answers_withheld=2 model_fixture_samples={}",samples.load(Ordering::SeqCst));

    // Simulate an interruption after only the first receipt. Even with
    // empty model history, continuation must restore the exact user target,
    // observe again and avoid replaying the first operation.
    let mut prior = crate::control_history::Note {
        task: crate::control_history::task::Checklist::start("scroll down then move to May"),
        ..Default::default()
    };
    prior.task.observe(
        &json!({"action":"scroll"}),
        &json!({"data":{
            "inputEpochMatched":true,"targetRegionChanged":true,
            "evidence":{"delivery":"delivered","uncertain":false,"effectObserved":true}
        }}),
        false,
    );
    db.save_control_note(chat, "t", &prior).unwrap();
    db.finish_agent_task_run("r", "completed", None, None, None)
        .unwrap();
    db.conn().execute_batch("INSERT INTO messages(id,conversation_id,role,content,artifacts_json,sort_order)
        VALUES('u2','fast-control-nav','user','continue','{\"kind\":\"fastComputerUse\"}',100);
        INSERT INTO conversation_turns(id,conversation_id,user_message_id) VALUES('t2','fast-control-nav','u2');
        INSERT INTO agent_task_runs(id,turn_id,conversation_id,user_message_id,model,provider,status)
        VALUES('r2','t2','fast-control-nav','u2','mock-model','fixture','running');").unwrap();
    frame.store(0, Ordering::SeqCst);
    samples.store(3, Ordering::SeqCst);
    gestures.lock().unwrap().clear();
    user_context.lock().unwrap().clear();
    let (tx, _rx) = mpsc::channel(512);
    executor
        .run(
            vec![],
            vec![ContentPart::Text {
                text: "continue".into(),
            }],
            &db,
            Some(chat),
            Some("t2"),
            tx,
            101,
        )
        .await
        .unwrap();
    assert_eq!(*gestures.lock().unwrap(), ["move"]);
    assert!(user_context
        .lock()
        .unwrap()
        .iter()
        .any(|text| text.contains("scroll down then move to May")
            && text.contains("Continue from operation 2")));
}

#[cfg(all(windows, feature = "desktop-control"))]
#[tokio::test]
async fn control_task_screen_goal_keeps_navigating_and_checks_the_box_receipt() {
    // A real fast executor and panel plan with a deterministic provider
    // and a private test surface. There is no gesture checklist or grant.
    // These pixels belong to Screen, not the Windows session running the
    // suite. Keep its input generation stable for each simulated turn.
    use crate::tools::computer_input::with_handoff_epoch;
    const WORDS: &str = "帮我打开控制台查一下套餐还剩多少额度，并用方框标出余量";
    const CURRENT: &str = "我已经打开了一个标签页，想查本月账单状态";
    use crate::tools::computer_use_tool::fast_live::Desktop;
    struct Actor(Arc<AtomicUsize>, Arc<Mutex<Vec<String>>>, &'static str);
    #[async_trait]
    impl LlmProvider for Actor {
        fn name(&self) -> &str {
            "screen-goal-fixture"
        }
        async fn list_models(&self) -> Result<Vec<String>, CoreError> {
            Ok(vec!["mock-model".into()])
        }
        async fn health_check(&self) -> Result<(), CoreError> {
            Ok(())
        }
        async fn complete(&self, _: &CompletionRequest) -> Result<CompletionResponse, CoreError> {
            unreachable!()
        }
        async fn stream_events(
            &self,
            request: &CompletionRequest,
        ) -> Result<BoxStream<'_, crate::llm::ProviderStreamEvent>, CoreError> {
            let frame = self.1.lock().unwrap().len();
            let index = self.0.fetch_add(1, Ordering::SeqCst) + 1;
            assert!(
                frame > 0,
                "do not spend a provider request asking to see the tab"
            );
            if index == 1 {
                assert!(request.messages.iter().any(|m| m.has_images()));
            }
            let (args, reply) = match self.2 {
                "stall" => {
                    assert!(index <= 3, "unchanged state cannot earn unlimited retries");
                    (
                        None,
                        match index {
                            1 => "好的，我先看一下当前标签页，稍后告诉你。",
                            2 => "我这就去帮您查询。",
                            _ => "要我继续查询吗？",
                        },
                    )
                }
                "resume" => {
                    assert!(request
                        .messages
                        .iter()
                        .any(|m| m.role == Role::User && m.text_content().contains(CURRENT)));
                    assert!(!request
                        .messages
                        .iter()
                        .any(|m| m.text_content().contains("stale answer")));
                    let tools = request.tools.as_deref().unwrap();
                    assert_eq!(tools.len(), 1);
                    let actions = tools[0].parameters["properties"]["action"]["enum"]
                        .as_array()
                        .unwrap();
                    assert!(!actions
                        .iter()
                        .any(|a| a == "type" || a == "press" || a == "switch_app"));
                    match index {
                        1 => (
                            Some(json!({"action":"click","frame":frame,"x":470,"y":250})),
                            "",
                        ),
                        2 => {
                            assert_eq!(self.1.lock().unwrap().as_slice(), ["observe", "click"]);
                            (None, "账单状态为已结清。")
                        }
                        _ => panic!("a real result must end the turn"),
                    }
                }
                "unbound" => panic!("an unbound nudge must not be sent to the model"),
                _ => match index {
                    1 => (
                        Some(json!({"action":"click","frame":frame,"x":80,"y":155})),
                        "",
                    ),
                    2 => (None, "已打开控制台。"),
                    3 => (
                        Some(json!({"action":"click","frame":frame,"x":470,"y":250})),
                        "",
                    ),
                    4 => (None, "找到 Qwen3.8 的入口。"),
                    5 => (
                        Some(json!({"action":"click","frame":frame,"x":880,"y":500})),
                        "",
                    ),
                    6 => (None, "剩余额度为 120 次。"),
                    7 => (
                        Some(
                            json!({"action":"highlight","frame":frame,"x":612,"y":400,"highlight_style":"box"}),
                        ),
                        "",
                    ),
                    8 => (None, "还剩 120 次，已用方框标注。"),
                    _ => panic!("unexpected model replay after the completed goal"),
                },
            };
            if args.is_some() {
                assert!(request
                    .tools
                    .as_ref()
                    .is_some_and(|tools| tools.iter().any(|t| t.name == "computer_use")));
            }
            let chunk = StreamChunk {
                delta: reply.into(),
                tool_call_delta: args.map(|a| ToolCallDelta {
                    id: format!("screen-{index}"),
                    name: Some("computer_use".into()),
                    arguments_delta: a.to_string().into(),
                    index: Some(0),
                    thought_signature: None,
                }),
                finish_reason: Some(FinishReason::Stop),
                thinking_delta: None,
                usage: None,
            };
            crate::llm::provider_events_from_chunk_stream(Box::pin(stream::iter(vec![Ok(chunk)])))
        }
    }
    struct Screen(Arc<Mutex<Vec<String>>>, Arc<Desktop>, &'static str);
    #[async_trait]
    impl Tool for Screen {
        fn name(&self) -> &str {
            "nexa_desktop"
        }
        fn description(&self) -> &str {
            "Isolated console"
        }
        fn desktop_camera(&self, _: &str) -> Option<Arc<Desktop>> {
            Some(self.1.clone())
        }
        fn ownership_selector(&self) -> &str {
            "computer_control"
        }
        fn parameters_schema(&self) -> Value {
            use crate::live_analysis::fast_control;
            fast_control::desktop_definition(fast_control::definition(), false, true).parameters
        }
        fn is_read_only(&self, args: &Value) -> bool {
            args["action"] != "click"
        }
        async fn execute(
            &self,
            ctx: crate::tools::ToolExecutionContext<'_>,
        ) -> Result<ToolResult, CoreError> {
            let args: Value = serde_json::from_str(ctx.arguments).unwrap();
            let mut steps = self.0.lock().unwrap();
            let action = args["action"].as_str().unwrap();
            let n = steps.len();
            if n == 0 {
                assert!(crate::tools::nexa_desktop::RECOVERY_VIEW.with(|v| *v));
                assert!(!crate::tools::nexa_desktop::LOCAL_RECEIPT.with(|v| *v));
                assert!(
                    crate::tools::nexa_desktop::HINT_QUERY.with(|q| q.as_deref() == Some(self.2))
                );
            }
            if action != "observe" {
                assert_eq!(args["frame"], n, "{args}");
            }
            let page = steps.iter().filter(|a| a.as_str() == "click").count()
                + usize::from(action == "click");
            let mut output = ToolOutput::text("fixture");
            let inspect = action == "observe";
            output.data = Some(if action == "highlight" {
                assert_eq!(args["highlight_style"], "box");
                json!({"frame":n,"status":"guide_shown","guideCount":1,
                    "evidence":{"delivery":"not_sent","uncertain":false}})
            } else {
                self.1.publish_test_frame((n + 1) as u64);
                output.llm_content = format!(
                    "FRAME {} {} Host observation\n{}",
                    n + 1,
                    if self.2 == CURRENT {
                        ["账单详情", "账单状态为已结清"][page]
                    } else {
                        ["Browser", "Dashboard", "Plan", "Remaining 120"][page]
                    },
                    json!({"frame":n+1, "controlCount":1, "controlHints":[{"match":"details","x":470,"y":250}]})
                );
                output.attachments.push(crate::tools::ToolOutputAttachment {
                    name: format!("desktop-{}.png", n + 1),
                    mime_type: "image/png".into(),
                    data: json!({"base64":"iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII="}),
                });
                json!({"frame":n+1,"captureMs":2,"status":if inspect{"inspection"}else{"input_delivered"},
                    "sourceFrame":n,"baselineFrame":n,"fullDesktop":true,"screenChanged":true,
                    "targetRegionChanged":true,"sameReceiver":true,"inputEpochMatched":true,
                    "controlCount":1,"controlHints":[{"match":"details","x":470,"y":250}],
                    "evidence":{"delivery":if inspect{"not_sent"}else{"delivered"},"effectObserved":!inspect,
                        "effectVerified":false,"uncertain":false}})
            });
            steps.push(action.to_owned());
            Ok(ToolResult::from_output(ctx.call_id, false, output))
        }
    }
    let db = Database::open_memory().unwrap();
    let chat = "fast-control-console";
    db.conn().execute_batch("INSERT INTO conversations(id,provider,model) VALUES('fast-control-console','fixture','mock-model');
        INSERT INTO messages(id,conversation_id,role,content,artifacts_json,sort_order)
        VALUES('u','fast-control-console','user','fixture','{\"kind\":\"fastComputerUse\"}',0);
        INSERT INTO conversation_turns(id,conversation_id,user_message_id) VALUES('t','fast-control-console','u');
        INSERT INTO agent_task_runs(id,turn_id,conversation_id,user_message_id,model,provider,status)
        VALUES('r','t','fast-control-console','u','mock-model','fixture','running');").unwrap();
    let gestures = Arc::new(Mutex::new(Vec::new()));
    let samples = Arc::new(AtomicUsize::new(0));
    let mut tools =
        ToolRegistry::new().with_computer_use_mode(crate::app_settings::ComputerUseMode::Fast);
    tools.register(Box::new(Screen(gestures.clone(), Arc::default(), WORDS)));
    let executor = AgentExecutor::new(
        Box::new(Actor(samples.clone(), gestures.clone(), "open")),
        tools,
        AgentConfig {
            model: Some("mock-model".into()),
            system_prompt: format!("{FAST_COMPUTER_USE_PROMPT}\nUse concise replies."),
            native_vision: Some(true),
            request_kind: AgentRequestKind::FastComputerUse {
                minimum_reasoning: false,
            },
            panel_plan: Some(
                crate::nexa_mode::hybrid::Plan::resolve(&db, WORDS, "auto", None).unwrap(),
            ),
            tool_approval_mode: ToolApprovalMode::AllowAll,
            max_iterations: 12,
            ..Default::default()
        },
    );
    let (tx, mut rx) = mpsc::channel(1024);
    let result = with_handoff_epoch(
        100,
        executor.run(
            vec![],
            vec![ContentPart::Text { text: WORDS.into() }],
            &db,
            Some(chat),
            Some("t"),
            tx,
            1,
        ),
    )
    .await
    .unwrap();
    assert_eq!(
        *gestures.lock().unwrap(),
        ["observe", "click", "click", "click", "highlight"]
    );
    assert_eq!(samples.load(Ordering::SeqCst), 8);
    assert_eq!(result.text_content(), "还剩 120 次，已用方框标注。");
    while let Ok(event) = rx.try_recv() {
        if let AgentEvent::TextDelta { delta } = event {
            assert!(!delta.contains("已打开控制台") && !delta.contains("Qwen3.8"));
        }
    }

    // The next three runs use the real note store and launch rows. The
    // second has only a short follow-up and a stale assistant message.
    let db = Database::open_memory().unwrap();
    db.conn()
        .execute(
            "INSERT INTO conversations(id,provider,model) VALUES(?1,'fixture','mock-model')",
            [chat],
        )
        .unwrap();
    for (i, (phase, words)) in [
        ("stall", CURRENT),
        ("resume", "那你查一下"),
        ("unbound", "那你查一下"),
    ]
    .into_iter()
    .enumerate()
    {
        let turn = format!("turn-{i}");
        let run = format!("run-{i}");
        let user = format!("user-{i}");
        let order = 100 * i as i64;
        db.conn()
            .execute(
                "INSERT INTO messages(id,conversation_id,role,content,artifacts_json,sort_order)
            VALUES(?1,?2,'user',?3,'{\"kind\":\"fastComputerUse\"}',?4)",
                rusqlite::params![user, chat, words, order],
            )
            .unwrap();
        db.conn().execute("INSERT INTO conversation_turns(id,conversation_id,user_message_id) VALUES(?1,?2,?3)",
            rusqlite::params![turn,chat,user]).unwrap();
        db.conn().execute("INSERT INTO agent_task_runs(id,turn_id,conversation_id,user_message_id,model,provider,status)
            VALUES(?1,?2,?3,?4,'mock-model','fixture','running')",rusqlite::params![run,turn,chat,user]).unwrap();
        gestures.lock().unwrap().clear();
        samples.store(0, Ordering::SeqCst);
        let mut tools =
            ToolRegistry::new().with_computer_use_mode(crate::app_settings::ComputerUseMode::Fast);
        tools.register(Box::new(Screen(gestures.clone(), Arc::default(), CURRENT)));
        let executor = AgentExecutor::new(
            Box::new(Actor(samples.clone(), gestures.clone(), phase)),
            tools,
            AgentConfig {
                model: Some("mock-model".into()),
                system_prompt: FAST_COMPUTER_USE_PROMPT.into(),
                native_vision: Some(true),
                request_kind: AgentRequestKind::FastComputerUse {
                    minimum_reasoning: true,
                },
                panel_plan: Some(
                    crate::nexa_mode::hybrid::Plan::resolve(&db, words, "auto", None).unwrap(),
                ),
                tool_approval_mode: ToolApprovalMode::AllowAll,
                max_iterations: 8,
                ..Default::default()
            },
        );
        let (tx, _rx) = mpsc::channel(512);
        let result = with_handoff_epoch(
            101 + i as u64,
            executor.run(
                vec![Message::text(Role::Assistant, "stale answer")],
                vec![ContentPart::Text { text: words.into() }],
                &db,
                Some(chat),
                Some(&turn),
                tx,
                order + 1,
            ),
        )
        .await
        .unwrap();
        let answer = result.text_content();
        match phase {
            "stall" => {
                assert!(answer.contains("暂停"), "{answer}");
                assert_eq!(*gestures.lock().unwrap(), ["observe"]);
                assert_eq!(samples.load(Ordering::SeqCst), 3);
            }
            "resume" => {
                assert_eq!(answer, "账单状态为已结清。");
                assert_eq!(*gestures.lock().unwrap(), ["observe", "click"]);
                assert_eq!(samples.load(Ordering::SeqCst), 2);
            }
            _ => {
                assert!(answer.contains("哪一项"), "{answer}");
                assert!(gestures.lock().unwrap().is_empty());
                assert_eq!(samples.load(Ordering::SeqCst), 0);
            }
        }
        db.finish_agent_task_run(&run, "completed", None, None, None)
            .unwrap();
    }
}

#[cfg(all(windows, feature = "desktop-control"))]
#[tokio::test]
async fn fast_computer_use_only_observes_when_the_model_requests_it() {
    struct Screen(Arc<Mutex<Vec<Value>>>);

    #[async_trait]
    impl Tool for Screen {
        fn name(&self) -> &str {
            "nexa_desktop"
        }
        fn description(&self) -> &str {
            "In-memory test desktop"
        }
        fn parameters_schema(&self) -> Value {
            use crate::live_analysis::fast_control;
            fast_control::desktop_definition(fast_control::definition(), false, true).parameters
        }
        fn is_read_only(&self, args: &Value) -> bool {
            matches!(args["action"].as_str(), Some("observe" | "look"))
        }
        async fn execute(
            &self,
            call: crate::tools::ToolExecutionContext<'_>,
        ) -> Result<ToolResult, CoreError> {
            let args: Value = serde_json::from_str(call.arguments).unwrap();
            let frame = match args["action"].as_str() {
                Some("look") => 88,
                _ => panic!("unexpected desktop input"),
            };
            assert!(!crate::tools::nexa_desktop::LOCAL_RECEIPT.with(|local| *local));
            self.0.lock().unwrap().push(args);
            let mut output = ToolOutput::text("Desktop observation");
            output.llm_content = format!("FRAME {frame}");
            output.data = Some(json!({"frame":frame, "screenChanged":true}));
            output.attachments.push(crate::tools::ToolOutputAttachment {
                name: format!("desktop-{frame}.png"),
                mime_type: "image/png".into(),
                data: json!({"base64":"iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII="}),
            });
            Ok(ToolResult::from_output(call.call_id, false, output))
        }
    }

    let actions = Arc::new(Mutex::new(Vec::new()));
    let mut registry =
        ToolRegistry::new().with_computer_use_mode(crate::app_settings::ComputerUseMode::Fast);
    registry.register(Box::new(Screen(actions.clone())));
    let requests = Arc::new(Mutex::new(Vec::new()));
    let inspect = json!({"action":"look","view":"active"});
    let executor = AgentExecutor::new(
        Box::new(CapturingScriptedProvider {
            stream_calls: Arc::new(AtomicUsize::new(0)),
            requests: requests.clone(),
            first_chunks: vec![StreamChunk {
                delta: String::new(),
                tool_call_delta: Some(ToolCallDelta {
                    id: "model_inspect".into(),
                    name: Some("computer_use".into()),
                    arguments_delta: inspect.to_string().into(),
                    index: Some(0),
                    thought_signature: None,
                }),
                finish_reason: Some(FinishReason::Stop),
                usage: None,
                thinking_delta: None,
            }],
            final_answer: "没有看到要关闭的标签页。",
        }),
        registry,
        AgentConfig {
            system_prompt: FAST_COMPUTER_USE_PROMPT.into(),
            model: Some("mock-model".into()),
            native_vision: Some(true),
            max_iterations: 5,
            tool_approval_mode: ToolApprovalMode::AllowAll,
            request_kind: AgentRequestKind::FastComputerUse {
                minimum_reasoning: true,
            },
            ..Default::default()
        },
    );
    let db = Database::open_memory().unwrap();
    let conversation = db
        .create_conversation(&CreateConversationInput {
            provider: "fixture".into(),
            model: "mock-model".into(),
            system_prompt: None,
            collection_context: None,
            project_id: None,
            persona_id: None,
        })
        .unwrap();
    let (tx, _rx) = mpsc::channel(256);
    let request = "帮我把当前这个 Tab 关掉。";
    executor
        .run(
            vec![],
            vec![ContentPart::Text {
                text: request.into(),
            }],
            &db,
            Some(&conversation.id),
            None,
            tx,
            0,
        )
        .await
        .unwrap();
    assert_eq!(*actions.lock().unwrap(), [inspect]);
    let requests = requests.lock().unwrap();
    assert_eq!(requests.len(), 2);
    assert!(requests[0]
        .iter()
        .any(|(role, text)| *role == Role::User && text == request));
    assert!(requests[0].iter().all(|(role, _)| *role != Role::Tool));
    assert!(requests[0]
        .iter()
        .all(|(_, text)| !text.contains("FRAME 88")));
    assert!(requests[1]
        .iter()
        .any(|(_, text)| text.contains("FRAME 88")));
    assert!(requests[1]
        .iter()
        .any(|(_, text)| text.contains("desktop-88.png")));
    let receipts: Vec<_> = db
        .get_messages(&conversation.id)
        .unwrap()
        .into_iter()
        .filter(|m| m.role == Role::Tool)
        .collect();
    assert_eq!(receipts.len(), 1);
    assert_eq!(receipts[0].tool_call_id.as_deref(), Some("model_inspect"));
    assert!(!serde_json::to_string(&receipts)
        .unwrap()
        .contains("iVBORw0K"));
}

#[tokio::test]
async fn fast_local_replies_use_normal_transcript_but_no_network_or_input() {
    use super::ToolSurfaceCapturingProvider;
    let db = Database::open_memory().unwrap();
    for (text, expected, system) in [
        ("一加一等于几", "2", FAST_COMPUTER_USE_PROMPT),
        ("4.5小时等于多少分钟？", "270分钟", FAST_PHONE_PROMPT),
        ("(7+5)*9", "108", FAST_COMPUTER_USE_PROMPT),
        (
            "是否能够听到我说话？",
            "收到了，我在。",
            FAST_COMPUTER_USE_PROMPT,
        ),
        ("你听到我说话吗?", "收到了，我在。", FAST_PHONE_PROMPT),
    ] {
        let samples = Arc::new(Mutex::new(Vec::new()));
        let executor = AgentExecutor::new(
            Box::new(ToolSurfaceCapturingProvider {
                tool_names: samples.clone(),
                latest_user_texts: Default::default(),
            }),
            ToolRegistry::new(),
            AgentConfig {
                model: Some("mock-model".into()),
                system_prompt: system.into(),
                execution_mode: if text.contains("听到") {
                    AgentExecutionMode::Plan
                } else {
                    AgentExecutionMode::Normal
                },
                request_kind: AgentRequestKind::FastComputerUse {
                    minimum_reasoning: true,
                },
                ..Default::default()
            },
        );
        let conversation = db
            .create_conversation(&CreateConversationInput {
                provider: "fixture".into(),
                model: "mock-model".into(),
                system_prompt: None,
                collection_context: None,
                project_id: None,
                persona_id: None,
            })
            .unwrap();
        let (tx, mut rx) = mpsc::channel(256);
        let result = executor
            .run(
                Vec::new(),
                vec![ContentPart::Text { text: text.into() }],
                &db,
                Some(&conversation.id),
                None,
                tx,
                0,
            )
            .await
            .unwrap();
        assert!(samples.lock().unwrap().is_empty());
        assert_eq!(result.text_content(), expected);
        let mut reply = String::new();
        while let Ok(e) = rx.try_recv() {
            match e {
                AgentEvent::TextDelta { delta } => reply.push_str(&delta),
                AgentEvent::ToolRunStarted { .. } => panic!("Unexpected tool"),
                _ => {}
            }
        }
        assert_eq!(reply, expected);
        assert_eq!(
            db.get_messages(&conversation.id)
                .unwrap()
                .into_iter()
                .filter(|m| m.role == Role::Assistant && m.content == expected)
                .count(),
            1
        );
    }
}

#[cfg(all(windows, feature = "desktop-control"))]
#[tokio::test]
async fn fast_visible_request_observes_without_prompts_and_respects_deny_all() {
    use crate::tools::computer_use_tool::fast_live::Desktop;
    struct Screen(Arc<AtomicUsize>, Arc<Desktop>);
    #[async_trait]
    impl Tool for Screen {
        fn name(&self) -> &str {
            "nexa_desktop"
        }
        fn description(&self) -> &str {
            "Isolated view"
        }
        fn ownership_selector(&self) -> &str {
            "computer_control"
        }
        fn parameters_schema(&self) -> Value {
            use crate::live_analysis::fast_control;
            fast_control::desktop_definition(fast_control::definition(), false, true).parameters
        }
        fn is_read_only(&self, args: &Value) -> bool {
            args["action"] == "observe"
        }
        fn requires_confirmation(&self, _: &Value) -> bool {
            true
        }
        fn desktop_camera(&self, _: &str) -> Option<Arc<Desktop>> {
            Some(self.1.clone())
        }
        async fn execute(
            &self,
            ctx: crate::tools::ToolExecutionContext<'_>,
        ) -> Result<ToolResult, CoreError> {
            let arguments: Value = serde_json::from_str(ctx.arguments).unwrap();
            let step = self.0.fetch_add(1, Ordering::SeqCst);
            if step == 1 {
                assert_eq!(
                    arguments,
                    json!({"action":"press","frame":5,"key_sequence":"alt+tab"})
                );
                let mut output = ToolOutput::text("Switched in fixture");
                output.data = Some(json!({"frame":6,"sourceFrame":5,"status":"window_switched",
                    "foregroundVerified":true,"inputEpochMatched":true,"screenChanged":true,
                    "evidence":{"delivery":"delivered","effectObserved":true,"effectVerified":true,"uncertain":false}}));
                return Ok(ToolResult::from_output(ctx.call_id, false, output));
            }
            assert_eq!(step, 0);
            assert_eq!(arguments, json!({"action":"observe"}));
            let mut output = ToolOutput::text("Observed test image");
            output.llm_content = "FRAME 5".to_owned();
            output.data = Some(json!({"frame":5,"status":"inspection","screenChanged":true,
                "evidence":{"delivery":"not_sent","uncertain":false}}));
            Ok(ToolResult::from_output(ctx.call_id, false, output))
        }
    }
    let db = Database::open_memory().unwrap();
    for (approved, prompt, navigation) in [
        (true, "看一下当前窗口，有什么？", false),
        (false, "看一下当前窗口，有什么？", false),
        (true, "切换到上一个窗口", true),
        (false, "切换到上一个窗口", true),
    ] {
        let actions = Arc::new(AtomicUsize::new(0));
        let requests = Arc::new(Mutex::new(Vec::new()));
        let mut registry =
            ToolRegistry::new().with_computer_use_mode(crate::app_settings::ComputerUseMode::Fast);
        registry.register(Box::new(Screen(actions.clone(), Arc::default())));
        let executor = AgentExecutor::new(
            Box::new(super::ToolSurfaceCapturingProvider {
                tool_names: requests.clone(),
                latest_user_texts: Default::default(),
            }),
            registry,
            AgentConfig {
                model: Some("mock-model".into()),
                system_prompt: FAST_COMPUTER_USE_PROMPT.into(),
                native_vision: Some(true),
                max_iterations: 4,
                require_tool_confirmation: true,
                tool_approval_mode: if approved {
                    ToolApprovalMode::Ask
                } else {
                    ToolApprovalMode::DenyAll
                },
                request_kind: AgentRequestKind::FastComputerUse {
                    minimum_reasoning: true,
                },
                ..Default::default()
            },
        )
        .with_approval_callback(Arc::new(|_| panic!("Nexa Mode must not wait for a prompt")));
        let conversation = db
            .create_conversation(&CreateConversationInput {
                provider: "fixture".into(),
                model: "mock-model".into(),
                system_prompt: None,
                collection_context: None,
                project_id: None,
                persona_id: None,
            })
            .unwrap();
        let (tx, _rx) = mpsc::channel(256);
        let answer = executor
            .run(
                Vec::new(),
                vec![ContentPart::Text {
                    text: prompt.into(),
                }],
                &db,
                Some(&conversation.id),
                None,
                tx,
                0,
            )
            .await;
        assert_eq!(
            actions.load(Ordering::SeqCst),
            usize::from(approved) * (1 + usize::from(navigation))
        );
        if navigation && approved {
            assert!(requests.lock().unwrap().is_empty());
            assert!(answer.unwrap().text_content().contains("已切换窗口"));
        } else if approved {
            assert!(!requests.lock().unwrap().is_empty());
        }
    }
}

#[test]
fn fast_brief_answer_has_no_control_adapters_even_for_malformed_requests() {
    let executor = AgentExecutor::new(
        Box::new(TextModel::default()),
        crate::tools::default_tool_registry(),
        AgentConfig {
            request_kind: AgentRequestKind::FastAnswer,
            ..Default::default()
        },
    );
    assert!(executor.tools.definitions().is_empty());
    for name in [
        "computer_use",
        "nexa_desktop",
        "computer_control",
        "computer_observe",
        "phone_control",
        "run_shell",
    ] {
        assert!(!executor.tools.contains(name));
    }
}

#[tokio::test]
async fn fast_phone_button_routes_through_real_observation_and_highlight_without_model_or_tap() {
    use crate::tools::phone_control_tool::{PhoneControlHost, PhoneControlTool};
    struct Device(Arc<AtomicUsize>, bool, bool);
    #[async_trait]
    impl PhoneControlHost for Device {
        fn local_only(&self) -> bool {
            self.2
        }
        fn guidance_only(&self) -> bool {
            self.1
        }
        async fn control(
            &self,
            _: &str,
            args: Value,
            _: tokio_util::sync::CancellationToken,
        ) -> Result<Value, CoreError> {
            assert_eq!(args["deviceId"], "local");
            match self.0.fetch_add(1, Ordering::SeqCst) {
                0 => {
                    assert_eq!(args["action"], "observe");
                    Ok(
                        json!({"observationId":"local-13","packageName":"org.example","nodes":[
                       {"class":"android.widget.Button","nodeId":2,"text":"导出","clickable":true,"editable":false},
                       {"class":"android.widget.Button","nodeId":3,"text":"导出全部","clickable":true,"editable":false}],
                       "truncated":false,"containsSensitiveFields":false}),
                    )
                }
                1 => {
                    assert_eq!(args["action"], "highlight");
                    assert_eq!(args["observationId"], "local-13");
                    assert_eq!(args["packageName"], "org.example");
                    assert_eq!(args["nodeId"], 2);
                    assert_eq!(args["highlightStyle"], "arrow");
                    Ok(
                        json!({"guideShown":true,"observationId":"local-13","packageName":"org.example","highlightStyle":"arrow","actionPerformed":false}),
                    )
                }
                _ => panic!("unexpected phone input"),
            }
        }
    }
    let db = Database::open_memory().unwrap();
    for (prompt, guide, local, expected_reads) in [
        ("导出按钮在哪？", true, true, 2),
        ("点击导出按钮", false, true, 1),
        ("点击导出按钮", false, false, 0),
        ("不要点击导出按钮", false, true, 0),
        ("翻译点击导出按钮", false, true, 0),
    ] {
        let calls = Arc::new(AtomicUsize::new(0));
        let requests = Arc::new(Mutex::new(Vec::new()));
        let mut tools =
            ToolRegistry::new().with_computer_use_mode(crate::app_settings::ComputerUseMode::Fast);
        tools.register(Box::new(PhoneControlTool(Arc::new(Device(
            calls.clone(),
            guide,
            local,
        )))));
        let executor = AgentExecutor::new(
            Box::new(super::ToolSurfaceCapturingProvider {
                tool_names: requests.clone(),
                latest_user_texts: Default::default(),
            }),
            tools,
            AgentConfig {
                model: Some("mock-model".into()),
                system_prompt: FAST_PHONE_PROMPT.into(),
                native_vision: Some(false),
                request_kind: AgentRequestKind::FastComputerUse {
                    minimum_reasoning: true,
                },
                tool_approval_mode: ToolApprovalMode::Ask,
                max_iterations: 5,
                ..Default::default()
            },
        );
        let conv = db
            .create_conversation(&CreateConversationInput {
                provider: "fixture".into(),
                model: "mock-model".into(),
                system_prompt: None,
                collection_context: None,
                project_id: None,
                persona_id: None,
            })
            .unwrap();
        let (send, _rx) = mpsc::channel(256);
        let result = executor
            .run(
                Vec::new(),
                vec![ContentPart::Text {
                    text: prompt.into(),
                }],
                &db,
                Some(&conv.id),
                None,
                send,
                0,
            )
            .await;
        assert_eq!(calls.load(Ordering::SeqCst), expected_reads, "{prompt}");
        assert_eq!(requests.lock().unwrap().is_empty(), guide);
        if guide {
            assert_eq!(result.unwrap().text_content(), "已标出按钮，没有点击。");
        }
    }
}

/// Only the Android IPC boundary is simulated. Keep the real local controller,
/// public computer_use routing, observation fence, and durable action receipts.
#[cfg(windows)]
#[tokio::test]
async fn phone_named_steps_reobserve_only_undelivered_actions_and_remap_the_next_target() {
    use crate::tools::phone_control_tool::{ControlFence, PhoneControlHost, PhoneControlTool};
    const REQUEST: &str = "点击客户；输入杭州；向下滚动";
    struct Device {
        calls: AtomicUsize,
        fence: Mutex<ControlFence>,
        uncertain: bool,
    }
    #[async_trait]
    impl PhoneControlHost for Device {
        fn local_only(&self) -> bool {
            true
        }
        async fn control(
            &self,
            _: &str,
            args: Value,
            cancel: tokio_util::sync::CancellationToken,
        ) -> Result<Value, CoreError> {
            assert!(!cancel.is_cancelled());
            let n = self.calls.fetch_add(1, Ordering::SeqCst);
            assert!(
                n < 6 && (!self.uncertain || n <= 1),
                "unexpected replay {n}"
            );
            assert_eq!(args["deviceId"], "local");
            assert!(!self.fence.lock().unwrap().reserve(&args)?);
            let mut view = json!({"packageName":"demo.people","observationId":format!("view-{n}"),"truncated":false,
                "containsSensitiveFields":false,"nodes":[
                {"nodeId":n+1,"clickNodeId":n+1,"editorHint":"客户","showingHint":n<4,"editable":true,
                 "class":"android.widget.EditText","enabled":true,"focused":n==3||n==4,
                 "text":if n<4{"客户"}else{"杭州"},"visibleBounds":[20,100,260,180]},
                {"nodeId":n+10,"scrollNodeId":n+10,"scrollable":true,"editable":false,"enabled":true,
                 "class":"android.widget.ScrollView","visibleBounds":[10,30,270,580]}]});
            if n == 0 || n == 2 {
                assert_eq!(args["action"], "observe");
            } else {
                assert_eq!(args["packageName"], "demo.people");
                assert_eq!(args["observationId"], format!("view-{}", n - 1));
                assert_eq!(args["nodeId"], if n == 5 { 14 } else { n });
                if n == 1 {
                    assert_eq!(args["action"], "click");
                    view["code"] = json!("stale_observation");
                    view["retryable"] = json!(true);
                    view["actionPerformed"] = json!(false);
                    view["actionOutcomeUnknown"] = json!(self.uncertain);
                } else {
                    let (action, method, effect) = match n {
                        3 => ("click", "accessibility_click", "editor_focused"),
                        4 => ("set_text", "accessibility_set_text", ""),
                        _ => ("scroll_forward", "accessibility_scroll", "target_scrolled"),
                    };
                    assert_eq!(args["action"], action);
                    if n == 4 {
                        assert_eq!(args["text"], "杭州");
                    }
                    view["inputMethod"] = json!(method);
                    view["nativeEffect"] = json!(effect);
                    view["effectNodeId"] = args["nodeId"].clone();
                    view["actionAccepted"] = json!(true);
                    view["actionPerformed"] = json!(true);
                    view["actionOutcomeUnknown"] = json!(false);
                    view["verified"] = json!(true);
                    view["textMatched"] = json!(n == 4);
                    view["screenChanged"] = json!(n != 3);
                }
            }
            self.fence
                .lock()
                .unwrap()
                .finish(args["action"].as_str().unwrap(), false, &view);
            Ok(view)
        }
    }
    for uncertain in [false, true] {
        let db = Database::open_memory().unwrap();
        let chat = "fast-control-phone-chain";
        db.conn().execute_batch("INSERT INTO conversations(id,provider,model) VALUES('fast-control-phone-chain','fixture','mock-model');
        INSERT INTO messages(id,conversation_id,role,content,artifacts_json,sort_order)
        VALUES('u','fast-control-phone-chain','user','点击客户；输入杭州；向下滚动','{\"kind\":\"fastComputerUse\"}',0);
        INSERT INTO conversation_turns(id,conversation_id,user_message_id) VALUES('t','fast-control-phone-chain','u');
        INSERT INTO agent_task_runs(id,turn_id,conversation_id,user_message_id,model,provider,status)
        VALUES('r','t','fast-control-phone-chain','u','mock-model','fixture','running');").unwrap();
        let device = Arc::new(Device {
            calls: AtomicUsize::new(0),
            fence: Mutex::new(ControlFence::new(REQUEST)),
            uncertain,
        });
        let mut tools =
            ToolRegistry::new().with_computer_use_mode(crate::app_settings::ComputerUseMode::Fast);
        tools.register(Box::new(PhoneControlTool(device.clone())));
        let requests = Arc::new(Mutex::new(Vec::new()));
        let executor = AgentExecutor::new(
            Box::new(super::ToolSurfaceCapturingProvider {
                tool_names: requests.clone(),
                latest_user_texts: Default::default(),
            }),
            tools,
            AgentConfig {
                model: Some("mock-model".into()),
                system_prompt: FAST_PHONE_PROMPT.into(),
                native_vision: Some(false),
                request_kind: AgentRequestKind::FastComputerUse {
                    minimum_reasoning: false,
                },
                tool_approval_mode: ToolApprovalMode::Ask,
                max_iterations: 10,
                ..Default::default()
            },
        )
        .with_activity_runtime(
            crate::activity::ActivityRuntime::with_database(db.clone()).unwrap(),
        );
        let (tx, _rx) = mpsc::channel(512);
        let result = executor
            .run(
                vec![],
                vec![ContentPart::Text {
                    text: REQUEST.into(),
                }],
                &db,
                Some(chat),
                Some("t"),
                tx,
                1,
            )
            .await;
        assert_eq!(
            device.calls.load(Ordering::SeqCst),
            if uncertain { 2 } else { 6 }
        );
        let note = db.control_note(chat, "t").unwrap().unwrap();
        if uncertain {
            assert!(note.uncertain);
            assert_eq!(note.task.position(), 0);
        } else {
            let reply = result.unwrap();
            assert!(requests.lock().unwrap().is_empty());
            assert!(reply.text_content().contains("3 步操作"));
            assert_eq!(note.task.position(), 3);
            assert!(!note.uncertain && !note.task.pending());
        }
    }
}

#[cfg(windows)]
#[tokio::test]
async fn control_task_phone_verified_sequence_remaps_one_scroll_pane_without_model_or_replay() {
    use crate::tools::phone_control_tool::{PhoneControlHost, PhoneControlTool};
    struct Pane(AtomicUsize);
    #[async_trait]
    impl PhoneControlHost for Pane {
        fn local_only(&self) -> bool {
            true
        }
        async fn control(
            &self,
            _: &str,
            args: Value,
            _: tokio_util::sync::CancellationToken,
        ) -> Result<Value, CoreError> {
            let n = self.0.fetch_add(1, Ordering::SeqCst);
            assert_eq!(args["deviceId"], "local");
            let id = n + 1;
            let mut view = json!({"packageName":"demo.reader","observationId":format!("obs-{n}"),
                "nodes":[{"nodeId":id,"class":"android.widget.ScrollView","scrollNodeId":id,
                "scrollable":true,"enabled":true,"editable":false,"visibleBounds":[0,0,300,600]}],
                "truncated":false,"containsSensitiveFields":false});
            if n == 0 {
                assert_eq!(args["action"], "observe");
            } else {
                assert!(n <= 2, "unexpected replay");
                assert_eq!(args["action"], "scroll_forward");
                assert_eq!(args["observationId"], format!("obs-{}", n - 1));
                assert_eq!(args["nodeId"], n);
                assert_eq!(args["nexaSequence"]["index"], n - 1);
                view["nativeSequence"] = json!({"index":n-1,"nodeIds":[id]});
                view["frameId"] = json!(format!("frame-{n}"));
                view["image"] = json!({"width":300,"height":600,"base64":"aGVsbG8="});
                view["actionAccepted"] = json!(true);
                view["actionPerformed"] = json!(true);
                view["actionOutcomeUnknown"] = json!(false);
                view["screenChanged"] = json!(true);
                view["inputMethod"] = json!("accessibility_scroll");
            }
            Ok(view)
        }
    }
    let db = Database::open_memory().unwrap();
    let chat = "fast-control-scroll";
    db.conn().execute_batch("INSERT INTO conversations(id,provider,model) VALUES('fast-control-scroll','fixture','mock-model');
        INSERT INTO messages(id,conversation_id,role,content,artifacts_json,sort_order)
        VALUES('u','fast-control-scroll','user','向下滚动两次','{\"kind\":\"fastComputerUse\"}',0);
        INSERT INTO conversation_turns(id,conversation_id,user_message_id) VALUES('t','fast-control-scroll','u');
        INSERT INTO agent_task_runs(id,turn_id,conversation_id,user_message_id,model,provider,status)
        VALUES('r','t','fast-control-scroll','u','mock-model','fixture','running');").unwrap();
    let device = Arc::new(Pane(AtomicUsize::new(0)));
    let mut tools =
        ToolRegistry::new().with_computer_use_mode(crate::app_settings::ComputerUseMode::Fast);
    tools.register(Box::new(PhoneControlTool(device.clone())));
    let requests = Arc::new(Mutex::new(Vec::new()));
    let executor = AgentExecutor::new(
        Box::new(super::ToolSurfaceCapturingProvider {
            tool_names: requests.clone(),
            latest_user_texts: Default::default(),
        }),
        tools,
        AgentConfig {
            model: Some("mock-model".into()),
            system_prompt: FAST_PHONE_PROMPT.into(),
            native_vision: Some(false),
            request_kind: AgentRequestKind::FastComputerUse {
                minimum_reasoning: true,
            },
            tool_approval_mode: ToolApprovalMode::Ask,
            max_iterations: 5,
            ..Default::default()
        },
    )
    .with_activity_runtime(crate::activity::ActivityRuntime::with_database(db.clone()).unwrap());
    let (tx, _rx) = mpsc::channel(256);
    let reply = executor
        .run(
            vec![],
            vec![ContentPart::Text {
                text: "向下滚动两次".into(),
            }],
            &db,
            Some(chat),
            Some("t"),
            tx,
            1,
        )
        .await
        .unwrap();
    assert_eq!(device.0.load(Ordering::SeqCst), 3);
    assert!(requests.lock().unwrap().is_empty());
    assert!(reply.text_content().contains("已滚动 2 次"));
    let note = db.control_note(chat, "t").unwrap().unwrap();
    assert_eq!(note.task.position(), 2);
    assert!(!note.uncertain && !note.task.pending());
}

#[tokio::test]
async fn fast_phone_verified_sequence_fills_two_fields_without_model_or_replay() {
    use crate::tools::phone_control_tool::{
        ControlFence, FormIntent, PhoneControlHost, PhoneControlTool,
    };
    const REQUEST: &str = "填写：标题=春天；城市=杭州";
    struct FormDevice {
        calls: AtomicUsize,
        fence: Mutex<ControlFence>,
        intent: Mutex<Option<FormIntent>>,
    }
    #[async_trait]
    impl PhoneControlHost for FormDevice {
        fn local_only(&self) -> bool {
            true
        }
        fn allows_form(&self, steps: &[Value]) -> bool {
            self.intent
                .lock()
                .unwrap()
                .take()
                .is_some_and(|intent| intent.matches(steps))
        }
        async fn control(
            &self,
            _: &str,
            args: Value,
            cancel: tokio_util::sync::CancellationToken,
        ) -> Result<Value, CoreError> {
            assert!(!cancel.is_cancelled());
            assert_eq!(args["deviceId"], "local");
            let commit = self.fence.lock().unwrap().reserve(&args)?;
            assert!(!commit, "the form must never submit");
            let call = self.calls.fetch_add(1, Ordering::SeqCst);
            match call {
                0 => assert_eq!(args["action"], "observe"),
                1 | 2 => {
                    assert_eq!(args["action"], "set_text");
                    assert_eq!(args["packageName"], "demo.editor");
                    assert_eq!(args["observationId"], format!("local-{}", call - 1));
                    assert_eq!(args["nexaSequence"]["index"], call - 1);
                    // A heading appeared after the first write. Using the old
                    // City node number would now edit the Title a second time.
                    let (id, value) = if call == 1 {
                        (0, "春天")
                    } else {
                        (2, "杭州")
                    };
                    assert_eq!(args["nodeId"], id);
                    assert_eq!(args["text"], value);
                }
                _ => panic!("unexpected input or replay after both writes"),
            }
            let mut nodes = vec![];
            if call > 0 {
                nodes.push(json!({"nodeId":0,"class":"android.widget.TextView","text":"表单"}));
            }
            let ids = if call == 0 { [0, 1] } else { [1, 2] };
            for (i, (label, value)) in [("标题", "春天"), ("城市", "杭州")].into_iter().enumerate()
            {
                let top = 80 + i * 60;
                nodes.push(json!({"nodeId":ids[i],"class":"android.widget.EditText","fieldLabel":label,
                    "text":if call>i {value} else {""},"editable":true,"enabled":true,"focused":false,
                    "visibleBounds":[20,top,300,top+48]}));
            }
            let mut result = json!({"packageName":"demo.editor","observationId":format!("local-{call}"),
                "nodes":nodes,"truncated":false,"containsSensitiveFields":false,"sensitiveFieldsOmitted":true});
            if call > 0 {
                result["actionAccepted"] = json!(true);
                result["actionPerformed"] = json!(true);
                result["actionOutcomeUnknown"] = json!(false);
                result["screenChanged"] = json!(true);
                result["verified"] = json!(true);
                result["textMatched"] = json!(true);
                result["inputMethod"] = json!("accessibility_set_text");
                result["frameId"] = json!(format!("frame-{call}"));
                result["image"] = json!({"width":320,"height":640,"displayWidth":320,"displayHeight":640,"base64":"aGVsbG8="});
                result["nativeSequence"] = json!({"index":call-1,"nodeIds":ids});
            }
            self.fence
                .lock()
                .unwrap()
                .finish(args["action"].as_str().unwrap(), commit, &result);
            Ok(result)
        }
    }
    let db = Database::open_memory().unwrap();
    let activity = crate::activity::ActivityRuntime::with_database(db.clone()).unwrap();
    let chat = db
        .create_conversation(
            &serde_json::from_value(json!({"provider":"fixture","model":"mock-model"})).unwrap(),
        )
        .unwrap();
    let device = Arc::new(FormDevice {
        calls: AtomicUsize::new(0),
        fence: Mutex::new(ControlFence::new(REQUEST)),
        intent: Mutex::new(FormIntent::parse(REQUEST)),
    });
    let mut tools =
        ToolRegistry::new().with_computer_use_mode(crate::app_settings::ComputerUseMode::Fast);
    tools.register(Box::new(PhoneControlTool(device.clone())));
    let requests = Arc::new(Mutex::new(Vec::new()));
    let executor = AgentExecutor::new(
        Box::new(super::ToolSurfaceCapturingProvider {
            tool_names: requests.clone(),
            latest_user_texts: Default::default(),
        }),
        tools,
        AgentConfig {
            model: Some("mock-model".into()),
            system_prompt: FAST_PHONE_PROMPT.into(),
            native_vision: Some(false),
            request_kind: AgentRequestKind::FastComputerUse {
                minimum_reasoning: true,
            },
            tool_approval_mode: ToolApprovalMode::Ask,
            max_iterations: 5,
            ..Default::default()
        },
    )
    .with_activity_runtime(activity);
    let (tx, _rx) = mpsc::channel(256);
    let result = executor
        .run(
            vec![],
            vec![ContentPart::Text {
                text: REQUEST.into(),
            }],
            &db,
            Some(&chat.id),
            None,
            tx,
            0,
        )
        .await
        .unwrap();
    let history = db.get_messages(&chat.id).unwrap();
    let calls = history
        .iter()
        .flat_map(|msg| &msg.tool_calls)
        .map(|call| {
            assert_eq!(call.name, "computer_use");
            serde_json::from_str::<Value>(&call.arguments).unwrap()
        })
        .collect::<Vec<_>>();
    assert_eq!(
        calls
            .iter()
            .map(|call| call["action"].as_str())
            .collect::<Vec<_>>(),
        [Some("observe"), Some("verified_sequence")]
    );
    assert_eq!(calls[1]["stepCount"], 2);
    assert!(
        calls[1].get("commands").is_none(),
        "no persisted field contents"
    );
    let receipts = history
        .iter()
        .filter(|msg| msg.role == Role::Tool)
        .collect::<Vec<_>>();
    assert_eq!(receipts.len(), 2);
    let sequence = &receipts[1].artifacts.as_ref().unwrap()["sequence"];
    assert_eq!(sequence["completed"], 2);
    assert!(sequence["steps"]
        .as_array()
        .unwrap()
        .iter()
        .all(|step| step["action"] == "set_text" && step["status"] == "verified"));
    assert_eq!(device.calls.load(Ordering::SeqCst), 3);
    assert!(
        requests.lock().unwrap().is_empty(),
        "no model call for exact assignments"
    );
    assert!(
        result.text_content().contains("已填写并核对"),
        "{}",
        result.text_content()
    );
}
