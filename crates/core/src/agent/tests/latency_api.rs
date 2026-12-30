//! Explicit, billable integration test. Run only this ignored test in a fresh
//! process. Set DEEPSEEK_API_KEY, optional comma-separated NEXA_LATENCY_CASES
//! and NEXA_LATENCY_REPEAT. The separate saved-provider test is opt-in,
//! uses one pinned direct API, and never opens the user's chat or browser.
use super::*;
use crate::llm::{create_provider, ProviderConfig};
use crate::tools::{ToolExecutionContext, ToolOutput};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde_json::{json, Value};
use std::time::Instant;

#[cfg(all(windows, feature = "desktop-control"))]
mod journey;

const MODEL: &str = "deepseek-flash";
const CASES: [&str; 12] = [
    "chat_zh",
    "chat_en",
    "long_zh",
    "long_en",
    "browser_zh",
    "browser_en",
    "panel_zh",
    "panel_en",
    "panel_static",
    "panel_position",
    "history_zh",
    "history_en",
];
const SESSION: &str = "browser_a256b19e570043bda829963ab3a30dad";
const TAB: &str = "tab_30b8f5a160af4af695091645da660f09";

fn task(case: &str) -> (String, String) {
    match case {
        "chat_zh" => ("将 75 减去 28，只回复计算结果的阿拉伯数字。".into(), "47".into()),
        "chat_en" => ("Return the uppercase initials of Mountain Pine Lake. Output only the three letters.".into(), "MPL".into()),
        "long_zh" | "long_en" => {
            let rows = (0..192).map(|i| format!("R{i:03}=V{:04}\n", (i*273+17)%10000)).collect::<String>();
            let query = if case == "long_zh" {
                "从表内依次提取 R135、R017、R082 的值，仅用英文逗号连接，不加空格或解释。"
            } else {
                "Extract the values for R135, R017, R082 in that order. Return only the three values separated by commas, without spaces."
            };
            let answer = [135,17,82].map(|i| format!("V{:04}", (i*273+17)%10000)).join(",");
            (format!("{rows}\n{query}"), answer)
        }
        "browser_zh" => ("用 computer_use 观察当前浏览器标签页，点击一次“日历”按钮。不要点其他控件，核实后结束。".into(), "e_2".into()),
        "browser_en" => ("Use computer_use to observe the current browser tab. Click the Notes button once, verify the result and stop.".into(), "e_5".into()),
        "panel_zh" => ("请在当前画面中单击红色方块一次。".into(), "red".into()),
        "panel_en" => ("Click the blue square once on this screen.".into(), "blue".into()),
        "panel_static" => ("Click the red square once on this screen.".into(), "red".into()),
        "panel_position" => ("单击右边的方块一次。".into(), "blue".into()),
        "history_zh" => ("更正一下，改到周五，房间不变。仅按“星期|房间号|人数”回复，星期写成周几，其他两项只写数字。".into(), "周五|406|12".into()),
        "history_en" => ("Change the quantity of pears to 7 and leave the rest unchanged. Return only the item names in descending order of quantity, separated by commas with no spaces.".into(), "pears,figs,plums".into()),
        _ => unreachable!(),
    }
}

#[derive(Default)]
struct Trial {
    start: Option<Instant>,
    first_action_ms: Option<u128>,
    reads: usize,
    observed_after_action: bool,
    attempts: usize,
    rejected: usize,
    frame: usize,
    hits: Vec<String>,
    rejection_codes: Vec<&'static str>,
}

// Two disjoint targets. The model gets only the rendered pixels and current
// frame number. The hit test below reads the actual submitted coordinates.
fn board(selected: Option<&str>) -> ToolOutputAttachment {
    let pixels = image::RgbImage::from_fn(600, 400, |x, y| {
        let color = match (x, y) {
            (60..240, 110..290) if selected != Some("red") => [223, 31, 45],
            (360..540, 110..290) if selected != Some("blue") => [21, 73, 229],
            (60..240 | 360..540, 110..290) => [14, 183, 76],
            _ => [239, 240, 242],
        };
        image::Rgb(color)
    });
    let mut png = std::io::Cursor::new(Vec::new());
    pixels.write_to(&mut png, image::ImageFormat::Png).unwrap();
    ToolOutputAttachment {
        name: "fixture.png".into(),
        mime_type: "image/png".into(),
        data: json!({"base64":STANDARD.encode(png.into_inner())}),
    }
}

struct Fixture {
    panel: bool,
    static_screen: bool,
    log: Arc<Mutex<Trial>>,
    #[cfg(all(windows, feature = "desktop-control"))]
    camera: Arc<crate::tools::computer_use_tool::fast_live::Desktop>,
}

// Offline Chromium render of the six declared controls, with a selection
// indicator at the active row. Derive the receipt from actual PNG bytes.
fn browser_view(n: usize, selected: Option<&str>) -> ToolOutput {
    let mut bitmap = image::load_from_memory(include_bytes!(
        "../../../../../testdata/computer-use/latency-buttons.png"
    ))
    .unwrap()
    .into_rgb8();
    let elements: Vec<_> = ["Home", "日历", "Contacts", "Draft", "Notes", "Settings"]
        .iter()
        .enumerate()
        .map(|(i, name)| {
            let id = format!("e_{}", i + 1);
            let pressed = selected == Some(id.as_str());
            let top = 40 + i as u32 * 65;
            if pressed {
                for y in top..top + 35 {
                    for x in 80..89 {
                        bitmap.put_pixel(x, y, image::Rgb([0, 134, 75]));
                    }
                }
            }
            json!({"name":name,"role":"button","tag":"button","visible":true,
                "enabled":true,"inputType":null,"href":null,"ref":id,"pressed":pressed,
                "bounds":{"x":80,"y":top,"width":180,"height":35}})
        })
        .collect();
    let mut png = std::io::Cursor::new(Vec::new());
    bitmap.write_to(&mut png, image::ImageFormat::Png).unwrap();
    let png = png.into_inner();
    let page = json!({"sessionId":SESSION,"tabId":TAB,"observationId":format!("obs_{n:032x}"),
        "url":"https://fixture.invalid/","capturedAtMs":chrono::Utc::now().timestamp_millis(),
        "elements":elements,"selectedRef":selected,
        "observationCoverage":{"query":"","offset":0,"returned":6,"totalMatches":6,"hasMore":false,"nextOffset":null},
        "frameLimitations":{"unavailableCount":0,"detailsOmitted":false,"frames":[]},
        "viewport":{"width":340,"height":440,"elementRefInputAvailable":true,"privateInputVisible":false,"opaqueAreas":[]},
        "screenshot":{"contentHash":blake3::hash(&png).to_hex().to_string(),
          "width":340,"height":440,"mimeType":"image/png","byteLength":png.len()}});
    let mut out = ToolOutput::text("Observed the synthetic test tab.");
    out.llm_content =
        crate::tools::browser_session_tool::browser_observation_for_model(&page).unwrap();
    out.artifacts = Some(json!({"kind":"browserObservation","observation":page}));
    out.data = Some(page);
    out.attachments.push(ToolOutputAttachment {
        name: "tab.png".into(),
        mime_type: "image/png".into(),
        data: json!({"base64":STANDARD.encode(png)}),
    });
    out
}

#[test]
fn browser_latency_uses_real_fresh_screenshot_receipts() {
    let first = browser_view(1, None);
    let next = browser_view(2, Some("e_2"));
    assert_ne!(
        first.data.as_ref().unwrap()["screenshot"]["contentHash"],
        next.data.as_ref().unwrap()["screenshot"]["contentHash"]
    );
    let result = ToolResult::from_output("check", false, next);
    assert!(crate::workflow_ir::is_verified_browser_visual_observation(
        "browser_session",
        result.artifacts.as_ref()
    ));
}

#[async_trait]
impl Tool for Fixture {
    fn active_browser_tab(&self, conversation_id: &str) -> Option<(String, String, u64)> {
        (!self.panel && conversation_id == "fixture").then(|| (SESSION.into(), TAB.into(), 1))
    }
    fn name(&self) -> &str {
        if self.panel {
            "nexa_desktop"
        } else {
            "browser_session"
        }
    }
    fn ownership_selector(&self) -> &str {
        if self.panel {
            "computer_control"
        } else {
            self.name()
        }
    }
    #[cfg(all(windows, feature = "desktop-control"))]
    fn desktop_camera(
        &self,
        _: &str,
    ) -> Option<Arc<crate::tools::computer_use_tool::fast_live::Desktop>> {
        self.panel.then(|| self.camera.clone())
    }
    #[cfg(all(windows, feature = "desktop-control"))]
    fn text_follow_camera(
        &self,
        _: &str,
    ) -> Option<Arc<crate::tools::computer_use_tool::fast_live::Desktop>> {
        // Never start the live compositor, even in a desktop-enabled build.
        None
    }
    fn description(&self) -> &str {
        "Isolated fixture. Observe before clicking. Exactly one click is requested."
    }
    fn parameters_schema(&self) -> Value {
        if self.panel {
            use crate::live_analysis::fast_control;
            fast_control::desktop_definition(fast_control::definition(), false, true).parameters
        } else {
            json!({"type":"object","properties":{
                "action":{"type":"string","enum":["observe","click"]},
                "sessionId":{"type":"string"},"tabId":{"type":"string"},
                "observationId":{"type":"string"},"targetRef":{"type":"string"}},
                "required":["action"],"additionalProperties":false})
        }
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
        let mut log = self.log.lock().unwrap();
        let read = self.is_read_only(&args);
        let prior = log.frame;
        if read {
            log.reads += 1;
            if !log.hits.is_empty() {
                log.observed_after_action = true;
            }
        } else {
            log.attempts += 1;
            let hit = if prior == 0 || args["action"] != "click" {
                None
            } else if self.panel && args["frame"] == prior {
                match (args["x"].as_u64(), args["y"].as_u64()) {
                    (Some(100..=399), Some(275..=724)) => Some("red"),
                    (Some(600..=899), Some(275..=724)) => Some("blue"),
                    _ => None,
                }
            } else if !self.panel
                // The active tab is the only tab. Like NativeBrowserSessionTool,
                // accept omitted session/tab IDs but never a conflicting one.
                && args.get("sessionId").is_none_or(|id| id == SESSION)
                && args.get("tabId").is_none_or(|id| id == TAB)
                && args["observationId"] == format!("obs_{prior:032x}")
            {
                args["targetRef"]
                    .as_str()
                    .filter(|s| matches!(*s, "e_1" | "e_2" | "e_3" | "e_4" | "e_5" | "e_6"))
            } else {
                None
            };
            let Some(hit) = hit else {
                log.rejected += 1;
                log.rejection_codes.push(if prior == 0 {
                    "no_observation"
                } else if args["action"] != "click" {
                    "unexpected_action"
                } else if self.panel && args["frame"] != prior {
                    "wrong_frame"
                } else if self.panel {
                    "missed_target"
                } else if args.get("sessionId").is_some_and(|id| id != SESSION) {
                    "wrong_session"
                } else if args.get("tabId").is_some_and(|id| id != TAB) {
                    "wrong_tab"
                } else if args["observationId"] != format!("obs_{prior:032x}") {
                    "wrong_observation"
                } else {
                    "unknown_ref"
                });
                return Ok(ToolResult::from_output(
                    ctx.call_id,
                    true,
                    ToolOutput::text("No input sent. Check the current target."),
                ));
            };
            if log.first_action_ms.is_none() {
                log.first_action_ms = Some(log.start.unwrap().elapsed().as_millis());
            }
            log.hits.push(hit.to_string());
        }
        log.frame += 1;
        let n = log.frame;
        let selected = log.hits.last().map(String::as_str);
        let mut out = ToolOutput::text("Fixture observation");
        if self.panel {
            // Satisfy the host's real draft/receiver checks. This test helper
            // projects immutable fixture windows at y=-100000, off the desktop.
            // No sampler, native tool or live camera is installed.
            #[cfg(all(windows, feature = "desktop-control"))]
            self.camera.publish_test_frame(n as u64);
            out.llm_content = format!("FRAME {n}. Coordinates normalized to 0..1000.");
            out.attachments
                .push(board(selected.filter(|_| !self.static_screen)));
            let changed = !read && !self.static_screen;
            out.data = Some(json!({"frame":n,"sourceFrame":prior,"baselineFrame":prior,
                "status":if read{"inspection"}else{"input_delivered"},"fullDesktop":true,
                "cropped":false,"redacted":false,"labelBand":0,"sameView":true,"sameReceiver":true,"inputEpochMatched":true,
                "foregroundChanged":false,"screenChanged":changed,"targetRegionChanged":changed,
                "menuVisible":false,
                "pointerDispatch":{"action":args["action"],"button":"left","requestedDelivered":!read,"incompleteBatch":false,
                    "buttonDown":u8::from(!read),"buttonUp":u8::from(!read)},
                "evidence":{"delivery":if read{"not_sent"}else{"delivered"},
                    "uncertain":false,"effectObserved":!read,"effectVerified":false}}));
        } else {
            out = browser_view(n, selected);
            if !read {
                let interaction = json!({"observationConsumed":true,"delivery":"inputSent",
                    "evidence":"changed","condition":"notRequested"});
                out.data.as_mut().unwrap()["interaction"] = interaction.clone();
                out.artifacts.as_mut().unwrap()["observation"]["interaction"] = interaction;
                out.llm_content =
                    crate::tools::browser_session_tool::browser_observation_for_model(
                        out.data.as_ref().unwrap(),
                    )
                    .unwrap();
            }
        }
        Ok(ToolResult::from_output(ctx.call_id, false, out))
    }
}

struct Route {
    name: &'static str,
    model: String,
    config: ProviderConfig,
}

// Only this explicit ignored test can access the saved route. Open in read-only
// mode, with no migrations or changes to the active selection, and never allow
// a command-line URL override or a credential to be moved to a different host.
#[cfg(windows)]
fn saved_route(name: &str) -> Route {
    let (name, url) = match name {
        "qwen" => (
            "qwen",
            "https://token-plan.cn-beijing.maas.aliyuncs.com/compatible-mode/v1",
        ),
        "alibaba_model_studio" => (
            "alibaba_model_studio",
            "https://dashscope.aliyuncs.com/compatible-mode/v1",
        ),
        "google" => ("google", "https://generativelanguage.googleapis.com/v1beta"),
        "deep_seek" => ("deep_seek", "https://api.deepseek.com"),
        "open_ai" => ("open_ai", "https://api.openai.com/v1"),
        "openrouter" => ("openrouter", "https://openrouter.ai/api/v1"),
        _ => panic!("Select a supported official API connection"),
    };
    let path = dirs::config_dir()
        .expect("No settings directory")
        .join("com.nexa.desktop/nexa.db");
    let conn =
        rusqlite::Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .expect("Cannot open existing settings read-only");
    crate::private_database::unlock(&conn, &path).expect("Cannot unlock settings");
    conn.execute_batch("PRAGMA query_only=ON").unwrap();
    let id: String = conn
        .query_row(
            "SELECT id FROM agent_configs
        WHERE provider=?1 AND rtrim(base_url,'/')=?2 AND length(api_key)>0
        GROUP BY provider HAVING count(*)=1",
            rusqlite::params![name, url],
            |r| r.get(0),
        )
        .expect("Expected a single saved connection for this provider and endpoint");
    let saved = crate::conversation::agent_config_on_connection(&conn, &id)
        .unwrap_or_else(|_| panic!("Saved connection unavailable"));
    assert!(
        saved.base_url.as_deref().map(|s| s.trim_end_matches('/')) == Some(url)
            && saved.provider == name
    );
    Route {
        name,
        model: saved.model,
        config: ProviderConfig {
            provider_type: crate::provider_registry::provider_type_for_parts(name, Some(url)),
            base_url: Some(url.into()),
            api_key: Some(saved.api_key),
            org_id: None,
            timeout_secs: Some(35),
            streaming: saved.provider_streaming,
        },
    }
}

fn failure_kind(message: &str) -> &'static str {
    let text = message.to_ascii_lowercase();
    for (kind, terms) in [
        (
            "quota",
            &[
                "insufficient_quota",
                "insufficient balance",
                "quota exceeded",
                "402",
            ][..],
        ),
        ("auth", &["401", "403", "unauthorized", "invalid api key"]),
        ("rate_limit", &["429", "rate limit"]),
        (
            "vision",
            &["image input", "support image", "vision", "multimodal"],
        ),
        (
            "model",
            &["404", "model not found", "unknown model", "does not exist"],
        ),
        ("invalid_request", &["400", "invalid request"]),
        ("network", &["connect", "timed out", "timeout", "tls"]),
        (
            "stale",
            &["stale", "observation_id", "observationid", "observation id"],
        ),
        ("loop", &["loop", "repeated", "repeating", "identical"]),
        ("verification", &["verif", "workflow", "confirmation"]),
        (
            "arguments",
            &["arguments", "invalid", "required", "unsupported"],
        ),
    ] {
        if terms.iter().any(|word| text.contains(word)) {
            return kind;
        }
    }
    "other"
}

// Offer the real desktop schema without installing a tool that might
// inspect or modify the host. These tasks need no external resources.
struct InertSkill;
#[async_trait]
impl Tool for InertSkill {
    fn name(&self) -> &str {
        "manage_skill"
    }
    fn description(&self) -> &str {
        static TOOL: crate::tools::manage_skill_tool::ManageSkillTool =
            crate::tools::manage_skill_tool::ManageSkillTool::Desktop;
        TOOL.description()
    }
    fn parameters_schema(&self) -> Value {
        crate::tools::manage_skill_tool::ManageSkillTool::Desktop.parameters_schema()
    }
    async fn execute(&self, ctx: ToolExecutionContext<'_>) -> Result<ToolResult, CoreError> {
        Ok(ToolResult::from_output(
            ctx.call_id,
            true,
            ToolOutput::text("Unavailable during this isolated test."),
        ))
    }
}

async fn run_case(case: &str, repeat: usize, route: &Route) {
    let panel = case.starts_with("panel_");
    let interactive = panel || case.starts_with("browser_");
    let (prompt, expected) = task(case);
    let provider = create_provider(route.config.clone()).expect("Cannot initialize API adapter");
    let db = Database::open_memory().unwrap();
    let chat = if panel {
        "fast-control-fixture"
    } else {
        "fixture"
    };
    db.conn()
        .execute(
            "INSERT INTO conversations(id,provider,model) VALUES(?1,?2,?3)",
            [chat, route.name, &route.model],
        )
        .unwrap();
    let log = Arc::new(Mutex::new(Trial::default()));
    let stress = std::env::var("NEXA_LATENCY_VOICE_AGE").as_deref() == Ok("1");
    let mut registry = ToolRegistry::new();
    let history = match case {
        "history_zh" => vec![
            Message::text(
                Role::User,
                "原计划周二，房间 406，八人。人数后来改成十二人。",
            ),
            Message::text(Role::Assistant, "好的，已记下更新。"),
        ],
        "history_en" => vec![
            Message::text(Role::User, "Here are the counts. Pears 9, figs 3, plums 4."),
            Message::text(Role::Assistant, "Understood."),
            Message::text(Role::User, "Correction. Pears 1, figs 5."),
            Message::text(Role::Assistant, "I have the revised counts."),
        ],
        _ => Vec::new(),
    };
    if !history.is_empty() {
        registry.register(Box::new(InertSkill));
    }
    if panel {
        registry = registry.with_computer_use_mode(crate::app_settings::ComputerUseMode::Fast);
    }
    if interactive {
        registry.register(Box::new(Fixture {
            panel,
            static_screen: case == "panel_static",
            log: log.clone(),
            #[cfg(all(windows, feature = "desktop-control"))]
            camera: if stress {
                Arc::default()
            } else {
                Arc::new(
                    crate::tools::computer_use_tool::fast_live::Desktop::isolated_text_test_camera(
                    ),
                )
            },
        }));
    }
    let mut config = AgentConfig {
        provider_type:Some(route.config.provider_type), model:Some(route.model.clone()), native_vision:Some(true),
        context_window:Some(131_072), temperature:Some(0.), reasoning_enabled:Some(false),
        max_iterations:5, tool_approval_mode:ToolApprovalMode::Ask,
        system_prompt:"Follow the user's exact instructions. Use the supplied isolated browser when requested. Replies should be concise.".into(),
        ..Default::default()
    };
    if panel {
        config.request_kind = AgentRequestKind::FastComputerUse {
            minimum_reasoning: true,
        };
        config.system_prompt = FAST_COMPUTER_USE_PROMPT.into();
    }
    let executor =
        AgentExecutor::new(provider, registry, config).with_approval_callback(Arc::new(|_| {
            Box::pin(async { ApprovalDecision::AllowOnce })
        }));
    let start = Instant::now();
    let executor = if !history.is_empty() {
        let (available, active) = crate::skills::get_turn_skills(&db, &prompt, 3, &[]).unwrap();
        executor
            .with_skills_override(available)
            .with_auto_loaded_skills_override(active)
    } else if panel {
        executor
            .with_skills_override(vec![])
            .with_auto_loaded_skills_override(vec![])
    } else {
        executor
    };
    let (tx, mut rx) = mpsc::channel(512);
    let debug = std::env::var("NEXA_LATENCY_DEBUG").as_deref() == Ok("1");
    log.lock().unwrap().start = Some(start);
    let events = tokio::spawn(async move {
        let mut first_text = None;
        let mut failed_tools = 0;
        let mut steps = Vec::new();
        let mut model_calls = 0usize;
        let mut gate_blocks = 0;
        let mut usage = None;
        while let Some(event) = rx.recv().await {
            match event {
                AgentEvent::ControllerStatus { code, .. } if code == "workflow_gate_blocked" => {
                    gate_blocks += 1;
                    steps.push(json!({"stage":"gate","ms":start.elapsed().as_millis()}))
                }
                AgentEvent::ControllerStatus { code, .. } if code == "model_request_started" => {
                    model_calls += 1;
                    steps.push(json!({"stage":"request","ms":start.elapsed().as_millis()}))
                }
                AgentEvent::TextDelta { delta }
                | AgentEvent::StreamBlockDelta {
                    channel: StreamBlockChannel::Answer,
                    delta,
                    ..
                } if !delta.trim().is_empty() => {
                    first_text.get_or_insert(start.elapsed().as_millis());
                }
                AgentEvent::ToolRunCompleted { run } => {
                    if run.status != ToolRunStatus::Completed {
                        failed_tools += 1;
                    }
                    {
                        let arguments: Value = run
                            .arguments
                            .as_deref()
                            .and_then(|s| serde_json::from_str(s).ok())
                            .unwrap_or_default();
                        let fields: Vec<_> = [
                            "action",
                            "frame",
                            "target",
                            "x",
                            "y",
                            "point",
                            "control",
                            "session_id",
                            "tab_id",
                            "target_ref",
                            "observation_id",
                            "sessionId",
                            "tabId",
                            "targetRef",
                            "observationId",
                        ]
                        .into_iter()
                        .filter(|key| arguments.get(*key).is_some())
                        .collect();
                        let code = run
                            .artifacts
                            .as_ref()
                            .and_then(|a| a["code"].as_str())
                            .filter(|s| {
                                s.len() < 60
                                    && s.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
                            });
                        let action = arguments["action"]
                            .as_str()
                            .filter(|a| {
                                matches!(*a, "observe" | "click" | "look" | "wait_for" | "type")
                            })
                            .unwrap_or("other");
                        let kind = (run.status != ToolRunStatus::Completed)
                            .then(|| failure_kind(run.content.as_deref().unwrap_or_default()));
                        steps.push(json!({"stage":"tool","ms":start.elapsed().as_millis(),"status":run.status.as_str(),
                            "action":action,"fields":fields,"code":code,"failure":kind}));
                        if debug {
                            println!(
                                "NEXA_LATENCY_DEBUG {}",
                                json!({"status":run.status.as_str(),"fields":fields,"code":code})
                            );
                        }
                    }
                }
                AgentEvent::UsageUpdate { usage_total, .. } => usage = Some(usage_total),
                AgentEvent::Done { usage_total, .. } => {
                    usage = Some(usage_total);
                    break;
                }
                _ => {}
            }
        }
        (
            first_text,
            failed_tools,
            usage,
            gate_blocks,
            steps,
            model_calls,
        )
    });
    let attempt = Arc::new(std::sync::OnceLock::new());
    let result = tokio::time::timeout(
        Duration::from_secs(80),
        crate::agent::model_attempt::FIRST_ATTEMPT.scope(
            attempt.clone(),
            executor.run(
                history,
                vec![ContentPart::Text { text: prompt }],
                &db,
                Some(chat),
                None,
                tx,
                0,
            ),
        ),
    )
    .await;
    drop(executor);
    let (first_text_ms, tool_errors, usage, gate_blocks, steps, model_calls) =
        events.await.unwrap();
    let total_ms = start.elapsed().as_millis();
    let (answer, error) = match result {
        Ok(Ok(answer)) => (answer.text_content().to_string(), None),
        Ok(Err(error)) => {
            let error = error.to_string();
            if debug {
                let lower = error.to_lowercase();
                let tags: Vec<_> = [
                    "schema",
                    "tools",
                    "invalid",
                    "unsupported",
                    "messages",
                    "history",
                    "budget",
                    "context",
                    "404",
                    "400",
                    "429",
                    "402",
                    "503",
                    "500",
                    "cache",
                    "signature",
                    "thinking",
                    "reasoning",
                    "identity",
                    "provider",
                    "route",
                    "upstream",
                    "network",
                    "assistant",
                    "policy",
                    "replay",
                    "conversation",
                    "parameters",
                    "manage_skill",
                    "instructions",
                    "permission",
                    "credentials",
                    "validation",
                    "projection",
                    "quota",
                    "credits",
                    "privacy",
                    "incompatible",
                    "missing",
                    "resource",
                    "non-empty",
                    "required",
                    "limit",
                    "metadata",
                    "response",
                    "projection",
                    "compatible",
                    "failover",
                    "fallback",
                    "stream",
                    "payload",
                    "internal",
                    "auth",
                    "request",
                ]
                .into_iter()
                .filter(|s| lower.contains(s))
                .collect();
                println!("NEXA_LATENCY_DEBUG {}", json!({"error_tags":tags}));
            }
            (String::new(), Some(failure_kind(&error)))
        }
        Err(_) => (String::new(), Some("timeout")),
    };
    let log = log.lock().unwrap();
    if debug {
        let safe = answer
            .replace(route.config.api_key.as_deref().unwrap_or(""), "[redacted]")
            .chars()
            .take(512)
            .collect::<String>();
        println!(
            "NEXA_LATENCY_DEBUG {}",
            json!({"case":case,"answer":safe,"fixture_errors":log.rejection_codes})
        );
    }
    let exhausted = answer.contains("The configured verified tool-round budget is complete");
    let correct = if interactive {
        log.hits.len() == 1
            && log.hits[0] == expected
            && log.rejected == 0
            && tool_errors == 0
            && !exhausted
            && !answer.trim().is_empty()
            && (panel || log.observed_after_action)
    } else {
        answer.trim() == expected && tool_errors == 0
    };
    let calls = {
        let conn = db.conn();
        let mut q=conn.prepare("SELECT prompt_tokens,completion_tokens,cache_read_tokens,latency_ms,time_to_first_token_ms FROM ai_usage_records WHERE operation_kind='agent_main' ORDER BY rowid").unwrap();
        q.query_map([],|row|Ok(json!({"input":row.get::<_,Option<i64>>(0)?,"output":row.get::<_,Option<i64>>(1)?,
            "cache":row.get::<_,Option<i64>>(2)?,"ms":row.get::<_,Option<i64>>(3)?,"first":row.get::<_,Option<i64>>(4)?})))
            .unwrap().collect::<Result<Vec<_>,_>>().unwrap()
    };
    let green = panel
        && (answer.contains("绿")
            || answer.contains("綠")
            || answer.to_lowercase().contains("green"));
    let stats = json!({"case":case,"repeat":repeat,"model":route.model,"provider":route.name,
        "green_mentioned":green,
        "prepare_ms":attempt.get().map(|t|t.duration_since(start).as_millis()),
        "steps":steps,"model_calls":model_calls.max(calls.len()),"usage_steps":calls,"first_text_ms":first_text_ms,
        "frame_age_policy": if !panel {"n/a"} else if stress {"voice"} else {"text"},
        "first_action_ms":log.first_action_ms,"total_ms":total_ms,"correct":correct && error.is_none(),
        "error":error,"tool_errors":tool_errors,"reads":log.reads,"attempts":log.attempts,
        "gate_blocks":gate_blocks,"budget_exhausted":exhausted,"observed_after_action":log.observed_after_action,
        "rejected":log.rejected,"actions":log.hits.len(),"extra_actions":log.hits.len().saturating_sub(1),
        "wrong_actions":log.hits.iter().filter(|hit| **hit != expected).count(),
        "answer_bytes":answer.len(),"input_tokens":usage.as_ref().map(|u|u.prompt_tokens),
        "output_tokens":usage.as_ref().map(|u|u.completion_tokens),
        "cached_tokens":usage.as_ref().and_then(|u|u.cache_read_tokens)});
    println!("NEXA_LATENCY {stats}");
}

#[tokio::test]
#[ignore = "billable official DeepSeek integration test, requires DEEPSEEK_API_KEY"]
async fn deepseek_flash_latency() {
    let key = std::env::var("DEEPSEEK_API_KEY").expect("DEEPSEEK_API_KEY required");
    assert!(!key.trim().is_empty());
    let route = Route {
        name: "deep_seek",
        model: MODEL.into(),
        config: ProviderConfig {
            provider_type: ProviderType::DeepSeek,
            base_url: Some("https://api.deepseek.com".into()),
            api_key: Some(key.trim().to_owned()),
            org_id: None,
            timeout_secs: Some(35),
            streaming: Default::default(),
        },
    };
    run_trials(&route).await;
}

#[cfg(windows)]
#[tokio::test]
#[ignore = "billable, only with an explicitly selected saved API connection"]
async fn configured_api_latency() {
    let name = std::env::var("NEXA_LATENCY_SAVED_PROVIDER").expect("Select a saved provider");
    run_trials(&saved_route(&name)).await;
}

async fn run_trials(route: &Route) {
    let selection = std::env::var("NEXA_LATENCY_CASES").unwrap_or_else(|_| CASES[..8].join(","));
    let cases: Vec<_> = selection.split(',').map(str::trim).collect();
    assert!(
        cases.iter().all(|case| CASES.contains(case)),
        "Unknown latency case"
    );
    let repeat: usize = std::env::var("NEXA_LATENCY_REPEAT")
        .unwrap_or_else(|_| "1".into())
        .parse()
        .unwrap();
    assert!((1..=30).contains(&repeat));
    for n in 1..=repeat {
        for case in &cases {
            run_case(case, n, route).await;
        }
    }
}
