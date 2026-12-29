//! A paired human viewer uses the existing capture, input, and receipt runtime.
//! Only local IPC can grant a source. Grants survive navigation, never restart.
use crate::{commands::AppState, remote::RemoteState};
use nexa_core::tools::{computer_use_tool, Tool, ToolExecutionContext};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
};
use tauri::{ipc::Channel, AppHandle, Manager};

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PickerImage {
    base64: String,
    width: u32,
    height: u32,
    codec: Option<nexa_remote::ScreenCodec>,
    key_frame: Option<bool>,
}

impl PickerImage {
    fn frame(self, id: uuid::Uuid, offered: bool, continuation: bool) -> Result<Value, String> {
        if self.base64.is_empty()
            || self.base64.len() > 1_400_000
            || self.width == 0
            || self.height == 0
        {
            return Err("Invalid screen frame.".into());
        }
        if self.codec.is_none() {
            return Ok(
                json!({"controlAvailable":false, "image":{"mimeType":"image/jpeg",
                "width":self.width,"height":self.height,"base64":self.base64}}),
            );
        }
        // Video only exists on the OS picker's view-only grant. No window,
        // observation, model input, or client-supplied metadata is forwarded.
        if !offered
            || self.key_frame.is_none()
            || (!continuation && self.key_frame != Some(true))
            || self.width.max(self.height) > 1280
            || self.width.min(self.height) > 720
            || !self.width.is_multiple_of(2)
            || !self.height.is_multiple_of(2)
        {
            return Err("Unexpected video frame for this screen pull.".into());
        }
        Ok(json!({"controlAvailable":false,"frameId":id,
            "video":{"codec":"avc1.42E01F","keyFrame":self.key_frame,
            "width":self.width,"height":self.height,"base64":self.base64}}))
    }
}

struct PickerRequest {
    id: uuid::Uuid,
    reply: tokio::sync::oneshot::Sender<Option<PickerImage>>,
}

struct SystemPicker {
    events: Channel<Option<Value>>,
    pending: Mutex<Option<PickerRequest>>,
    // Only a viewer which echoed the last sent access unit can consume
    // a delta. Losing a pull or replacing the grant forces a fresh IDR.
    video_frame: Mutex<Option<uuid::Uuid>>,
}

impl Drop for SystemPicker {
    fn drop(&mut self) {
        let _ = self.events.send(None);
    }
}

impl SystemPicker {
    async fn capture(&self, offered: bool, known: Option<&str>) -> Result<Value, String> {
        let id = uuid::Uuid::new_v4();
        let continuation = self
            .video_frame
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
            .is_some_and(|previous| known.is_some_and(|value| value == previous.to_string()));
        let (reply, receiver) = tokio::sync::oneshot::channel();
        *self.pending.lock().unwrap_or_else(|e| e.into_inner()) = Some(PickerRequest { id, reply });
        let event = if offered {
            json!({"requestId":id,"continueStream":continuation})
        } else {
            json!(id)
        };
        self.events.send(Some(event)).map_err(|e| e.to_string())?;
        let image = tokio::time::timeout(std::time::Duration::from_secs(10), receiver)
            .await
            .map_err(|_| "The system screen picker did not supply a frame in time.")?
            .ok()
            .flatten()
            .ok_or("The selected screen is unavailable.")?;
        let output = image.frame(id, offered, continuation)?;
        if output.get("video").is_some() {
            *self.video_frame.lock().unwrap_or_else(|e| e.into_inner()) = Some(id);
        }
        Ok(output)
    }
}

struct Share {
    id: String,
    source: String,
    picker: Option<SystemPicker>,
    control: bool,
    gate: tokio::sync::Mutex<()>,
    stopped: nexa_core::agent::CancellationToken,
    ready: AtomicBool,
}
impl Share {
    async fn capture(
        &self,
        video: Option<nexa_remote::ScreenCodec>,
        known: Option<&str>,
    ) -> Result<Value, String> {
        if let Some(picker) = &self.picker {
            return picker
                .capture(video.is_some() && !self.control, known)
                .await;
        }
        if let Some(monitor) = self.source.strip_prefix("monitor:") {
            #[cfg(windows)]
            {
                let monitor = monitor.to_owned();
                return tokio::task::spawn_blocking(move || {
                    computer_use_tool::monitors::observe_monitor(&monitor)
                })
                .await
                .map_err(|e| e.to_string())?;
            }
            #[cfg(not(windows))]
            {
                let _ = monitor;
                return Err("Use the system screen picker on this platform.".into());
            }
        }
        computer_use_tool::observe_user_share_window(&self.source, &self.id)
            .await
            .map_err(|e| e.to_string())
    }
}
impl Drop for Share {
    fn drop(&mut self) {
        self.stopped.cancel();
        computer_use_tool::release_desktop_session(&self.id, &self.id);
    }
}
#[derive(Default)]
pub struct RemoteScreenState {
    grants: Mutex<HashMap<String, Arc<Share>>>,
    phones: Mutex<HashMap<String, Arc<PhoneView>>>,
}
struct PhoneView {
    device: String,
    cancel: nexa_core::agent::CancellationToken,
}
impl RemoteScreenState {
    fn begin(&self, owner: &str, share: Arc<Share>) {
        if let Some(previous) = self
            .grants
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(owner.into(), share)
        {
            previous.stopped.cancel();
            computer_use_tool::stop_desktop_session(&previous.id, &previous.id);
        }
    }
    fn finish_grant(
        &self,
        owner: &str,
        share: &Arc<Share>,
        validated: Result<(), String>,
    ) -> Result<(), String> {
        let mut grants = self.grants.lock().unwrap_or_else(|e| e.into_inner());
        let current = grants
            .get(owner)
            .is_some_and(|current| Arc::ptr_eq(current, share));
        if validated.is_err() || share.stopped.is_cancelled() || !current {
            share.stopped.cancel();
            if current {
                grants.remove(owner);
            }
            return Err(validated
                .err()
                .unwrap_or_else(|| "Screen sharing stopped or the device disconnected.".into()));
        }
        share.ready.store(true, Ordering::Release);
        Ok(())
    }
    pub fn stop(&self, owner: &str) {
        self.stop_phone_views(owner);
        self.stop_share(owner);
    }
    pub fn stop_phone_views(&self, owner: &str) {
        self.phones
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|_, view| {
                if view.device == owner {
                    view.cancel.cancel();
                    false
                } else {
                    true
                }
            });
    }
    pub fn stop_share(&self, owner: &str) {
        self.release(owner, None);
    }
    fn release(&self, owner: &str, expected: Option<&str>) -> bool {
        let mut grants = self.grants.lock().unwrap_or_else(|e| e.into_inner());
        if expected.is_some_and(|id| !grants.get(owner).is_some_and(|share| share.id == id)) {
            return false;
        }
        if let Some(share) = grants.remove(owner) {
            drop(grants);
            share.stopped.cancel();
            computer_use_tool::stop_desktop_session(&share.id, &share.id);
            return true;
        }
        false
    }
    pub fn stop_all(&self) {
        self.phones
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|_, view| {
                view.cancel.cancel();
                false
            });
        let owners = self
            .grants
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .keys()
            .cloned()
            .collect::<Vec<_>>();
        for owner in owners {
            self.stop(&owner);
        }
    }
    fn share(&self, owner: &str) -> Result<Arc<Share>, String> {
        self.grants
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(owner)
            .filter(|share| share.ready.load(Ordering::Acquire) && !share.stopped.is_cancelled())
            .cloned()
            .ok_or("Choose a display or window and enable sharing on the computer.".into())
    }
    pub fn status(&self, owner: &str) -> Value {
        self.share(owner)
            .map(|share| json!({"active":true,"sessionId":share.id,"control":share.control}))
            .unwrap_or(json!({"active":false}))
    }
    pub fn statuses(&self) -> Value {
        json!(self.grants.lock().unwrap_or_else(|e|e.into_inner()).iter().filter(|(_, share)| share.ready.load(Ordering::Acquire) && !share.stopped.is_cancelled()).map(|(owner, share)|
            json!({"deviceId":owner,"sessionId":share.id,"active":true,"control":share.control,"source":share.source})).collect::<Vec<_>>())
    }
}

fn notify_share(app: &AppHandle, owner: &str) {
    crate::app_events::emit_main_window_event(app, "remote:screen-changed", &());
    if let Ok(server) = app.state::<RemoteState>().server() {
        server.publish(
            Some(owner),
            "screen:share",
            app.state::<RemoteScreenState>().status(owner),
        );
    }
}

pub fn release(app: &AppHandle, owner: &str, expected: Option<&str>) -> Value {
    let screens = app.state::<RemoteScreenState>();
    if screens.release(owner, expected) {
        notify_share(app, owner);
    }
    screens.status(owner)
}

#[tauri::command]
pub fn remote_screen_status_cmd(app: AppHandle) -> Value {
    app.state::<RemoteScreenState>().statuses()
}

#[tauri::command]
pub async fn remote_screen_share_cmd(
    app: AppHandle,
    device_id: String,
    source: Option<String>,
    session_id: Option<String>,
    control: bool,
    webview: tauri::Webview,
    picker_events: Option<tauri::ipc::JavaScriptChannelId>,
) -> Result<Value, String> {
    let picker = picker_events.map(|id| SystemPicker {
        events: id.channel_on(webview),
        pending: Mutex::new(None),
        video_frame: Mutex::new(None),
    });
    let screens = app.state::<RemoteScreenState>();
    if let Some(source) = source {
        let server = app.state::<RemoteState>().server()?;
        if !server.connected_device_ids().contains(&device_id) {
            return Err("Connect this paired device before sharing.".into());
        }
        let id = format!("remote-screen:{}", uuid::Uuid::new_v4());
        if source.starts_with("picker:") != picker.is_some() {
            return Err("The selected system capture session is unavailable.".into());
        }
        let control = control && !source.starts_with("monitor:") && picker.is_none();
        let share = Arc::new(Share {
            id,
            source,
            picker,
            control,
            gate: tokio::sync::Mutex::new(()),
            stopped: Default::default(),
            ready: AtomicBool::new(false),
        });
        // Publish a pending, unusable grant before awaiting capture, so Stop,
        // disconnect, replacement, and revoke invalidate in-progress starts.
        screens.begin(&device_id, share.clone());
        notify_share(&app, &device_id);
        let validated = tokio::select! {
            _ = share.stopped.cancelled() => Err("Screen sharing was stopped before it started.".into()),
            result = share.capture(None, None) => result.map(|_| ()),
        };
        if server.shutdown.is_cancelled() || !server.connected_device_ids().contains(&device_id) {
            share.stopped.cancel();
        }
        let result = screens.finish_grant(&device_id, &share, validated);
        notify_share(&app, &device_id);
        result?;
    } else {
        return Ok(release(&app, &device_id, session_id.as_deref()));
    }
    Ok(screens.status(&device_id))
}

/// Local system picker callback. Match both the source and the outstanding pull
/// so that late frames and track-ended notifications cannot affect a new share.
#[tauri::command]
pub fn remote_screen_picker_reply_cmd(
    app: AppHandle,
    device_id: String,
    source: String,
    request_id: Option<uuid::Uuid>,
    image: Option<PickerImage>,
) {
    let screens = app.state::<RemoteScreenState>();
    let mut grants = screens.grants.lock().unwrap_or_else(|e| e.into_inner());
    let Some(share) = grants
        .get(&device_id)
        .filter(|share| share.source == source)
    else {
        return;
    };
    let Some(picker) = &share.picker else { return };
    if let Some(request_id) = request_id {
        let mut pending = picker.pending.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(request) = pending.take_if(|request| request.id == request_id) {
            let _ = request.reply.send(image);
        }
    } else {
        share.stopped.cancel();
        grants.remove(&device_id);
        drop(grants);
        notify_share(&app, &device_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn pending() -> Arc<Share> {
        Arc::new(Share {
            id: uuid::Uuid::new_v4().to_string(),
            source: "test-window".into(),
            picker: None,
            control: true,
            gate: tokio::sync::Mutex::new(()),
            stopped: Default::default(),
            ready: AtomicBool::new(false),
        })
    }
    #[test]
    fn stop_invalidates_pending_grant_and_phone_view() {
        let screens = RemoteScreenState::default();
        let share = pending();
        screens.begin("phone", share.clone());
        let view = Arc::new(PhoneView {
            device: "phone".into(),
            cancel: Default::default(),
        });
        screens
            .phones
            .lock()
            .unwrap()
            .insert("viewer".into(), view.clone());
        assert!(screens.share("phone").is_err());
        screens.stop("phone");
        assert!(share.stopped.is_cancelled());
        assert!(view.cancel.is_cancelled());
        assert!(screens.finish_grant("phone", &share, Ok(())).is_err());
        assert_eq!(screens.status("phone")["active"], false);
        assert!(screens.phones.lock().unwrap().is_empty());
    }
    #[test]
    fn replaced_start_cannot_publish_or_remove_newer_grant() {
        let screens = RemoteScreenState::default();
        let old = pending();
        let new = pending();
        screens.begin("phone", old.clone());
        screens.begin("phone", new.clone());
        assert!(old.stopped.is_cancelled());
        assert!(screens.finish_grant("phone", &old, Ok(())).is_err());
        screens.finish_grant("phone", &new, Ok(())).unwrap();
        assert!(Arc::ptr_eq(&screens.share("phone").unwrap(), &new));
        assert!(!screens.release("phone", Some(&old.id)));
        assert!(!new.stopped.is_cancelled());
        assert_eq!(screens.status("phone")["sessionId"], new.id);
        screens.stop_all();
        assert!(new.stopped.is_cancelled());
        assert!(screens.share("phone").is_err());
    }
    #[test]
    fn paired_video_requires_manifest_offer_and_a_key_after_loss() {
        use nexa_remote::{RemoteCommand, ScreenCodec};
        let pull = |offer: Value| {
            serde_json::from_value::<RemoteCommand>(
                json!({"method":"screen.pull","params":{"acceptVideo":offer}}),
            )
        };
        assert!(matches!(
            pull(json!("avc1.42E01F")),
            Ok(RemoteCommand::ScreenPull {
                accept_video: Some(ScreenCodec::Avc),
                ..
            })
        ));
        assert!(pull(json!("av1")).is_err());
        assert!(matches!(
            serde_json::from_value::<RemoteCommand>(json!({"method":"screen.pull","params":{}})),
            Ok(RemoteCommand::ScreenPull {
                accept_video: None,
                ..
            })
        ));
        let id = uuid::Uuid::new_v4();
        let sample = |key, width| PickerImage {
            base64: "AAAAAWWA".into(),
            codec: Some(ScreenCodec::Avc),
            key_frame: Some(key),
            width,
            height: 720,
        };
        assert!(sample(true, 1280).frame(id, false, false).is_err());
        assert!(sample(false, 1280).frame(id, true, false).is_err());
        assert!(sample(true, 1281).frame(id, true, false).is_err());
        for (key, continuation) in [(true, false), (true, true), (false, true)] {
            let mut response = sample(key, 1280).frame(id, true, continuation).unwrap();
            project_frame(&mut response, "share", None);
            assert_eq!(response["frameId"], id.to_string());
            assert_eq!(response["sessionId"], "share");
            assert_eq!(response["controlAvailable"], false);
            assert_eq!(response["video"]["keyFrame"], key);
            assert!(response.get("image").is_none() && response.get("observationId").is_none());
        }
    }

    #[test]
    fn conditional_frames_reuse_pixels_only_within_the_observed_grant() {
        let original = json!({"image":{"base64":"cGl4ZWxz","width":2,"height":1,"mimeType":"image/jpeg"},"observationId":"first"});
        let mut initial = original.clone();
        project_frame(&mut initial, "grant-a", None);
        let known = initial["frameId"].as_str();
        let mut next = original.clone();
        next["observationId"] = json!("next");
        project_frame(&mut next, "grant-a", known);
        assert!(next.get("image").is_none());
        assert_eq!(next["unchanged"], true);
        assert_eq!(next["observationId"], "next");
        assert_eq!(next["sessionId"], "grant-a");
        for (session, width) in [("grant-b", 2), ("grant-a", 1)] {
            let mut changed = original.clone();
            changed["image"]["width"] = json!(width);
            project_frame(&mut changed, session, known);
            assert_ne!(changed["frameId"], initial["frameId"]);
            assert!(changed["image"]["base64"].is_string());
        }
    }
    #[cfg(windows)]
    #[tokio::test]
    #[ignore = "requires an interactive Windows display"]
    async fn paired_monitor_supplies_a_view_only_frame() {
        let monitors =
            serde_json::to_value(computer_use_tool::monitors::monitors().unwrap()).unwrap();
        let id = monitors[0]["id"].as_str().expect("a connected display");
        let mut share = pending();
        Arc::get_mut(&mut share).unwrap().source = format!("monitor:{id}");
        let frame = share.capture(None, None).await.unwrap();
        assert_eq!(frame["controlAvailable"], false);
        assert!(frame.get("observationId").is_none());
        let image = &frame["image"];
        assert_eq!(image["mimeType"], "image/jpeg");
        assert!(image["base64"].as_str().unwrap().starts_with("/9j/"));
        assert!(image["width"].as_u64().unwrap() > 0 && image["height"].as_u64().unwrap() > 0);
    }
    #[tokio::test]
    async fn paired_inputs_pass_the_real_computer_control_argument_contract() {
        let directory = tempfile::tempdir().unwrap();
        let db = nexa_core::db::Database::new(directory.path().join("input.db")).unwrap();
        let runtime = nexa_core::activity::ActivityRuntime::with_database(db.clone()).unwrap();
        for input in [
            json!({"action":"click", "x":12, "y":24}),
            json!({"action":"scroll", "x":12, "y":24, "scroll_y":3}),
            json!({"action":"type_text", "text":"sample"}),
            json!({"action":"key", "key_sequence":"ENTER"}),
            json!({"action":"focus_window"}),
        ] {
            let mut input = input;
            input["observation_id"] = json!(uuid::Uuid::new_v4().to_string());
            input["window_id"] = json!(1);
            let args = screen_input_arguments(input).unwrap();
            let context = ToolExecutionContext::new("contract", &args, &db, &[])
                .with_activity_runtime(&runtime);
            let result = computer_use_tool::ComputerControlTool
                .execute(context)
                .await
                .unwrap();
            // No real observation is installed: valid arguments must reach the
            // observation guard, while a wrong adapter coordinate enum fails
            // earlier with invalid_computer_action. No OS input can run here.
            assert_eq!(
                result.artifacts.as_ref().unwrap()["code"],
                "computer_observation_stale",
                "{args}: {}",
                result.content
            );
        }
    }
}

pub async fn frame(
    app: &AppHandle,
    owner: &str,
    conditional: bool,
    known: Option<&str>,
    video: Option<nexa_remote::ScreenCodec>,
) -> Result<Value, String> {
    let share = match app.state::<RemoteScreenState>().share(owner) {
        Ok(share) => share,
        Err(_) if conditional => return Ok(json!({"active":false})),
        Err(error) => return Err(error),
    };
    let _gate = share
        .gate
        .try_lock()
        .map_err(|_| "The previous screen operation is still finishing.")?;
    let mut result = tokio::select! {
        biased;
        _ = share.stopped.cancelled() => return Err("Screen sharing stopped.".into()),
        result = share.capture(video, known) => result?,
    };
    if share.stopped.is_cancelled() {
        return Err("Screen sharing stopped.".into());
    }
    result["controlAvailable"] = json!(share.control && result["controlAvailable"] == true);
    if conditional {
        project_frame(&mut result, &share.id, known);
    }
    Ok(result)
}

/// Pixels can be reused only within this grant. The latest observation and
/// control metadata always travel, even when no image bytes are needed.
fn project_frame(frame: &mut Value, session_id: &str, known: Option<&str>) {
    frame["sessionId"] = json!(session_id);
    let image = &frame["image"];
    let Some(encoded) = image["base64"].as_str() else {
        return;
    };
    let mut hash = blake3::Hasher::new();
    for field in [session_id, image["mimeType"].as_str().unwrap_or_default()] {
        hash.update(field.as_bytes());
        hash.update(&[0]);
    }
    for field in ["width", "height"] {
        hash.update(&image[field].as_u64().unwrap_or_default().to_le_bytes());
    }
    let id = hash.update(encoded.as_bytes()).finalize().to_hex();
    if known == Some(id.as_str()) {
        frame.as_object_mut().unwrap().remove("image");
        frame["unchanged"] = json!(true);
    }
    frame["frameId"] = json!(id.as_str());
}

fn screen_input_arguments(mut input: Value) -> Result<String, String> {
    let fields = input.as_object_mut().ok_or("Invalid screen input")?;
    if fields.keys().any(|key| {
        ![
            "action",
            "observation_id",
            "window_id",
            "x",
            "y",
            "text",
            "key_sequence",
            "scroll_y",
            "scroll_x",
            "button",
        ]
        .contains(&key.as_str())
    }) || !matches!(
        fields.get("action").and_then(Value::as_str),
        Some("click" | "type_text" | "key" | "scroll" | "focus_window")
    ) {
        return Err("Unsupported screen input".into());
    }
    fields.insert(
        "coordinate_space".into(),
        json!(computer_use_tool::CAPTURED_IMAGE_COORDINATE_SPACE),
    );
    fields.insert("include_elements".into(), json!(false));
    Ok(input.to_string())
}

pub async fn input(
    app: &AppHandle,
    owner: &str,
    input: Value,
    expected: Option<&str>,
) -> Result<Value, String> {
    let share = app.state::<RemoteScreenState>().share(owner)?;
    if expected.is_some_and(|id| id != share.id) {
        return Err("The shared source changed. View the new source before sending input.".into());
    }
    if !share.control {
        return Err("This share is view only. Enable control on the computer.".into());
    }
    let _gate = share
        .gate
        .try_lock()
        .map_err(|_| "The previous screen operation is still finishing.")?;
    let args = screen_input_arguments(input)?;
    let state = app.state::<AppState>();
    let runtime = nexa_core::activity::ActivityRuntime::with_database((*state.db).clone())
        .map_err(|e| e.to_string())?;
    let call = uuid::Uuid::new_v4().to_string();
    let context = ToolExecutionContext::new(&call, &args, &state.db, &[])
        .with_conversation_id(Some(&share.id))
        .with_turn_id(Some(&share.id))
        .with_activity_runtime(&runtime);
    let result = tokio::select! {
        _ = share.stopped.cancelled() => return Err("Screen control stopped. The outcome may be unknown; refresh before acting again.".into()),
        result = computer_use_tool::ComputerControlTool.execute(context) => result.map_err(|e|e.to_string())?,
    };
    let data = result
        .artifacts
        .as_ref()
        .and_then(|artifacts| artifacts.get("data"));
    input_receipt(
        data.unwrap_or(&Value::Null),
        result.is_error,
        &result.content,
    )
}

/// A viewer needs delivery and verification, not a second copy of the captured
/// image, accessibility tree or typed text embedded in the tool result.
fn input_receipt(data: &Value, failed: bool, fallback: &str) -> Result<Value, String> {
    if failed {
        return Err(data["message"].as_str().unwrap_or(fallback).into());
    }
    let accepted = data["inputDelivered"]
        .as_bool()
        .or_else(|| data["actionAccepted"].as_bool());
    let delivery = match accepted {
        Some(true) => "delivered",
        Some(false) => "not_committed",
        None => "uncertain",
    };
    Ok(json!({
        "accepted":accepted == Some(true), "deliveryStatus":delivery,
        "verified":data["verified"] == true || data["textMatched"] == true,
    }))
}

#[tauri::command]
pub fn remote_phone_screen_open_cmd(app: AppHandle, device_id: String) -> Result<String, String> {
    let server = app.state::<RemoteState>().server()?;
    let screens = app.state::<RemoteScreenState>();
    let mut views = screens.phones.lock().unwrap_or_else(|e| e.into_inner());
    if !server.phone_control_enabled_ids().contains(&device_id) {
        return Err("Connect and enable this computer's phone control on Android first.".into());
    }
    let id = uuid::Uuid::new_v4().to_string();
    views.insert(
        id.clone(),
        Arc::new(PhoneView {
            device: device_id,
            cancel: Default::default(),
        }),
    );
    Ok(id)
}

#[tauri::command]
pub fn remote_phone_screen_stop_cmd(app: AppHandle, session_id: String) {
    if let Some(view) = app
        .state::<RemoteScreenState>()
        .phones
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&session_id)
    {
        view.cancel.cancel();
    }
}

#[tauri::command]
pub async fn remote_phone_screen_cmd(
    app: AppHandle,
    session_id: String,
    mut arguments: Value,
) -> Result<Value, String> {
    let action = arguments["action"]
        .as_str()
        .ok_or("Specify a phone action")?;
    if !matches!(
        action,
        "screenshot"
            | "tap"
            | "set_text"
            | "back"
            | "home"
            | "recents"
            | "scroll_forward"
            | "scroll_backward"
    ) {
        return Err("Unsupported phone screen action".into());
    }
    let view = app
        .state::<RemoteScreenState>()
        .phones
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&session_id)
        .cloned()
        .ok_or("This phone viewer was stopped. Open it again before sending input.")?;
    if action == "screenshot" {
        return app
            .state::<RemoteState>()
            .server()?
            .control_phone(&view.device, arguments, view.cancel.clone())
            .await;
    }
    // Human-driven input uses the canonical phone receipt path as agent input.
    arguments["deviceId"] = json!(view.device);
    let state = app.state::<AppState>();
    let runtime = nexa_core::activity::ActivityRuntime::with_database((*state.db).clone())
        .map_err(|e| e.to_string())?;
    let args = arguments.to_string();
    let call = uuid::Uuid::new_v4().to_string();
    let mut context = ToolExecutionContext::new(&call, &args, &state.db, &[])
        .with_conversation_id(Some(&session_id))
        .with_turn_id(Some(&session_id))
        .with_execution_id(&call)
        .with_activity_runtime(&runtime);
    context.cancel_token = Some(&view.cancel);
    let tool = nexa_core::tools::phone_control_tool::PhoneControlTool(Arc::new(
        crate::phone_control::PairedPhoneHost(app.clone()),
    ));
    let result = tool.execute(context).await.map_err(|e| e.to_string())?;
    let data: Value = serde_json::from_str(&result.content).map_err(|_| {
        "The phone returned an unreadable input receipt. Observe before acting again."
    })?;
    input_receipt(
        &data,
        result.is_error,
        "The phone could not confirm this action. Observe before acting again.",
    )
}
