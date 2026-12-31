use super::*;
use crate::tools::DelegationCompletion;

struct PendingWorker {
    unread: std::sync::atomic::AtomicBool,
    release: Arc<Notify>,
}

#[async_trait]
impl DelegationCompletion for PendingWorker {
    fn outstanding(&self) -> bool {
        self.unread.load(Ordering::Acquire)
    }

    fn interrupt_wait(&self) {
        self.release.notify_one();
    }

    async fn collect(&self, wait: bool) -> Result<Vec<serde_json::Value>, CoreError> {
        if !wait {
            return Ok(vec![]);
        }
        self.release.notified().await;
        self.unread.store(false, Ordering::Release);
        Ok(vec![
            serde_json::json!({"status":"failed","error":"worker-unique-finding"}),
        ])
    }
}

#[async_trait]
impl Tool for PendingWorker {
    fn name(&self) -> &str {
        "spawn_subagent"
    }
    fn description(&self) -> &str {
        "Test worker"
    }
    fn parameters_schema(&self) -> serde_json::Value {
        serde_json::json!({"type":"object"})
    }
    fn delegation_completion(&self) -> Option<&dyn DelegationCompletion> {
        Some(self)
    }
    async fn execute(
        &self,
        _: crate::tools::ToolExecutionContext<'_>,
    ) -> Result<ToolResult, CoreError> {
        panic!("the parent must not restart the worker")
    }
}

fn chunk(text: &str, thinking: Option<&str>, last: bool) -> StreamChunk {
    StreamChunk {
        delta: text.to_owned(),
        thinking_delta: thinking.map(str::to_owned),
        tool_call_delta: None,
        finish_reason: last.then_some(FinishReason::Stop),
        usage: None,
    }
}

#[tokio::test]
async fn early_summary_stays_private_until_the_parent_consumes_the_receipt() {
    verify_parent_join(false).await;
}

#[tokio::test]
async fn steering_before_a_blocking_join_interrupts_detached_workers_without_losing_receipts() {
    verify_parent_join(true).await;
}

async fn verify_parent_join(steered: bool) {
    let mut tools = ToolRegistry::new();
    let release = Arc::new(Notify::new());
    tools.register(Box::new(PendingWorker {
        unread: true.into(),
        release: release.clone(),
    }));
    let requests = Arc::new(Mutex::new(Vec::new()));
    let (input, receiver) = mpsc::unbounded_channel();
    if steered {
        input
            .send(AgentSteeringMessage::text(
                "Change the scope before synthesis",
            ))
            .unwrap();
    }
    let executor = AgentExecutor::new(
        Box::new(CapturingScriptedProvider {
            requests: requests.clone(),
            stream_calls: Arc::new(AtomicUsize::new(0)),
            first_chunks: vec![chunk("premature summary", None, true)],
            final_answer: "Worker reported a failure",
        }),
        tools,
        AgentConfig {
            model: Some("mock-model".into()),
            ..Default::default()
        },
    )
    .with_steering_receiver(receiver);
    let (tx, mut rx) = mpsc::channel(128);
    let drain = tokio::spawn(async move {
        let mut visible = String::new();
        let mut joined = false;
        while let Some(event) = rx.recv().await {
            match event {
                AgentEvent::ControllerStatus { code, .. } if code == "waiting_for_subagents" => {
                    assert!(visible.is_empty());
                    joined = true;
                    if !steered {
                        release.notify_one();
                    }
                }
                AgentEvent::TextDelta { delta } => visible.push_str(&delta),
                AgentEvent::Done { .. } => assert!(joined),
                _ => {}
            }
        }
        (joined, visible)
    });
    let db = Database::open_memory().unwrap();
    let result = tokio::time::timeout(
        Duration::from_secs(10),
        executor.run(
            vec![],
            vec![ContentPart::Text {
                text: "Summarize the results".into(),
            }],
            &db,
            None,
            None,
            tx,
            0,
        ),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(result.text_content(), "Worker reported a failure");
    assert_eq!(drain.await.unwrap(), (true, result.text_content()));
    let requests = requests.lock().unwrap();
    assert_eq!(requests.len(), 2);
    if steered {
        assert!(requests[0]
            .iter()
            .any(|(_, text)| text.contains("Change the scope before synthesis")));
    }
    assert!(requests[1]
        .iter()
        .any(|(role, text)| *role == Role::User && text.contains("worker-unique-finding")));
    assert!(requests[1]
        .iter()
        .all(|(_, text)| !text.contains("premature summary")));
}

#[tokio::test]
async fn late_thinking_does_not_reopen_the_answering_phase() {
    let executor = AgentExecutor::new(
        Box::new(ScriptedProvider {
            stream_calls: Arc::new(AtomicUsize::new(0)),
            first_chunks: vec![
                chunk("", Some("before"), false),
                chunk("answer", None, false),
                chunk("", Some("late"), false),
                chunk("!", None, true),
            ],
            final_answer: "unexpected retry",
        }),
        ToolRegistry::new(),
        AgentConfig {
            model: Some("mock-model".into()),
            ..Default::default()
        },
    );
    let (tx, mut rx) = mpsc::channel(128);
    let result = executor
        .run(
            vec![],
            vec![ContentPart::Text {
                text: "Give a short answer.".into(),
            }],
            &Database::open_memory().unwrap(),
            None,
            None,
            tx,
            0,
        )
        .await
        .unwrap();
    assert_eq!(result.text_content(), "answer!");
    let mut thoughts = Vec::new();
    while let Some(event) = rx.recv().await {
        if let AgentEvent::Thinking { content } = event {
            thoughts.push(content);
        }
    }
    assert_eq!(thoughts, ["before"]);
}

#[tokio::test]
async fn assigned_short_code_review_starts_once_without_a_model_tool_request() {
    struct Critic(Arc<AtomicUsize>);
    #[async_trait]
    impl Tool for Critic {
        fn name(&self) -> &str {
            "spawn_subagent"
        }
        fn description(&self) -> &str {
            "Queue a critic"
        }
        fn parameters_schema(&self) -> serde_json::Value {
            serde_json::json!({"type":"object","properties":{
                "allowed_tools":{"type":"array","items":{"enum":["read_file","run_shell"]}},
                "name":{"type":"string"}, "role_id":{"enum":["critic"]}, "context":{"type":"string"}, "task":{"type":"string"},
                "expected_output":{"type":"string"}
            }})
        }
        async fn execute(
            &self,
            ctx: crate::tools::ToolExecutionContext<'_>,
        ) -> Result<ToolResult, CoreError> {
            let args: serde_json::Value = serde_json::from_str(ctx.arguments).unwrap();
            assert_eq!(args["role_id"], "critic");
            assert_eq!(args["name"], "Regression review");
            assert_eq!(args["allowed_tools"], serde_json::json!(["read_file"]));
            assert!(args.get("agent_config_id").is_none() && args.get("model").is_none());
            self.0.fetch_add(1, Ordering::SeqCst);
            Ok(ToolResult {
                call_id: ctx.call_id.to_owned(),
                is_error: false,
                content: "Queued".into(),
                artifacts: Some(serde_json::json!({"id":"queued-critic","kind":"subagent_result"})),
            })
        }
    }
    for (query, expected) in [
        ("Review the Rust code in src/main.rs for regressions.", 1),
        ("Review the Rust code in src/main.rs. No subagents.", 0),
        ("Hello!", 0),
    ] {
        let mut tools = ToolRegistry::new();
        let count = Arc::new(AtomicUsize::new(0));
        tools.register(Box::new(Critic(count.clone())));
        let requests = Arc::new(Mutex::new(Vec::new()));
        let executor = AgentExecutor::new(
            Box::new(CapturingScriptedProvider {
                requests: requests.clone(),
                stream_calls: Arc::new(AtomicUsize::new(0)),
                first_chunks: vec![chunk("Done", None, true)],
                final_answer: "Done",
            }),
            tools,
            AgentConfig {
                model: Some("mock-model".into()),
                assigned_workers: crate::intelligence::AssignedWorkers {
                    review: true,
                    ..Default::default()
                },
                ..Default::default()
            },
        )
        .with_approval_callback(Arc::new(|_| {
            Box::pin(async { ApprovalDecision::AllowOnce })
        }));
        let (tx, _rx) = mpsc::channel(256);
        let db = Database::open_memory().unwrap();
        executor
            .run(
                vec![],
                vec![ContentPart::Text { text: query.into() }],
                &db,
                None,
                None,
                tx,
                0,
            )
            .await
            .unwrap();
        assert_eq!(count.load(Ordering::SeqCst), expected, "{query}");
        assert_eq!(
            requests.lock().unwrap()[0]
                .iter()
                .any(|(role, text)| *role == Role::User && text.contains("queued-critic")),
            expected > 0
        );
    }
}
