use async_trait::async_trait;
use nexa_core::{error::CoreError, tools::phone_control_tool::PhoneControlHost};
use serde_json::{json, Value};
use tauri::AppHandle;
use tokio_util::sync::CancellationToken;

use nexa_core::tools::phone_control_tool::{launcher_key, requested_app, ControlFence, FormIntent};

pub struct PhoneHost {
    form: std::sync::Mutex<Option<FormIntent>>,
    fence: Option<tokio::sync::Mutex<LocalControl>>,
    guidance: bool,
    inspect_only: bool,
    control_session: String,
    app: AppHandle,
    lane: std::sync::Arc<tokio::sync::Mutex<()>>,
    lease: std::sync::Mutex<Option<tokio::sync::OwnedMutexGuard<()>>>,
}

struct LocalControl {
    guard: ControlFence,
    requested_app: Option<String>,
    launcher: Option<(String, String)>,
}

impl LocalControl {
    fn new(request: &str) -> Self {
        Self {
            guard: ControlFence::new(request),
            requested_app: requested_app(request),
            launcher: None,
        }
    }

    fn bind_inventory(&mut self, receipt: &mut Value) {
        self.launcher = None;
        let Some(apps) = receipt.get_mut("apps").and_then(Value::as_array_mut) else {
            return;
        };
        // Strip native metadata even if the inventory is malformed. Require
        // one match across labels and package IDs, never choose by list order.
        let matches = apps
            .iter_mut()
            .enumerate()
            .filter_map(|(index, app)| {
                let fields = app.as_object_mut()?;
                fields.remove("canOpen");
                fields.remove("matchedName");
                let matched = fields.remove("nexaMatchedName");
                let activity = fields.remove("launcherActivity")?;
                let name = self.requested_app.as_ref()?;
                let package = app["packageName"].as_str()?;
                let label = app["name"].as_str()?;
                let alias = matched
                    .as_ref()
                    .and_then(Value::as_str)
                    .is_some_and(|alias| launcher_key(alias) == *name);
                (name == &launcher_key(package) || name == &launcher_key(label) || alias)
                    .then_some((index, package.to_owned(), activity.as_str()?.to_owned()))
            })
            .collect::<Vec<_>>();
        if let [(index, package, activity)] = matches.as_slice() {
            apps[*index]["canOpen"] = json!(true);
            apps[*index]["matchedName"] = json!(self.requested_app.as_deref());
            self.launcher = Some((package.clone(), activity.clone()));
        }
    }

    fn prepare(&mut self, args: &mut Value) -> Result<bool, CoreError> {
        let commit = self.guard.reserve(args)?;
        if args["action"] == "list_apps" {
            self.launcher = None;
            args["nexaLocalInventory"] = json!(true);
            if let Some(requested) = &self.requested_app {
                args["nexaLauncherName"] = json!(requested);
                if args["query"].as_str().is_none_or(|q| q.trim().is_empty()) {
                    args["query"] = json!(requested);
                }
            }
        } else if args["action"] == "open_app" {
            let Some((_, activity)) = self.launcher.take().filter(|(package, _)| {
                args["deviceId"] == "local" && args["packageName"] == *package
            }) else {
                return Err(CoreError::InvalidInput(
                    "Use list_apps first. Open only the exact named app marked canOpen, or inspect Home or Recents for its visible icon.".into(),
                ));
            };
            args["nexaLauncherActivity"] = json!(activity);
            args["nexaLauncherName"] = json!(self.requested_app.take());
            args["nexaFastFeedback"] = json!(true);
        }
        Ok(commit)
    }
}

fn rejected(code: &str, message: &str) -> Value {
    json!({"code":code,"actionAccepted":false,"actionPerformed":false,
        "retryable":false,"message":message})
}

impl PhoneHost {
    pub fn new(
        app: AppHandle,
        lane: std::sync::Arc<tokio::sync::Mutex<()>>,
        control_session: String,
    ) -> Self {
        Self {
            app,
            control_session,
            lane,
            lease: Default::default(),
            fence: None,
            form: Default::default(),
            guidance: false,
            inspect_only: false,
        }
    }
    pub fn for_control(mut self, enabled: bool, request: &str) -> Self {
        if enabled {
            self.form = std::sync::Mutex::new(FormIntent::parse(request));
            self.inspect_only = nexa_core::tools::phone_control_tool::inspection_requested(request);
            self.guidance = !self.inspect_only && nexa_core::nexa_mode::restrict_gestures(request);
            self.fence = Some(tokio::sync::Mutex::new(LocalControl::new(request)));
        }
        self
    }
}
#[async_trait]
impl PhoneControlHost for PhoneHost {
    fn allows_form(&self, steps: &[Value]) -> bool {
        // Consume before the first native call, even when it may be interrupted.
        // A new call id or another blank form cannot renew this turn's request.
        self.form
            .lock()
            .ok()
            .and_then(|mut f| f.take())
            .is_some_and(|form| form.matches(steps))
    }
    fn sensitive_target(&self, args: &Value) -> bool {
        self.fence.as_ref().is_some_and(|fence| {
            fence.try_lock().map_or(true, |state| {
                // Inspect a snapshot only. The real reservation and target check
                // still happen once, immediately before the device operation.
                state.guard.clone().reserve(args).unwrap_or(true)
            })
        })
    }
    fn local_only(&self) -> bool {
        self.fence.is_some()
    }
    fn guidance_only(&self) -> bool {
        self.guidance
    }
    fn inspect_without_input(&self) -> bool {
        self.inspect_only
    }
    async fn control(
        &self,
        call_id: &str,
        mut arguments: Value,
        cancel: CancellationToken,
    ) -> Result<Value, CoreError> {
        if arguments["deviceId"]
            .as_str()
            .is_some_and(|id| id != "local")
        {
            return Ok(rejected("phone_target_mismatch", "This conversation operates this phone. Choose a computer conversation for paired devices."));
        }
        if arguments["action"] == "list_devices" {
            return Ok(json!({"devices":[{"id":"local","name":"This phone",
                "phoneControlVersion":crate::remote::PHONE_CONTROL_VERSION}]}));
        }
        // The shared tool already validates gestures. Paired protocol
        // negotiation must not remove a local-only capability.
        let Some(fields) = arguments.as_object_mut() else {
            return Ok(rejected(
                "invalid_phone_gesture",
                "Expected a phone action.",
            ));
        };
        for key in [
            "nexaLocalInventory",
            "nexaLauncherActivity",
            "nexaLauncherName",
            "nexaGuideOnly",
        ] {
            fields.remove(key);
        }
        if arguments["action"] != "status" {
            let mut lease = self.lease.lock().unwrap_or_else(|e| e.into_inner());
            if lease.is_none() {
                let Ok(owned) = self.lane.clone().try_lock_owned() else {
                    return Ok(rejected(
                        "control_busy",
                        "Another phone task is operating the screen. Wait for that task to finish.",
                    ));
                };
                *lease = Some(owned);
            }
        }
        let mut fence = if let Some(fence) = &self.fence {
            Some(fence.lock().await)
        } else {
            None
        };
        let commit = if let Some(f) = fence.as_mut() {
            match f.prepare(&mut arguments) {
                Ok(commit) => commit,
                Err(e) => return Ok(rejected("phone_control_restricted", &e.to_string())),
            }
        } else {
            false
        };
        let op = arguments["action"].as_str().unwrap_or_default().to_owned();
        arguments.as_object_mut().unwrap().remove("deviceId");
        arguments["requestId"] = json!(call_id);
        arguments["nexaControlSession"] = json!(&self.control_session);
        if self.guidance && matches!(op.as_str(), "observe" | "highlight") {
            arguments["nexaGuideOnly"] = json!(true);
        }
        let mut response = tokio::select! {
            result = crate::platform::call(&self.app, "phoneControl", arguments) => result.map_err(CoreError::InvalidInput),
            _ = cancel.cancelled() => {
                let _ = crate::platform::call(&self.app, "cancelPhoneControl", json!({"requestId":call_id})).await;
                Ok(json!({"code":"phone_control_cancelled","retryable":false,"message":"The phone action was cancelled. Observe before deciding whether another action is needed; never repeat an uncertain send."}))
            }
        };
        if let (Some(f), Ok(receipt)) = (fence.as_mut(), response.as_mut()) {
            if op == "list_apps" {
                f.bind_inventory(receipt);
            }
            f.guard.finish(&op, commit, receipt);
        }
        response
    }
}

#[test]
fn phone_launcher_never_shortens_a_name_to_another_installed_app() {
    for (words, name, prefix) in [
        ("打开微信输入法", "微信输入法", "微信"),
        ("打开百度输入法", "百度输入法", "百度"),
        ("打开下厨房", "下厨房", "厨房"),
        ("打开百度搜索", "百度搜索", "百度"),
        (
            "Open Books and Read Stories",
            "Books and Read Stories",
            "Books",
        ),
        (
            "Open Clock Next Generation",
            "Clock Next Generation",
            "Clock",
        ),
    ] {
        let mut local = LocalControl::new(words);
        let mut list = json!({"apps":[
            {"name":prefix,"packageName":"demo.short","launcherActivity":"Short"},
            {"name":name,"packageName":"demo.full","launcherActivity":"Full"}
        ]});
        local.bind_inventory(&mut list);
        assert!(list["apps"][0]["canOpen"].is_null(), "{words}");
        assert_eq!(list["apps"][1]["canOpen"], true, "{words}");
        assert_eq!(local.launcher.as_ref().unwrap().0, "demo.full");
        let mut prefix_only =
            json!({"apps":[{"name":prefix,"packageName":"demo.short","launcherActivity":"Short"}]});
        local.bind_inventory(&mut prefix_only);
        assert!(local.launcher.is_none());
    }
}

#[test]
fn phone_launcher_checks_bound_inventory_even_when_labels_differ_by_locale() {
    let mut local = LocalControl::new("先打开一下微信，然后查看聊天");
    let mut search = json!({"action":"list_apps","deviceId":"local"});
    local.prepare(&mut search).unwrap();
    assert_eq!(search["query"], "微信");
    assert_eq!(search["nexaLauncherName"], "微信");
    let entry = json!({"name":"WeChat","packageName":"demo.chat","launcherActivity":"Main","nexaMatchedName":"微信"});
    let mut inventory = json!({"apps":[entry]});
    local.bind_inventory(&mut inventory);
    assert_eq!(inventory["apps"][0]["matchedName"], "微信");
    assert_eq!(inventory["apps"][0]["canOpen"], true);
    assert!(!inventory.to_string().contains("launcherActivity"));
    assert!(!inventory.to_string().contains("nexaMatchedName"));
    let mut other = LocalControl::new("查找应用 微信");
    other.bind_inventory(&mut inventory);
    assert!(inventory["apps"][0].get("canOpen").is_none());
    assert!(other
        .prepare(&mut json!({"action":"open_app","packageName":"demo.chat","deviceId":"local"}))
        .is_err());
}

#[test]
fn launch_requires_a_unique_user_named_app_from_this_turn_and_consumes_it() {
    assert_eq!(
        requested_app("打开时钟然后点击闹钟").as_deref(),
        Some("时钟")
    );
    assert_eq!(
        requested_app("Open Clock then tap Alarms").as_deref(),
        Some("clock")
    );
    let entry =
        json!({"name":"Clock","packageName":"app.clock","launcherActivity":"app.clock.Main"});
    let inventory = || json!({"apps":[entry,{"name":"Other","packageName":"app.other","launcherActivity":"Other"}]});
    let launch = || json!({"action":"open_app","deviceId":"local","packageName":"app.clock"});
    let mut task = LocalControl::new("请帮我打开 Clock，然后看看闹钟");
    assert!(task.prepare(&mut launch()).is_err());
    let mut duplicate = json!({"apps":[entry,entry]});
    task.bind_inventory(&mut duplicate);
    assert!(task.prepare(&mut launch()).is_err());
    let mut page = inventory();
    task.bind_inventory(&mut page);
    assert_eq!(page["apps"][0]["canOpen"], true);
    assert!(!page.to_string().contains("launcherActivity"));
    let mut other = launch();
    other["packageName"] = json!("app.other");
    assert!(task.prepare(&mut other).is_err());
    task.bind_inventory(&mut inventory());
    let mut args = launch();
    assert!(task.prepare(&mut args).is_ok());
    assert_eq!(args["nexaLauncherActivity"], "app.clock.Main");
    assert_eq!(args["nexaLauncherName"], "clock");
    task.bind_inventory(&mut inventory());
    assert!(task.prepare(&mut launch()).is_err());
    for request in [
        "Open Clock Pro",
        "Don't open Clock",
        "Show me where Clock is",
        "只看屏幕",
    ] {
        let mut task = LocalControl::new(request);
        task.bind_inventory(&mut inventory());
        assert!(task.prepare(&mut launch()).is_err());
    }
}
