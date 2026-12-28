//! Native transport for the existing desktop protocol. Tokens never cross IPC.
use crate::platform;
use futures::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::{collections::HashMap, future::Future, sync::Arc, time::Duration};
use tauri::{AppHandle, Emitter, Manager};
use tokio::sync::Mutex;
use tokio_tungstenite::{
    connect_async,
    tungstenite::{client::IntoClientRequest, http::HeaderValue, Message},
};
use tokio_util::sync::CancellationToken;

// Serialize read-modify-write updates to the encrypted host collection.
static HOST_STORE: Mutex<()> = Mutex::const_new(());

// The base capability remains phone-control-v1. Negotiate gestures from
// this socket's authenticated ready event, never a cached pairing record.
pub(crate) const PHONE_CONTROL_VERSION: u64 = 2;

fn control_version(payload: &Value) -> u64 {
    payload["phoneControlVersion"]
        .as_u64()
        .unwrap_or(1)
        .clamp(1, PHONE_CONTROL_VERSION)
}

pub(crate) fn gesture_rejection(args: &Value, version: u64) -> Option<Value> {
    let action = args["action"].as_str().unwrap_or_default();
    let extended = action == "recents"
        || args["tapCount"] == 2
        || (matches!(action, "scroll_forward" | "scroll_backward")
            && (args.get("x").is_some() || args.get("y").is_some()));
    let code = if extended && version < 2 {
        "phone_gesture_unsupported"
    } else if action == "open_app" && args["nexaFastFeedback"] == true
        || nexa_core::tools::phone_control_tool::validate_phone_gesture(args).is_err()
    {
        "invalid_phone_gesture"
    } else {
        return None;
    };
    Some(
        json!({"code":code, "actionAccepted":false, "actionPerformed":false,
        "retryable":false, "message":"The requested gesture is unavailable. No phone input was sent."}),
    )
}

type AudioReply = tokio::sync::oneshot::Sender<Result<(), String>>;
struct AudioFrame {
    session: String,
    data: String,
    reply: AudioReply,
}
struct EventConnection {
    owner: String,
    device: String,
    cancel: CancellationToken,
    audio: Arc<Mutex<Option<tokio::sync::mpsc::Sender<AudioFrame>>>>,
    reconnect: Arc<tokio::sync::Notify>,
    route_changes: tokio::sync::watch::Sender<bool>,
    voice: tokio::sync::watch::Sender<bool>,
}

/// Keeps only the selected host's existing event subscription alive. It
/// never changes the separate permission to control this Android device.
pub(crate) struct VoiceLease {
    active: tokio::sync::watch::Sender<bool>,
    closed: CancellationToken,
}

impl VoiceLease {
    pub(crate) async fn cancelled(&self) {
        self.closed.cancelled().await;
    }
}

impl Drop for VoiceLease {
    fn drop(&mut self) {
        self.active.send_replace(false);
    }
}

#[derive(Default)]
pub struct RemoteHosts {
    pub background: tokio::sync::watch::Sender<bool>,
    connections: Mutex<HashMap<String, EventConnection>>,
}

pub fn origin(input: &str) -> Result<String, String> {
    let url = reqwest::Url::parse(input)
        .map_err(|_| "Enter the HTTPS pairing URL from your computer.")?;
    if url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.host_str().is_none()
    {
        return Err("Use an HTTPS endpoint with a trusted certificate.".into());
    }
    Ok(url.origin().ascii_serialization())
}

async fn client() -> Result<reqwest::Client, String> {
    static HTTP: tokio::sync::OnceCell<reqwest::Client> = tokio::sync::OnceCell::const_new();
    HTTP.get_or_try_init(|| async {
        reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(10))
            .build()
            .map_err(|e| e.to_string())
    })
    .await
    .cloned()
}
fn request(
    client: &reqwest::Client,
    method: reqwest::Method,
    endpoint: &str,
    path: &str,
) -> reqwest::RequestBuilder {
    client
        .request(method, format!("{endpoint}{path}"))
        .header("Origin", endpoint)
        .header("X-Pinggy-No-Screen", "1")
}

async fn response(response: reqwest::Response) -> Result<Value, String> {
    let status = response.status();
    if response
        .content_length()
        .is_some_and(|size| size > 32 * 1024 * 1024)
    {
        return Err("The response is too large to display on this phone.".into());
    }
    let mut bytes = Vec::new();
    let mut body = response.bytes_stream();
    while let Some(chunk) = body.next().await {
        let chunk = chunk.map_err(|_| "The connection was interrupted.")?;
        if bytes.len() + chunk.len() > 32 * 1024 * 1024 {
            return Err("The response is too large to display on this phone.".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    let value: Value = serde_json::from_slice(&bytes)
        .map_err(|_| format!("The endpoint did not return Nexa data ({status})."))?;
    if !status.is_success() {
        return Err(value["error"]
            .as_str()
            .unwrap_or("The computer rejected this request.")
            .into());
    }
    Ok(value)
}

fn public_host(saved: &Value) -> Value {
    json!({"id":saved["manifest"]["serverId"],"token":"","device":saved["device"],"manifest":saved["manifest"],"endpoint":saved["endpoint"]})
}

pub async fn configure_phone_control(
    app: &AppHandle,
    id: &str,
    enabled: bool,
) -> Result<(), String> {
    let saved = host(app, id).await?;
    if enabled
        && !saved["manifest"]["capabilities"]
            .as_array()
            .is_some_and(|items| items.iter().any(|item| item == "phone-control-v1"))
    {
        return Err("Update the paired computer to a version supporting phone control.".into());
    }
    platform::call(
        app,
        "remoteControl",
        json!({"action":if enabled {"enable"} else {"disable"},"hostId":id}),
    )
    .await?;
    Ok(())
}

async fn phone_control_enabled(app: &AppHandle, id: &str) -> bool {
    tokio::time::timeout(
        Duration::from_secs(2),
        platform::call(app, "remoteControl", json!({"action":"status","hostId":id})),
    )
    .await
    .ok()
    .and_then(Result::ok)
    .is_some_and(|value| value["enabled"] == true)
}

struct PhoneRequestGuard {
    app: AppHandle,
    host: String,
    id: String,
    active: bool,
}
impl Drop for PhoneRequestGuard {
    fn drop(&mut self) {
        if !self.active {
            return;
        }
        let app = self.app.clone();
        let host = self.host.clone();
        let id = self.id.clone();
        tauri::async_runtime::spawn(async move {
            let _ = platform::call(
                &app,
                "remoteControl",
                json!({"action":"cancel","hostId":host,"requestId":id}),
            )
            .await;
        });
    }
}

pub async fn hosts(app: &AppHandle) -> Result<Vec<Value>, String> {
    let saved = platform::read_secret(app, "remote-hosts")
        .await?
        .unwrap_or(json!([]));
    Ok(saved
        .as_array()
        .ok_or("Invalid saved host list.")?
        .iter()
        .map(public_host)
        .collect())
}

async fn host(app: &AppHandle, id: &str) -> Result<Value, String> {
    let saved = platform::read_secret(app, "remote-hosts")
        .await?
        .unwrap_or(json!([]));
    saved
        .as_array()
        .and_then(|list| list.iter().find(|host| host["manifest"]["serverId"] == id))
        .cloned()
        .ok_or("Pair this computer first.".into())
}

pub(crate) async fn supports_model_sync(app: &AppHandle, id: &str) -> Result<bool, String> {
    let saved = host(app, id).await?;
    Ok([
        &saved["manifest"]["capabilities"],
        &saved["device"]["capabilities"],
    ]
    .iter()
    .all(|capabilities| {
        capabilities
            .as_array()
            .is_some_and(|items| items.iter().any(|item| item == "model-connection-sync-v1"))
    }))
}

pub(crate) async fn paired_guard(
    app: &AppHandle,
    id: &str,
) -> Result<tokio::sync::MutexGuard<'static, ()>, String> {
    let guard = HOST_STORE.lock().await;
    host(app, id).await?;
    Ok(guard)
}

pub async fn pair(
    app: &AppHandle,
    pairing_url: String,
    name: String,
    client_nonce: String,
    share_workspace: bool,
) -> Result<Value, String> {
    uuid::Uuid::parse_str(&client_nonce).map_err(|_| "A stable pairing request ID is required.")?;
    let url = reqwest::Url::parse(&pairing_url).map_err(|_| "Invalid pairing URL.")?;
    let fields: HashMap<_, _> = reqwest::Url::parse(&format!(
        "https://pair.invalid/?{}",
        url.fragment().unwrap_or("")
    ))
    .map_err(|_| "Invalid pairing link.")?
    .query_pairs()
    .into_owned()
    .collect();
    let code = fields
        .get("pair")
        .ok_or("Paste the complete pairing link, including its pairing code.")?;
    let expected = fields
        .get("server")
        .ok_or("The pairing link needs its computer identity.")?;
    let endpoint = origin(&pairing_url)?;
    let http = client().await?;
    let health = response(
        request(&http, reqwest::Method::GET, &endpoint, "/api/health")
            .timeout(Duration::from_secs(15))
            .send()
            .await
            .map_err(|_| "The computer is unreachable or its certificate is not trusted.")?,
    )
    .await?;
    if health["version"] != 1 || health["serverId"].as_str() != Some(expected) {
        return Err("This pairing link points to a different or incompatible computer.".into());
    }
    let mut request_body = json!({"code":code,"name":name,"clientNonce":client_nonce});
    if let Some(key) = fields.get("key") {
        request_body["linkKey"] = json!(key);
    }
    // Older hosts reject unknown fields, and existing pairings retain their original grants.
    if health["capabilities"]
        .as_array()
        .is_some_and(|items| items.iter().any(|item| item == "model-connection-sync-v1"))
    {
        request_body["capabilities"] = json!(["model-connection-sync-v1"]);
    }
    if share_workspace
        && health["capabilities"]
            .as_array()
            .is_some_and(|items| items.iter().any(|item| item == "portable-workspace-v1"))
    {
        let mut grants = request_body["capabilities"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        grants.push(json!("portable-workspace-v1"));
        request_body["capabilities"] = json!(grants);
    }
    let mut paired = response(
        request(&http, reqwest::Method::POST, &endpoint, "/api/pair")
            .json(&request_body)
            .timeout(Duration::from_secs(20))
            .send()
            .await
            .map_err(|_| "Pairing was interrupted. Retry the same link.")?,
    )
    .await?;
    if paired["manifest"]["serverId"].as_str() != Some(expected)
        || paired["token"].as_str().is_none()
    {
        return Err("The computer identity changed during pairing.".into());
    }
    paired["endpoint"] = json!(endpoint);
    let _guard = HOST_STORE.lock().await;
    let mut saved = platform::read_secret(app, "remote-hosts")
        .await?
        .unwrap_or(json!([]));
    let list = saved.as_array_mut().ok_or("Invalid saved host list.")?;
    list.retain(|item| item["manifest"]["serverId"].as_str() != Some(expected));
    list.push(paired.clone());
    platform::save_secret(app, "remote-hosts", Some(&saved)).await?;
    drop(_guard);
    // An old webview may still have a command waiting for negotiation.
    // Retire that channel even if the new pairing uses the same server ID.
    let hosts = app.state::<Arc<RemoteHosts>>();
    let old = hosts
        .connections
        .lock()
        .await
        .get(expected)
        .filter(|entry| paired["device"]["id"] != entry.device)
        .map(|entry| entry.owner.clone());
    if let Some(owner) = old {
        hosts.close(expected, Some(&owner)).await;
    }
    Ok(public_host(&paired))
}

pub async fn forget(app: &AppHandle, id: &str) -> Result<(), String> {
    let _ = platform::call(
        app,
        "remoteControl",
        json!({"action":"disable","hostId":id}),
    )
    .await;
    let _guard = HOST_STORE.lock().await;
    let mut saved = platform::read_secret(app, "remote-hosts")
        .await?
        .unwrap_or(json!([]));
    saved
        .as_array_mut()
        .ok_or("Invalid saved host list.")?
        .retain(|item| item["manifest"]["serverId"] != id);
    platform::save_secret(app, "remote-hosts", Some(&saved)).await
}

fn apply_manifest(saved: &mut Value, manifest: &Value) -> Result<bool, String> {
    if manifest["serverId"] != saved["manifest"]["serverId"] {
        return Err("The computer identity changed.".into());
    }
    let routes = manifest["endpoints"]
        .as_array()
        .ok_or("Invalid computer routes.")?;
    let endpoints: Vec<Value> = routes
        .iter()
        .filter(|route| route["url"].as_str().is_some_and(|url| origin(url).is_ok()))
        .cloned()
        .collect();
    let current_retained = endpoints
        .iter()
        .any(|route| route["url"] == saved["endpoint"]);
    saved["manifest"] = manifest.clone();
    saved["manifest"]["endpoints"] = json!(endpoints);
    if !current_retained {
        saved["endpoint"] = endpoints
            .first()
            .map(|route| route["url"].clone())
            .unwrap_or(Value::Null);
    }
    Ok(!current_retained)
}

async fn update_manifest(
    app: &AppHandle,
    id: &str,
    device: &str,
    manifest: &Value,
) -> Result<(), String> {
    let _guard = HOST_STORE.lock().await;
    let mut saved = platform::read_secret(app, "remote-hosts")
        .await?
        .unwrap_or(json!([]));
    let item = saved
        .as_array_mut()
        .and_then(|list| {
            list.iter_mut()
                .find(|item| item["manifest"]["serverId"] == id)
        })
        .ok_or("This computer is no longer paired.")?;
    if item["device"]["id"] != device {
        return Err("The paired device changed.".into());
    }
    apply_manifest(item, manifest)?;
    platform::save_secret(app, "remote-hosts", Some(&saved)).await
}

fn endpoint_kind<'a>(manifest: &'a Value, endpoint: &str) -> &'a str {
    manifest["endpoints"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|route| {
            route["url"]
                .as_str()
                .and_then(|url| origin(url).ok())
                .as_deref()
                == Some(endpoint)
        })
        .and_then(|route| route["kind"].as_str())
        .unwrap_or("tunnel")
}

async fn choose_reachable(
    probes: impl Iterator<Item = impl Future<Output = Option<String>>>,
) -> Option<String> {
    // A healthy saved route gets a head start. A stalled route only holds up
    // anonymous health probes; the selected route receives the operation once.
    let mut probes = probes;
    let mut first = futures::stream::FuturesUnordered::new();
    first.push(probes.next()?);
    if let Ok(Some(Some(endpoint))) =
        tokio::time::timeout(Duration::from_millis(250), first.next()).await
    {
        return Some(endpoint);
    }
    let remaining = futures::stream::iter(probes).buffer_unordered(3);
    let mut candidates = futures::stream::select(first, remaining);
    while let Some(result) = candidates.next().await {
        if result.is_some() {
            return result;
        }
    }
    None
}

async fn reachable(http: &reqwest::Client, saved: &Value) -> Result<String, String> {
    let manifest = &saved["manifest"];
    let server_id = manifest["serverId"]
        .as_str()
        .ok_or("The paired computer identity is missing.")?;
    let routes = manifest["endpoints"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|route| route["url"].as_str());
    let mut seen = std::collections::HashSet::new();
    let endpoints: Vec<_> = saved["endpoint"]
        .as_str()
        .into_iter()
        .chain(routes)
        .filter_map(|url| origin(url).ok())
        .filter(|url| seen.insert(url.clone()))
        .collect();
    let probes = endpoints.into_iter().map(|endpoint| async move {
        let reply = request(http, reqwest::Method::GET, &endpoint, "/api/health")
            .timeout(Duration::from_secs(5))
            .send()
            .await
            .ok()?;
        let health = response(reply).await.ok()?;
        (health["version"] == 1 && health["serverId"].as_str() == Some(server_id))
            .then_some(endpoint)
    });
    choose_reachable(probes).await.ok_or_else(|| {
        "The paired computer is unreachable. Check its remote access and network connection.".into()
    })
}

pub fn route_scoped_request(method: &str, params: Option<&Value>) -> bool {
    matches!(method, "live.summarize" | "live.stop")
        || (method == "models.list" && params.is_some_and(|p| p["externalAgent"] == true))
}

pub async fn rpc(
    app: &AppHandle,
    id: &str,
    method: String,
    params: Option<Value>,
) -> Result<Value, String> {
    if matches!(method.as_str(), "chat.fastStart" | "chat.fastTarget") {
        return Err("A live paired control connection is required.".into());
    }
    rpc_bound(app, id, method, params, None).await
}

async fn rpc_bound(
    app: &AppHandle,
    id: &str,
    method: String,
    params: Option<Value>,
    device: Option<&str>,
) -> Result<Value, String> {
    // The server retains its typed command allowlist; this bridge has no desktop
    // IPC dispatch and sends only to a freshly identity-checked paired host.
    // A delayed 401 belongs to this connection, never a replacement call.
    let connection = app
        .state::<Arc<RemoteHosts>>()
        .connections
        .lock()
        .await
        .get(id)
        .map(|entry| (entry.cancel.clone(), entry.owner.clone()));
    let saved = host(app, id).await?;
    if device.is_some_and(|expected| saved["device"]["id"] != expected) {
        return Err("The paired device changed. Reconnect before continuing.".into());
    }
    let http = client().await?;
    let endpoint = reachable(&http, &saved).await?;
    let route_scoped = route_scoped_request(&method, params.as_ref());
    let outgoing = request(&http, reqwest::Method::POST, &endpoint, "/api/rpc")
        .bearer_auth(
            saved["token"]
                .as_str()
                .ok_or("Pairing token unavailable.")?,
        )
        .json(&json!({"method":method,"params":params}));
    let outgoing = if route_scoped {
        // Route changes cancel the request. The host bounds each meeting
        // report batch or ACP handshake separately, not the combined run.
        outgoing
    } else {
        outgoing.timeout(Duration::from_secs(match method.as_str() {
            "device.control.result" => 15,
            "sync.connections" => 30,
            _ => 145,
        }))
    };
    let reply = outgoing.send()
        .await
        .map_err(|_| if method == "screen.input" {
            "Screen input delivery is uncertain. Inspect the screen after reconnecting before acting again."
        } else { "The connection changed. Retry to recover the task." })?;
    if reply.status() == reqwest::StatusCode::UNAUTHORIZED
        && connection
            .as_ref()
            .is_none_or(|(token, _)| !token.is_cancelled())
    {
        if let Some((cancel, _)) = &connection {
            cancel.cancel();
        }
        emit_revoked(
            app,
            id,
            connection.as_ref().map(|(_, owner)| owner.as_str()),
        );
    }
    if method == "sync.serviceCredentials"
        && reply.status() == reqwest::StatusCode::UNPROCESSABLE_ENTITY
    {
        return Err("Update both devices to use model connection sync.".into());
    }
    let result = response(reply).await?;
    Ok(result["result"].clone())
}

fn emit_revoked(app: &AppHandle, id: &str, owner: Option<&str>) {
    let control_app = app.clone();
    let control_id = id.to_owned();
    tauri::async_runtime::spawn(async move {
        let _ = platform::call(
            &control_app,
            "remoteControl",
            json!({"action":"disable","hostId":control_id}),
        )
        .await;
    });
    let _ = app.emit("mobile:remote", json!({"hostId":id,"connectionId":owner,"event":"connection:state","payload":{"phase":"revoked","endpoint":null}}));
}

impl RemoteHosts {
    pub(crate) async fn voice_lease(
        &self,
        host: Option<&str>,
        owner: Option<&str>,
    ) -> Result<Option<VoiceLease>, String> {
        let (host, owner) = match (host, owner) {
            (None, None) => return Ok(None),
            (Some(host), Some(owner)) if !host.is_empty() && !owner.is_empty() => (host, owner),
            _ => return Err("speech_interrupted".into()),
        };
        let connections = self.connections.lock().await;
        let entry = connections
            .get(host)
            .filter(|entry| entry.owner == owner && !entry.cancel.is_cancelled())
            .ok_or("speech_interrupted")?;
        if entry.voice.send_replace(true) {
            return Err("speech_busy".into());
        }
        Ok(Some(VoiceLease {
            active: entry.voice.clone(),
            closed: entry.cancel.clone(),
        }))
    }

    pub async fn watch_route(
        &self,
        host: &str,
        owner: Option<&str>,
    ) -> Result<tokio::sync::watch::Receiver<bool>, String> {
        self.connections
            .lock()
            .await
            .get(host)
            .filter(|entry| Some(entry.owner.as_str()) == owner)
            .map(|entry| entry.route_changes.subscribe())
            .ok_or_else(|| "The remote route changed. Reconnect and try again.".to_string())
    }

    async fn control_route(
        &self,
        host: &str,
        owner: Option<&str>,
    ) -> Result<(String, tokio::sync::watch::Receiver<bool>), String> {
        let connections = self.connections.lock().await;
        let entry = connections
            .get(host)
            .filter(|entry| Some(entry.owner.as_str()) == owner && !entry.cancel.is_cancelled())
            .ok_or("The paired control route changed.")?;
        let ready = entry.route_changes.subscribe();
        if !*ready.borrow() || entry.device.is_empty() {
            return Err("The paired control route is offline.".into());
        }
        Ok((entry.device.clone(), ready))
    }

    pub async fn control_rpc(
        &self,
        app: &AppHandle,
        host: &str,
        owner: Option<&str>,
        method: String,
        params: Option<Value>,
    ) -> Result<Value, String> {
        let (device, mut route) = self.control_route(host, owner).await?;
        tokio::select! {
            biased;
            _ = route.changed() => Err("The control connection changed. Check the original computer before continuing.".into()),
            result = rpc_bound(app,host,method,params,Some(&device)) => result,
        }
    }

    pub async fn close(&self, id: &str, connection_id: Option<&str>) {
        let mut connections = self.connections.lock().await;
        if connections
            .get(id)
            .is_some_and(|entry| connection_id.is_none_or(|id| id == entry.owner))
        {
            if let Some(entry) = connections.remove(id) {
                entry.route_changes.send_replace(false);
                entry.cancel.cancel();
            }
        }
    }
    pub async fn audio(
        &self,
        host: &str,
        owner: &str,
        session: String,
        data: String,
    ) -> Result<(), String> {
        if data.len() > 44_000 {
            return Err("Audio packet is too large".into());
        }
        let (slot, reconnect) = {
            let connections = self.connections.lock().await;
            let Some(entry) = connections.get(host).filter(|e| e.owner == owner) else {
                return Ok(());
            };
            (entry.audio.clone(), entry.reconnect.clone())
        };
        let Some(channel) = slot.lock().await.clone() else {
            return Ok(());
        };
        let (reply, receive) = tokio::sync::oneshot::channel();
        if channel
            .try_send(AudioFrame {
                session,
                data,
                reply,
            })
            .is_err()
        {
            reconnect.notify_one();
            return Ok(());
        }
        match tokio::time::timeout(Duration::from_secs(3), receive).await {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => Ok(()),
            Err(_) => {
                reconnect.notify_one();
                Ok(())
            }
        }
    }

    pub async fn reconnect(&self, host: &str, owner: &str) {
        if let Some(entry) = self
            .connections
            .lock()
            .await
            .get(host)
            .filter(|entry| entry.owner == owner)
        {
            entry.reconnect.notify_one();
        }
    }

    pub async fn connect(
        self: &Arc<Self>,
        app: AppHandle,
        id: String,
        connection_id: String,
        expected_device: &str,
    ) -> Result<(), String> {
        let mut connections = self.connections.lock().await;
        let mut saved = host(&app, &id).await?;
        if expected_device.is_empty() || saved["device"]["id"] != expected_device {
            return Err("The paired device changed.".into());
        }
        let device = expected_device.to_owned();
        let cancel = CancellationToken::new();
        let audio = Arc::new(Mutex::new(None));
        let reconnect = Arc::new(tokio::sync::Notify::new());
        let (route_changes, _) = tokio::sync::watch::channel(false);
        let (voice, mut listening) = tokio::sync::watch::channel(false);
        let entry = EventConnection {
            owner: connection_id.clone(),
            device: device.clone(),
            cancel: cancel.clone(),
            audio: audio.clone(),
            reconnect: reconnect.clone(),
            route_changes: route_changes.clone(),
            voice,
        };
        if let Some(previous) = connections.insert(id.clone(), entry) {
            previous.route_changes.send_replace(false);
            previous.cancel.cancel();
        }
        let mut background = self.background.subscribe();
        tokio::spawn(async move {
            // Revocation and final socket shutdown also retire the native
            // recorder. Transient transport reconnects retain the same owner.
            let _retire = cancel.clone().drop_guard();
            let Ok(http) = client().await else { return };
            let mut failures = 0u32;
            loop {
                let hidden = *background.borrow_and_update();
                let in_call = *listening.borrow_and_update();
                if hidden && !in_call && !phone_control_enabled(&app, &id).await {
                    tokio::select! {
                        _ = cancel.cancelled() => break,
                        result = background.changed() => if result.is_err() { break; },
                        result = listening.changed() => if result.is_err() { break; },
                    }
                    continue;
                }
                let _ = app.emit("mobile:remote", json!({"hostId":id,"connectionId":connection_id,"event":"connection:state","payload":{"phase":"reconnecting","endpoint":null}}));
                let attempt = async {
                    let endpoint = reachable(&http, &saved).await?;
                    let mut request =
                        format!("{}/api/events", endpoint.replacen("https:", "wss:", 1))
                            .into_client_request()
                            .map_err(|e| e.to_string())?;
                    request.headers_mut().insert(
                        "Origin",
                        HeaderValue::from_str(&endpoint).map_err(|e| e.to_string())?,
                    );
                    let token = saved["token"].as_str().ok_or("Missing pairing token")?;
                    request.headers_mut().insert(
                        "Authorization",
                        HeaderValue::from_str(&format!("Bearer {token}"))
                            .map_err(|_| "Invalid pairing token")?,
                    );
                    request
                        .headers_mut()
                        .insert("X-Pinggy-No-Screen", HeaderValue::from_static("1"));
                    let (mut socket, _) =
                        tokio::time::timeout(Duration::from_secs(15), connect_async(request))
                            .await
                            .map_err(|_| "Connection timed out.")?
                            .map_err(|e| e.to_string())?;
                    socket
                        .send(Message::Text(
                            json!({"token":saved["token"]}).to_string().into(),
                        ))
                        .await
                        .map_err(|e| e.to_string())?;
                    let mut heartbeat = tokio::time::interval(Duration::from_secs(5));
                    let mut last_message = tokio::time::Instant::now();
                    let mut control_session = String::new();
                    let mut gesture_version = 1;
                    let mut control_advertised = None;
                    let (audio_sender, mut audio_frames) =
                        tokio::sync::mpsc::channel::<AudioFrame>(16);
                    let mut acknowledgments = HashMap::<u64, AudioReply>::new();
                    let mut sequence = 0u64;
                    let mut control_calls = tokio::task::JoinSet::new();
                    let mut seen_control_ids = std::collections::VecDeque::<String>::new();
                    loop {
                        tokio::select! {
                            _ = cancel.cancelled() => { let _ = socket.close(None).await; return Ok::<bool,String>(false); },
                            _ = reconnect.notified() => return Ok(true),
                            Some(frame) = audio_frames.recv() => {
                                if frame.reply.is_closed() { continue; }
                                if acknowledgments.len() >= 16 { return Ok(true); }
                                sequence += 1;
                                let packet = json!({"id":sequence,"method":"live.audio","params":{"sessionId":frame.session,"data":frame.data}});
                                socket.send(Message::Text(packet.to_string().into())).await.map_err(|e|e.to_string())?;
                                acknowledgments.insert(sequence,frame.reply);
                            },
                            result = async {
                                tokio::select! {
                                    result = background.changed() => result,
                                    result = listening.changed() => result,
                                }
                            } => {
                                if result.is_err() { return Ok(false); }
                                let hidden = *background.borrow_and_update();
                                let in_call = *listening.borrow_and_update();
                                if hidden && !in_call && !phone_control_enabled(&app, &id).await {
                                    let _ = socket.close(None).await;
                                    return Ok(true);
                                }
                            },
                            _ = heartbeat.tick() => {
                                if last_message.elapsed() > Duration::from_secs(20) { return Err("Connection heartbeat expired.".into()); }
                                socket.send(Message::Text("ping".into())).await.map_err(|e| e.to_string())?;
                                if !control_session.is_empty() {
                                    let enabled=phone_control_enabled(&app,&id).await;
                                    if !enabled && *background.borrow() && !*listening.borrow() {
                                        let _ = socket.close(None).await;
                                        return Ok(true);
                                    }
                                    if control_advertised != Some(enabled) {
                                        socket.send(Message::Text(json!({"type":"phoneControl","version":gesture_version,"enabled":enabled}).to_string().into())).await.map_err(|e|e.to_string())?;
                                        control_advertised=Some(enabled);
                                    }
                                }
                            },
                            _ = control_calls.join_next(), if !control_calls.is_empty() => {},
                            message = socket.next() => {
                                let message = message.ok_or("Connection closed.")?.map_err(|e| e.to_string())?;
                                last_message = tokio::time::Instant::now();
                                if let Message::Close(Some(frame)) = &message {
                                    if frame.code == tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode::Policy {
                                        emit_revoked(&app, &id,Some(&connection_id));
                                        return Ok(false);
                                    }
                                }
                                if let Message::Text(text) = message {
                                    if text.len() > 2 * 1024 * 1024 { return Err("Remote event exceeds the display limit.".into()); }
                                    let Ok(event) = serde_json::from_str::<Value>(&text) else { continue };
                                    if matches!(event["event"].as_str(), Some("connection:ack" | "connection:input-error")) {
                                        if let Some(reply) = event["payload"]["id"].as_u64().and_then(|id| acknowledgments.remove(&id)) {
                                            let result = if event["event"] == "connection:ack" { Ok(()) } else { Err(event["payload"]["message"].as_str().unwrap_or("Live audio was rejected.").to_owned()) };
                                            let _ = reply.send(result);
                                        }
                                        continue;
                                    }
                                    let ready = event["event"] == "connection:ready";
                                    if ready && event["payload"]["device"]["id"].as_str().is_some_and(|d|d!=device) {
                                        return Err("The paired device changed.".into());
                                    }
                                    if ready || event["event"] == "connection:manifest" {
                                        let manifest = if ready { &event["payload"]["manifest"] } else { &event["payload"] };
                                        saved["endpoint"] = json!(endpoint);
                                        let reconnect = apply_manifest(&mut saved, manifest)?;
                                        update_manifest(&app, &id, &device, manifest).await?;
                                        if reconnect && !ready { return Err("The computer routes changed.".into()); }
                                    }
                                    if ready {
                                        if saved["manifest"]["capabilities"].as_array().is_some_and(|items|items.iter().any(|item|item == "phone-control-v1")) {
                                            control_session=event["payload"]["controlSessionId"].as_str().unwrap_or_default().to_owned();
                                            gesture_version=control_version(&event["payload"]);
                                            let enabled=phone_control_enabled(&app,&id).await;
                                            socket.send(Message::Text(json!({"type":"phoneControl","version":gesture_version,"enabled":enabled}).to_string().into())).await.map_err(|e|e.to_string())?;
                                            control_advertised=Some(enabled);
                                        }
                                        *audio.lock().await = Some(audio_sender.clone());
                                        failures = 0;
                                        route_changes.send_replace(true);
                                        let _ = app.emit("mobile:remote", json!({"hostId":id,"connectionId":connection_id,"event":"connection:state","payload":{"phase":"connected","endpoint":{"url":endpoint,"kind":endpoint_kind(&saved["manifest"], &endpoint)}}}));
                                    }
                                    if event["event"] == "connection:revoked" {
                                        emit_revoked(&app, &id,Some(&connection_id));
                                        return Ok(false);
                                    }
                                    if event["event"] == "device:control-cancel" {
                                        if let Some(request_id)=event["payload"]["id"].as_str() {
                                            let _=platform::call(&app,"remoteControl",json!({"action":"cancel","hostId":id,"requestId":request_id})).await;
                                        }
                                        continue;
                                    }
                                    if event["event"] == "device:control" && !control_session.is_empty() {
                                        // The broker admits one operation per phone. Do not let
                                        // a malformed peer accumulate native work or result tasks.
                                        // A completed native call can still be delivering its
                                        // HTTP acknowledgement when the next request arrives.
                                        // Permit that overlap; native execution remains serialized.
                                        if control_calls.len() >= 2 { return Err("The phone control channel is overloaded.".into()); }
                                        let Some(request_id)=event["payload"]["id"].as_str().filter(|value|uuid::Uuid::parse_str(value).is_ok()) else {continue};
                                        if seen_control_ids.iter().any(|id|id == request_id) { continue; }
                                        seen_control_ids.push_back(request_id.to_owned()); if seen_control_ids.len()>256 {seen_control_ids.pop_front();}
                                        let mut arguments=event["payload"]["arguments"].clone();
                                        if !arguments.is_object() {continue;}
                                        // Original screen viewers sent the last visible app
                                        // with Home even though Home has no target control.
                                        if gesture_version == 1 && arguments["action"] == "home" {
                                            if let Some(fields) = arguments.as_object_mut() {
                                                fields.remove("observationId");
                                                fields.remove("packageName");
                                            }
                                        }
                                        let control_app=app.clone(); let host=id.clone(); let request_id=request_id.to_owned(); let session_id=control_session.clone();
                                        control_calls.spawn(async move {
                                            if let Some(result) = gesture_rejection(&arguments, gesture_version) {
                                                let _=rpc(&control_app,&host,"device.control.result".into(),Some(json!({"requestId":request_id,"sessionId":session_id,"result":result}))).await;
                                                return;
                                            }
                                            let mut guard=PhoneRequestGuard{app:control_app.clone(),host:host.clone(),id:request_id.clone(),active:true};
                                            let reply=tokio::time::timeout(Duration::from_secs(25),platform::call(&control_app,"remoteControl",json!({"action":"execute","hostId":host,"requestId":request_id,"arguments":arguments}))).await;
                                            let result=match reply {
                                                Ok(Ok(value))=>{guard.active=false;value},
                                                Ok(Err(error))=>{guard.active=false;json!({"code":"phone_control_unavailable","retryable":false,"message":error})},
                                                Err(_)=>json!({"code":"phone_control_outcome_unknown","retryable":false,"message":"The native phone operation did not return. Observe before continuing; never repeat an uncertain send."}),
                                            };
                                            drop(guard);
                                            let _=rpc(&control_app,&host,"device.control.result".into(),Some(json!({"requestId":request_id,"sessionId":session_id,"result":result}))).await;
                                        });
                                        continue;
                                    }
                                    let _ = app.emit("mobile:remote", json!({"hostId":id,"connectionId":connection_id,"event":event["event"],"payload":event["payload"]}));
                                }
                            }
                        }
                    }
                };
                let stopped = tokio::select! { _ = cancel.cancelled() => true, result = attempt => matches!(result, Ok(false)) };
                route_changes.send_replace(false);
                if stopped {
                    break;
                }
                *audio.lock().await = None;
                failures = failures.saturating_add(1);
                tokio::select! { _ = cancel.cancelled() => break, _ = tokio::time::sleep(Duration::from_secs(1u64 << failures.min(3))) => {} }
            }
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn paired_target_control_requires_live_owner_and_cannot_cross_a_reconnect() {
        let hosts = RemoteHosts::default();
        let (route_changes, _) = tokio::sync::watch::channel(false);
        let token = CancellationToken::new();
        hosts.connections.lock().await.insert(
            "machine".into(),
            EventConnection {
                device: "pair-a".into(),
                owner: "connection-a".into(),
                cancel: token.clone(),
                audio: Default::default(),
                reconnect: Default::default(),
                route_changes: route_changes.clone(),
                voice: Default::default(),
            },
        );
        let route = || hosts.control_route("machine", Some("connection-a"));
        assert!(route().await.is_err());
        route_changes.send_replace(true);
        assert!(hosts.control_route("machine", None).await.is_err());
        assert!(hosts.control_route("machine", Some("old")).await.is_err());
        assert!(hosts
            .control_route("other", Some("connection-a"))
            .await
            .is_err());
        let (device, mut previous) = route().await.unwrap();
        assert_eq!(device, "pair-a");
        route_changes.send_replace(false);
        route_changes.send_replace(true);
        assert!(previous.has_changed().unwrap());
        previous.changed().await.unwrap();
        let (_, current) = route().await.unwrap();
        hosts.close("machine", Some("old")).await;
        assert!(!current.has_changed().unwrap());
        hosts.close("machine", Some("connection-a")).await;
        assert!(token.is_cancelled() && current.has_changed().unwrap());
        assert!(route().await.is_err());
    }

    #[tokio::test]
    async fn background_voice_follows_one_pairing_and_releases_on_stop_or_disconnect() {
        let hosts = RemoteHosts::default();
        let (voice, mut watching) = tokio::sync::watch::channel(false);
        hosts.connections.lock().await.insert(
            "desktop".into(),
            EventConnection {
                owner: "session".into(),
                device: "paired".into(),
                cancel: CancellationToken::new(),
                audio: Default::default(),
                reconnect: Default::default(),
                route_changes: Default::default(),
                voice,
            },
        );
        assert!(hosts.voice_lease(None, None).await.unwrap().is_none());
        assert!(hosts.voice_lease(Some("desktop"), None).await.is_err());
        assert!(hosts
            .voice_lease(Some("desktop"), Some("stale"))
            .await
            .is_err());
        assert!(!*watching.borrow());
        let start = || hosts.voice_lease(Some("desktop"), Some("session"));
        let first = start().await.unwrap().unwrap();
        assert!(*watching.borrow_and_update());
        assert!(start().await.is_err());
        drop(first);
        assert!(!*watching.borrow());
        let call = start().await.unwrap().unwrap();
        hosts.close("desktop", Some("session")).await;
        tokio::time::timeout(Duration::from_secs(1), call.cancelled())
            .await
            .unwrap();
        assert!(start().await.is_err());
    }

    #[test]
    fn phone_control_negotiates_per_connection_and_never_reduces_tap_count() {
        assert_eq!(control_version(&json!({})), 1);
        assert_eq!(control_version(&json!({"phoneControlVersion": 2})), 2);
        for gesture in [
            json!({"action":"tap","tapCount":2,"x":2,"y":3}),
            json!({"action":"recents"}),
            json!({"action":"scroll_forward","x":2,"y":3}),
        ] {
            assert_eq!(
                gesture_rejection(&gesture, 1).unwrap()["actionPerformed"],
                false
            );
            assert!(gesture_rejection(&gesture, 2).is_none());
        }
        assert!(gesture_rejection(&json!({"action":"tap","x":2,"y":3}), 1).is_none());
        assert!(gesture_rejection(&json!({"action":"scroll_backward","nodeId":3}), 1).is_none());
    }

    #[test]
    fn only_long_host_jobs_share_the_paired_route_lifetime() {
        for method in ["live.summarize", "live.stop"] {
            assert!(route_scoped_request(method, None));
        }
        let params = json!({"externalAgent": true});
        assert!(route_scoped_request("models.list", Some(&params)));
        assert!(!route_scoped_request("models.list", None));
        assert!(!route_scoped_request("live.start", Some(&params)));
        assert!(!route_scoped_request("device.control.result", None));
    }

    #[tokio::test]
    async fn healthy_saved_route_avoids_backup_probes_and_stalled_routes_yield() {
        let seen = std::cell::Cell::new(0);
        let route = choose_reachable(["lan", "backup"].into_iter().map(|route| {
            let seen = &seen;
            async move {
                seen.set(seen.get() + 1);
                Some(route.to_owned())
            }
        }))
        .await;
        assert_eq!(route.as_deref(), Some("lan"));
        assert_eq!(seen.get(), 1);
        let fallback = choose_reachable(["stalled", "wrong-host", "backup"].into_iter().map(
            |route| async move {
                match route {
                    "stalled" => std::future::pending().await,
                    "wrong-host" => None,
                    _ => Some(route.to_owned()),
                }
            },
        ));
        assert_eq!(
            tokio::time::timeout(Duration::from_secs(2), fallback)
                .await
                .unwrap()
                .as_deref(),
            Some("backup")
        );
        let manifest = json!({"endpoints":[{"url":"https://pc.example/","kind":"lan"}]});
        assert_eq!(endpoint_kind(&manifest, "https://pc.example"), "lan");
    }
    #[test]
    fn rotated_routes_replace_stale_endpoint_without_changing_identity() {
        let mut saved = json!({"endpoint":"https://old.example","manifest":{"serverId":"pc"}});
        let next = json!({"serverId":"pc","endpoints":[{"url":"http://unsafe.example"},{"url":"https://new.example"}]});
        assert!(apply_manifest(&mut saved, &next).unwrap());
        assert_eq!(saved["endpoint"], "https://new.example");
        assert_eq!(saved["manifest"]["endpoints"].as_array().unwrap().len(), 1);
        assert!(!apply_manifest(&mut saved, &next).unwrap());
        let before = saved.clone();
        assert!(apply_manifest(&mut saved, &json!({"serverId":"other","endpoints":[]})).is_err());
        assert_eq!(before, saved);
    }
}
