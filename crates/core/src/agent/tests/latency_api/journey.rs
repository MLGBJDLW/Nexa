//! Opt-in API trial on an in-memory application. No OS input or capture.
use super::*;
use crate::tools::computer_use_tool::fast_live::Desktop;
use image::{Rgb, RgbImage};

const REQUEST: &str =
    "请点击设置菜单，把阅读界面的主题改成深色，看到已应用后告诉我页面上的结果编号。";
const RESULT: &str = "684219";
const CHAT: &str = "fast-control-reading-fixture";
const TURN: &str = "reading-turn";

// Controls shown on each page. The last field belongs to the hit tester
// only and is never serialized into the model's observation.
const PAGES: [(&str, [&str; 6], usize); 6] = [
    (
        "LIBRARY",
        ["SETTINGS", "RECENT", "BOOKS", "DOWNLOADS", "", ""],
        0,
    ),
    (
        "SETTINGS",
        ["AUDIO", "NOTICES", "DISPLAY", "READING", "LANGUAGE", ""],
        3,
    ),
    (
        "READING",
        ["PAGES", "LAYOUT", "APPEARANCE", "FONTS", "", ""],
        2,
    ),
    (
        "APPEARANCE",
        ["SPACING", "THEME", "TEXT SIZE", "MARGINS", "", ""],
        1,
    ),
    ("THEME", ["", "", "LIGHT", "SYSTEM", "DARK", ""], 4),
    ("REVIEW", ["", "", "BACK", "CANCEL", "", "APPLY"], 5),
];

fn center(slot: usize) -> (u32, u32) {
    (260 + 480 * (slot as u32 % 2), 300 + 240 * (slot as u32 / 2))
}

// A tiny fixed bitmap alphabet keeps every screenshot reproducible without
// depending on installed fonts or a window manager.
fn label(img: &mut RgbImage, x: u32, y: u32, text: &str, color: Rgb<u8>) {
    const FONT: [[u8; 7]; 36] = [
        [14, 17, 17, 31, 17, 17, 17],
        [30, 17, 17, 30, 17, 17, 30],
        [15, 16, 16, 16, 16, 16, 15],
        [30, 17, 17, 17, 17, 17, 30],
        [31, 16, 16, 30, 16, 16, 31],
        [31, 16, 16, 30, 16, 16, 16],
        [15, 16, 16, 23, 17, 17, 15],
        [17, 17, 17, 31, 17, 17, 17],
        [31, 4, 4, 4, 4, 4, 31],
        [7, 2, 2, 2, 2, 18, 12],
        [17, 18, 20, 24, 20, 18, 17],
        [16, 16, 16, 16, 16, 16, 31],
        [17, 27, 21, 21, 17, 17, 17],
        [17, 25, 21, 19, 17, 17, 17],
        [14, 17, 17, 17, 17, 17, 14],
        [30, 17, 17, 30, 16, 16, 16],
        [14, 17, 17, 17, 21, 18, 13],
        [30, 17, 17, 30, 20, 18, 17],
        [15, 16, 16, 14, 1, 1, 30],
        [31, 4, 4, 4, 4, 4, 4],
        [17, 17, 17, 17, 17, 17, 14],
        [17, 17, 17, 17, 17, 10, 4],
        [17, 17, 17, 21, 21, 27, 17],
        [17, 17, 10, 4, 10, 17, 17],
        [17, 17, 10, 4, 4, 4, 4],
        [31, 1, 2, 4, 8, 16, 31],
        [14, 17, 19, 21, 25, 17, 14],
        [4, 12, 4, 4, 4, 4, 14],
        [14, 17, 1, 2, 4, 8, 31],
        [30, 1, 1, 14, 1, 1, 30],
        [2, 6, 10, 18, 31, 2, 2],
        [31, 16, 16, 30, 1, 1, 30],
        [14, 16, 16, 30, 17, 17, 14],
        [31, 1, 2, 4, 8, 8, 8],
        [14, 17, 17, 14, 17, 17, 14],
        [14, 17, 17, 15, 1, 1, 14],
    ];
    for (col, byte) in text.bytes().enumerate() {
        let glyph = match byte {
            b'A'..=b'Z' => (byte - b'A') as usize,
            b'0'..=b'9' => 26 + (byte - b'0') as usize,
            _ => continue,
        };
        for dy in 0..28 {
            for dx in 0..20 {
                if FONT[glyph][dy as usize / 4] & (16 >> (dx / 4)) != 0 {
                    img.put_pixel(x + col as u32 * 24 + dx, y + dy, color);
                }
            }
        }
    }
}

#[derive(Default)]
struct Board {
    frame: u64,
    completed: usize,
    reads: usize,
    attempts: usize,
    wrong: usize,
    repeats: usize,
    rejected: Vec<&'static str>,
    timeline: Vec<u128>,
}

impl Board {
    fn input(&mut self, args: &Value) -> Result<(), &'static str> {
        self.attempts += 1;
        if args["action"] != "click"
            || args.get("button").is_some_and(|b| b != "left")
            || args.get("click_count").is_some_and(|n| n != 1)
            || ["text", "submit", "key_sequence", "commands", "modifiers"]
                .iter()
                .any(|&key| args.get(key).is_some())
        {
            return Err("not_single_click");
        }
        let (Some(x), Some(y)) = (args["x"].as_u64(), args["y"].as_u64()) else {
            return Err("no_point");
        };
        let slot = (0..6).find(|&i| {
            let (cx, cy) = center(i);
            x.abs_diff(cx.into()) < 200 && y.abs_diff(cy.into()) < 88
        });
        if slot.is_some_and(|i| PAGES[..self.completed].iter().any(|p| p.2 == i)) {
            self.repeats += 1;
        }
        if self.frame == 0 || args["frame"] != self.frame {
            return Err("stale_frame");
        }
        let Some(page) = PAGES.get(self.completed) else {
            return Err("after_completion");
        };
        if slot != Some(page.2) {
            self.wrong += 1;
            return Err("wrong_control");
        }
        self.completed += 1;
        Ok(())
    }

    fn view(&self, read: bool) -> ToolOutput {
        let (title, labels) = PAGES
            .get(self.completed)
            .map(|p| (p.0, p.1))
            .unwrap_or(("APPLIED", [""; 6]));
        let dark = self.completed >= PAGES.len() - 1;
        let bg = if dark {
            Rgb([24, 32, 48])
        } else {
            Rgb([238, 243, 249])
        };
        let ink = if dark {
            Rgb([240, 245, 255])
        } else {
            Rgb([24, 32, 48])
        };
        let mut image = RgbImage::from_pixel(1000, 500, bg);
        label(&mut image, 60, 18, title, ink);
        label(&mut image, 680, 18, &format!("FRAME {}", self.frame), ink);
        let detail = match self.completed {
            4 => "CURRENT THEME LIGHT".to_owned(),
            5 => "SELECTED THEME DARK".to_owned(),
            6 => format!("THEME DARK   RESULT ID {RESULT}"),
            _ => String::new(),
        };
        label(&mut image, 60, 60, &detail, ink);
        // An unrelated live activity strip changes on every observation.
        // Its motion is never credited as a successful action.
        for x in 60..940u32 {
            for y in 460..480u32 {
                let noise = ((x * 17 + y * 31 + self.frame as u32 * 43) % 130) as u8;
                image.put_pixel(x, y, Rgb([noise, noise + 35, noise + 65]));
            }
        }
        let mut hints = Vec::new();
        for (i, name) in labels
            .iter()
            .enumerate()
            .filter(|(_, name)| !name.is_empty())
        {
            let (x, y) = center(i);
            let selected = self.completed == 4 && *name == "LIGHT";
            let fill = if selected {
                Rgb([17, 120, 90])
            } else {
                Rgb([38, 81, 151])
            };
            for dx in x - 200..x + 200 {
                for dy in y / 2 - 44..y / 2 + 44 {
                    image.put_pixel(dx, dy, fill);
                }
            }
            label(
                &mut image,
                x - name.len() as u32 * 12,
                y / 2 - 14,
                name,
                Rgb([255, 255, 255]),
            );
            hints.push(json!({"name":name,"role":"button","x":x,"y":y,"selected":selected}));
        }
        let mut png = std::io::Cursor::new(Vec::new());
        image.write_to(&mut png, image::ImageFormat::Png).unwrap();
        let n = self.frame;
        let prior = n - 1;
        let mut out = ToolOutput::text("Synthetic reading app");
        out.llm_content = format!(
            "FRAME {n}. {title}. {detail}. Visible controls with center coordinates normalized 0..1000: {}",
            Value::Array(hints.clone())
        );
        out.data = Some(json!({
            "frame":n, "sourceFrame":prior, "baselineFrame":prior,
            "status":if read{"inspection"}else{"input_delivered"},
            "fullDesktop":true, "cropped":false, "redacted":false, "labelBand":0,
            "sameView":prior>0,"sameReceiver":prior>0,"inputEpochMatched":(prior>0).then_some(true),
            "foregroundChanged":false, "screenChanged":prior>0, "targetRegionChanged":!read,
            "menuVisible":false, "controlHints":hints,
            "pointerDispatch":{"action":if read{"observe"}else{"click"},"requestedDelivered":!read,"incompleteBatch":false,
                "button":"left","buttonDown":u8::from(!read),"buttonUp":u8::from(!read)},
            "evidence":{"delivery":if read{"not_sent"}else{"delivered"},"uncertain":false,
                "effectObserved":!read,"effectVerified":false}
        }));
        out.attachments.push(ToolOutputAttachment {
            name: format!("reading-{n}.png"),
            mime_type: "image/png".into(),
            data: json!({"base64":STANDARD.encode(png.into_inner())}),
        });
        out
    }
}

struct ReadingApp {
    board: Arc<Mutex<Board>>,
    camera: Arc<Desktop>,
    start: Instant,
}

#[async_trait]
impl Tool for ReadingApp {
    fn name(&self) -> &str {
        "nexa_desktop"
    }
    fn ownership_selector(&self) -> &str {
        "computer_control"
    }
    fn desktop_camera(&self, _: &str) -> Option<Arc<Desktop>> {
        Some(self.camera.clone())
    }
    fn text_follow_camera(&self, _: &str) -> Option<Arc<Desktop>> {
        None
    }
    fn description(&self) -> &str {
        "Observe the current window. Click one visible control using its latest FRAME and normalized x,y. Each click returns the updated screen."
    }
    fn parameters_schema(&self) -> Value {
        json!({"type":"object","properties":{
            "action":{"type":"string","enum":["observe","click"]},
            "frame":{"type":"integer","minimum":1},
            "x":{"type":"integer","minimum":0,"maximum":1000},
            "y":{"type":"integer","minimum":0,"maximum":1000},
            "button":{"type":"string","enum":["left"]},
            "click_count":{"type":"integer","enum":[1]}
        },"required":["action"],"additionalProperties":false})
    }
    fn is_read_only(&self, args: &Value) -> bool {
        args["action"] == "observe"
    }
    fn is_concurrency_safe(&self, _: &Value) -> bool {
        false
    }
    fn requires_confirmation(&self, args: &Value) -> bool {
        !self.is_read_only(args)
    }
    async fn execute(&self, ctx: ToolExecutionContext<'_>) -> Result<ToolResult, CoreError> {
        let args: Value = serde_json::from_str(ctx.arguments).unwrap_or_default();
        let mut state = self.board.lock().unwrap();
        let read = self.is_read_only(&args);
        if read {
            state.reads += 1;
        } else if let Err(code) = state.input(&args) {
            state.rejected.push(code);
            return Ok(ToolResult::from_output(
                ctx.call_id,
                true,
                ToolOutput::text("No input sent. Inspect the current screen."),
            ));
        } else {
            state.timeline.push(self.start.elapsed().as_millis());
        }
        state.frame += 1;
        self.camera.publish_single_window_test_frame(state.frame);
        Ok(ToolResult::from_output(
            ctx.call_id,
            false,
            state.view(read),
        ))
    }
}

#[tokio::test]
#[ignore = "billable saved API trial with synthetic screenshots only"]
async fn configured_api_journey() {
    let name = std::env::var("NEXA_LATENCY_SAVED_PROVIDER")
        .expect("Select an official saved API connection");
    let route = saved_route(&name);
    let provider = create_provider(route.config.clone()).expect("Could not create API provider");
    let db = Database::open_memory().unwrap();
    {
        let conn = db.conn();
        conn.execute(
            "INSERT INTO conversations(id,provider,model) VALUES(?1,?2,?3)",
            rusqlite::params![CHAT, route.name, &route.model],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO messages(id,conversation_id,role,content,artifacts_json,sort_order)
            VALUES('u',?1,'user',?2,'{\"kind\":\"fastComputerUse\",\"computerUseFast\":true}',0)",
            rusqlite::params![CHAT, REQUEST],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO conversation_turns(id,conversation_id,user_message_id) VALUES(?1,?2,'u')",
            [TURN, CHAT],
        )
        .unwrap();
        conn.execute("INSERT INTO agent_task_runs(id,turn_id,conversation_id,user_message_id,model,provider,status)
            VALUES('r',?1,?2,'u',?3,?4,'running')",rusqlite::params![TURN,CHAT,&route.model,route.name]).unwrap();
    }
    let board = Arc::new(Mutex::new(Board::default()));
    let mut registry =
        ToolRegistry::new().with_computer_use_mode(crate::app_settings::ComputerUseMode::Fast);
    let start = Instant::now();
    registry.register(Box::new(ReadingApp {
        board: board.clone(),
        camera: Arc::new(Desktop::isolated_text_test_camera()),
        start,
    }));
    let executor = AgentExecutor::new(
        provider,
        registry,
        AgentConfig {
            provider_type: Some(route.config.provider_type),
            model: Some(route.model.clone()),
            system_prompt: FAST_COMPUTER_USE_PROMPT.into(),
            context_window: Some(131_072),
            max_iterations: 18,
            temperature: Some(0.),
            reasoning_enabled: Some(false),
            native_vision: Some(true),
            request_kind: AgentRequestKind::FastComputerUse {
                minimum_reasoning: true,
            },
            tool_approval_mode: ToolApprovalMode::Ask,
            ..Default::default()
        },
    )
    .with_approval_callback(Arc::new(|_| {
        Box::pin(async { ApprovalDecision::AllowOnce })
    }))
    .with_skills_override(Vec::new())
    .with_auto_loaded_skills_override(Vec::new());
    let (tx, mut rx) = mpsc::channel(512);
    let drain = tokio::spawn(async move {
        let (mut requests, mut errors, mut continuations) = (0usize, 0usize, 0usize);
        while let Some(event) = rx.recv().await {
            match event {
                AgentEvent::ControllerStatus { code, .. } if code == "model_request_started" => {
                    requests += 1
                }
                AgentEvent::ControllerStatus { code, .. }
                    if code == "control_task_continuation"
                        || code == "control_goal_continuation" =>
                {
                    continuations += 1
                }
                AgentEvent::ToolRunCompleted { run } if run.status != ToolRunStatus::Completed => {
                    errors += 1
                }
                _ => {}
            }
        }
        (requests, errors, continuations)
    });
    let result = tokio::time::timeout(
        Duration::from_secs(120),
        executor.run(
            vec![],
            vec![ContentPart::Text {
                text: REQUEST.to_owned(),
            }],
            &db,
            Some(CHAT),
            Some(TURN),
            tx,
            1,
        ),
    )
    .await;
    drop(executor);
    let (requests, errors, continuations) = drain.await.unwrap();
    let usage_calls: usize = db
        .conn()
        .query_row(
            "SELECT count(*) FROM ai_usage_records WHERE operation_kind='agent_main'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let state = board.lock().unwrap();
    let (confirmed, error) = match result {
        Ok(Ok(answer)) => {
            let text = answer.text_content();
            let confirmed = state.completed == PAGES.len()
                && text
                    .split(|c: char| !c.is_ascii_digit())
                    .any(|v| v == RESULT);
            let reason = if !state.rejected.is_empty() {
                Some("rejected_input")
            } else if errors > 0 {
                Some("tool_error")
            } else if state.completed < PAGES.len() {
                Some("early_stop")
            } else if !confirmed {
                Some("result_missing")
            } else {
                None
            };
            (confirmed, reason)
        }
        Ok(Err(error)) => (false, Some(failure_kind(&error.to_string()))),
        Err(_) => (false, Some("timeout")),
    };
    println!(
        "NEXA_JOURNEY {}",
        json!({
            "case":"reading_theme","provider":route.name,"model":route.model,
            "steps":state.completed,"required":PAGES.len(),"attempts":state.attempts,
            "wrong":state.wrong,"repeated":state.repeats,"rejected":state.rejected,
            "confirmed":confirmed,"reads":state.reads,"model_calls":requests.max(usage_calls),
            "tool_errors":errors,"continuations":continuations,"step_ms":state.timeline,
            "total_ms":start.elapsed().as_millis(),"correct":confirmed && error.is_none(),"error":error
        })
    );
}
