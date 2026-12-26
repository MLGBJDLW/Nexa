//! Interactive Chrome regressions in separate disposable profiles. The
//! default fixture is offline. The two public smoke tests send one synthetic
//! query each. A test actor derives coordinates from the same numbered JPEG
//! available to the model. No provider, browser API or screenshot persistence.
#![cfg(all(windows, feature = "desktop-control"))]

#[path = "fixtures/search_field.rs"]
mod search_field;

use base64::{engine::general_purpose::STANDARD, Engine};
use nexa_core::activity::ActivityRuntime;
use nexa_core::app_settings::ComputerUseMode;
use nexa_core::db::Database;
use nexa_core::tools::{
    computer_use_tool::fast_live::Desktop, default_tool_registry,
    desktop_automation_tool::AppIndex, ToolExecutionContext, ToolRegistry,
};
use serde_json::{json, Value};
use std::{
    process::{Child, Command},
    sync::Arc,
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::{HWND, LPARAM, WPARAM},
    UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowTextW, GetWindowThreadProcessId, PostMessageW, WM_CLOSE,
    },
};

fn owner(hwnd: HWND) -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    pid
}

fn title(hwnd: HWND) -> String {
    let mut buf = [0u16; 200];
    let n = unsafe { GetWindowTextW(hwnd, &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

struct Browser {
    child: Child,
    hwnd: usize,
    token: String,
    page: Page,
    _dir: tempfile::TempDir,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Page {
    Offline,
    NewTab,
    Google,
}

const SEARCH: &str = "Nexa search test 42";

impl Page {
    fn ready(self, title: &str, token: &str) -> bool {
        let page = title.strip_suffix(" - Google Chrome").unwrap_or(title);
        match self {
            Self::Offline => title.starts_with(token),
            Self::Google => page == "Google",
            Self::NewTab => matches!(
                page,
                "New Tab" | "新标签页" | "新建标签页" | "新分頁" | "新しいタブ"
            ),
        }
    }
}

impl Drop for Browser {
    fn drop(&mut self) {
        let hwnd = HWND(self.hwnd as *mut _);
        if self.hwnd != 0
            && matches!(self.child.try_wait(), Ok(None))
            && owner(hwnd) == self.child.id()
        {
            let _ = unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) };
            for _ in 0..50 {
                if !matches!(self.child.try_wait(), Ok(None)) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(60));
            }
        }
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

const CASES:[(&str,&str,&str);2]=[
    ("typed","<input type=search name=query aria-label=Search placeholder=Search>","visual search 42"),
    ("live","<textarea name=query rows=1 role=combobox aria-label=Search placeholder=Search></textarea>","杭州 天气 27"),
];

impl Browser {
    async fn open(page: Page) -> Self {
        let _ = AppIndex::cached().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let token = format!("NexaSearch{}-", uuid::Uuid::new_v4().simple());
        let exe = std::path::PathBuf::from(std::env::var_os("ProgramFiles").unwrap())
            .join(r"Google\Chrome\Application\chrome.exe");
        let mut cmd = Command::new(exe);
        cmd.arg(format!(
            "--user-data-dir={}",
            dir.path().join("profile").display()
        ))
        .args([
            "--no-first-run",
            "--no-default-browser-check",
            "--disable-background-networking",
            "--disable-sync",
            "--disable-extensions",
            "--new-window",
            "--start-maximized",
        ]);
        match page {
            Page::Offline => {
                cmd.arg("--host-resolver-rules=MAP * ~NOTFOUND");
                for (mode, field, query) in CASES {
                    let path = dir.path().join(format!("{mode}.html"));
                    let html = include_str!("fixtures/visual-search.html")
                        .replace("__TOKEN__", &token)
                        .replace("__FIELD__", field)
                        .replace("__MODE__", mode)
                        .replace("__QUERY__", query);
                    std::fs::write(&path, html).unwrap();
                    cmd.arg(url::Url::from_file_path(path).unwrap().as_str());
                }
            }
            Page::NewTab => {
                cmd.arg("chrome://newtab/");
            }
            Page::Google => {
                cmd.arg("https://www.google.com/");
            }
        }
        let mut browser = Self {
            child: cmd.spawn().unwrap(),
            hwnd: 0,
            token,
            page,
            _dir: dir,
        };
        let start = Instant::now();
        loop {
            let front = unsafe { GetForegroundWindow() };
            if owner(front) == browser.child.id() && page.ready(&title(front), &browser.token) {
                browser.hwnd = front.0 as usize;
                tokio::time::sleep(Duration::from_millis(500)).await;
                return browser;
            }
            assert!(
                browser.child.try_wait().unwrap().is_none()
                    && start.elapsed() < Duration::from_secs(12),
                "Disposable Chrome {page:?} unavailable or blocked. No input sent."
            );
            tokio::time::sleep(Duration::from_millis(60)).await;
        }
    }

    fn current_title(&self) -> String {
        let front = unsafe { GetForegroundWindow() };
        assert_eq!(front.0 as usize, self.hwnd, "Lost foreground");
        assert_eq!(owner(front), self.child.id());
        title(front)
    }

    fn state(&self) -> String {
        let current = self.current_title();
        if self.page != Page::Offline {
            assert!(
                self.page.ready(&current, &self.token),
                "Unexpected navigation, no further input"
            );
            return current;
        }
        let label = current
            .strip_prefix(&self.token)
            .expect("Unexpected page in disposable Chrome");
        assert!(
            !label.contains("invalid"),
            "Wrong field, query or repeated input"
        );
        label.to_string()
    }

    async fn expect(&self, state: &str) {
        let start = Instant::now();
        while !self.state().starts_with(state) {
            assert!(
                start.elapsed() < Duration::from_secs(4),
                "Expected fixture state {state}"
            );
            tokio::time::sleep(Duration::from_millis(60)).await;
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum FieldState {
    Blank,
    ClickedBlank,
    Idle,
    Focused,
    Typed,
}

struct Frame {
    number: u64,
    jpeg: String,
}

impl Frame {
    fn current(screen: &Desktop) -> Self {
        let (jpeg, _) = screen.sample().unwrap();
        let number = screen.publish_latest().unwrap();
        Self { number, jpeg }
    }

    fn image(&self) -> image::RgbImage {
        image::load_from_memory(&STANDARD.decode(&self.jpeg).unwrap())
            .unwrap()
            .to_rgb8()
    }

    fn grid(x: u32, y: u32, width: u32, height: u32) -> (u64, u64) {
        let axis = |v: u32, size: u32| (1000. * v as f64 / f64::from(size - 1)).round() as u64;
        (axis(x, width), axis(y, height))
    }

    // Offline actor looks for two long, colored borders surrounding blank
    // space. Only this controlled page uses these colors. A trusted page event
    // changes the color on focus, exact text or a wrong non-editable click.
    fn marker(&self, state: FieldState) -> Option<(u64, u64)> {
        let image = self.image();
        let (w, h) = image.dimensions();
        let blank = matches!(state, FieldState::Blank | FieldState::ClickedBlank);
        let minimum = if blank { w / 14 } else { w / 7 };
        let mut rows = Vec::new();
        for (y, row) in image.rows().enumerate() {
            let (mut count, mut sum) = (0, 0);
            for (x, pixel) in row.enumerate() {
                let [r, g, b] = pixel.0.map(i16::from);
                let border = match state {
                    FieldState::Blank => r - g > 45 && g - b > 55,
                    FieldState::ClickedBlank => b - r > 38 && r - g > 30,
                    FieldState::Idle => g - r > 48 && b - r > 48 && b >= g - 25,
                    FieldState::Focused => r - g > 48 && b - g > 32 && r > b - 25,
                    FieldState::Typed => g - r > 47 && g - b > 32,
                };
                if border {
                    count += 1;
                    sum += x as u32;
                }
            }
            if count > minimum {
                rows.push((sum / count, y as u32));
            }
        }
        let &(left, top) = rows.first()?;
        let &(right, bottom) = rows.last()?;
        if bottom - top < 10 || bottom - top > h / 5 || left.abs_diff(right) > w / 24 {
            return None;
        }
        let (x, y) = ((left + right) / 2, (top + bottom) / 2);
        if blank && image.get_pixel(x, y).0.iter().any(|&v| v < 225) {
            return None;
        }
        Some(Self::grid(x, y, w, h))
    }

    // The public test pages have no instrumentation. This fixture-only
    // actor detects a candidate from the JPEG, never a host bitmap or DOM.
    fn public_field(&self) -> Option<(u64, u64)> {
        const BAND: u32 = 38;
        let image = self.image();
        let (w, h) = image.dimensions();
        let content =
            image::imageops::crop_imm(&image, 0, BAND, w, h.checked_sub(BAND)?).to_image();
        let pixels = image::DynamicImage::ImageRgb8(content).into_rgba8();
        let (x, y) = search_field::locate(&pixels, None)?;
        Some(Self::grid(x, y + BAND, w, h))
    }
}

struct Session<'a> {
    browser: &'a Browser,
    screen: Arc<Desktop>,
    tools: ToolRegistry,
    db: Database,
    runtime: ActivityRuntime,
    live: bool,
}
impl<'a> Session<'a> {
    fn new(browser: &'a Browser, live: bool) -> Self {
        let screen = Arc::new(Desktop::default());
        let tools = default_tool_registry()
            .with_computer_use_mode(ComputerUseMode::Fast)
            .with_nexa_desktop(screen.clone(), live);
        let db = Database::open_memory().unwrap();
        let runtime = ActivityRuntime::with_database(db.clone()).unwrap();
        Self {
            browser,
            screen,
            tools,
            db,
            runtime,
            live,
        }
    }

    fn check_input(&self, command: &Value) {
        self.browser.state();
        let rx = self
            .screen
            .receiver(command)
            .expect("Missing pixel receiver");
        assert_eq!(
            (rx.0, rx.1),
            (self.browser.hwnd as u64, self.browser.child.id()),
            "Fixture was covered"
        );
    }

    async fn miss_non_editor(&self, frame: Frame) -> Frame {
        assert_eq!(self.browser.page, Page::Offline);
        assert!(!self.live);
        let (frame, x, y) = self.wait_field(frame, FieldState::Blank).await;
        let command =
            json!({"action":"click","x":x,"y":y,"frame":frame.number,"text":"must never type"});
        self.check_input(&command);
        let raw = command.to_string();
        let outcome = self
            .tools
            .execute(
                "computer_use",
                ToolExecutionContext::new("intentional-miss", &raw, &self.db, &[])
                    .with_activity_runtime(&self.runtime)
                    .with_conversation_id(Some("offline-search")),
            )
            .await;
        let failure = match outcome {
            Ok(result) if result.is_error => result.content,
            Err(error) => error.to_string(),
            Ok(_) => panic!("The executor accepted typing after a non-editor click"),
        };
        assert!(
            failure.contains("focus_not_confirmed"),
            "Unexpected failure after non-editor click: {failure}"
        );
        assert!(self.screen.receiver(&command).is_none());
        // Any key, paste or beforeinput between the blank click and the
        // first real input pointerdown permanently invalidates the page.
        let (fresh, _, _) = self
            .wait_field(Frame::current(&self.screen), FieldState::ClickedBlank)
            .await;
        assert!(fresh.number > frame.number);
        self.browser.expect("typed-ready").await;
        println!(
            "Non-editor received the original click. Text was withheld before a new observation."
        );
        fresh
    }

    async fn input(&self, id: &str, frame: &Frame, mut command: Value) -> Frame {
        command["frame"] = json!(frame.number);
        self.check_input(&command);
        let before = Instant::now();
        let raw = command.to_string();
        let send = async {
            let r = self
                .tools
                .execute(
                    "computer_use",
                    ToolExecutionContext::new(id, &raw, &self.db, &[])
                        .with_activity_runtime(&self.runtime)
                        .with_conversation_id(Some("offline-search")),
                )
                .await
                .unwrap();
            assert!(!r.is_error, "{id}: {}", r.content);
            let out = r.output_channels();
            if self.live {
                assert!(out.attachments.is_empty());
                let after = self
                    .screen
                    .readback()
                    .await
                    .expect("Missing live post-action view");
                Frame {
                    number: after.number,
                    jpeg: after.jpeg,
                }
            } else {
                assert_eq!(out.attachments.len(), 1);
                Frame {
                    number: out.data.unwrap()["frame"].as_u64().unwrap(),
                    jpeg: out.attachments[0].data["base64"]
                        .as_str()
                        .unwrap()
                        .to_owned(),
                }
            }
        };
        let after = if self.live {
            let sample = async {
                loop {
                    tokio::time::sleep(Duration::from_millis(75)).await;
                    let screen = self.screen.clone();
                    tokio::task::spawn_blocking(move || {
                        screen.sample().unwrap();
                        screen.publish_latest();
                    })
                    .await
                    .unwrap();
                }
            };
            tokio::select! {
                frame=send=>frame,
                _=sample=>unreachable!(),
                _=tokio::time::sleep(Duration::from_secs(15))=>panic!("Timeout at {id}"),
            }
        } else {
            send.await
        };
        self.browser.current_title();
        assert!(after.number > frame.number);
        assert!(self.screen.receiver(&command).is_none());
        println!("{id} delivered with fresh image in {:?}", before.elapsed());
        after
    }

    async fn wait_field(&self, mut frame: Frame, state: FieldState) -> (Frame, u64, u64) {
        for _ in 0..4 {
            self.browser.state();
            if let Some((x, y)) = frame.marker(state) {
                println!("Fixture JPEG marker {state:?} at ({x},{y})");
                return (frame, x, y);
            }
            tokio::time::sleep(Duration::from_millis(80)).await;
            frame = Frame::current(&self.screen);
        }
        panic!("No visible fixture marker for {state:?}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "interactive, opens two local pages in a fresh Chrome profile and tests real mouse and keyboard input"]
async fn disposable_chrome_searches_from_numbered_pixels() {
    let browser = Browser::open(Page::Offline).await;
    for (mode, _, query) in CASES {
        let session = Session::new(&browser, mode == "live");
        let mut frame = Frame::current(&session.screen);
        assert_eq!(
            session.screen.foreground_browser_frame(),
            Some(frame.number)
        );
        if !browser.state().starts_with(&format!("{mode}-ready")) {
            let key = if session.live { "ctrl+tab" } else { "ctrl+1" };
            frame = session
                .input(
                    "switch-tab",
                    &frame,
                    json!({"action":"press","key_sequence":key}),
                )
                .await;
        }
        browser.expect(&format!("{mode}-ready")).await;
        if !session.live {
            frame = session.miss_non_editor(frame).await;
        }
        let (frame, x, y) = session.wait_field(frame, FieldState::Idle).await;
        let hover = session
            .input("hover", &frame, json!({"action":"move","x":x,"y":y}))
            .await;
        let (hover, x, y) = session.wait_field(hover, FieldState::Idle).await;
        let result = if session.live {
            let command = json!({"action":"click","x":x,"y":y,"text":query,"submit":true});
            session.input("live-fill", &hover, command).await
        } else {
            let focus = session
                .input("focus", &hover, json!({"action":"click","x":x,"y":y}))
                .await;
            let (focus, _, _) = session.wait_field(focus, FieldState::Focused).await;
            let typed = session
                .input("type", &focus, json!({"action":"type","text":query}))
                .await;
            let (typed, _, _) = session.wait_field(typed, FieldState::Typed).await;
            session
                .input(
                    "enter",
                    &typed,
                    json!({"action":"press","key_sequence":"enter"}),
                )
                .await
        };
        browser.expect(&format!("{mode}-result")).await;
        println!("{mode} search reached the delayed local result with one click and one Enter");
        if session.live {
            let latest = Frame::current(&session.screen);
            assert!(latest.number >= result.number);
            session
                .input(
                    "return",
                    &latest,
                    json!({"action":"press","key_sequence":"ctrl+shift+tab"}),
                )
                .await;
            browser.expect("typed-result").await;
        }
    }
}

async fn public_search(page: Page, live: bool) {
    let browser = Browser::open(page).await;
    let session = Session::new(&browser, live);
    // Wait for the search box to render. An interstitial or unexpected
    // title can never become an alternate target or trigger a second click.
    let start = Instant::now();
    let (frame, x, y) = loop {
        browser.state();
        let frame = Frame::current(&session.screen);
        if let Some((x, y)) = frame.public_field() {
            break (frame, x, y);
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "{page:?} search box unavailable or blocked. No input sent."
        );
        tokio::time::sleep(Duration::from_millis(200)).await;
    };
    println!("Public test actor selected ({x},{y}) in the numbered JPEG");
    let proposal = json!({"action":"click","x":x,"y":y,"text":SEARCH,"submit":true});
    session.input("public-search", &frame, proposal).await;
    let sent = Instant::now();
    let expected = format!("{SEARCH} - Google ");
    loop {
        let current = browser.current_title();
        let heading = current.strip_suffix(" - Google Chrome").unwrap_or(&current);
        if heading.starts_with(&expected) {
            println!("{page:?} reached the Google results title for the exact synthetic query");
            return;
        }
        assert!(
            sent.elapsed() < Duration::from_secs(15),
            "{page:?} Google result unavailable, blocked or mismatched. No retries."
        );
        tokio::time::sleep(Duration::from_millis(150)).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "interactive, sends one synthetic search from a disposable Chrome new tab"]
async fn disposable_chrome_new_tab_search() {
    public_search(Page::NewTab, false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "interactive, sends one synthetic search from the Google home page in disposable Chrome"]
async fn disposable_chrome_google_home_search() {
    public_search(Page::Google, true).await;
}
