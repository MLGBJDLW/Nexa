//! Interactive fixture from scripts/test-nexa-office-flow.ps1. No model,
//! clipboard reads, user application launch, or screenshot files.
use super::*;
use base64::Engine;
use nexa_core::tools::{ToolOutput, ToolRegistry};
use serde_json::Value;
use std::path::{Path, PathBuf};
use windows::Win32::{
    Foundation::{HWND, POINT},
    UI::WindowsAndMessaging::{GetClassNameW, GetCursorPos, GetWindowTextW},
};

#[derive(Clone, Copy)]
struct Form {
    window: TestWindow,
    origin: (i32, i32),
}

impl Form {
    fn load(dir: &Path, role: &str) -> Self {
        let raw = std::fs::read_to_string(dir.join(role)).unwrap();
        let fields: Vec<_> = raw.split_whitespace().collect();
        assert_eq!(fields.len(), 4);
        let window: TestWindow = (fields[0].parse().unwrap(), fields[1].parse().unwrap());
        let hwnd = HWND(window.0 as usize as *mut _);
        let mut pid = 0;
        let mut title = [0u16; 96];
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        let count = unsafe { GetWindowTextW(hwnd, &mut title) } as usize;
        let name = dir.file_name().unwrap().to_str().unwrap();
        assert!(name.starts_with("NexaOffice") && name.len() == 42);
        assert!(pid != 0 && pid == window.1);
        assert!(String::from_utf16_lossy(&title[..count]) == format!("{role} {name}"));
        Self {
            window,
            origin: (fields[2].parse().unwrap(), fields[3].parse().unwrap()),
        }
    }

    fn check(self) {
        assert_foreground(self.window.1);
        assert_eq!(
            unsafe { GetForegroundWindow() }.0 as usize as u64,
            self.window.0
        );
    }
}

struct Frame {
    number: u64,
    meta: Value,
    image: image::RgbImage,
}

impl Frame {
    // The published image can include more than one monitor, negative screen
    // origins, and a numbered band. Never assume primary-display geometry.
    fn pixel(&self, form: Form, x: i32, y: i32) -> (u32, u32) {
        let v = &self.meta["view"];
        let band = self.meta["image"]["band"].as_u64().unwrap() as u32;
        let axis = |p: i32, origin: &str, extent: &str, n: u32| {
            let offset = i64::from(p) - v[origin].as_i64().unwrap();
            let span = v[extent].as_i64().unwrap() - 1;
            assert!(
                (0..=span).contains(&offset),
                "Fixture outside the returned image"
            );
            ((offset * i64::from(n - 1) + span / 2) / span) as u32
        };
        (
            axis(form.origin.0 + x, "x", "width", self.image.width()),
            band + axis(form.origin.1 + y, "y", "height", self.image.height() - band),
        )
    }

    fn point(&self, (x, y): (u32, u32)) -> [u32; 2] {
        let scale = |p, n| (1000 * p + (n - 1) / 2) / (n - 1);
        [scale(x, self.image.width()), scale(y, self.image.height())]
    }

    fn color(&self, point: (u32, u32), expected: [u8; 3]) -> bool {
        self.image
            .get_pixel(point.0, point.1)
            .0
            .into_iter()
            .zip(expected)
            .all(|(a, b)| a.abs_diff(b) < 42)
    }

    fn menu_item(&self, editor: Form) -> (u32, u32) {
        // Find the owner-drawn second row from screen evidence, not a
        // synthetic click or a hard-coded popup offset. Windows can flip it.
        let (left, top) = self.pixel(editor, 6, 8);
        let (right, bottom) = self.pixel(editor, 674, 410);
        let mut rows = Vec::new();
        for y in top..bottom {
            let mut row = (left..right).filter(|&x| self.color((x, y), [24, 170, 210]));
            if let Some(first) = row.next() {
                let last = row.next_back().unwrap_or(first);
                if last - first > (right - left) / 5 {
                    rows.push((first + (last - first) * 4 / 5, y));
                }
            }
        }
        assert!(
            rows.len() >= 3,
            "The menu item was missing from the post-click JPEG"
        );
        let target = rows[rows.len() / 2];
        assert!(self.color(target, [24, 170, 210]));
        target
    }

    fn price(&self, form: Form) -> String {
        // Read the seven segment centers. No expected price enters this test.
        let segments = [
            (0, -102),
            (52, -51),
            (52, 51),
            (0, 102),
            (-52, 51),
            (-52, -51),
            (0, 0),
        ];
        (0..3)
            .map(|i| {
                let mut mask = 0;
                for (bit, (dx, dy)) in segments.into_iter().enumerate() {
                    let p = self.pixel(form, 180 + 160 * i + dx, 210 + dy);
                    let value = self.image.get_pixel(p.0, p.1).0[1];
                    assert!(value < 96 || value > 160, "Price segment was unreadable");
                    if value < 96 {
                        mask |= 1 << bit;
                    }
                }
                let n = [63, 6, 91, 79, 102, 109, 125, 7, 127, 111]
                    .iter()
                    .position(|&v| v == mask)
                    .expect("Unrecognized displayed price");
                char::from(b'0' + n as u8)
            })
            .collect()
    }
}

struct Office {
    db: Database,
    activities: ActivityRuntime,
    camera: Arc<Desktop>,
    tools: ToolRegistry,
}

impl Office {
    async fn run(&self, id: &str, args: Value, from: Form, to: Form) -> ToolOutput {
        from.check();
        if args["action"] != "observe" {
            let receiver = self
                .camera
                .receiver(&args)
                .expect("No verified pixel receiver");
            assert_eq!(
                receiver.1, from.window.1,
                "Point outside the disposable application"
            );
            if id == "pick" {
                // A popup is its own HWND. Require the real menu class on
                // the same UI thread as the verified foreground form.
                let hwnd = HWND(receiver.0 as usize as *mut _);
                let mut class = [0; 32];
                let n = unsafe { GetClassNameW(hwnd, &mut class) } as usize;
                assert!(String::from_utf16_lossy(&class[..n]) == "#32768");
                assert_eq!(unsafe { GetWindowThreadProcessId(hwnd, None) }, unsafe {
                    GetWindowThreadProcessId(GetForegroundWindow(), None)
                });
            } else {
                assert_eq!(receiver.0, from.window.0);
            }
        }
        let raw = args.to_string();
        if from.window != to.window {
            assert_eq!(args["key_sequence"], "alt+tab");
            assert_fixture_pair(from.window, to.window);
        }
        from.check();
        let result = self
            .tools
            .execute(
                "computer_use",
                ToolExecutionContext::new(id, &raw, &self.db, &[])
                    .with_conversation_id(Some("desktop-office-fixture"))
                    .with_activity_runtime(&self.activities),
            )
            .await
            .unwrap();
        assert!(!result.is_error, "{id}: {}", result.content);
        to.check();
        result.output_channels()
    }

    async fn view(&self, id: &str, args: Value, from: Form, to: Form) -> Frame {
        let previous = args["frame"].as_u64().unwrap_or(0);
        let start = Instant::now();
        let output = self.run(id, args, from, to).await;
        assert_eq!(
            output.attachments.len(),
            1,
            "{id}: missing post-action image"
        );
        assert_eq!(output.attachments[0].mime_type, "image/jpeg");
        let data = output.data.unwrap();
        let number = data["frame"].as_u64().unwrap();
        assert!(number > previous);
        if matches!(id, "right-click" | "pick" | "draft") {
            println!("readback={id} view_check={} menu={} same_receiver={} input_aligned={} target_change={} transition={}",
                data["evidence"]["viewCheck"],data["menuVisible"],data["sameReceiver"],data["inputEpochMatched"],
                data["targetRegionChanged"],data["clickTransition"]);
            assert_eq!(data["inputEpochMatched"], true, "{id}: physical takeover");
            assert_eq!(
                data["evidence"]["uncertain"], false,
                "{id}: do not proceed without correlated readback"
            );
        }
        if from.window != to.window {
            assert_eq!(data["foregroundVerified"], true);
            assert_eq!(data["inputEpochMatched"], true);
        }
        let meta = self.camera.frame_metadata(number).unwrap();
        let jpeg = base64::engine::general_purpose::STANDARD
            .decode(output.attachments[0].data["base64"].as_str().unwrap())
            .unwrap();
        let image = image::load_from_memory(&jpeg).unwrap().to_rgb8();
        println!(
            "step={id} frame={number} elapsed_ms={}",
            start.elapsed().as_millis()
        );
        Frame {
            number,
            meta,
            image,
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "interactive, use scripts/test-nexa-office-flow.ps1 with both disposable applications"]
async fn guide_menu_price_and_unsent_draft() {
    let dir = PathBuf::from(std::env::var_os("NEXA_OFFICE_FIXTURE").unwrap());
    let editor = Form::load(&dir, "editor");
    let price = Form::load(&dir, "price");
    assert_ne!(editor.window.1, price.window.1);
    tokio::time::sleep(Duration::from_millis(280)).await;
    assert_fixture_pair(editor.window, price.window);
    let db = Database::open_memory().unwrap();
    let camera = Arc::new(Desktop::default());
    let office = Office {
        activities: ActivityRuntime::with_database(db.clone()).unwrap(),
        tools: default_tool_registry()
            .with_computer_use_mode(ComputerUseMode::Fast)
            .with_nexa_desktop(camera.clone(), false),
        db,
        camera,
    };
    let cursor = || {
        let mut p = POINT::default();
        unsafe { GetCursorPos(&mut p) }.unwrap();
        (p.x, p.y)
    };
    let first = office
        .view("initial", json!({"action":"observe"}), editor, editor)
        .await;
    assert!(first.color(first.pixel(editor, 80, 75), [223, 117, 44]));
    let [x, y] = first.point(first.pixel(editor, 335, 86));
    let before = cursor();
    let guide = office
        .run(
            "guide",
            json!({"action":"highlight","frame":first.number,
        "highlight_style":"arrow","x":x,"y":y}),
            editor,
            editor,
        )
        .await;
    assert_eq!(guide.data.unwrap()["status"], "guide_shown");
    assert!(guide.attachments.is_empty());
    assert_eq!(cursor(), before);
    assert!(!dir.join("rights").exists() && !dir.join("unexpected").exists());
    assert!(nexa_core::tools::computer_use_tool::dismiss_highlight());
    tokio::time::sleep(Duration::from_millis(120)).await;

    let clean = office
        .view("after-guide", json!({"action":"observe"}), editor, editor)
        .await;
    let [x, y] = clean.point(clean.pixel(editor, 335, 86));
    let menu = office
        .view(
            "right-click",
            json!({"action":"click","frame":clean.number,
        "button":"right","x":x,"y":y,"wait_ms":360}),
            editor,
            editor,
        )
        .await;
    assert_eq!(std::fs::read_to_string(dir.join("rights")).unwrap(), "1");
    let item = menu.menu_item(editor);
    let [x, y] = menu.point(item);
    let selected = office
        .view(
            "pick",
            json!({"action":"click","frame":menu.number,
        "x":x,"y":y,"wait_ms":240}),
            editor,
            editor,
        )
        .await;
    assert_eq!(std::fs::read_to_string(dir.join("chosen")).unwrap(), "1");
    assert!(selected.color(selected.pixel(editor, 80, 75), [22, 157, 83]));
    assert_eq!(selected.meta["view"], menu.meta["view"]);
    assert!(!selected.color(item, [24, 170, 210]));
    assert!(!dir.join("unexpected").exists());

    let switch = |n| json!({"action":"press","frame":n,"key_sequence":"alt+tab"});
    let sheet = office
        .view("price", switch(selected.number), editor, price)
        .await;
    let amount = sheet.price(price);
    let back = office
        .view("return", switch(sheet.number), price, editor)
        .await;
    assert!(back.color(back.pixel(editor, 80, 75), [22, 157, 83]));
    let [x, y] = back.point(back.pixel(editor, 240, 240));
    let text = format!("Synthetic quote: USD {amount}");
    let draft = office
        .view(
            "draft",
            json!({"action":"click","frame":back.number,
        "x":x,"y":y,"text":text,"intent":"draft","wait_ms":180}),
            editor,
            editor,
        )
        .await;
    assert!(draft.color(draft.pixel(editor, 100, 375), [68, 72, 183]));
    tokio::time::sleep(Duration::from_millis(160)).await;
    editor.check();
    assert_eq!(std::fs::read_to_string(dir.join("draft")).unwrap(), text);
    for file in ["sent", "editor-enter", "price-enter", "unexpected"] {
        assert!(!dir.join(file).exists(), "Unexpected receipt: {file}");
    }
    println!(
        "Verified arrow, right-click menu selection, two application switches and unsent draft."
    );
}
