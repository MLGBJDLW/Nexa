//! In-memory Start / Search sequence, including the actual model request.
//! No shell, desktop capture, account or external provider is involved.
use super::*;
use crate::tools::computer_use_tool::fast_live::Desktop;
use base64::{engine::general_purpose::STANDARD, Engine as _};

fn frame_png(frame: usize) -> Vec<u8> {
    let mut bytes = std::io::Cursor::new(Vec::new());
    let pixels = image::RgbaImage::from_pixel(2, 2, image::Rgba([frame as u8, 45, 60, 255]));
    pixels
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap();
    bytes.into_inner()
}

struct Menu {
    camera: Arc<Desktop>,
    actions: Arc<Mutex<Vec<String>>>,
    omit_after: usize,
    delayed: bool,
}

#[async_trait]
impl Tool for Menu {
    fn name(&self) -> &str {
        "nexa_desktop"
    }
    fn description(&self) -> &str {
        "Isolated Start menu"
    }
    fn ownership_selector(&self) -> &str {
        "computer_control"
    }
    fn desktop_camera(&self, _: &str) -> Option<Arc<Desktop>> {
        Some(self.camera.clone())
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
        let mut actions = self.actions.lock().unwrap();
        let n = actions.len() + 1;
        match n {
            1 => assert_eq!(args["action"], "observe"),
            2 => assert_eq!(
                args,
                json!({"action":"press","key_sequence":"win","frame":1})
            ),
            3 => assert_eq!(args, json!({"action":"type","text":"微信","frame":2})),
            4 if self.delayed => assert_eq!(
                args,
                json!({"action":"look","view":"desktop","wait_ms":450})
            ),
            4 => assert_eq!(
                args["action"], "observe",
                "missing pixels must never repeat a gesture"
            ),
            _ => panic!("unexpected input or second recovery: {args}"),
        }
        // The real draft guard binds key and text proposals to a native
        // receiver even for a fixture. Publish only the synthetic window.
        self.camera.publish_test_frame(n as u64);
        actions.push(call.call_id.to_owned());
        let read = self.is_read_only(&args);
        let mut out = ToolOutput::text("menu fixture");
        out.llm_content = format!("FRAME {n}");
        out.data = Some(
            json!({"frame":n,"sourceFrame":args["frame"],"baselineFrame":n-1,
            "status":if read{"inspection"}else if n==3{"field_filled"}else{"input_delivered"},
            "captureMs":2,"fullDesktop":true,"cropped":false,"screenChanged":true,
            "sameReceiver":true,"sameView":true,"inputEpochMatched":true,
            "requestedAppState":"absent","startSurface":if n>1{Some("search")}else{None},
            "startSearchReady":n>1,"startTransitionVerified":n==2,
            "evidence":{"delivery":if read{"not_sent"}else{"delivered"},"effectObserved":!read,"uncertain":false}}),
        );
        if n < 3 || n > self.omit_after {
            out.attachments.push(crate::tools::ToolOutputAttachment {
                name: "menu.png".into(),
                mime_type: "image/png".into(),
                data: json!({"base64":STANDARD.encode(frame_png(n))}),
            });
        }
        Ok(ToolResult::from_output(call.call_id, false, out))
    }
}

struct Model(Arc<AtomicUsize>, usize, Arc<Mutex<Vec<String>>>, bool);
#[async_trait]
impl LlmProvider for Model {
    fn name(&self) -> &str {
        "test-request-projection"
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
        let sample = self.0.fetch_add(1, Ordering::SeqCst);
        let expected_frame = if self.3 && sample == 0 { 3 } else { self.1 };
        let actions = self.2.lock().unwrap();
        assert_eq!(
            actions.len(),
            expected_frame,
            "model sampled before the correct menu image: {actions:?}"
        );
        let expected = actions.last().unwrap();
        let tool = request
            .messages
            .iter()
            .rev()
            .find(|m| m.role == Role::Tool)
            .unwrap();
        assert_eq!(tool.name.as_deref(), Some(expected.as_str()));
        let images: Vec<_> = request.messages.iter().filter(|m| m.has_images()).collect();
        let latest = images.last().expect("no image reached the actor");
        let [(parts, origin)] = latest.screen_tool_parts() else {
            panic!("missing unique image binding")
        };
        assert_eq!(origin, expected);
        let encoded = latest.parts[parts.clone()]
            .iter()
            .filter_map(|part| match part {
                ContentPart::Image { data, media_type } if media_type == "image/png" => {
                    Some(STANDARD.decode(data).unwrap())
                }
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(
            encoded,
            [frame_png(expected_frame)],
            "the image must be from the exact latest tool call"
        );
        if self.1 == 4 && !self.3 {
            assert_eq!(images.len(), 1, "old pixels must retire before a recovery");
        }
        let chunk = StreamChunk {
            delta: if self.3 && sample == 0 {
                "搜索结果中没有可核实的应用。".into()
            } else {
                "应用未安装，搜索中没有结果。".into()
            },
            tool_call_delta: None,
            finish_reason: Some(FinishReason::Stop),
            usage: None,
            thinking_delta: None,
        };
        crate::llm::provider_events_from_chunk_stream(Box::pin(stream::iter(vec![Ok(chunk)])))
    }
}

#[tokio::test]
async fn fast_desktop_projection_missing_search_image_only_refreshes_once_without_retyping() {
    for (omit_after, views, samples) in [(2, 3, 1), (3, 4, 1), (4, 4, 0)] {
        check_menu(omit_after, views, samples, false).await;
    }
}

#[tokio::test]
async fn fast_desktop_projection_verified_but_slow_search_rechecks_one_full_view() {
    check_menu(2, 4, 2, true).await;
}

async fn check_menu(omit_after: usize, views: usize, samples: usize, delayed: bool) {
    let db = Database::open_memory().unwrap();
    // Native sessions and emergency-stop tokens are keyed outside the
    // in-memory DB. Parallel scenarios must not share those identifiers.
    // Keep the actual control-bar namespace: ordinary chat sessions do
    // not acquire the desktop vision and follow-through controllers.
    let chat = format!("fast-control-menu-{omit_after}-{delayed}");
    let turn = format!("{chat}-turn");
    {
        let conn = db.conn();
        conn.execute(
            "INSERT INTO conversations(id,provider,model) VALUES(?1,'fixture','mock-model')",
            [&chat],
        )
        .unwrap();
        conn.execute(
            r#"INSERT INTO messages(id,conversation_id,role,content,artifacts_json,sort_order)
            VALUES('u',?1,'user','打开微信','{"kind":"fastComputerUse"}',0)"#,
            [&chat],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO conversation_turns(id,conversation_id,user_message_id) VALUES(?1,?2,'u')",
            [&turn, &chat],
        )
        .unwrap();
        conn.execute("INSERT INTO agent_task_runs(id,turn_id,conversation_id,user_message_id,model,provider,status)
            VALUES('r',?1,?2,'u','mock-model','fixture','running')",[&turn,&chat]).unwrap();
    }
    let actions = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::new(AtomicUsize::new(0));
    let mut tools =
        ToolRegistry::new().with_computer_use_mode(crate::app_settings::ComputerUseMode::Fast);
    tools.register(Box::new(Menu {
        camera: Arc::default(),
        actions: actions.clone(),
        omit_after,
        delayed,
    }));
    let agent = AgentExecutor::new(
        Box::new(Model(seen.clone(), views, actions.clone(), delayed)),
        tools,
        AgentConfig {
            model: Some("mock-model".into()),
            system_prompt: FAST_COMPUTER_USE_PROMPT.into(),
            native_vision: Some(true),
            tool_approval_mode: ToolApprovalMode::AllowAll,
            request_kind: AgentRequestKind::FastComputerUse {
                minimum_reasoning: true,
            },
            max_iterations: 8,
            ..Default::default()
        },
    );
    let (tx, mut rx) = mpsc::channel(512);
    let answer = crate::tools::computer_input::with_handoff_epoch(
        100 + 2 * omit_after as u64 + u64::from(delayed),
        agent.run(
            vec![],
            vec![ContentPart::Text {
                text: "打开微信".into(),
            }],
            &db,
            Some(&chat),
            Some(&turn),
            tx,
            1,
        ),
    )
    .await
    .unwrap();
    let mut streamed = String::new();
    while let Ok(event) = rx.try_recv() {
        if let AgentEvent::TextDelta { delta } = event {
            streamed.push_str(&delta);
        }
    }
    assert!(
        !streamed.contains("没有可核实的应用"),
        "provisional search result was streamed"
    );
    assert_eq!(
        actions.lock().unwrap().len(),
        views,
        "omitted through {omit_after}"
    );
    assert_eq!(seen.load(Ordering::SeqCst), samples);
    if delayed {
        assert!(answer.text_content().contains("未安装"));
        assert!(
            !answer.text_content().contains("没有可核实的应用"),
            "the provisional answer escaped"
        );
    }
    if samples == 0 {
        assert!(
            answer.text_content().contains("截图"),
            "{:?}",
            answer.text_content()
        );
    }
}
