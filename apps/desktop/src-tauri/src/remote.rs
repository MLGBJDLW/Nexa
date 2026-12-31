//! The paired phone surface delegates to canonical desktop services and policy.
use crate::commands::{
    self,
    live::{self, LiveState},
    AppState, ApprovalState,
};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use nexa_remote::*;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
};
use tauri::{AppHandle, Manager, State};

#[derive(Default)]
pub struct RemoteState {
    run_scopes: Mutex<std::collections::VecDeque<(String, String, bool)>>,
    credential_offers: Mutex<nexa_core::service_credentials::PendingOffers>,
    pub(crate) downloads:
        Arc<Mutex<std::collections::HashMap<String, crate::remote_workspace::Download>>>,
    pub(crate) uploads:
        Arc<Mutex<std::collections::HashMap<String, crate::remote_workspace::Upload>>>,
    runtime: Mutex<Option<RemoteRuntime>>,
    lifecycle: tokio::sync::Mutex<()>,
    preparing: Mutex<Option<Arc<tokio::sync::Notify>>>,
    revision: std::sync::atomic::AtomicU64,
}
struct RemoteRuntime {
    server: Arc<RemoteServer>,
    _listeners: Vec<RunningListener>,
    tunnel: Option<public_access::ManagedPublicAccess>,
    certificate_path: Option<PathBuf>,
    warning: Option<String>,
}
impl Drop for RemoteRuntime {
    fn drop(&mut self) {
        self.server.shutdown.cancel();
    }
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RemoteOptions {
    pub lan: bool,
    pub quick_tunnel: bool,
    pub public_url: Option<String>,
    #[serde(default)]
    pub public_provider: tunnel::PublicTunnelProvider,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteStatus {
    enabled: bool,
    preparing: bool,
    connected_device_ids: Vec<String>,
    phone_control_enabled_ids: Vec<String>,
    pairing_device_id: Option<String>,
    manifest: Option<ConnectionManifest>,
    devices: Vec<Device>,
    certificate_path: Option<String>,
    warning: Option<String>,
    tunnel_running: bool,
    public_routes: Vec<public_access::PublicRouteStatus>,
}

impl RemoteState {
    pub fn publish_duplex_preference_changed(&self) {
        if let Ok(server) = self.server() {
            server.publish(None, "live:duplex-preference-changed", json!({}));
        }
    }
    pub fn publish_voice(&self, owner: &str, event: &Value) {
        if let Ok(server) = self.server() {
            server.publish(Some(owner), "voice:event", event.clone());
        }
    }
    pub(crate) fn publish_connections_changed(&self) {
        if let Ok(server) = self.server() {
            server.publish(None, "connections:changed", json!({}));
        }
    }
    pub(crate) fn publish_run_event(
        &self,
        conversation: &str,
        event: &nexa_core::agent_run::AgentRunEvent,
        visible: impl FnOnce() -> bool,
    ) {
        let Some(server) = self
            .runtime
            .lock()
            .ok()
            .and_then(|state| state.as_ref().map(|runtime| runtime.server.clone()))
            .filter(|server| server.has_subscribers())
        else {
            return;
        };
        // Parentage is fixed at conversation creation. The active stream
        // is normally the most recently admitted scope.
        let known = self
            .run_scopes
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .rev()
            .find(|(c, r, _)| c == conversation && r == &event.run_id)
            .map(|(_, _, allowed)| *allowed);
        if known.unwrap_or_else(|| {
            let allowed = visible();
            let mut scopes = self.run_scopes.lock().unwrap_or_else(|e| e.into_inner());
            if scopes.len() >= 128 {
                scopes.pop_front();
            }
            scopes.push_back((conversation.into(), event.run_id.clone(), allowed));
            allowed
        }) {
            let mut envelope = json!({"conversationId": conversation, "runEvent": null});
            envelope["runEvent"] = project_live_run_event(event);
            server.publish(None, "agent://run-event", envelope);
        }
    }
    pub fn publish_live<T: Serialize + ?Sized>(&self, owner: &str, event: &T) {
        if let Some(server) = self
            .runtime
            .lock()
            .ok()
            .and_then(|state| state.as_ref().map(|runtime| runtime.server.clone()))
        {
            if let Ok(value) = serde_json::to_value(event) {
                server.publish(Some(owner), "live:event", value);
            }
        }
    }
    pub fn shutdown(&self) {
        self.revision
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if let Some(cancel) = self
            .preparing
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
        {
            cancel.notify_one();
        }
        if let Ok(mut runtime) = self.runtime.lock() {
            runtime.take();
        }
    }
    pub(crate) fn server(&self) -> Result<Arc<RemoteServer>, String> {
        self.runtime
            .lock()
            .map_err(|_| "Remote state is unavailable")?
            .as_ref()
            .map(|runtime| runtime.server.clone())
            .ok_or("Remote access is not enabled".into())
    }
    fn status(&self) -> RemoteStatus {
        let preparing = self
            .preparing
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_some();
        let state = self.runtime.lock().unwrap_or_else(|e| e.into_inner());
        match state.as_ref() {
            None => RemoteStatus {
                enabled: false,
                preparing,
                connected_device_ids: vec![],
                phone_control_enabled_ids: vec![],
                pairing_device_id: None,
                manifest: None,
                devices: vec![],
                certificate_path: None,
                warning: None,
                tunnel_running: false,
                public_routes: vec![],
            },
            Some(runtime) => RemoteStatus {
                enabled: true,
                preparing,
                connected_device_ids: runtime.server.connected_device_ids(),
                phone_control_enabled_ids: runtime.server.phone_control_enabled_ids(),
                pairing_device_id: runtime.server.pairing_device_id(),
                manifest: Some(runtime.server.manifest()),
                devices: runtime.server.devices(),
                certificate_path: runtime
                    .certificate_path
                    .as_ref()
                    .map(|path| path.to_string_lossy().into_owned()),
                warning: if runtime
                    .tunnel
                    .as_ref()
                    .is_some_and(|tunnel| !tunnel.is_running())
                {
                    Some("remote_public_reconnecting".into())
                } else {
                    runtime.warning.clone()
                },
                tunnel_running: runtime
                    .tunnel
                    .as_ref()
                    .is_some_and(|tunnel| tunnel.is_running()),
                public_routes: runtime
                    .tunnel
                    .as_ref()
                    .map(|access| access.statuses())
                    .unwrap_or_default(),
            },
        }
    }
}
#[tauri::command]
pub fn remote_status_cmd(state: State<'_, RemoteState>) -> RemoteStatus {
    state.status()
}
#[tauri::command]
pub async fn start_remote_cmd(
    app: AppHandle,
    state: State<'_, RemoteState>,
    options: RemoteOptions,
) -> Result<RemoteStatus, String> {
    let revision = state.revision.load(std::sync::atomic::Ordering::SeqCst);
    let _gate = state.lifecycle.lock().await;
    if revision != state.revision.load(std::sync::atomic::Ordering::SeqCst) {
        return Err("Remote setup was cancelled".into());
    }
    if state
        .runtime
        .lock()
        .map_err(|_| "Remote state is unavailable")?
        .is_some()
    {
        return Ok(state.status());
    }
    let cancel = Arc::new(tokio::sync::Notify::new());
    *state.preparing.lock().unwrap_or_else(|e| e.into_inner()) = Some(cancel.clone());
    crate::app_events::emit_main_window_event(&app, "remote:status-changed", &());
    let result = tokio::select! { biased; _ = cancel.notified() => Err("Remote setup was cancelled".to_string()), result = build_remote_runtime(&app, options) => result };
    state
        .preparing
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take();
    let outcome = match result {
        Ok(runtime) => {
            *state.runtime.lock().unwrap_or_else(|e| e.into_inner()) = Some(runtime);
            Ok(state.status())
        }
        Err(error) => Err(error),
    };
    crate::app_events::emit_main_window_event(&app, "remote:status-changed", &());
    outcome
}

async fn build_remote_runtime(
    app: &AppHandle,
    options: RemoteOptions,
) -> Result<RemoteRuntime, String> {
    let directory = app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("remote");
    let auth_path = directory.clone();
    let auth = tokio::task::spawn_blocking(move || AuthStore::open(&auth_path))
        .await
        .map_err(|e| e.to_string())??;
    let server = RemoteServer::new(
        auth,
        Arc::new(DesktopHost {
            app: app.clone(),
            control_links: PairedControlLinks::default(),
        }),
    );
    let loopback = server.listen(([127, 0, 0, 1], 8790).into(), None).await?;
    let loopback_url = format!("http://{}", loopback.address);
    let mut runtime = RemoteRuntime {
        server: server.clone(),
        _listeners: vec![loopback],
        tunnel: None,
        certificate_path: None,
        warning: None,
    };
    if options.lan {
        let addresses = tls::lan_addresses()?;
        if addresses.is_empty() {
            runtime.warning = Some(
                "No LAN interface is available. Public or SSH access can still be used.".into(),
            );
        } else {
            let identity = tls::identity(&directory, &addresses).await?;
            runtime.certificate_path = Some(identity.certificate_path);
            for address in addresses {
                match server
                    .listen((address, 8791).into(), Some(identity.config.clone()))
                    .await
                {
                    Ok(listener) => runtime._listeners.push(listener),
                    Err(error) => runtime.warning = Some(error),
                }
            }
        }
    }
    if let Some(url) = options.public_url.filter(|url| !url.trim().is_empty()) {
        server.add_endpoint(Endpoint {
            url: url.trim().trim_end_matches('/').into(),
            kind: EndpointKind::Tunnel,
        })?;
    }
    if options.quick_tunnel {
        runtime.tunnel = Some(
            public_access::start(
                server.clone(),
                directory.join("helper"),
                loopback_url,
                options.public_provider,
            )
            .await,
        );
    }
    Ok(runtime)
}
#[tauri::command]
pub async fn stop_remote_cmd(app: AppHandle, state: State<'_, RemoteState>) -> Result<(), String> {
    *state
        .credential_offers
        .lock()
        .map_err(|_| "Credential review is unavailable")? = Default::default();
    state
        .downloads
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clear();
    state
        .uploads
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clear();
    app.state::<crate::remote_screen::RemoteScreenState>()
        .stop_all();
    crate::app_events::emit_main_window_event(&app, "remote:screen-changed", &());
    state
        .revision
        .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    if let Some(cancel) = state
        .preparing
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
    {
        cancel.notify_one();
    }
    let _gate = state.lifecycle.lock().await;
    let runtime = state
        .runtime
        .lock()
        .map_err(|_| "Remote state is unavailable")?
        .take();
    if let Some(runtime) = runtime {
        runtime.server.stop().await;
    }
    crate::app_events::emit_main_window_event(&app, "remote:status-changed", &());
    Ok(())
}
#[tauri::command]
pub async fn revoke_remote_device_cmd(
    app: AppHandle,
    state: State<'_, RemoteState>,
    device_id: String,
) -> Result<(), String> {
    state.server()?.revoke(&device_id).await?;
    state
        .credential_offers
        .lock()
        .map_err(|_| "Credential review is unavailable")?
        .forget(&device_id);
    state
        .downloads
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&device_id);
    state
        .uploads
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&device_id);
    app.state::<crate::commands::AppState>()
        .db_executor
        .write(move |db| nexa_core::portable_workspace::forget_device(db, &device_id))
        .await
        .map_err(|e| e.to_string())?;
    crate::app_events::emit_main_window_event(&app, "remote:status-changed", &());
    Ok(())
}
#[tauri::command]
pub async fn remote_service_accounts_cmd(
    app: AppHandle,
    device_id: String,
    action: String,
    ids: Vec<String>,
) -> Result<Value, String> {
    use nexa_core::{error::CoreError, service_credentials as accounts};
    let handle = app.clone();
    let result = app
        .state::<AppState>()
        .db_executor
        .write(move |db| {
            let state = handle.state::<RemoteState>();
            let mut offers = state
                .credential_offers
                .lock()
                .map_err(|_| CoreError::Internal("Credential review is unavailable".into()))?;
            let server = state.server().map_err(CoreError::InvalidInput)?;
            if !server.devices().iter().any(|d| {
                d.id == device_id
                    && d.capabilities
                        .iter()
                        .any(|c| c == MODEL_CONNECTION_SYNC_CAPABILITY)
            }) {
                return Err(CoreError::InvalidInput(
                    "Pair this device with connection sharing enabled".into(),
                ));
            }
            match action.as_str() {
                "list" => {}
                "offer" => offers.offer(
                    &device_id,
                    true,
                    &accounts::selected(&db.load_app_config()?, &ids)?,
                )?,
                "accept" => {
                    db.import_service_accounts(
                        &device_id,
                        &ids,
                        &offers.read(&device_id, false, &ids)?,
                    )?;
                    offers.dismiss(&device_id, &ids)?;
                }
                "dismiss" => offers.dismiss(&device_id, &ids)?,
                _ => {
                    return Err(CoreError::InvalidInput(
                        "Unknown credential review action".into(),
                    ))
                }
            }
            Ok(accounts::Review {
                local: accounts::available(&db.load_app_config()?),
                offers: offers.list(&device_id, false),
            })
        })
        .await
        .map_err(|e| e.to_string())?;
    value(result.value)
}

#[tauri::command]
pub fn remote_pairing_cmd(
    app: AppHandle,
    state: State<'_, RemoteState>,
    endpoint_url: Option<String>,
    share_workspace: Option<bool>,
) -> Result<Value, String> {
    let server = state.server()?;
    let pairing = server.pairing_with_workspace(share_workspace.unwrap_or(false));
    let manifest = server.manifest();
    let preferred = endpoint_url.or_else(|| {
        state.runtime.lock().ok().and_then(|runtime| {
            runtime.as_ref().and_then(|runtime| {
                runtime
                    .tunnel
                    .as_ref()
                    .and_then(|access| access.preferred_url())
            })
        })
    });
    if preferred.as_ref().is_some_and(|url| {
        !manifest
            .endpoints
            .iter()
            .any(|endpoint| &endpoint.url == url)
    }) {
        return Err("The selected remote address is no longer available".into());
    }
    let endpoint = manifest
        .endpoints
        .iter()
        .find(|endpoint| preferred.as_ref() == Some(&endpoint.url))
        .or_else(|| {
            manifest
                .endpoints
                .iter()
                .find(|endpoint| endpoint.kind == EndpointKind::Tunnel)
        })
        .or_else(|| {
            manifest
                .endpoints
                .iter()
                .find(|endpoint| endpoint.kind == EndpointKind::Lan)
        })
        .or_else(|| manifest.endpoints.first())
        .ok_or("No remote address is ready")?;
    let url = format!(
        "{}/#pair={}&server={}&key={}",
        endpoint.url, pairing.code, manifest.server_id, pairing.link_key
    );
    let svg = nexa_remote::pairing_qr(&url)?;
    crate::app_events::emit_main_window_event(&app, "remote:status-changed", &());
    Ok(json!({"pairing":pairing,"url":url,"qrSvg":svg,"endpointKind":endpoint.kind}))
}

struct DesktopHost {
    app: AppHandle,
    control_links: PairedControlLinks,
}

// Each authenticated device has one link for its current connection
// lifetime. Only StartFastTurn can bind an executor. A dropped connection
// never resolves a conversation to its (possibly different) current run.
type TurnToken = nexa_core::agent::CancellationToken;
type ControlLink = Arc<Mutex<Option<Vec<std::sync::Weak<TurnToken>>>>>;

#[derive(Default)]
struct PairedControlLinks(Mutex<std::collections::HashMap<String, ControlLink>>);

impl PairedControlLinks {
    fn connected(&self, owner: &str) {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entry(owner.to_owned())
            .or_insert_with(|| Arc::new(Mutex::new(Some(Vec::new()))));
    }
    fn current(&self, owner: &str) -> Result<ControlLink, String> {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(owner)
            .cloned()
            .ok_or_else(|| {
                "The paired connection changed. Reconnect before starting Nexa Mode.".into()
            })
    }
    fn revoke(&self, owner: &str) {
        let link = self
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(owner);
        if let Some(link) = link {
            let active = link.lock().unwrap_or_else(|e| e.into_inner()).take();
            for token in active.into_iter().flatten().filter_map(|t| t.upgrade()) {
                token.cancel();
            }
        }
    }
}

tokio::task_local! { static PAIRED_CONTROL: ControlLink; }

pub(crate) fn bind_paired_control(cancel: &TurnToken) -> Option<Arc<TurnToken>> {
    PAIRED_CONTROL
        .try_with(|link| {
            let token = Arc::new(cancel.clone());
            let mut active = link.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(active) = active.as_mut() {
                active.retain(|prior| prior.strong_count() > 0);
                active.push(Arc::downgrade(&token));
            } else {
                // Revocation can race the DB launch transaction.
                token.cancel();
            }
            token
        })
        .ok()
}
fn value<T: Serialize>(value: T) -> Result<Value, String> {
    serde_json::to_value(value).map_err(|e| e.to_string())
}
fn project_run_event(mut event: Value) -> Value {
    event["payload"] = paired_run_payload(
        event["kind"].as_str().unwrap_or_default(),
        event["visibility"] == "user",
        &event["payload"],
    );
    event
}

// Never serialize desktop-only artifacts, screenshots, plans or provider
// receipts just to discard them. Replay and live events use one allowlist.
fn project_live_run_event(event: &nexa_core::agent_run::AgentRunEvent) -> Value {
    let mut wire = json!({
        "version": event.version, "runId": event.run_id, "turnId": event.turn_id,
        "eventSeq": event.event_seq, "kind": event.kind, "phase": event.phase,
        "visibility": event.visibility, "persistence": event.persistence,
        "displayKind": event.display_kind, "importance": event.importance, "label": event.label,
        "payload": null,
    });
    if let Some(status) = &event.status {
        wire["status"] = Value::String(status.clone());
    }
    if let Some(timestamp) = &event.created_at {
        wire["createdAt"] = Value::String(timestamp.clone());
    }
    wire["payload"] = paired_run_payload(
        event.kind.as_str(),
        event.visibility.as_str() == "user",
        &event.payload,
    );
    wire
}

fn paired_run_field(value: &Value, limit: usize) -> Value {
    let Some(text) = value.as_str() else {
        return value.clone();
    };
    if text.len() <= limit {
        return Value::String(text.to_owned());
    }
    let end = text
        .char_indices()
        .nth(limit)
        .map_or(text.len(), |(index, _)| index);
    Value::String(text[..end].to_owned())
}

fn paired_run_payload(kind: &str, user_visible: bool, original: &Value) -> Value {
    let fields = match kind {
        "outputDelta" => &["blockId", "channel", "offset", "delta"][..],
        "outputSnapshot" => &["blockId", "channel", "text"][..],
        "streamReset" => &["reason", "discardSample"][..],
        "done" => &["status", "assistantMessageId"][..],
        "error" => &["message", "code"][..],
        _ => &[][..],
    };
    let mut payload = serde_json::Map::new();
    for key in fields {
        if let Some(value) = original.get(key) {
            payload.insert((*key).into(), paired_run_field(value, 128_000));
        }
    }
    if user_visible
        && kind == "status"
        && matches!(
            original["code"].as_str(),
            Some("moa_review_started" | "moa_review_settled" | "moa_review_finished")
        )
    {
        if let Some(review) =
            nexa_core::mixture_of_agents::AdvisorReview::for_display(&original["advisorReview"])
        {
            payload.insert("code".into(), original["code"].clone());
            payload.insert("advisorReview".into(), serde_json::json!(review));
        }
    }
    if user_visible && kind.starts_with("tool") {
        let mut run = serde_json::Map::new();
        for key in [
            "callId",
            "toolName",
            "status",
            "arguments",
            "content",
            "progressNote",
            "durationMs",
            "isError",
        ] {
            if let Some(value) = original["run"].get(key) {
                run.insert(key.into(), paired_run_field(value, 16_000));
            }
        }
        payload.insert("run".into(), Value::Object(run));
    }
    Value::Object(payload)
}
pub(crate) fn desktop_pairing_capabilities() -> Vec<String> {
    vec![
        "socket-ticket-v1".into(),
        MODEL_CONNECTION_SYNC_CAPABILITY.into(),
        "service-credential-offers-v1".into(),
        WORKSPACE_CAPABILITY.into(),
        PHONE_CONTROL_CAPABILITY.into(),
        SCREEN_VIEW_CAPABILITY.into(),
        SCREEN_AVC_CAPABILITY.into(),
        #[cfg(windows)]
        "screen-control-v1".into(),
        "chat-schedules-v1".into(),
        "chat-tasks-v1".into(),
        "chat-fleet-v1".into(),
        "chat-fleet-worktrees-v1".into(),
        "chat-refine-v1".into(),
        "chat-management-v1".into(),
        "chat-search-v1".into(),
        "chat-archive-search-v1".into(),
        "chat-delete-archived-v1".into(),
        "chat-steering-v1".into(),
        "chat-goal-v1".into(),
        "chat-stop-run-v1".into(),
        "interaction-retry-v1".into(),
        "chat-continue-v1".into(),
        "chat-retry-v1".into(),
        "chat-duplex-v1".into(),
        "chat-fast-v1".into(),
        "fast-target-v1".into(),
        "chat-duplex-default-v1".into(),
        "live-record-management-v1".into(),
        "live-meeting-v1".into(),
        "live-meeting-asr-v1".into(),
        "live-text-input-v1".into(),
    ]
}

fn verify_control_target(
    selected: Option<&str>,
    host: &str,
    enabled: bool,
    input: bool,
    read_only: bool,
) -> Result<(), String> {
    if selected.is_some_and(|id| id != host) {
        return Err("The selected computer changed. Reconnect to the original target.".into());
    }
    if !enabled {
        return Err("Enable Nexa Mode on the paired computer first.".into());
    }
    if !read_only && !input {
        return Err("Input disabled on this computer.".into());
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn paired_live_run_events_match_replay_without_desktop_only_data() {
    use nexa_core::agent::StreamBlockChannel;
    use nexa_core::agent_run::{AgentRunEvent, AgentRunEventKind, AgentRunEventVisibility};
    let mut event = AgentRunEvent::output_delta(
        "run",
        Some("turn"),
        3,
        "a",
        StreamBlockChannel::Answer,
        0,
        "🙂",
    );
    event.payload["request"] = json!({"secret":"desktop-only"});
    event.payload["run"] = json!({"callId":"id","toolName":"read_file","status":"running",
        "content":"好".repeat(16_001),"artifacts":{"image":"desktop-only"}});
    for visibility in [
        AgentRunEventVisibility::User,
        AgentRunEventVisibility::Internal,
    ] {
        event.visibility = visibility;
        for kind in AgentRunEventKind::ALL {
            event.kind = kind;
            let paired = project_live_run_event(&event);
            assert_eq!(
                paired,
                project_run_event(serde_json::to_value(&event).unwrap())
            );
            assert!(!paired.to_string().contains("desktop-only"));
            if visibility == AgentRunEventVisibility::User
                && kind == AgentRunEventKind::ToolCompleted
            {
                assert_eq!(
                    paired["payload"]["run"]["content"]
                        .as_str()
                        .unwrap()
                        .chars()
                        .count(),
                    16_000
                );
            }
        }
        event.status = None;
        event.created_at = Some("2026-01-01".into());
    }
}

#[cfg(test)]
#[test]
fn paired_target_never_transfers_an_action_to_a_different_host() {
    assert!(verify_control_target(Some("alpha"), "beta", true, true, false).is_err());
    for selected in [Some("alpha"), None] {
        assert!(verify_control_target(selected, "alpha", false, false, true).is_err());
        assert!(verify_control_target(selected, "alpha", true, false, false).is_err());
        assert!(verify_control_target(selected, "alpha", true, false, true).is_ok());
        assert!(verify_control_target(selected, "alpha", true, true, false).is_ok());
    }
}

#[cfg(test)]
#[tokio::test]
async fn paired_target_disconnect_stops_only_the_bound_run_and_fences_late_launches() {
    let links = PairedControlLinks::default();
    assert!(links.current("a").is_err());
    links.connected("a");
    links.connected("b");
    let first = links.current("a").unwrap();
    let token = TurnToken::new();
    assert!(bind_paired_control(&token).is_none());
    let _live = PAIRED_CONTROL
        .scope(first.clone(), async { bind_paired_control(&token) })
        .await
        .unwrap();
    let peer = TurnToken::new();
    let _peer = PAIRED_CONTROL
        .scope(links.current("b").unwrap(), async {
            bind_paired_control(&peer)
        })
        .await
        .unwrap();
    links.revoke("a");
    assert!(token.is_cancelled() && !peer.is_cancelled());
    assert!(links.current("a").is_err());
    links.connected("a");
    let replacement = TurnToken::new();
    let _new = PAIRED_CONTROL
        .scope(links.current("a").unwrap(), async {
            bind_paired_control(&replacement)
        })
        .await
        .unwrap();
    let late = TurnToken::new();
    PAIRED_CONTROL
        .scope(first, async { bind_paired_control(&late) })
        .await
        .unwrap();
    assert!(late.is_cancelled() && !replacement.is_cancelled());
    links.revoke("b");
    assert!(peer.is_cancelled() && !replacement.is_cancelled());
}

#[async_trait::async_trait]
impl RemoteHost for DesktopHost {
    fn capabilities(&self) -> Vec<String> {
        desktop_pairing_capabilities()
    }
    async fn execute(&self, owner: &str, command: RemoteCommand) -> Result<Value, String> {
        let app = &self.app;
        let state = app.state::<AppState>();
        use RemoteCommand::*;
        let mut control_link = None;
        // This is a capability query over the authenticated pairing. It
        // allocates neither a desktop view nor an input lease.
        if matches!(&command, FastTarget | StartFastTurn { .. }) {
            let server = app.state::<RemoteState>().server()?;
            if !server.devices().iter().any(|d| d.id == owner) {
                return Err("Pairing no longer available.".into());
            }
            let id = server.server_id();
            let enabled = state
                .db
                .load_computer_use_mode()
                .map_err(|e| e.to_string())?
                .is_fast();
            let input = enabled
                && state
                    .db
                    .load_app_config()
                    .map_err(|e| e.to_string())?
                    .tool_approval_mode
                    != nexa_core::approval::ToolApprovalMode::DenyAll;
            if let StartFastTurn {
                target_id,
                read_only,
                ..
            } = &command
            {
                verify_control_target(target_id.as_deref(), &id, enabled, input, *read_only)?;
                control_link = Some(self.control_links.current(owner)?);
            } else {
                self.control_links.current(owner)?;
                return Ok(
                    json!({"kind":"desktop","targetId":id,"enabled":enabled,"view":enabled,
                    "input":input,"live":false, "reason":if !enabled{Some("mode_disabled")}else if !input{Some("input_disabled")}else{None}}),
                );
            }
        }
        if let StartFastTurn {
            conversation_id, ..
        }
        | StartTurn {
            conversation_id, ..
        }
        | Goal {
            conversation_id, ..
        }
        | StopTurn {
            conversation_id, ..
        }
        | CanContinue {
            conversation_id, ..
        }
        | ContinueTurn {
            conversation_id, ..
        }
        | RetryTurn {
            conversation_id, ..
        }
        | SteerTurn {
            conversation_id, ..
        } = &command
        {
            let id = conversation_id.clone();
            state
                .db_executor
                .read(move |db| db.require_remote_conversation(&id))
                .await
                .map_err(|e| e.to_string())?;
        }
        match command {
            FastTarget => Err("No active computer target.".into()),
            Workspace { request } => crate::remote_workspace::execute(app, owner, request).await,
            ScreenStatus => Ok(app.state::<crate::remote_screen::RemoteScreenState>().status(owner)),
            ScreenFrame => crate::remote_screen::frame(app, owner, false, None, None).await,
            ScreenPull { known_frame_id, accept_video } => crate::remote_screen::frame(app, owner, true, known_frame_id.as_deref(), accept_video).await,
            ScreenInput { input, session_id } => crate::remote_screen::input(app, owner, input, session_id.as_deref()).await,
            ScreenStop => Ok(crate::remote_screen::release(app, owner, None)),
            ScreenRelease { session_id } => Ok(crate::remote_screen::release(app, owner, Some(&session_id))),
            PhoneControlResult { .. } => Err("Phone results are owned by the authenticated transport.".into()),
            PreviewHtml { html } => value(app.state::<RemoteState>().server()?.create_html_preview(owner, html)?),
            ReleasePreview { id } => { app.state::<RemoteState>().server()?.release_html_preview(owner, &id); value(()) },
            FilePreview { path, verify_content_hash, start_line, focus_slide, sheet_window } => {
                let db=state.db.clone();let data=app.path().app_data_dir().map_err(|e|e.to_string())?;
                let preview=tokio::task::spawn_blocking(move|| -> Result<_,String>{
                    use std::io::Seek;
                    let (mut original,canonical)=nexa_core::portable_workspace::open_paired_file(&db,&path).map_err(|e|e.to_string())?;
                    let file=original.try_clone().map_err(|e|e.to_string())?;
                    let resolved=commands::ResolvedLocalFile{canonical,source:None};
                    let mut preview=commands::build_resolved_preview(&db,resolved,file,Some(&data),start_line,focus_slide,sheet_window,true)?;
                    if matches!(&preview.structured_preview, Some(nexa_core::preview::StructuredPreview::Document { assets, .. }) if !assets.is_empty()) {
                        // Source sharing may change during parsing. Images and document
                        // text leave the host together, under the current parent grant.
                        nexa_core::portable_workspace::open_paired_file(&db,&preview.path).map_err(|e|e.to_string())?;
                    }
                    if verify_content_hash.unwrap_or(false)&&preview.hash.starts_with("metadata:"){original.rewind().map_err(|e|e.to_string())?;let mut h=blake3::Hasher::new();h.update_reader(original).map_err(|e|e.to_string())?;preview.hash=h.finalize().to_hex().to_string();}
                    preview.editable=false;preview.agent_edit_allowed=false;Ok(preview)
                }).await.map_err(|e|e.to_string())??;
                value(preview)
            }
            FileData { path, expected_hash } => {
                let db=state.db.clone();
                let (file,file_path)=tokio::task::spawn_blocking(move||nexa_core::portable_workspace::open_paired_file(&db,&path)).await.map_err(|e|e.to_string())?.map_err(|e|e.to_string())?;
                let mime_type=nexa_core::parse::detect_mime_type(&file_path);
                let file=tokio::fs::File::from_std(file);
                let mut bytes = Vec::new();
                use tokio::io::AsyncReadExt;
                file.take(8 * 1024 * 1024 + 1).read_to_end(&mut bytes).await.map_err(|e| e.to_string())?;
                if bytes.len() > 8 * 1024 * 1024 { return Err("Remote preview download is limited to 8 MiB".into()); }
                if let Some(expected) = expected_hash {
                    if blake3::hash(&bytes).to_hex().as_str() != expected { return Err("The cited file changed before its data could be displayed.".into()); }
                }
                value(format!("data:{};base64,{}", mime_type, B64.encode(bytes)))
            }
            Evidence { chunk_id, reference } => {
                if let Some(reference) = reference {
                    let reference: nexa_core::evidence::EvidenceRef = serde_json::from_value(reference).map_err(|error| error.to_string())?;
                    if reference.block_id.to_string() != chunk_id { return Err("Evidence block identity mismatch".into()); }
                    value(commands::resolve_evidence_ref(app.state(), reference).await?)
                } else { value(commands::get_evidence_card(app.state(), chunk_id).await?) }
            }
            EvidenceContext { reference } => value(commands::get_evidence_context(app.state(), serde_json::from_value(reference).map_err(|error| error.to_string())?).await?),
            EvidenceOutline { reference, after_index } => value(commands::get_document_outline(app.state(), serde_json::from_value(reference).map_err(|error| error.to_string())?, after_index).await?),
            VoiceStart { request_id } => commands::remote_voice::start(app, owner, request_id).await,
            VoiceAudio { session_id, data } => commands::remote_voice::audio(app, owner, &session_id, data).await,
            VoiceSnapshot { session_id } => commands::remote_voice::snapshot(app, owner, &session_id),
            VoiceFinish { session_id } => commands::remote_voice::finish(app, owner, &session_id).await,
            VoiceCancel { session_id } => commands::remote_voice::cancel(app, owner, &session_id).await,
            Preferences => state.db_executor.write(|db| {
                let locale = db.load_app_config()?.ui_locale;
                let appearance = db.load_appearance_registry()?;
                Ok(json!({"locale":locale,"appearance":appearance}))
            }).await.map(|result| result.value).map_err(|e| e.to_string()),
            ThemeBackground { asset_id } => {
                let asset_app = app.clone();
                let asset = tauri::async_runtime::spawn_blocking(move || {
                    commands::resolve_theme_background_cmd(asset_app, asset_id)
                }).await.map_err(|error| error.to_string())??;
                if asset.bytes > 8 * 1024 * 1024 { return Err("Theme background is too large for remote delivery".into()); }
                let file = tokio::fs::File::open(asset.path).await.map_err(|e| e.to_string())?;
                let mut bytes = Vec::with_capacity(asset.bytes as usize);
                use tokio::io::AsyncReadExt;
                file.take(8 * 1024 * 1024 + 1).read_to_end(&mut bytes).await.map_err(|e| e.to_string())?;
                if bytes.len() > 8 * 1024 * 1024 { return Err("Theme background is too large for remote delivery".into()); }
                value(format!("data:{};base64,{}", asset.media_type, B64.encode(bytes)))
            }
            Connections => state.db_executor.read(|db| {
                Ok(db.list_agent_configs()?.into_iter().map(|config| {
                    json!({"id":config.id,"name":config.name,"provider":config.provider,"model":config.model,"isDefault":config.is_default,
                        "presetId":nexa_core::provider_catalog::display_preset_id(&config.provider, config.base_url.as_deref()),
                        "externalAgent":nexa_core::external_agent::preset(&config.provider).is_some(),
                        "defaultSelection":nexa_core::conversation::TurnModelSelection::from(&config)})
                }).collect::<Vec<_>>())
            }).await.map_err(|e| e.to_string()).and_then(|result| value(result.value)),
            SyncConnections { input } => {
                let request = serde_json::from_value::<nexa_core::connection_sync::ConnectionExchange>(input)
                    .map_err(|_| "Invalid model connection sync request.")?;
                let device_name = app.state::<RemoteState>().server()?.devices().into_iter()
                    .find(|device| device.id == owner).map(|device| device.name)
                    .ok_or("This device is no longer paired.")?;
                let result = state.db_executor.write(move |db| db.exchange_model_connections(&request, &device_name))
                    .await.map_err(|error| error.to_string())?.value;
                if result.created > 0 || result.updated > 0 {
                    crate::app_events::emit_app_event(app,"agent-configs-changed",&json!({}));
                }
                value(result)
            }
            ServiceCredentials { request } => {
                use nexa_core::service_credentials::CredentialRequest;
                let request: CredentialRequest =
                    serde_json::from_value(request).map_err(|_| "Invalid service account request")?;
                let state = app.state::<RemoteState>();
                let mut offers = state
                    .credential_offers
                    .lock()
                    .map_err(|_| "Credential review is unavailable")?;
                let result = match request {
                    CredentialRequest::List => value(offers.list(owner, true)),
                    CredentialRequest::Read { ids } => {
                        value(offers.read(owner, true, &ids).map_err(|e| e.to_string())?)
                    }
                    CredentialRequest::Offer { accounts } => {
                        offers
                            .offer(owner, false, &accounts)
                            .map_err(|e| e.to_string())?;
                        Ok(Value::Null)
                    }
                    CredentialRequest::Dismiss { ids } => {
                        offers.dismiss(owner, &ids).map_err(|e| e.to_string())?;
                        Ok(Value::Null)
                    }
                };
                result
            }
            Models { connection_id, model, .. } => value(commands::model_choices::model_choices(app, connection_id, model).await?),
            ScheduleDecision { conversation_id, run_id, allow } => {
                let id = run_id.clone();
                state.db_executor.read(move |db| {
                    db.require_remote_conversation(&conversation_id)?;
                    let due = db.get_workflow_due_for_run(&id)?;
                    if due.automation.conversation_id.as_deref() != Some(&conversation_id) {
                        return Err(nexa_core::error::CoreError::InvalidInput("Occurrence belongs to another conversation".into()));
                    }
                    if allow {
                        nexa_core::tools::automation_tool::validate_phone_schedule_grants(&due.automation)?;
                        db.validate_workflow_conversation(&due.automation, &conversation_id)?;
                    }
                    Ok(())
                }).await.map_err(|e| e.to_string())?;
                if allow { value(commands::approve_workflow_automation_run_cmd(app.state(), app.state(), app.state(), app.state(), app.clone(), run_id, None).await?) }
                else { value(commands::deny_workflow_automation_run_cmd(app.state(), run_id)?) }
            }
            ConversationSchedules { conversation_id, input } => state.db_executor.write(move |db|
                nexa_core::tools::automation_tool::conversation_schedule_action(db, &conversation_id, input)
            ).await.map(|result| result.value).map_err(|e| e.to_string()),
            RefineDraft { connection_id, model_selection, draft } => {
                let selection = model_selection.map(serde_json::from_value).transpose().map_err(|error| error.to_string())?;
                value(commands::refine_chat_draft_cmd(app.state(), connection_id, selection, draft).await?)
            }
            Fleet { conversation_id } => state.db_executor.read(move |db| db.remote_fleet(&conversation_id, false))
                .await.map(|r| r.value).map_err(|e| e.to_string()),
            Tasks { before } => state.db_executor.read(move |db| db.remote_tasks(before))
                .await.map(|result| result.value).map_err(|e| e.to_string()),
            Conversations { before } => state.db_executor
                .read(move |db| db.remote_conversations(before.as_deref()))
                .await.map(|result| result.value).map_err(|e| e.to_string()),
            SearchChats { query, before, archived } => state.db_executor
                .read(move |db| db.search_chat_history(&query, archived, before.as_ref()))
                .await.map_err(|e| e.to_string()).and_then(|result| value(result.value)),
            Conversation { conversation_id, before_order } => state.db_executor
                .read(move |db| db.remote_messages(&conversation_id, before_order))
                .await.map(|result| result.value).map_err(|e| e.to_string()),
            Message { conversation_id, message_id, offset, channel } => state.db_executor
                .read(move |db| if channel.as_deref() == Some("thinking") { db.remote_message_thinking(&conversation_id, &message_id, offset) } else { db.remote_message_text(&conversation_id, &message_id, offset) })
                .await.map(|result| result.value).map_err(|e| e.to_string()),
            MessageAttachment { conversation_id, message_id, index } => state.db_executor
                .read(move |db| db.remote_message_attachment(&conversation_id, &message_id, index))
                .await.map(|result| result.value).map_err(|e| e.to_string()),
            ArchivedConversations { before } => state.db_executor.read(move |db| db.remote_archived_conversations(before.as_deref())).await.map(|r| r.value).map_err(|e| e.to_string()),
            RestoreConversation { conversation_id } => state.db_executor.write(move |db| { db.require_remote_conversation(&conversation_id)?; db.unarchive_conversation(&conversation_id).map(|_| Value::Null) }).await.map(|r| r.value).map_err(|e| e.to_string()),
            ArchiveConversation { conversation_id } => state.db_executor.write(move |db| { db.require_remote_conversation(&conversation_id)?; db.archive_conversations_batch(&[conversation_id]).map(|count| json!(count)) }).await.map(|r| r.value).map_err(|e| e.to_string()),
            // The guarded delete verifies root ownership and archive state
            // atomically. A retry after a lost success reply returns zero.
            DeleteArchivedConversation { conversation_id } => state.db_executor.write(move |db| db.delete_archived_conversations_batch(&[conversation_id]).map(|count| json!(count))).await.map(|r| r.value).map_err(|e| e.to_string()),
            DeleteConversation { conversation_id } => state.db_executor.write(move |db| { db.require_remote_conversation(&conversation_id)?; db.delete_conversations_batch(&[conversation_id]).map(|count| json!(count)) }).await.map(|r| r.value).map_err(|e| e.to_string()),
            DiscardEmptyConversation { conversation_id } => {
                let owner = owner.to_owned();
                state.db_executor.write(move |db| db.discard_empty_duplex_conversation(&owner, &conversation_id))
                    .await.map(|r| json!(r.value)).map_err(|e| e.to_string())
            }
            CreateConversation { connection_id, model_selection, for_duplex } => {
                let owner = owner.to_owned();
                state.db_executor.write(move |db| {
                    let saved = db.get_agent_config(&connection_id)?;
                    let config = match model_selection {
                        Some(input) => serde_json::from_value::<nexa_core::conversation::TurnModelSelection>(input)?.apply(&saved)?,
                        None => saved,
                    };
                    let conversation = db.create_remote_routed_conversation(&config.provider, &config.id, &(&config).into(), for_duplex.then_some(owner.as_str()))?;
                    Ok(json!({"id":conversation.id,"title":conversation.title,"model":conversation.model,"provider":conversation.provider,"agentConfigId":conversation.agent_config_id,"modelSelection":conversation.model_selection}))
                }).await.map(|result| result.value).map_err(|e| e.to_string())
            }
            Goal { conversation_id, action, goal_id } => {
                commands::conversation_goal_cmd(app.state(), conversation_id, action, goal_id).await
            }
            StartFastTurn {conversation_id, connection_id, message, idempotency_key, model_selection, read_only, spoken, reasoning, adaptive, target_id} => {
                if spoken {
                    nexa_core::live_analysis::voice_input::route_final(&message,state.db.recent_fast_selection(&conversation_id).unwrap_or(false))
                        .ok_or("No actionable voice instruction.")?;
                }
                if !state.db.load_computer_use_mode().map_err(|e| e.to_string())?.is_fast() {
                    return Err("Enable Nexa Mode on the paired computer first.".into());
                }
                let request=serde_json::from_value(json!({
                    "conversationId":conversation_id,"agentConfigId":connection_id,"message":message,
                    "idempotencyKey":idempotency_key,"modelSelection":model_selection,
                    "executionMode":"normal","powerMode":"standard","collaborationMode":"direct",
                    "attachments":[], "userArtifacts":{"kind":"fastComputerUse","computerUseFast":true,
                        "skipPersonalMemory":true,"computerUseModelReasoning":reasoning,"computerUseAdaptive":adaptive,"controlSurface":"paired","pairedTargetId":target_id,"pairedObservationOnly":read_only}
                })).map_err(|e|e.to_string())?;
                let link = control_link.ok_or("No active paired control session.")?;
                value(PAIRED_CONTROL.scope(link, commands::agent_chat_cmd(app.state(),app.state(),app.state(),app.state(),app.state(),app.state(),app.clone(),request)).await?)
            }
            StartTurn { conversation_id, connection_id, message, idempotency_key, model_selection, attachments, execution_mode, power_mode, collaboration_mode, vision_turn_override, goal } => {
                let artifacts = goal.map(|value| serde_json::from_value::<nexa_core::conversation::goal::GoalStart>(*value))
                    .transpose().map_err(|error| error.to_string())?
                    .map(|intent| intent.artifact(&message));
                let request = serde_json::from_value(json!({
                    "conversationId":conversation_id,"agentConfigId":connection_id,
                    "userArtifacts":artifacts,
                    "message":message,"idempotencyKey":idempotency_key,"modelSelection":model_selection,
                    "attachments":attachments,"executionMode":execution_mode.unwrap_or_else(|| "normal".into()),
                    "powerMode":power_mode.unwrap_or_else(|| "standard".into()),
                    "collaborationMode":collaboration_mode.unwrap_or_else(|| "direct".into()),
                    "visionTurnOverride":vision_turn_override
                })).map_err(|e| e.to_string())?;
                value(commands::agent_chat_cmd(
                    app.state(), app.state(), app.state(), app.state(), app.state(), app.state(),
                    app.clone(), request,
                ).await?)
            }
            CanContinue { conversation_id, run_id } => state.db_executor.read(move |db| {
                Ok(db.paired_task_continuation(&conversation_id, &run_id, false)?.is_some())
            }).await.map(|r| json!(r.value)).map_err(|e| e.to_string()),
            ContinueTurn { conversation_id, run_id } => {
                let request = state.db_executor.read(move |db| db.paired_task_continuation(&conversation_id, &run_id, true))
                    .await.map_err(|e| e.to_string())?.value.ok_or("This task no longer has a resumable checkpoint.")?;
                value(commands::agent_chat_cmd(
                    app.state(), app.state(), app.state(), app.state(), app.state(), app.state(),
                    app.clone(), request,
                ).await?)
            }
            RetryTurn { conversation_id, run_id, retry_revision, plan_only } => {
                let (chat, source) = (conversation_id.clone(), run_id.clone());
                if let Some(accepted) = state.db_executor.read(move |db| db.phone_retry_receipt(&chat, &source))
                    .await.map_err(|e| e.to_string())?.value {
                    return Ok(json!({"runId":accepted.run_id, "turnId":accepted.turn_id}));
                }
                let request = state.db_executor.read(move |db| db.paired_reply_retry(&conversation_id, &run_id, &retry_revision, plan_only))
                    .await.map_err(|e| e.to_string())?.value;
                let launch = commands::agent_chat_cmd(
                    app.state(), app.state(), app.state(), app.state(), app.state(), app.state(),
                    app.clone(), request,
                ).await?;
                Ok(json!({"runId":launch.run_id, "turnId":launch.turn_id}))
            }
            StopTurn { conversation_id, run_id } => {
                commands::agent_stop_cmd(app.state(), app.state(), app.state(), app.clone(), conversation_id,
                    run_id.map(commands::AgentStopTarget::RunId)).await?;
                Ok(Value::Null)
            }
            SteerTurn { conversation_id, run_id, message } => {
                app.state::<commands::AgentState>().sessions.steer_active_run(&conversation_id, Some(&run_id), message.trim()).await.map_err(|error| error.to_string())?;
                Ok(Value::Null)
            }
            Resume { conversation_id, run_id, after_sequence, durable_high_water } => state.db_executor.read(move |db| {
                let mut page = db.remote_run_page(&conversation_id, run_id.as_deref(), after_sequence.unwrap_or(0), durable_high_water)?;
                if let Some(events) = page["events"].as_array_mut() {
                    for event in events { *event = project_run_event(event.take()); }
                }
                Ok(page)
            }).await.map(|result| result.value).map_err(|e| e.to_string()),
            Interactions { conversation_id } => state.db_executor
                .remote_pending_interactions(conversation_id)
                .await.map_err(|e| e.to_string()).and_then(value),
            RespondInteraction { input } => {
                let input = state.db.resolve_phone_answer(input).map_err(|e| e.to_string())?;
                if let Some(receipt) = state.db.phone_answer_receipt(&input).map_err(|e|e.to_string())? {
                    return value(receipt);
                }
                let request = state.db_executor.write(move |db| db.paired_question_continuation(&input))
                    .await.map_err(|e| e.to_string())?.value;
                value(commands::agent_chat_cmd(
                    app.state(), app.state(), app.state(), app.state(), app.state(), app.state(),
                    app.clone(), request,
                ).await?)
            }
            Approvals => {
                let approvals = app.state::<ApprovalState>();
                let pending = approvals.pending.lock().await;
                value(pending.values().map(|entry| {
                    json!({"runId":entry.task_run_id,"request":entry.request})
                }).collect::<Vec<_>>())
            }
            RespondApproval { request_id, decision } => {
                commands::approve_tool_call_cmd(app.state(), request_id, decision).await?;
                Ok(Value::Null)
            }
            LiveConnections => value(live::connections(app).await?),
            LiveMeetingAsr => value(live::meeting_asr_choices_cmd(app.clone()).await?),
            LiveDuplexPreference => value(live::duplex_preference(app).await?),
            LiveStart { request } => {
                let request = serde_json::from_value(request).map_err(|e| e.to_string())?;
                value(live::start(app, owner, request).await?)
            }
            LiveSnapshot { session_id } => value(app.state::<LiveState>().manager.snapshot(owner, &session_id)?),
            LiveText { session_id, text } => value(app.state::<LiveState>().manager.text(owner, &session_id, text).await?),
            LiveFrame { session_id, mime_type, data } => {
                app.state::<LiveState>().manager.frame(owner, &session_id, &mime_type, &data)?;
                Ok(Value::Null)
            }
            LiveAudio { session_id, data } => {
                let audio = B64.decode(data).map_err(|_| "Invalid audio encoding")?;
                live::audio(app, owner, &session_id, audio).await?;
                Ok(Value::Null)
            }
            LiveEditMeeting { session_id, meeting } => {
                let meeting = serde_json::from_value(meeting).map_err(|e| e.to_string())?;
                value(live::edit_meeting(app, owner.to_owned(), session_id, meeting).await?)
            }
            LiveStop { session_id } => value(live::stop(app, owner, &session_id).await?),
            LiveResolveDelegation { session_id, id, result } => value(app.state::<LiveState>().manager.resolve_delegation(owner, &session_id, id, result)?),
            LiveTruncatePlayback { session_id, item_id, content_index, audio_end_ms, playback_overrun } => {
                app.state::<LiveState>().manager.playback_cutoff(owner, &session_id, item_id, content_index, audio_end_ms, playback_overrun)?;
                Ok(Value::Null)
            }
            LiveSummarize { session_id, connection_id, model_selection } => {
                let selection = model_selection.map(serde_json::from_value).transpose().map_err(|e| e.to_string())?;
                value(live::summarize(app, owner, &session_id, &connection_id, selection).await?)
            }
            LiveRecords | OlderLiveRecords { .. } => {
                let before = match command {
                    OlderLiveRecords { before } => Some(before),
                    _ => None,
                };
                let owner = owner.to_owned();
                state.db_executor.read(move |db| db.list_live_records(&owner, before))
                    .await.map_err(|e| e.to_string()).and_then(|result| value(result.value))
            }
            LiveRecord { session_id } => {
                let owner = owner.to_owned();
                state.db_executor.read(move |db| db.load_live_record(&owner, &session_id))
                    .await.map_err(|e| e.to_string()).and_then(|result| value(result.value))
            }
            DeleteLiveRecord { session_id } => {
                let owner = owner.to_owned();
                state.db_executor.write(move |db| db.delete_live_record(&owner, &session_id))
                    .await.map_err(|e| e.to_string())?;
                Ok(Value::Null)
            }
            Certificate => {
                let path = app.state::<RemoteState>().runtime.lock()
                    .map_err(|_| "Remote state is unavailable")?.as_ref()
                    .and_then(|runtime| runtime.certificate_path.clone())
                    .ok_or("LAN TLS is not enabled")?;
                value(tokio::fs::read_to_string(path).await.map_err(|e| e.to_string())?)
            }
        }
    }
    async fn disconnected(&self, owner: &str) {
        self.control_links.revoke(owner);
        self.app
            .state::<crate::remote_screen::RemoteScreenState>()
            .stop(owner);
        crate::app_events::emit_main_window_event(&self.app, "remote:screen-changed", &());
        self.app.state::<LiveState>().manager.stop_owner(owner);
        commands::remote_voice::stop_owner(&self.app, owner).await;
    }
    fn phone_control_changed(&self, owner: &str, enabled: bool) {
        if !enabled {
            self.app
                .state::<crate::remote_screen::RemoteScreenState>()
                .stop_phone_views(owner);
        }
        crate::app_events::emit_main_window_event(&self.app, "remote:status-changed", &());
    }
    async fn connection_changed(&self, owner: &str, connected: bool) {
        if connected {
            self.control_links.connected(owner);
        } else {
            self.control_links.revoke(owner);
            self.app
                .state::<crate::remote_screen::RemoteScreenState>()
                .stop(owner);
            crate::app_events::emit_main_window_event(&self.app, "remote:screen-changed", &());
        }
        self.app
            .state::<LiveState>()
            .manager
            .connection_notice(owner, connected);
        crate::app_events::emit_main_window_event(&self.app, "remote:status-changed", &());
    }
    fn asset(&self, path: &str) -> Option<WebAsset> {
        self.app
            .asset_resolver()
            .get(path.to_string())
            .map(|asset| WebAsset {
                bytes: asset.bytes,
                mime_type: asset.mime_type,
            })
    }
}
