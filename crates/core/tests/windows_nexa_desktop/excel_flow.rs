//! Opt-in. PowerShell owns the single disposable workbook and verifies the
//! active COM objects before each dispatch. All input uses numbered images.
use super::*;
use nexa_core::browser_runtime::ForegroundInputWatch;
use std::path::PathBuf;
use windows::Win32::UI::WindowsAndMessaging::GetWindowTextW;

struct Workbook {
    dir: PathBuf,
    target: TestWindow,
    name: String,
    watch: ForegroundInputWatch,
}

impl Workbook {
    fn check(&self) {
        assert!(
            !self.watch.changed(),
            "User input interrupted Excel control"
        );
        assert!(!self.dir.join("stop").exists());
        assert_foreground(self.target.1);
        let hwnd = unsafe { GetForegroundWindow() };
        assert_eq!(hwnd.0 as usize as u64, self.target.0);
        let mut title = [0u16; 256];
        let n = unsafe { GetWindowTextW(hwnd, &mut title) } as usize;
        assert!(
            String::from_utf16_lossy(&title[..n]).contains(&self.name),
            "The private workbook is no longer foreground"
        );
    }

    async fn verify_with_owner(&self, id: &str) {
        self.check();
        std::fs::write(self.dir.join(format!("{id}.ready")), []).unwrap();
        let now = Instant::now();
        while !self.dir.join(format!("{id}.ok")).exists() {
            assert!(
                now.elapsed() < Duration::from_secs(10),
                "COM verification timed out: {id}"
            );
            self.check();
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        self.check();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "interactive Excel test, only via scripts/test-nexa-excel-flow.ps1"]
async fn select_table_and_insert_default_chart() {
    let workbook = Workbook {
        dir: PathBuf::from(std::env::var_os("NEXA_EXCEL_FIXTURE").unwrap()),
        target: (
            std::env::var("NEXA_EXCEL_HWND").unwrap().parse().unwrap(),
            std::env::var("NEXA_EXCEL_PID").unwrap().parse().unwrap(),
        ),
        name: std::env::var("NEXA_EXCEL_NAME").unwrap(),
        watch: ForegroundInputWatch::start().unwrap(),
    };
    assert!(!workbook.name.is_empty());
    let db = Database::open_memory().unwrap();
    let activities = ActivityRuntime::with_database(db.clone()).unwrap();
    let camera = Arc::new(Desktop::default());
    let tools = default_tool_registry()
        .with_computer_use_mode(ComputerUseMode::Fast)
        .with_nexa_desktop(camera.clone(), false);
    let mut frame = 0u64;
    for (id, chord) in [
        ("initial", None),
        ("select", Some("ctrl+shift+end")),
        ("selected", None),
        // F11 creates a chart sheet in this workbook. Avoid Alt+F1:
        // a graphics overlay can register it globally for screenshots.
        ("insert", Some("f11")),
        ("chart", None),
    ] {
        workbook.verify_with_owner(id).await;
        let args = if let Some(key) = chord {
            let args = json!({"action":"press","key_sequence":key,"frame":frame});
            let receiver = camera.receiver(&args).expect("Stale keyboard receiver");
            assert_eq!((receiver.0, receiver.1), workbook.target);
            args
        } else {
            json!({"action":"observe"})
        };
        let raw = args.to_string();
        workbook.check();
        let start = Instant::now();
        let result = tools
            .execute(
                "computer_use",
                ToolExecutionContext::new(id, &raw, &db, &[])
                    .with_conversation_id(Some("desktop-excel-fixture"))
                    .with_activity_runtime(&activities),
            )
            .await
            .unwrap();
        workbook.check();
        assert!(
            !result.is_error,
            "Excel action failed at {id}: {}",
            result.content
        );
        let output = result.output_channels();
        let receipt = output.data.expect("Missing Excel tool receipt");
        println!(
            "excel_receipt={id} capture_failure={} retry={} check={} changed={} epoch={} receiver={}",
            receipt["captureFailure"],
            receipt["privacyRetried"],
            receipt["evidence"]["viewCheck"],
            receipt["screenChanged"],
            receipt["inputEpochMatched"],
            receipt["sameReceiver"]
        );
        assert_eq!(
            output.attachments.len(),
            1,
            "Missing numbered image at {id}"
        );
        assert_eq!(output.attachments[0].mime_type, "image/jpeg");
        let next = receipt["frame"].as_u64().unwrap();
        assert!(next > frame);
        let evidence = camera.frame_metadata(next).unwrap();
        assert_eq!(evidence["view"], evidence["desktop"]);
        frame = next;
        println!(
            "excel_step={id} frame={frame} elapsed_ms={}",
            start.elapsed().as_millis()
        );
    }
    workbook.verify_with_owner("done").await;
}
