//! Exercise ordinary browser verification through the real dispatcher.
use super::*;

struct Browser(Arc<Mutex<Vec<Value>>>);

#[async_trait]
impl Tool for Browser {
    fn name(&self) -> &str {
        "browser_session"
    }
    fn active_browser_tab(&self, conversation: &str) -> Option<(String, String, u64)> {
        (conversation == "fixture").then(|| ("original-session".into(), "original-tab".into(), 1))
    }
    fn description(&self) -> &str {
        "Test tab"
    }
    fn parameters_schema(&self) -> Value {
        crate::tools::browser_session_tool::browser_session_parameters_schema()
    }
    fn requires_confirmation(&self, _: &Value) -> bool {
        true
    }
    fn is_concurrency_safe(&self, _: &Value) -> bool {
        false
    }
    fn is_read_only(&self, args: &Value) -> bool {
        args["action"] == "observe"
    }
    async fn execute(
        &self,
        ctx: crate::tools::ToolExecutionContext<'_>,
    ) -> Result<ToolResult, CoreError> {
        let args: Value = serde_json::from_str(ctx.arguments).unwrap();
        let mut calls = self.0.lock().unwrap();
        calls.push(args);
        let n = calls.len();
        let page = json!({"sessionId":"original-session","tabId":"original-tab",
            "url":"https://fixture.invalid/","capturedAtMs":1000+n,"observationId":format!("obs_{n}"),
            "screenshot":{"contentHash":if n==1{"before"}else{"after"}},
            "elements":[{"ref":"e_2","name":"Notes","role":"button","pressed":n>1}]});
        let mut out = ToolOutput::text("Browser observation");
        out.llm_content = page.to_string();
        out.artifacts = Some(json!({"kind":"browserObservation","observation":page}));
        let mut data = page;
        if n == 2 {
            data["interaction"] =
                json!({"observationConsumed":true,"delivery":"inputSent","evidence":"changed"});
        }
        out.data = Some(data);
        Ok(ToolResult::from_output(ctx.call_id, false, out))
    }
}

struct Actor(Arc<AtomicUsize>, usize);

#[async_trait]
impl LlmProvider for Actor {
    fn name(&self) -> &str {
        "browser-fixture"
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
        req: &CompletionRequest,
    ) -> Result<BoxStream<'_, ProviderStreamEvent>, CoreError> {
        let n = self.0.fetch_add(1, Ordering::SeqCst);
        let args = match n {
            0 => Some(
                json!({"action":"click","target":{"kind":"browser","session_id":"original-session","tab_id":"original-tab"},
                "observation_id":"obs_1","target_ref":"e_2"}),
            ),
            _ => {
                let latest = req
                    .messages
                    .iter()
                    .rev()
                    .find(|m| m.role == Role::Tool)
                    .unwrap();
                assert!(
                    latest.text_content().contains(&format!("obs_{}", self.1)),
                    "expected obs_{} before final answer, received {:?}",
                    self.1,
                    latest.text_content()
                );
                None
            }
        };
        let chunk = StreamChunk {
            delta: if args.is_some() {
                String::new()
            } else {
                "Notes is selected.".into()
            },
            tool_call_delta: args.map(|a| ToolCallDelta {
                id: format!("sample-{n}"),
                name: Some("computer_use".into()),
                arguments_delta: a.to_string().into(),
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
async fn standard_browser_readback_uses_exact_tab_approval_and_round_budget() {
    for limit in [5, 2] {
        let db = Database::open_memory().unwrap();
        db.conn().execute("INSERT INTO conversations(id,provider,model) VALUES('fixture','mock','mock-model')",[]).unwrap();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let samples = Arc::new(AtomicUsize::new(0));
        let approvals = Arc::new(AtomicUsize::new(0));
        let requested = approvals.clone();
        let mut tools = ToolRegistry::new();
        tools.register(Box::new(Browser(calls.clone())));
        let expected = if limit == 2 { 2 } else { 3 };
        let agent = AgentExecutor::new(
            Box::new(Actor(samples.clone(), expected)),
            tools,
            AgentConfig {
                max_iterations: limit,
                model: Some("mock-model".into()),
                native_vision: Some(true),
                require_tool_confirmation: true,
                tool_approval_mode: ToolApprovalMode::Ask,
                ..Default::default()
            },
        )
        .with_approval_callback(Arc::new(move |_| {
            requested.fetch_add(1, Ordering::SeqCst);
            Box::pin(async { ApprovalDecision::AllowOnce })
        }));
        let (tx, mut rx) = mpsc::channel(512);
        let outcome = agent.run(vec![],vec![ContentPart::Text{
            text:"Use computer_use to observe the current browser tab. Click the Notes button once, verify the result and stop.".into()
        }], &db, Some("fixture"),None,tx,0).await;
        let log = calls.lock().unwrap();
        assert_eq!(log.len(), expected);
        assert_eq!(approvals.load(Ordering::SeqCst), expected);
        assert_eq!(
            log[0],
            json!({"action":"observe","sessionId":"original-session","tabId":"original-tab"})
        );
        assert_eq!(log[1]["action"], "click");
        assert_eq!(log[1]["observationId"], "obs_1");
        if limit == 5 {
            assert_eq!(
                log[2],
                json!({"action":"observe","sessionId":"original-session","tabId":"original-tab"})
            );
            assert_eq!(samples.load(Ordering::SeqCst), 2);
            assert_eq!(outcome.unwrap().text_content(), "Notes is selected.");
            while let Ok(event) = rx.try_recv() {
                assert!(
                    !matches!(event,AgentEvent::ControllerStatus{code,..} if code=="workflow_gate_blocked")
                );
            }
        }
    }
}
