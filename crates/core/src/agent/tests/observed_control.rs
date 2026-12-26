use super::*;
use crate::tools::ToolOutput;
use serde_json::{json, Value};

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
        let page = json!({"sessionId":"s","tabId":"t","observationId":"page-A","elements":[
            {"name":"Contacts","role":"button","ref":"e_1"},
            {"name":"Calendar","role":"button","ref":"e_2"},
            {"name":"Settings","role":"button","ref":"e_3"}]});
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

struct TextModel(AtomicUsize);

#[async_trait]
impl LlmProvider for TextModel {
    fn name(&self) -> &str {
        "text-model"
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
        if request.model == "qwen4-max" {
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
        let step = self.0.fetch_add(1, Ordering::SeqCst);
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
                assert_eq!(def.parameters["properties"]["control"]["type"], "string");
                let data = request
                    .messages
                    .iter()
                    .rev()
                    .find(|m| m.role == Role::Tool)
                    .unwrap()
                    .text_content();
                let page: Value = serde_json::from_str(&data).unwrap();
                let control = page["elements"][1]["control"].as_str().unwrap();
                Some(json!({"action":"click","control":control}))
            }
            _ => {
                let sampled = request
                    .messages
                    .iter()
                    .rev()
                    .find_map(|m| m.tool_calls.as_ref())
                    .unwrap();
                assert!(
                    sampled[0].arguments.contains("\"control\""),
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
                id: format!("call_{step}"),
                name: Some("computer_use".into()),
                arguments_delta: args.to_string().into(),
                index: Some(0),
                thought_signature: None,
            }),
            finish_reason: Some(FinishReason::Stop),
            usage: None,
            thinking_delta: None,
        };
        crate::llm::provider_events_from_chunk_stream(Box::pin(stream::iter(vec![Ok(chunk)])))
    }
}

#[tokio::test]
async fn fast_text_model_selects_one_control_and_still_requires_approval() {
    check_control_turn(false).await;
}

#[tokio::test]
async fn fast_computer_use_skips_discovery_and_thinking_but_retains_approval() {
    check_control_turn(true).await;
}

async fn check_control_turn(panel: bool) {
    let clicks = Arc::new(AtomicUsize::new(0));
    let approvals = Arc::new(AtomicUsize::new(0));
    let requested = approvals.clone();
    let mut registry =
        ToolRegistry::new().with_computer_use_mode(crate::app_settings::ComputerUseMode::Fast);
    registry.register(Box::new(Page(clicks.clone())));
    let mut config = AgentConfig {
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
            observe_foreground: false,
        };
        config.provider_type = Some(ProviderType::Qwen);
        config.model = Some("qwen4-max".into());
        config.system_prompt = FAST_COMPUTER_USE_PROMPT.into();
        config.reasoning_effort = Some(ReasoningEffort::High);
        config.thinking_budget = Some(4096);
    }
    let executor = AgentExecutor::new(Box::new(TextModel(AtomicUsize::new(0))), registry, config)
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
                text: "Click Calendar once.".into(),
            }],
            &db,
            Some(&conversation.id),
            None,
            tx,
            0,
        )
        .await
        .unwrap();
    assert_eq!(approvals.load(Ordering::SeqCst), 1);
    assert_eq!(clicks.load(Ordering::SeqCst), 1);
    let messages = db.get_messages(&conversation.id).unwrap();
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
        Box::new(TextModel(AtomicUsize::new(0))),
        registry,
        AgentConfig {
            request_kind: AgentRequestKind::FastComputerUse {
                minimum_reasoning: true,
                observe_foreground: true,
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
async fn fast_computer_use_typed_request_observes_before_model_and_never_injects_input() {
    // A direct-sounding request still needs a visual decision. The first
    // model sample deliberately asks to inspect again, then stops.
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
                Some("observe") => 87,
                Some("look") => 88,
                _ => panic!("unexpected desktop input"),
            };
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
                observe_foreground: true,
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
    assert_eq!(
        *actions.lock().unwrap(),
        [json!({"action":"observe"}), inspect]
    );
    let requests = requests.lock().unwrap();
    assert_eq!(requests.len(), 2);
    assert!(requests[0]
        .iter()
        .any(|(role, text)| *role == Role::User && text == request));
    assert!(requests[0].iter().all(|(role, _)| *role != Role::Tool));
    for (sample, frame) in requests.iter().zip([87, 88]) {
        assert!(sample
            .iter()
            .any(|(_, text)| text.contains(&format!("FRAME {frame}"))));
        assert!(sample
            .iter()
            .any(|(_, text)| text.contains(&format!("desktop-{frame}.png"))));
    }
    let receipts: Vec<_> = db
        .get_messages(&conversation.id)
        .unwrap()
        .into_iter()
        .filter(|m| m.role == Role::Tool)
        .collect();
    assert_eq!(receipts.len(), 2);
    assert_eq!(receipts[1].tool_call_id.as_deref(), Some("model_inspect"));
    assert!(!serde_json::to_string(&receipts)
        .unwrap()
        .contains("iVBORw0K"));
}
