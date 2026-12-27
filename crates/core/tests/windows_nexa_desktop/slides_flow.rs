//! Opt-in local PowerPoint fixture. COM creates and verifies the document in
//! the harness. Only Nexa supplies images, draws the guide and sends input.
use super::*;
use base64::Engine;
use nexa_core::tools::{ToolOutput, ToolRegistry};
use serde_json::Value;
use std::path::PathBuf;
use windows::Win32::{
    Foundation::POINT,
    UI::{
        Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO},
        WindowsAndMessaging::{GetClassNameW, GetCursorPos},
    },
};

fn input_state() -> (i32, i32, u32) {
    let mut p = POINT::default();
    let mut info = LASTINPUTINFO {
        cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
        ..Default::default()
    };
    unsafe { GetCursorPos(&mut p) }.unwrap();
    assert!(unsafe { GetLastInputInfo(&mut info) }.as_bool());
    (p.x, p.y, info.dwTime)
}

// Find the intersection of four solid quadrants in the numbered JPEG.
// Require a large contiguous pattern, excluding the left thumbnail pane.
fn picture(image: &image::RgbImage) -> [u32; 2] {
    let (w, h) = image.dimensions();
    let matches = |x, y, expected: [u8; 3]| {
        image
            .get_pixel(x, y)
            .0
            .into_iter()
            .zip(expected)
            .all(|(a, b)| a.abs_diff(b) <= 32)
    };
    let mut radius = w.min(h) / 4;
    while radius >= 14 {
        for y in (radius..h - radius).step_by(3) {
            for x in (radius.max(w / 4)..w - radius).step_by(3) {
                if [radius, radius / 2, 6].into_iter().all(|d| {
                    matches(x - d, y - d, [225, 47, 88])
                        && matches(x + d, y - d, [15, 177, 132])
                        && matches(x - d, y + d, [45, 81, 207])
                        && matches(x + d, y + d, [246, 183, 30])
                }) {
                    let scale = |p, n| (1000 * p + (n - 1) / 2) / (n - 1);
                    return [scale(x, w), scale(y, h)];
                }
            }
        }
        radius /= 2;
    }
    panic!("No large fixture picture found in the current Nexa frame");
}

struct Slides {
    dir: PathBuf,
    receiver: (u64, u32, u64),
    db: Database,
    activities: ActivityRuntime,
    camera: Arc<Desktop>,
    tools: ToolRegistry,
}

impl Slides {
    fn check(&self) {
        assert!(!self.dir.join("stop").exists());
        assert_foreground(self.receiver.1);
        let hwnd = unsafe { GetForegroundWindow() };
        assert_eq!(hwnd.0 as usize as u64, self.receiver.0);
        let mut class = [0; 64];
        let n = unsafe { GetClassNameW(hwnd, &mut class) } as usize;
        assert!(String::from_utf16_lossy(&class[..n]).eq_ignore_ascii_case("PPTFrameClass"));
    }

    async fn run(&self, id: &str, request: &str, args: Value) -> ToolOutput {
        self.check();
        let guide = nexa_core::nexa_mode::guidance_only(request);
        if args["action"] != "observe" {
            assert_eq!(self.camera.receiver(&args), Some(self.receiver));
            assert_eq!(args["action"], if guide { "highlight" } else { "click" });
        }
        let raw = args.to_string();
        self.check();
        let result = self
            .tools
            .execute(
                "computer_use",
                ToolExecutionContext::new(id, &raw, &self.db, &[])
                    .with_conversation_id(Some("nexa-slides-fixture"))
                    .with_turn_id(Some(if guide { "guide-turn" } else { "handoff-turn" }))
                    .with_activity_runtime(&self.activities),
            )
            .await
            .unwrap();
        assert!(!result.is_error, "Failed {id}: {}", result.content);
        self.check();
        result.output_channels()
    }

    async fn locate(&self, id: &str, request: &str) -> (u64, [u32; 2]) {
        let out = self.run(id, request, json!({"action":"observe"})).await;
        let number = out.data.unwrap()["frame"].as_u64().unwrap();
        assert_eq!(out.attachments.len(), 1);
        assert_eq!(out.attachments[0].mime_type, "image/jpeg");
        let jpeg = base64::engine::general_purpose::STANDARD
            .decode(out.attachments[0].data["base64"].as_str().unwrap())
            .unwrap();
        let image = image::load_from_memory(&jpeg).unwrap().to_rgb8();
        (number, picture(&image))
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "interactive, use scripts/test-nexa-slides-flow.ps1 with no running PowerPoint instance"]
async fn guide_then_take_over_picture() {
    let dir = PathBuf::from(std::env::var_os("NEXA_SLIDES_FIXTURE").unwrap());
    let name = dir.file_name().unwrap().to_str().unwrap();
    let nonce = name.strip_prefix("NexaSlides").unwrap();
    assert!(nonce.len() == 32 && nonce.bytes().all(|c| c.is_ascii_hexdigit()));
    let raw = std::fs::read_to_string(dir.join("target")).unwrap();
    let mut fields = raw.split_whitespace();
    let receiver = (
        fields.next().unwrap().parse::<u64>().unwrap(),
        fields.next().unwrap().parse::<u32>().unwrap(),
        fields.next().unwrap().parse::<u64>().unwrap(),
    );
    assert!(receiver.0 != 0 && receiver.1 != 0 && receiver.2 != 0);
    let db = Database::open_memory().unwrap();
    let camera = Arc::new(Desktop::default());
    let slides = Slides {
        activities: ActivityRuntime::with_database(db.clone()).unwrap(),
        tools: default_tool_registry()
            .with_computer_use_mode(ComputerUseMode::Fast)
            .with_nexa_desktop(camera.clone(), false),
        dir,
        receiver,
        db,
        camera,
    };
    let guide = "用箭头指给我看这张图片，我自己点";
    assert!(nexa_core::nexa_mode::guidance_only(guide));
    let before = input_state();
    let (first, [x, y]) = slides.locate("guide-view", guide).await;
    let arrow = slides
        .run(
            "guide",
            guide,
            json!({
                "action":"highlight", "frame":first, "highlight_style":"arrow", "x":x,"y":y
            }),
        )
        .await;
    assert_eq!(arrow.data.unwrap()["status"], "guide_shown");
    assert!(arrow.attachments.is_empty());
    tokio::time::sleep(Duration::from_millis(220)).await;
    assert!(nexa_core::tools::computer_use_tool::dismiss_highlight());
    assert_eq!(input_state(), before);
    std::fs::write(slides.dir.join("guided"), "ok").unwrap();
    // No second instruction until the independent host verifies the
    // untouched selection in the original disposable presentation.
    let start = Instant::now();
    while !slides.dir.join("takeover").exists() {
        slides.check();
        assert!(start.elapsed() < Duration::from_secs(12));
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let take_over = "现在你接手，点击选中这张图片";
    assert!(!nexa_core::nexa_mode::guidance_only(take_over));
    let (fresh, [x, y]) = slides.locate("handoff-view", take_over).await;
    assert!(fresh > first);
    assert_eq!(input_state(), before);
    let click = slides
        .run(
            "select",
            take_over,
            json!({
                "action":"click","frame":fresh,"x":x,"y":y,"click_count":1,"wait_ms":250
            }),
        )
        .await;
    let receipt = click.data.expect("Missing post-selection receipt");
    assert!(
        receipt["frame"].as_u64().is_some_and(|n| n > fresh) && click.attachments.len() == 1,
        "Missing fresh selection image: captureFailure={} effect={}",
        receipt["captureFailure"],
        receipt["effect"]
    );
    println!("Guide generated without input. One selection click sent from fresh evidence.");
}
