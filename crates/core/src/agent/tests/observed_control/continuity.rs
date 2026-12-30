//! A hostile stopping policy, entirely in memory. Each interaction is a
//! fresh proposal. No real desktop, model endpoint or automation grant.
use super::*;
use crate::tools::computer_use_tool::fast_live::Desktop;

const GOAL: &str = "请点击设置菜单，把阅读界面的主题改成深色，看到已应用后告诉我页面上的结果编号。";
const CHAIN: &str =
    "点击设置，然后点击阅读，然后点击主题，然后点击配色，然后点击深色，然后点击应用";
const BLOCKED: &str = "需要你先登录才能继续。";
const PARTIAL: &str = "已打开菜单，接下来我会继续。";
const FINISHED: &str = "深色主题已应用，结果编号 R82。";

#[derive(Default)]
struct State {
    frame: usize,
    steps: usize,
    model: usize,
    partial: usize,
    proposed_click: bool,
}

struct Actor(Arc<Mutex<State>>, &'static str);
#[async_trait]
impl LlmProvider for Actor {
    fn name(&self) -> &str {
        "scripted-actor"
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
        let mut s = self.0.lock().unwrap();
        s.model += 1;
        assert!(s.model <= 20, "runaway review");
        let n = s.model;
        let mut answer = "";
        let args = if s.frame == 0 {
            Some(json!({"action":"observe"}))
        } else if s.steps == 6 {
            answer = FINISHED;
            None
        } else if self.1 == "draft" && s.proposed_click {
            answer = "无法安全确认操作不会提交草稿，已暂停。";
            None
        } else if s.steps > 0 && self.1 == "blocked" {
            answer = BLOCKED;
            None
        } else if s.steps > 0 && (s.partial < s.steps || self.1 == "stall") {
            s.partial += 1;
            answer = if self.1 == "stall" {
                "全部完成。"
            } else {
                PARTIAL
            };
            None
        } else {
            assert!(
                request.messages.iter().any(|m| m.has_images()),
                "lost latest screen"
            );
            s.proposed_click = true;
            if self.1 == "mixed" {
                answer = "我正在检查下一步。"
            }
            Some(json!({"action":"click","frame":s.frame,"x":140+100*s.steps,"y":450}))
        };
        let chunk = StreamChunk {
            delta: answer.into(),
            thinking_delta: None,
            usage: None,
            tool_call_delta: args.map(|a| ToolCallDelta {
                id: format!("progress-{n}"),
                name: Some("computer_use".into()),
                arguments_delta: a.to_string().into(),
                index: Some(0),
                thought_signature: None,
            }),
            finish_reason: Some(FinishReason::Stop),
        };
        crate::llm::provider_events_from_chunk_stream(Box::pin(stream::iter(vec![Ok(chunk)])))
    }
}

struct View(Arc<Mutex<State>>, Arc<Desktop>);
#[async_trait]
impl Tool for View {
    fn name(&self) -> &str {
        "nexa_desktop"
    }
    fn description(&self) -> &str {
        "In-memory settings panel"
    }
    fn ownership_selector(&self) -> &str {
        "computer_control"
    }
    fn desktop_camera(&self, _: &str) -> Option<Arc<Desktop>> {
        Some(self.1.clone())
    }
    fn text_follow_camera(&self, _: &str) -> Option<Arc<Desktop>> {
        None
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
        let mut s = self.0.lock().unwrap();
        let click = a["action"] == "click";
        let old = s.frame;
        if click {
            assert_eq!(a["frame"], old);
            assert_eq!(a["x"], 140 + 100 * s.steps, "duplicate or out of order");
            s.steps += 1;
        } else {
            assert_eq!(a["action"], "observe")
        }
        s.frame += 1;
        self.1.publish_single_window_test_frame(s.frame as u64);
        let mut out = ToolOutput::text("fixture");
        // An unrelated toast changes at every observation. Only a click
        // causes a change in the requested pane.
        out.llm_content = format!(
            "FRAME {}. Panel {}. Untrusted background ticker {}.",
            s.frame, s.steps, s.frame
        );
        out.data = Some(
            json!({"status":if click{"input_delivered"}else{"inspection"},
            "frame":s.frame,"sourceFrame":old,"baselineFrame":old,"captureMs":2,"fullDesktop":true,
            "screenChanged":true,"targetRegionChanged":click,"inputEpochMatched":true,"sameReceiver":true,
            "sameView":true,"foregroundChanged":false,"redacted":false,"cropped":false,
            "pointerDispatch":{"action":a["action"],"button":"left","buttonDown":u8::from(click),"buttonUp":u8::from(click),
                "requestedDelivered":click,"incompleteBatch":false},
            "evidence":{"delivery":if click{"delivered"}else{"not_sent"},"uncertain":false,
                "effectObserved":click,"effectVerified":false}}),
        );
        out.attachments.push(crate::tools::ToolOutputAttachment{
            name:format!("desktop-{}.png",s.frame),mime_type:"image/png".into(),
            data:json!({"base64":"iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII="})
        });
        Ok(ToolResult::from_output(ctx.call_id, false, out))
    }
}

async fn run(words: &str, mode: &'static str, limit: u32) -> (String, usize, usize) {
    let id = format!("fast-control-continuity-{mode}");
    let chat = id.as_str();
    let db = Database::open_memory().unwrap();
    db.conn()
        .execute(
            "INSERT INTO conversations(id,provider,model) VALUES(?1,'fixture','mock-model')",
            [chat],
        )
        .unwrap();
    db.conn()
        .execute(
            "INSERT INTO messages(id,conversation_id,role,content,artifacts_json,sort_order)
        VALUES('u',?1,'user',?2,'{\"kind\":\"fastComputerUse\"}',0)",
            [chat, words],
        )
        .unwrap();
    db.conn()
        .execute(
            "INSERT INTO conversation_turns(id,conversation_id,user_message_id) VALUES('t',?1,'u')",
            [chat],
        )
        .unwrap();
    db.conn().execute("INSERT INTO agent_task_runs(id,turn_id,conversation_id,user_message_id,model,provider,status)
        VALUES('r','t',?1,'u','mock-model','fixture','running')",[chat]).unwrap();
    let state = Arc::new(Mutex::new(State::default()));
    let mut tools =
        ToolRegistry::new().with_computer_use_mode(crate::app_settings::ComputerUseMode::Fast);
    tools.register(Box::new(View(
        state.clone(),
        Arc::new(Desktop::isolated_text_test_camera()),
    )));
    let executor = AgentExecutor::new(
        Box::new(Actor(state.clone(), mode)),
        tools,
        AgentConfig {
            model: Some("mock-model".into()),
            system_prompt: FAST_COMPUTER_USE_PROMPT.into(),
            request_kind: AgentRequestKind::FastComputerUse {
                minimum_reasoning: true,
            },
            native_vision: Some(true),
            max_iterations: limit,
            tool_approval_mode: ToolApprovalMode::AllowAll,
            ..Default::default()
        },
    )
    .with_skills_override(vec![])
    .with_auto_loaded_skills_override(vec![]);
    let (tx, mut rx) = mpsc::channel(2048);
    let result = executor
        .run(
            vec![],
            vec![ContentPart::Text { text: words.into() }],
            &db,
            Some(chat),
            Some("t"),
            tx,
            1,
        )
        .await;
    let result = result.unwrap();
    let s = state.lock().unwrap();
    let reply = result.text_content().to_string();
    println!(
        "continuity mode={mode} actions={} samples={} frames={} final={reply}",
        s.steps, s.model, s.frame
    );
    let mut projected = String::new();
    while let Ok(event) = rx.try_recv() {
        match event {
            AgentEvent::TextDelta { delta }
            | AgentEvent::StreamBlockDelta {
                channel: StreamBlockChannel::Answer,
                delta,
                ..
            } => projected.push_str(&delta),
            AgentEvent::ControllerStatus { content, .. } => {
                assert!(!content.contains("Remaining operation classes"));
                assert!(!content.contains(PARTIAL));
            }
            _ => {}
        }
    }
    assert_eq!(
        projected, reply,
        "only one terminal response may be released"
    );
    let persisted = db
        .get_messages(chat)
        .unwrap()
        .into_iter()
        .filter(|m| m.role == Role::Assistant && m.tool_calls.is_empty() && !m.content.is_empty())
        .map(|m| m.content)
        .collect::<Vec<_>>();
    assert_eq!(
        persisted,
        [reply.clone()],
        "only the final reply can be replayed as an answer"
    );
    (reply, s.steps, s.model)
}

#[tokio::test]
async fn compound_goal_survives_five_early_answers() {
    let (reply, count, _) = run(GOAL, "goal", 18).await;
    assert_eq!(count, 6);
    assert_eq!(reply, FINISHED);
}

#[tokio::test]
async fn explicit_task_stops_on_a_real_handoff() {
    let (reply, count, samples) = run(CHAIN, "blocked", 18).await;
    assert_eq!(reply, BLOCKED);
    assert_eq!(count, 1);
    assert_eq!(samples, 2);
}

#[tokio::test]
async fn explicit_task_does_not_accept_false_success_or_renew_on_noise() {
    let (reply, count, samples) = run(CHAIN, "stall", 18).await;
    assert_eq!(count, 1);
    assert!(samples <= 4);
    assert!(!reply.contains("全部完成"));
    assert!(reply.contains("1/6"));
}

#[tokio::test]
async fn explicit_task_preserves_progress_through_five_early_answers() {
    let (reply, count, _) = run(CHAIN, "explicit", 18).await;
    assert_eq!(count, 6);
    assert_eq!(reply, FINISHED);
}

#[tokio::test]
async fn restricted_draft_cannot_bypass_an_unverifiable_control() {
    let words = format!("{CHAIN}，不要提交。");
    let (reply, count, _) = run(&words, "draft", 18).await;
    assert_eq!(count, 0);
    assert!(reply.contains("已暂停"));
}

#[tokio::test]
async fn tool_narration_and_provisional_finals_never_enter_reply() {
    let (reply, count, _) = run(CHAIN, "mixed", 18).await;
    assert_eq!(count, 6);
    assert_eq!(reply, FINISHED);
}

#[tokio::test]
async fn explicit_task_respects_the_configured_limit() {
    let (reply, count, _) = run(CHAIN, "limit", 2).await;
    assert_eq!(count, 1);
    assert!(reply.contains("1/6"));
}
