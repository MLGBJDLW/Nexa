//! Real Chromium and windowless WPF controls with a deterministic provider.
//! Only the fixture driver can interact with the isolated surface.
use super::*;
use crate::tools::computer_input::with_handoff_epoch;
use crate::tools::computer_use_tool::fast_live::{test_desktop_hints, Desktop};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use std::{path::Path, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::{ChildStdin, ChildStdout},
};

const SITE: &str = "我在搜索框里已经输入了百炼，请打开官网，然后站内搜索 Token Plan";
const RESULTS: &str = "当前页已经有搜索结果，帮我打开百炼官网，然后站内搜索 Token Plan";
const TAB: &str = "帮我打开之前那个阿里云的登录页";
const AMBIGUOUS: &str = "打开之前阿里云百炼控制台的标签页";
const PROJECT: &str = "打开那个有项目记录的页签";
const TWO_PROJECTS: &str = "切换到项目记录那个页签";
const RIGHT: &str = "右边那个";
const INFORMAL: &str = "把项目记录那块给我调出来";
const CHAT: &str = "fast-control-browser";

struct Pipe {
    writer: ChildStdin,
    reader: BufReader<ChildStdout>,
}

// The assertion side of the fixture knows only the latest call and the
// digest of its real pixels, never an expected control, outcome or position.
struct PublishedImage {
    frame: u64,
    origin: String,
    digest: blake3::Hash,
}
type LatestImage = Arc<Mutex<Option<PublishedImage>>>;

struct Surface {
    pipe: tokio::sync::Mutex<Pipe>,
    images: std::path::PathBuf,
    camera: Arc<Desktop>,
    records: Arc<Mutex<Vec<Value>>>,
    latest: LatestImage,
}

#[async_trait]
impl Tool for Surface {
    fn name(&self) -> &str {
        "nexa_desktop"
    }
    fn description(&self) -> &str {
        "Isolated visible application"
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
        ctx: crate::tools::ToolExecutionContext<'_>,
    ) -> Result<ToolResult, CoreError> {
        let args: Value = serde_json::from_str(ctx.arguments).unwrap();
        let action = args["action"].as_str().unwrap();
        let inspect = self.is_read_only(&args);
        if !inspect {
            assert_eq!(args["frame"], self.records.lock().unwrap().len(), "{args}");
        }
        // The actor's first voluntary read can precede creation of a goal.
        // Do not invent a search query or hints for that observation.
        let query = crate::tools::nexa_desktop::HINT_QUERY
            .with(|q| q.clone())
            .unwrap_or_default();
        let mut command = args.clone();
        let reuse = crate::tools::nexa_desktop::REUSE_SEARCH_ONLY.with(|v| *v);
        if action == "type" {
            assert!(reuse, "this provider never proposes the first search");
            command["reuseOnly"] = json!(true);
        }
        if action == "click" && args["text"].is_null() {
            if let Some(plan) =
                crate::nexa_mode::browser_search_terms(&query).filter(|p| p.prefilled)
            {
                command["verifyPrefill"] = json!(plan.initial);
            }
        }
        let mut channel = self.pipe.lock().await;
        channel
            .writer
            .write_all(format!("{command}\n").as_bytes())
            .await
            .unwrap();
        let mut line = String::new();
        tokio::time::timeout(Duration::from_secs(18), channel.reader.read_line(&mut line))
            .await
            .unwrap()
            .unwrap();
        let record: Value = serde_json::from_str(&line).expect("isolated browser response");
        assert!(
            record["error"].is_null(),
            "browser rejected action {args}: {}",
            record["error"]
        );
        let id = record["id"].as_u64().unwrap();
        self.camera.publish_single_window_test_frame(id);
        let hints = test_desktop_hints(&query, record["elements"].as_array().unwrap());
        let selected = record["elements"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["selected"] == true)
            .map(|e| e["name"].clone());
        self.records.lock().unwrap().push(json!({
            "id":id,"sourceFrame":args["frame"],"action":action,"stage":record["stage"],
            "counts":record["counts"],"selected":selected,"selectedIndex":record["selectedIndex"]
        }));
        eprintln!(
            "isolated step {id}: {action} -> {} ({} projected hints)",
            record["stage"],
            hints.len()
        );
        let submitted = record["submitted"] == true;
        let status = if submitted {
            "submitted"
        } else if inspect {
            "inspection"
        } else {
            "input_delivered"
        };
        let meta = json!({"frame":id,"controlCount":hints.len(),"controlHints":hints});
        let mut output = ToolOutput::text(status);
        output.llm_content = format!("{status} FRAME {id}. Host observation\n{meta}");
        let png = std::fs::read(self.images.join(format!("{id}.png"))).unwrap();
        *self.latest.lock().unwrap() = Some(PublishedImage {
            frame: id,
            origin: ctx.call_id.to_owned(),
            digest: blake3::hash(&png),
        });
        output.attachments.push(crate::tools::ToolOutputAttachment {
            name: "browser.png".into(),
            mime_type: "image/png".into(),
            data: json!({"base64":STANDARD.encode(png)}),
        });
        output.data = Some(json!({
            "frame":id,"status":status,"captureMs":3,"sourceFrame":args["frame"],"baselineFrame":args["frame"],
            "fullDesktop":true,"sameReceiver":true,"sameView":true,"inputEpochMatched":true,
            "targetRegionChanged":record["changed"],"screenChanged":record["changed"],"focusChanged":record["focused"],
            "searchInput":record["searchInput"],"browserSearchVerified":submitted,
            "searchReuseVerified":record["searchReuseVerified"],
            "searchDocumentChanged":record["searchDocumentChanged"],
            "controlCount":hints.len(),"controlHints":hints,
            "evidence":{"delivery":if inspect{"not_sent"}else{"delivered"},"uncertain":false,"effectObserved":!inspect,"effectVerified":submitted}
        }));
        Ok(ToolResult::from_output(ctx.call_id, false, output))
    }
}

#[derive(Default)]
struct Decisions {
    samples: u8,
    focus: bool,
    gave_up: bool,
    entered: bool,
    site: bool,
}
struct Provider {
    steps: Mutex<Decisions>,
    words: &'static str,
    latest: LatestImage,
}

fn assert_current_image(request: &CompletionRequest, view: &Value, latest: &LatestImage) {
    let snapshot = latest.lock().unwrap();
    let expected = snapshot.as_ref().expect("missing fixture frame");
    assert_eq!(
        view["frame"].as_u64(),
        Some(expected.frame),
        "stale first observation"
    );
    let last = request
        .messages
        .iter()
        .rposition(|m| m.role == Role::Tool)
        .unwrap();
    assert!(
        request.messages[last].name.as_ref() == Some(&expected.origin),
        "stale first tool result"
    );
    let image = request.messages[last + 1..]
        .iter()
        .rev()
        .find(|m| m.has_images())
        .expect("first observation reached the actor without pixels");
    let [(range, origin)] = image.screen_tool_parts() else {
        panic!("first observation lacks a unique image binding")
    };
    assert!(
        origin == &expected.origin && image.role == Role::User,
        "wrong image owner"
    );
    assert!(
        image.parts[range.clone()].iter().any(|part| match part {
            ContentPart::Image { media_type, data } if media_type == "image/png" => STANDARD
                .decode(data)
                .is_ok_and(|bytes| blake3::hash(&bytes) == expected.digest),
            _ => false,
        }),
        "first observation image does not match the latest fixture frame"
    );
}

fn sample(
    index: u8,
    next: Option<Value>,
    text: &str,
) -> Result<BoxStream<'static, crate::llm::ProviderStreamEvent>, CoreError> {
    let chunk = StreamChunk {
        delta: text.into(),
        tool_call_delta: next.map(|args| ToolCallDelta {
            id: format!("handoff-{index}"),
            name: Some("computer_use".into()),
            arguments_delta: args.to_string().into(),
            index: Some(0),
            thought_signature: None,
        }),
        finish_reason: Some(FinishReason::Stop),
        thinking_delta: None,
        usage: None,
    };
    crate::llm::provider_events_from_chunk_stream(Box::pin(stream::iter(vec![Ok(chunk)])))
}

#[async_trait]
impl LlmProvider for Provider {
    fn name(&self) -> &str {
        "isolated-web"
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
        let mut steps = self.steps.lock().unwrap();
        steps.samples += 1;
        assert!(steps.samples <= 13, "navigation did not converge");
        if self.words == INFORMAL && steps.samples == 1 {
            assert!(!request
                .messages
                .iter()
                .any(|m| m.role == Role::Tool || m.has_images()));
            return sample(steps.samples, Some(json!({"action":"observe"})), "");
        }
        // Use the provider-visible projection only. The test driver never
        // tells this actor which step, coordinates or fixture ids are right.
        let view = request
            .messages
            .iter()
            .rev()
            .filter(|m| m.role == Role::Tool)
            .find_map(|m| {
                let text = m.text_content();
                let (_, json) = text.split_once(" Host observation\n")?;
                serde_json::from_str::<Value>(json.lines().next()?).ok()
            })
            .expect("the first provider request must include a real observation");
        if steps.samples == if self.words == INFORMAL { 2 } else { 1 } {
            assert_current_image(request, &view, &self.latest);
        }
        let frame = &view["frame"];
        let hints = view["controlHints"].as_array().unwrap();
        let point = |tag: &str| {
            hints
                .iter()
                .find(|h| h["match"] == tag && h["ambiguous"] != true)
        };
        let click = |h: &Value| json!({"action":"click","x":h["x"],"y":h["y"],"frame":frame});
        let (next, text) = if self.words == RIGHT {
            if !steps.entered {
                assert!(request.messages.iter().any(|m| {
                    m.role == Role::User
                        && m.text_content().contains(RIGHT)
                        && m.text_content().contains(TWO_PROJECTS)
                }));
                assert!(request.messages.iter().any(|m| m.has_images()));
                assert!(!request
                    .messages
                    .iter()
                    .any(|m| m.text_content().contains("stale answer")));
                let tools = request.tools.as_deref().unwrap();
                assert_eq!(tools.len(), 1);
                assert_eq!(tools[0].name, "computer_use");
                let actions = tools[0].parameters["properties"]["action"]["enum"]
                    .as_array()
                    .unwrap();
                assert!(actions.iter().any(|v| v == "click"));
                assert!(!actions
                    .iter()
                    .any(|v| v == "press" || v == "type" || v == "switch_app"));
            }
            let mut tabs = hints
                .iter()
                .filter(|h| {
                    h["role"] == "tab_item"
                        && h["source"] == "uia"
                        && h["match"] == "tab_target"
                        && h["ambiguous"] == true
                })
                .collect::<Vec<_>>();
            tabs.sort_unstable_by_key(|h| h["x"].as_u64().unwrap());
            assert_eq!(tabs.len(), 2, "fresh tab pair required: {hints:?}");
            assert_ne!(tabs[0]["x"], tabs[1]["x"]);
            let right = tabs[1];
            if steps.entered {
                assert_eq!(
                    right["selected"], true,
                    "do not repeat an unconfirmed click"
                );
                (None, "已切换到右侧的项目记录页签。")
            } else {
                assert_ne!(right["selected"], true);
                steps.entered = true;
                (Some(click(right)), "")
            }
        } else if self.words == INFORMAL {
            if !steps.gave_up {
                assert!(hints.is_empty());
                steps.gave_up = true;
                (None, "没找到。")
            } else {
                let mut candidates = hints.iter().filter(|h| {
                    h["source"] == "uia" && h["role"] == "tab_item" && h["match"] == "query_term"
                });
                let tab = candidates
                    .next()
                    .unwrap_or_else(|| panic!("missing named tab: {hints:?}"));
                assert!(candidates.next().is_none());
                if steps.entered {
                    assert_eq!(tab["selected"], true);
                    (None, "已切换到项目记录页。")
                } else {
                    steps.entered = true;
                    (Some(click(tab)), "")
                }
            }
        } else if matches!(self.words, AMBIGUOUS | TWO_PROJECTS) {
            assert!(
                hints
                    .iter()
                    .any(|h| h["ambiguous"] == true && h["role"] == "tab_item"),
                "{hints:?}"
            );
            (None, "不知道要选哪个标签页。")
        } else if matches!(self.words, TAB | PROJECT) {
            let tag = if self.words == TAB {
                "tab_login"
            } else {
                "tab_target"
            };
            let tab = point(tag).unwrap_or_else(|| panic!("missing {tag} in {hints:?}"));
            assert_eq!(tab["role"], "tab_item");
            if tab["selected"] == true || steps.samples > 1 {
                (
                    None,
                    if self.words == TAB {
                        "已切换到阿里云的登录页。"
                    } else {
                        "已切换到项目记录页。"
                    },
                )
            } else {
                (Some(click(tab)), "")
            }
        } else if self.words == RESULTS && !steps.gave_up {
            assert!(point("official_result").is_none(), "no offscreen controls");
            steps.gave_up = true;
            (None, "当前搜索结果没看到官网。")
        } else if self.words == RESULTS && !steps.focus {
            assert!(point("official_result").is_none());
            steps.focus = true;
            (
                Some(json!({"action":"scroll","frame":frame,"x":500,"y":710,"scroll_y":5})),
                "",
            )
        } else if !steps.focus {
            steps.focus = true;
            (
                Some(click(point("search_control").expect("focused query"))),
                "",
            )
        } else if !steps.gave_up {
            steps.gave_up = true;
            (None, "点了搜索框，但页面上没有什么东西。")
        } else if let Some(link) = point("official_result").filter(|_| !steps.entered) {
            steps.entered = true;
            (Some(click(link)), "")
        } else if !steps.entered {
            (None, "搜索结果还没显示，我没有找到官网。")
        } else if !steps.site {
            let mut search = click(point("search_control").expect("on-site field"));
            search["text"] = json!("Token Plan");
            search["submit"] = json!(true);
            steps.site = true;
            (Some(search), "")
        } else {
            assert!(
                point("plan").is_some(),
                "a real result must be present: {hints:?}"
            );
            (None, "已进入百炼官网，站内搜索结果中有 Token Plan 个人版。")
        };
        sample(steps.samples, next, text)
    }
}

#[tokio::test]
async fn control_task_headless_handoff_rejects_previous_generation() {
    let camera = Desktop::default();
    with_handoff_epoch(1, async {
        camera.publish_single_window_test_frame(1);
        assert!(camera.inventory_foreground(1).is_some());
    })
    .await;
    with_handoff_epoch(2, async {
        assert!(
            camera.frame_metadata(1).is_some(),
            "the frame has not expired"
        );
        assert!(
            camera.inventory_foreground(1).is_none(),
            "prior generation must be refused"
        );
        camera.publish_single_window_test_frame(2);
        assert!(camera.inventory_foreground(2).is_some());
    })
    .await;
}

#[tokio::test]
#[ignore = "requires local Playwright Chromium; isolated HTML and a scripted provider only"]
async fn control_task_headless_handoff_uses_real_browser_receipts() {
    for (words, flag) in [
        (SITE, None),
        (RESULTS, Some("--existing")),
        (TAB, Some("--tabs")),
        (AMBIGUOUS, Some("--ambiguous")),
    ] {
        run_fixture(words, flag).await;
    }
}

#[tokio::test]
#[ignore = "requires Windows PowerShell and WPF, no visible windows or OS input"]
async fn control_task_headless_handoff_selects_a_wpf_tab_over_a_same_named_button() {
    run_fixture(PROJECT, Some("wpf")).await;
    run_fixture(TWO_PROJECTS, Some("wpf-duplicate")).await;
}

#[tokio::test]
#[ignore = "requires Windows PowerShell and WPF, no visible windows or OS input"]
async fn control_task_headless_handoff_replans_after_a_voluntary_wpf_observation() {
    assert!(crate::nexa_mode::ScreenGoal::parse(INFORMAL).is_none());
    run_fixture(INFORMAL, Some("wpf")).await;
}

async fn run_fixture(words: &'static str, flag: Option<&'static str>) {
    let images = tempfile::tempdir().unwrap();
    let mut cmd = if matches!(words, PROJECT | TWO_PROJECTS | INFORMAL) {
        let mut command = tokio::process::Command::new("powershell.exe");
        command
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-STA",
                "-Command",
                include_str!("../../../tools/computer_use_tool/fast_live/app_handoff_fixture.ps1"),
            ])
            .env("NEXA_APP_FIXTURE", images.path())
            .env(
                "NEXA_APP_DUPLICATE",
                if words == TWO_PROJECTS { "1" } else { "0" },
            );
        command
    } else {
        let mut command = tokio::process::Command::new("node");
        command
            .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/desktop"))
            .arg("scripts/drive-browser-handoff.mjs")
            .arg(images.path());
        if let Some(flag) = flag {
            command.arg(flag);
        }
        command
    };
    cmd.creation_flags(0x08000000)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .kill_on_drop(true);
    let mut child = cmd.spawn().unwrap();
    let camera = Arc::new(Desktop::default());
    let records = Arc::new(Mutex::new(Vec::new()));
    let latest = Arc::new(Mutex::new(None));
    let surface = Surface {
        pipe: tokio::sync::Mutex::new(Pipe {
            writer: child.stdin.take().unwrap(),
            reader: BufReader::new(child.stdout.take().unwrap()),
        }),
        images: images.path().to_owned(),
        camera,
        records: records.clone(),
        latest: latest.clone(),
    };
    let db = Database::open_memory().unwrap();
    db.conn()
        .execute(
            "INSERT INTO conversations(id,provider,model) VALUES(?1,'fixture','mock-model')",
            [CHAT],
        )
        .unwrap();
    let mut tools =
        ToolRegistry::new().with_computer_use_mode(crate::app_settings::ComputerUseMode::Fast);
    tools.register(Box::new(surface));
    // Each turn has its own executor and grants. Cloning the registry keeps
    // the same process, camera and monotonically numbered frames alive.
    let answer = run_turn(&db, tools.clone(), words, 0, latest.clone()).await;
    check_first_turn(words, flag, &answer, &records.lock().unwrap());
    if words == TWO_PROJECTS {
        assert!(
            answer.contains("左边") && answer.contains("右边"),
            "{answer}"
        );
        let note = crate::control_history::read_note(&db.conn(), CHAT, "turn-0")
            .unwrap()
            .unwrap();
        assert_eq!(
            note.lookup,
            Some(crate::control_history::task::LookupBinding::new(
                "turn-0",
                words,
                crate::nexa_mode::LookupOutcome::ChooseTab
            ))
        );
        let before = records.lock().unwrap().len();
        let reply = run_turn(&db, tools.clone(), RIGHT, 1, latest).await;
        let records = records.lock().unwrap();
        let fresh = &records[before..];
        assert_eq!(
            fresh.len(),
            2,
            "expected a new read and one click: {fresh:?}"
        );
        assert_eq!(fresh[0]["action"], "observe");
        assert_ne!(fresh[0]["id"], records[before - 1]["id"]);
        assert_eq!(fresh[0]["counts"]["clicks"], 0);
        assert_eq!(fresh[0]["selectedIndex"], 0);
        assert_eq!(fresh[1]["action"], "click");
        assert_eq!(fresh[1]["sourceFrame"], fresh[0]["id"]);
        assert_eq!(fresh[1]["counts"]["clicks"], 1);
        assert_eq!(fresh[1]["counts"]["submits"], 0);
        assert_eq!(fresh[1]["selectedIndex"], 3);
        assert_eq!(fresh[1]["selected"], "项目记录");
        assert!(
            reply.contains("右侧") && reply.contains("项目记录"),
            "{reply}"
        );
    }
    drop(tools);
    let status = tokio::time::timeout(Duration::from_secs(8), child.wait())
        .await
        .unwrap()
        .unwrap();
    assert!(status.success());
}

async fn run_turn(
    db: &Database,
    tools: ToolRegistry,
    words: &'static str,
    index: i64,
    latest: LatestImage,
) -> String {
    let user = format!("user-{index}");
    let turn = format!("turn-{index}");
    let run = format!("run-{index}");
    let order = 100 * index;
    db.conn()
        .execute(
            "INSERT INTO messages(id,conversation_id,role,content,artifacts_json,sort_order)
         VALUES(?1,?2,'user',?3,'{\"kind\":\"fastComputerUse\"}',?4)",
            rusqlite::params![user, CHAT, words, order],
        )
        .unwrap();
    db.conn()
        .execute(
            "INSERT INTO conversation_turns(id,conversation_id,user_message_id) VALUES(?1,?2,?3)",
            rusqlite::params![turn, CHAT, user],
        )
        .unwrap();
    db.conn().execute(
        "INSERT INTO agent_task_runs(id,turn_id,conversation_id,user_message_id,model,provider,status)
         VALUES(?1,?2,?3,?4,'mock-model','fixture','running')",
        rusqlite::params![run, turn, CHAT, user],
    ).unwrap();
    let history = if words == RIGHT {
        // The preceding run must have sealed its own ChooseTab outcome.
        // Never seed the binding or supply the old screenshot to the actor.
        let followup = crate::nexa_mode::ScreenFollowup::parse(words).unwrap();
        assert_eq!(
            db.previous_screen_lookup(CHAT, &turn, followup).unwrap(),
            Some(("turn-0".to_owned(), TWO_PROJECTS.to_owned()))
        );
        vec![Message::text(Role::Assistant, "stale answer")]
    } else {
        vec![]
    };
    let plan = crate::nexa_mode::hybrid::Plan::resolve(db, words, "auto", None).unwrap();
    assert!(plan.desktop && !plan.web && plan.first.is_none());
    let executor = AgentExecutor::new(
        Box::new(Provider {
            steps: Default::default(),
            words,
            latest,
        }),
        tools,
        AgentConfig {
            model: Some("mock-model".into()),
            system_prompt: FAST_COMPUTER_USE_PROMPT.into(),
            native_vision: Some(true),
            request_kind: AgentRequestKind::FastComputerUse {
                minimum_reasoning: true,
            },
            panel_plan: Some(plan),
            tool_approval_mode: ToolApprovalMode::AllowAll,
            max_iterations: 20,
            ..Default::default()
        },
    );
    let (tx, mut rx) = mpsc::channel(1536);
    let result = with_handoff_epoch(
        index as u64 + 1,
        executor.run(
            history,
            vec![ContentPart::Text { text: words.into() }],
            db,
            Some(CHAT),
            Some(&turn),
            tx,
            order + 1,
        ),
    )
    .await;
    let mut continued = false;
    let mut diagnosed = false;
    while let Ok(event) = rx.try_recv() {
        match event {
            AgentEvent::TextDelta { delta } => {
                assert!(!delta.contains("没有什么东西") && !delta.contains("结果还没显示"));
                if words == INFORMAL {
                    assert!(!delta.contains("没找到"));
                }
            }
            AgentEvent::ControllerStatus { code, .. } if code == "control_goal_continuation" => {
                continued = true;
            }
            AgentEvent::ControllerStatus { code, content, .. }
                if !diagnosed && code == "loop_guard_intervention" =>
            {
                let category = if content.contains("Multiple targets") {
                    "ambiguous"
                } else if content.contains("verified web search field") {
                    "search-scope"
                } else if content.contains("current window") {
                    "window-scope"
                } else {
                    "other"
                };
                eprintln!("offscreen handoff withheld input: {category}");
                diagnosed = true;
            }
            _ => {}
        }
    }
    let result = result.unwrap();
    if matches!(words, INFORMAL | RESULTS) {
        assert!(continued, "an unfinished observation needs goal recovery");
    }
    db.finish_agent_task_run(&run, "completed", None, None, None)
        .unwrap();
    result.text_content()
}

fn check_first_turn(words: &str, flag: Option<&str>, answer: &str, records: &[Value]) {
    let last = records.last().unwrap();
    let counts = &last["counts"];
    eprintln!("handoff complete: {flag:?} answer={answer} counts={counts}");
    match words {
        SITE => {
            assert!(answer.contains("Token Plan"));
            assert_eq!(last["stage"], "matches");
            assert_eq!(counts["webSubmits"], 1);
            assert_eq!(counts["siteSubmits"], 1);
            assert_eq!(counts["typed"], 1);
            assert_eq!(counts["reused"], 1);
            assert!(records.iter().any(|r| r["stage"] == "loading"));
            assert!(records.iter().any(|r| r["stage"] == "results"));
            assert!(records.iter().any(|r| r["stage"] == "console"));
        }
        RESULTS => {
            assert!(answer.contains("Token Plan"));
            assert_eq!(records[0]["stage"], "results");
            assert_eq!(last["stage"], "matches");
            assert_eq!(counts["scrolls"], 1);
            assert_eq!(counts["webSubmits"], 0);
            assert_eq!(counts["siteSubmits"], 1);
            assert_eq!(counts["typed"], 1);
            assert_eq!(counts["reused"], 0);
            assert_eq!(counts["clicks"], 2);
        }
        TAB => {
            assert_eq!(counts["clicks"], 1);
            assert_eq!(last["selected"], "登录 - 阿里云");
            assert!(answer.contains("登录页"));
        }
        PROJECT | INFORMAL => {
            if words == INFORMAL {
                assert_eq!(
                    records
                        .iter()
                        .map(|r| r["action"].as_str().unwrap())
                        .collect::<Vec<_>>(),
                    ["observe", "observe", "click"]
                );
                assert_eq!(last["selectedIndex"], 1);
            }
            assert_eq!(counts["clicks"], 1);
            assert_eq!(last["selected"], "项目记录");
            assert!(answer.contains("项目记录"));
        }
        _ => {
            assert_eq!(counts["clicks"], 0);
            assert_eq!(counts["submits"], 0);
            assert!(answer.contains("多个标签页"));
        }
    }
}
