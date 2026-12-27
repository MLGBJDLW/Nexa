use async_trait::async_trait;
use nexa_core::{error::CoreError, tools::phone_control_tool::PhoneControlHost};
use serde_json::{json, Value};
use tauri::AppHandle;
use tokio_util::sync::CancellationToken;

use nexa_core::tools::phone_control_tool::ControlFence;

pub struct PhoneHost {
    fence: Option<tokio::sync::Mutex<ControlFence>>,
    guidance: bool,
    inspect_only: bool,
    app: AppHandle,
    lane: std::sync::Arc<tokio::sync::Mutex<()>>,
    lease: std::sync::Mutex<Option<tokio::sync::OwnedMutexGuard<()>>>,
}

impl PhoneHost {
    pub fn new(app: AppHandle, lane: std::sync::Arc<tokio::sync::Mutex<()>>) -> Self {
        Self {
            app,
            lane,
            lease: Default::default(),
            fence: None,
            guidance: false,
            inspect_only: false,
        }
    }
    pub fn for_control(mut self, enabled: bool, request: &str) -> Self {
        if enabled {
            self.inspect_only = nexa_core::tools::phone_control_tool::inspection_requested(request);
            self.guidance = !self.inspect_only && nexa_core::nexa_mode::restrict_gestures(request);
            self.fence = Some(tokio::sync::Mutex::new(ControlFence::new(request)));
        }
        self
    }
}
#[async_trait]
impl PhoneControlHost for PhoneHost {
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
            return Err(CoreError::InvalidInput("This conversation operates this phone. Choose a computer conversation for paired devices.".into()));
        }
        if arguments["action"] == "list_devices" {
            return Ok(json!({"devices":[{"id":"local","name":"This phone",
                "phoneControlVersion":crate::remote::PHONE_CONTROL_VERSION}]}));
        }
        if let Some(rejected) =
            crate::remote::gesture_rejection(&arguments, crate::remote::PHONE_CONTROL_VERSION)
        {
            return Ok(rejected);
        }
        if arguments["action"] != "status" {
            let mut lease = self.lease.lock().unwrap_or_else(|e| e.into_inner());
            if lease.is_none() {
                *lease = Some(self.lane.clone().try_lock_owned().map_err(|_| CoreError::InvalidInput(
                    "Another phone task is operating the screen. Continue with independent work or wait for that task to finish.".into()
                ))?);
            }
        }
        let mut fence = if let Some(fence) = &self.fence {
            Some(fence.lock().await)
        } else {
            None
        };
        let commit = if let Some(f) = fence.as_mut() {
            f.reserve(&arguments)?
        } else {
            false
        };
        let op = arguments["action"].as_str().unwrap_or_default().to_owned();
        arguments.as_object_mut().unwrap().remove("deviceId");
        arguments["requestId"] = json!(call_id);
        if self.guidance && matches!(op.as_str(), "observe" | "highlight") {
            arguments["nexaGuideOnly"] = json!(true);
        }
        let response = tokio::select! {
            result = crate::platform::call(&self.app, "phoneControl", arguments) => result.map_err(CoreError::InvalidInput),
            _ = cancel.cancelled() => {
                let _ = crate::platform::call(&self.app, "cancelPhoneControl", json!({"requestId":call_id})).await;
                Ok(json!({"code":"phone_control_cancelled","retryable":false,"message":"The phone action was cancelled. Observe before deciding whether another action is needed; never repeat an uncertain send."}))
            }
        };
        if let (Some(f), Ok(receipt)) = (fence.as_mut(), response.as_ref()) {
            f.finish(&op, commit, receipt);
        }
        response
    }
}
