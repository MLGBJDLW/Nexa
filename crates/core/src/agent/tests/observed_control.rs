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
    let clicks = Arc::new(AtomicUsize::new(0));
    let approvals = Arc::new(AtomicUsize::new(0));
    let requested = approvals.clone();
    let mut registry =
        ToolRegistry::new().with_computer_use_mode(crate::app_settings::ComputerUseMode::Fast);
    registry.register(Box::new(Page(clicks.clone())));
    let executor = AgentExecutor::new(
        Box::new(TextModel(AtomicUsize::new(0))),
        registry,
        AgentConfig {
            model: Some("mock-model".into()),
            native_vision: Some(false),
            require_tool_confirmation: true,
            ..Default::default()
        },
    )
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
