use crate::{
    AuthStore, ConnectionManifest, Device, Endpoint, EndpointKind, PairingCode, RemoteEvent,
    RemoteHost, RpcRequest,
};
use axum::{
    body::Body,
    extract::{
        ws::{close_code, CloseFrame, Message, WebSocket},
        DefaultBodyLimit, Path, Request, State, WebSocketUpgrade,
    },
    http::{header, HeaderMap, HeaderValue, Method, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use futures::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    net::SocketAddr,
    sync::{Arc, Mutex, RwLock},
    time::Duration,
};
use tokio::sync::{broadcast, Semaphore};
use tokio_util::sync::CancellationToken;

// Eight MiB of attachments encoded as base64, plus bounded chat metadata.
const MAX_BODY: usize = 12 * 1024 * 1024;
const BODY_READ_TIMEOUT: Duration = Duration::from_secs(10);
pub const RECONNECT_GRACE: Duration = Duration::from_secs(30);

pub struct RemoteServer {
    auth: Mutex<AuthStore>,
    endpoints: RwLock<Vec<Endpoint>>,
    host: Arc<dyn RemoteHost>,
    events: broadcast::Sender<Arc<SocketEvent>>,
    pub shutdown: CancellationToken,
    devices_changed: tokio::sync::Notify,
    connections: Mutex<HashMap<String, (usize, u64)>>,
    sockets: Arc<Semaphore>,
    handshakes: Arc<Semaphore>,
    socket_tickets: Mutex<HashMap<String, (String, std::time::Instant)>>,
    requests: Arc<Semaphore>,
    public_posts: Arc<Semaphore>,
    uploads: Arc<Semaphore>,
    previews: Mutex<crate::html_preview::HtmlPreviewStore>,
    device_control: Arc<crate::device_control::DeviceControl>,
}
struct SocketEvent {
    owner: Option<String>,
    text: axum::extract::ws::Utf8Bytes,
}
pub struct RunningListener {
    pub address: SocketAddr,
    pub task: tokio::task::JoinHandle<Result<(), String>>,
    handle: axum_server::Handle<SocketAddr>,
}
impl RunningListener {
    pub fn stop(&self) {
        self.handle.graceful_shutdown(Some(Duration::from_secs(1)));
    }
}
impl Drop for RunningListener {
    fn drop(&mut self) {
        self.handle.shutdown();
        self.task.abort();
    }
}

impl RemoteServer {
    pub fn new(auth: AuthStore, host: Arc<dyn RemoteHost>) -> Arc<Self> {
        let (events, _) = broadcast::channel(128);
        Arc::new(Self {
            auth: Mutex::new(auth),
            endpoints: RwLock::new(vec![]),
            host,
            events,
            shutdown: CancellationToken::new(),
            devices_changed: tokio::sync::Notify::new(),
            connections: Mutex::new(HashMap::new()),
            sockets: Arc::new(Semaphore::new(24)),
            handshakes: Arc::new(Semaphore::new(24)),
            socket_tickets: Mutex::default(),
            requests: Arc::new(Semaphore::new(32)),
            // Pairing and health probes accept small JSON objects. Their slow
            // bodies never reserve one of the paired RPC or health GET slots.
            public_posts: Arc::new(Semaphore::new(64)),
            uploads: Arc::new(Semaphore::new(8)),
            previews: Mutex::new(crate::html_preview::HtmlPreviewStore::default()),
            device_control: Arc::default(),
        })
    }
    pub fn server_id(&self) -> String {
        self.auth
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .server_id()
            .to_string()
    }
    pub fn devices(&self) -> Vec<Device> {
        self.auth
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .devices()
    }
    pub fn phone_control_devices(&self) -> Value {
        let connected = self.connected_device_ids();
        json!({"devices":self.devices().into_iter().map(|device| {
            let version = self.device_control.version(&device.id);
            json!({"id":device.id,"name":device.name,"connected":connected.contains(&device.id),
                "controlEnabled":version.is_some(),"phoneControlVersion":version})
        }).collect::<Vec<_>>()})
    }
    pub fn phone_control_enabled_ids(&self) -> Vec<String> {
        self.connected_device_ids()
            .into_iter()
            .filter(|owner| self.device_control.enabled(owner))
            .collect()
    }
    pub async fn control_phone(
        &self,
        owner: &str,
        arguments: Value,
        cancel: CancellationToken,
    ) -> Result<Value, String> {
        if !self
            .auth
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .has_device(owner)
        {
            return Err("The phone is not paired or its access was revoked.".into());
        }
        tokio::select! {
            result = self.device_control.request(owner,arguments,cancel) => result,
            _ = self.revoked(owner) => Err("Phone pairing was revoked. Observe after pairing again; never repeat an uncertain action.".into()),
            _ = self.shutdown.cancelled() => Err("Remote access stopped. The phone action outcome may be unknown.".into()),
        }
    }
    pub fn pairing(&self) -> PairingCode {
        self.auth
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .rotate_pairing()
    }
    pub fn pairing_with_workspace(&self, workspace: bool) -> PairingCode {
        self.auth
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .rotate_pairing_with_workspace(workspace)
    }
    pub fn pairing_device_id(&self) -> Option<String> {
        self.auth
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pairing_device_id()
    }
    pub fn connected_device_ids(&self) -> Vec<String> {
        self.connections
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter(|(_, (count, _))| *count > 0)
            .map(|(id, _)| id.clone())
            .collect()
    }
    pub fn manifest(&self) -> ConnectionManifest {
        ConnectionManifest {
            server_id: self.server_id(),
            host_name: std::env::var("COMPUTERNAME")
                .or_else(|_| std::env::var("HOSTNAME"))
                .ok()
                .or_else(|| std::fs::read_to_string("/etc/hostname").ok())
                .map(|value| {
                    value
                        .trim()
                        .chars()
                        .filter(|c| !c.is_control())
                        .take(96)
                        .collect::<String>()
                })
                .filter(|name| !name.is_empty()),
            endpoints: self
                .endpoints
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .clone(),
            reconnect_grace_seconds: RECONNECT_GRACE.as_secs(),
            capabilities: self.host.capabilities(),
        }
    }
    pub fn add_endpoint(&self, mut endpoint: Endpoint) -> Result<(), String> {
        validate_endpoint(&endpoint)?;
        endpoint.url = url::Url::parse(&endpoint.url)
            .map_err(|_| "Invalid connection address")?
            .origin()
            .ascii_serialization();
        let mut endpoints = self.endpoints.write().unwrap_or_else(|e| e.into_inner());
        let changed = !endpoints.iter().any(|entry| entry.url == endpoint.url);
        if changed {
            endpoints.push(endpoint);
        }
        drop(endpoints);
        if !changed {
            return Ok(());
        }
        self.publish(
            None,
            "connection:manifest",
            serde_json::to_value(self.manifest())
                .map_err(|_| "Unable to encode connection manifest")?,
        );
        Ok(())
    }
    pub fn retire_endpoint(&self, url: &str) {
        let mut endpoints = self.endpoints.write().unwrap_or_else(|e| e.into_inner());
        let before = endpoints.len();
        endpoints.retain(|endpoint| endpoint.url != url);
        let changed = before != endpoints.len();
        drop(endpoints);
        if changed {
            if let Ok(manifest) = serde_json::to_value(self.manifest()) {
                self.publish(None, "connection:manifest", manifest);
            }
        }
    }
    pub fn publish(&self, owner: Option<&str>, event: &str, payload: Value) {
        if self.shutdown.is_cancelled() {
            return;
        }
        if !self.has_subscribers() {
            return;
        }
        let event = RemoteEvent {
            event: event.into(),
            payload,
            owner: owner.map(str::to_owned),
        };
        if let Ok(text) = serde_json::to_string(&event) {
            let _ = self.events.send(Arc::new(SocketEvent {
                owner: event.owner,
                text: text.into(),
            }));
        }
    }
    pub fn has_subscribers(&self) -> bool {
        self.events.receiver_count() > 0
    }
    /// A short-lived read capability for an isolated, opaque-origin iframe.
    pub fn create_html_preview(&self, owner: &str, html: String) -> Result<String, String> {
        let id = self
            .previews
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .create(owner, html)?;
        Ok(format!("/preview/{id}"))
    }
    pub fn release_html_preview(&self, owner: &str, id: &str) {
        self.previews
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .release(owner, id);
    }
    pub async fn revoke(self: &Arc<Self>, id: &str) -> Result<(), String> {
        let server = self.clone();
        let device_id = id.to_string();
        tokio::task::spawn_blocking(move || {
            server
                .auth
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .revoke(&device_id)
        })
        .await
        .map_err(|_| "Device revocation failed")??;
        self.devices_changed.notify_waiters();
        self.previews
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .revoke_owner(id);
        self.connections
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(id);
        self.host.disconnected(id).await;
        Ok(())
    }
    pub async fn stop(&self) {
        self.shutdown.cancel();
        for device in self.devices() {
            self.host.disconnected(&device.id).await;
        }
    }
    pub fn router(self: &Arc<Self>) -> Router {
        Router::new()
            .route("/api/health", get(health).post(health_echo))
            .route("/api/pair", post(pair))
            .route("/api/manifest", get(manifest))
            .route("/api/rpc", post(rpc))
            .route("/api/events", get(events))
            .route("/api/socket-ticket", post(socket_ticket))
            .route("/preview/{id}", get(html_preview))
            .route("/preview/{id}/document", get(html_preview_document))
            .fallback(get(asset))
            .layer(DefaultBodyLimit::max(MAX_BODY))
            .layer(tower_http::compression::CompressionLayer::new())
            .layer(middleware::from_fn_with_state(self.clone(), boundary))
            .with_state(self.clone())
    }
    pub async fn listen(
        self: &Arc<Self>,
        address: SocketAddr,
        tls: Option<axum_server::tls_rustls::RustlsConfig>,
    ) -> Result<RunningListener, String> {
        // Binding already opens a listening socket and can prompt for Windows
        // firewall access. Reject a disallowed address before touching the OS.
        if tls.is_none() && !address.ip().is_loopback() {
            return Err("Plain HTTP remote access is restricted to loopback".into());
        }
        let socket = std::net::TcpListener::bind(address)
            .map_err(|e| format!("Unable to listen on {address}: {e}"))?;
        socket
            .set_nonblocking(true)
            .map_err(|_| "Unable to configure remote listener")?;
        let address = socket
            .local_addr()
            .map_err(|_| "Unable to read listener address")?;
        let endpoint = Endpoint {
            url: format!(
                "{}://{address}",
                if tls.is_some() { "https" } else { "http" }
            ),
            kind: if address.ip().is_loopback() {
                EndpointKind::Ssh
            } else {
                EndpointKind::Lan
            },
        };
        self.add_endpoint(endpoint)?;
        let app = self.router();
        let handle = axum_server::Handle::new();
        let server_handle = handle.clone();
        let task = tokio::spawn(async move {
            match tls {
                Some(config) => axum_server::from_tcp_rustls(socket, config)
                    .map_err(|e| e.to_string())?
                    .handle(server_handle)
                    .serve(app.into_make_service())
                    .await
                    .map_err(|e| e.to_string()),
                None => axum_server::from_tcp(socket)
                    .map_err(|e| e.to_string())?
                    .handle(server_handle)
                    .serve(app.into_make_service())
                    .await
                    .map_err(|e| e.to_string()),
            }
        });
        Ok(RunningListener {
            address,
            task,
            handle,
        })
    }
    fn authenticate(&self, headers: &HeaderMap) -> Option<Device> {
        let token = headers
            .get(header::AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.strip_prefix("Bearer "))?;
        self.auth
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .authenticate(token)
    }
    async fn revoked(&self, id: &str) {
        loop {
            let changed = self.devices_changed.notified();
            tokio::pin!(changed);
            changed.as_mut().enable();
            if !self
                .auth
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .has_device(id)
            {
                return;
            }
            changed.await;
        }
    }
    fn allows_origin(&self, origin: &str) -> bool {
        self.endpoints
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .any(|endpoint| endpoint.url == origin)
    }
    fn allows_host(&self, host: &str) -> bool {
        self.endpoints
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .any(|endpoint| {
                url::Url::parse(&endpoint.url).is_ok_and(|url| {
                    let authority = &url[url::Position::BeforeHost..url::Position::AfterPort];
                    authority.eq_ignore_ascii_case(host)
                        || (endpoint.kind == EndpointKind::Ssh
                            && host
                                == format!(
                                    "localhost:{}",
                                    url.port_or_known_default().unwrap_or(80)
                                ))
                })
            })
    }
}
fn failure(status: StatusCode, message: impl Into<String>) -> Response {
    (status, Json(json!({"error":message.into()}))).into_response()
}
fn unauthorized() -> Response {
    failure(
        StatusCode::UNAUTHORIZED,
        "Device is not paired or has been revoked",
    )
}
pub fn validate_endpoint(endpoint: &Endpoint) -> Result<(), String> {
    let url = url::Url::parse(&endpoint.url).map_err(|_| "Invalid connection address")?;
    if url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || !matches!(url.path(), "" | "/")
        || endpoint.url.ends_with('/')
    {
        return Err(
            "Use a server origin without paths, credentials, query, or trailing slash".into(),
        );
    }
    if url.scheme() != "https"
        && !(endpoint.kind == EndpointKind::Ssh
            && url.scheme() == "http"
            && matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "[::1]")))
    {
        return Err("Use HTTPS, or a localhost SSH forwarding address".into());
    }
    Ok(())
}
async fn boundary(
    State(server): State<Arc<RemoteServer>>,
    request: Request,
    next: Next,
) -> Response {
    if server.shutdown.is_cancelled() {
        return failure(StatusCode::SERVICE_UNAVAILABLE, "Remote access has stopped");
    }
    let Some(host) = request
        .headers()
        .get(header::HOST)
        .and_then(|value| value.to_str().ok())
    else {
        return failure(StatusCode::BAD_REQUEST, "Missing host");
    };
    if !server.allows_host(host) {
        return failure(StatusCode::FORBIDDEN, "Unknown remote host");
    }
    let origin = request
        .headers()
        .get(header::ORIGIN)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    let immutable_asset = request.uri().path().starts_with("/assets/");
    let isolated_preview = request.uri().path().starts_with("/preview/");
    if origin
        .as_deref()
        .is_some_and(|origin| !server.allows_origin(origin))
    {
        return failure(
            StatusCode::FORBIDDEN,
            "Origin is not an authorized Nexa address",
        );
    }
    if request.method() == Method::POST && origin.is_none() {
        return failure(
            StatusCode::FORBIDDEN,
            "An authorized browser origin is required",
        );
    }
    let mut response = admitted_request(&server, request, next).await;
    let headers = response.headers_mut();
    if let Some(origin) = origin.and_then(|value| HeaderValue::from_str(&value).ok()) {
        headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, origin);
        headers.insert(
            header::ACCESS_CONTROL_ALLOW_METHODS,
            HeaderValue::from_static("GET, POST, OPTIONS"),
        );
        headers.insert(
            header::ACCESS_CONTROL_ALLOW_HEADERS,
            HeaderValue::from_static("Authorization, Content-Type, X-Pinggy-No-Screen"),
        );
        headers.insert(
            "access-control-allow-private-network",
            HeaderValue::from_static("true"),
        );
        headers.insert(header::VARY, HeaderValue::from_static("Origin"));
    }
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(if immutable_asset {
            "public, max-age=31536000, immutable"
        } else {
            "no-store"
        }),
    );
    headers.insert(
        "x-content-type-options",
        HeaderValue::from_static("nosniff"),
    );
    headers.insert("referrer-policy", HeaderValue::from_static("no-referrer"));
    if !isolated_preview {
        headers.insert("x-frame-options", HeaderValue::from_static("DENY"));
    }
    let origins = server
        .endpoints
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .flat_map(|endpoint| [endpoint.url.clone(), endpoint.url.replacen("http", "ws", 1)])
        .collect::<Vec<_>>()
        .join(" ");
    if !isolated_preview {
        let csp = format!("default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' https: data: blob:; media-src 'self' data: blob:; frame-src 'self' data: blob: {origins}; font-src 'self'; connect-src 'self' {origins}; worker-src 'self' blob:; object-src 'none'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'");
        if let Ok(csp) = HeaderValue::from_str(&csp) {
            headers.insert(header::CONTENT_SECURITY_POLICY, csp);
        }
    }
    headers.insert(
        "permissions-policy",
        HeaderValue::from_static(if isolated_preview {
            crate::html_preview::PERMISSIONS_POLICY
        } else {
            "camera=(self), microphone=(self), geolocation=()"
        }),
    );
    response
}

async fn admitted_request(server: &Arc<RemoteServer>, request: Request, next: Next) -> Response {
    let authenticated_rpc = request.method() == Method::POST && request.uri().path() == "/api/rpc";
    let authenticated_post = authenticated_rpc
        || request.method() == Method::POST && request.uri().path() == "/api/socket-ticket";
    if authenticated_post && server.authenticate(request.headers()).is_none() {
        return unauthorized();
    }
    let lane = if request.method() == Method::POST && !authenticated_post {
        &server.public_posts
    } else {
        &server.requests
    };
    let Ok(_permit) = lane.clone().try_acquire_owned() else {
        return failure(
            StatusCode::TOO_MANY_REQUESTS,
            "Remote request queue is full",
        );
    };
    let _upload = if authenticated_rpc {
        match server.uploads.clone().try_acquire_owned() {
            Ok(permit) => Some(permit),
            Err(_) => return failure(StatusCode::TOO_MANY_REQUESTS, "Remote upload queue is full"),
        }
    } else {
        None
    };
    let request = if request.method() == Method::POST {
        let (parts, body) = request.into_parts();
        let bytes = match tokio::time::timeout(
            if authenticated_rpc {
                Duration::from_secs(120)
            } else {
                BODY_READ_TIMEOUT
            },
            axum::body::to_bytes(
                body,
                if authenticated_rpc {
                    MAX_BODY
                } else {
                    4 * 1024
                },
            ),
        )
        .await
        {
            Ok(Ok(bytes)) => bytes,
            Ok(Err(_)) => {
                return failure(
                    StatusCode::PAYLOAD_TOO_LARGE,
                    "Unable to read a bounded remote request body",
                )
            }
            Err(_) => return failure(StatusCode::REQUEST_TIMEOUT, "Remote request body timed out"),
        };
        Request::from_parts(parts, Body::from(bytes))
    } else {
        request
    };
    if request.method() == Method::OPTIONS {
        StatusCode::NO_CONTENT.into_response()
    } else {
        next.run(request).await
    }
}

async fn html_preview(State(server): State<Arc<RemoteServer>>, Path(id): Path<String>) -> Response {
    serve_html_preview(&server, &id, false)
}
async fn html_preview_document(
    State(server): State<Arc<RemoteServer>>,
    Path(id): Path<String>,
) -> Response {
    serve_html_preview(&server, &id, true)
}
fn serve_html_preview(server: &RemoteServer, id: &str, document: bool) -> Response {
    let previews = server.previews.lock().unwrap_or_else(|e| e.into_inner());
    let Some((owner, html)) = previews.read(id) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    if !server
        .auth
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .has_device(owner)
    {
        return StatusCode::NOT_FOUND.into_response();
    }
    let body = if document {
        html.to_string()
    } else {
        let Some(host) = crate::html_preview::host_document(id) else {
            return StatusCode::NOT_FOUND.into_response();
        };
        host
    };
    (
        [
            (header::CONTENT_TYPE, "text/html; charset=utf-8"),
            (
                header::CONTENT_SECURITY_POLICY,
                if document {
                    crate::html_preview::DOCUMENT_CSP
                } else {
                    crate::html_preview::HOST_CSP
                },
            ),
        ],
        body,
    )
        .into_response()
}

async fn health(State(server): State<Arc<RemoteServer>>) -> Json<Value> {
    Json(
        json!({"serverId":server.server_id(),"version":1,"capabilities":server.host.capabilities()}),
    )
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HealthProbe {
    nonce: String,
}
async fn health_echo(
    State(server): State<Arc<RemoteServer>>,
    Json(probe): Json<HealthProbe>,
) -> Response {
    if uuid::Uuid::parse_str(&probe.nonce).is_err() {
        return failure(StatusCode::BAD_REQUEST, "Invalid network probe");
    }
    Json(json!({"serverId":server.server_id(), "nonce":probe.nonce})).into_response()
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PairRequest {
    code: String,
    link_key: Option<String>,
    name: String,
    client_nonce: String,
    #[serde(default)]
    capabilities: Vec<String>,
}
async fn pair(State(server): State<Arc<RemoteServer>>, Json(input): Json<PairRequest>) -> Response {
    let pairing = server.clone();
    match tokio::task::spawn_blocking(move || {
        pairing
            .auth
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pair_from_link(
                &input.code,
                &input.name,
                &input.client_nonce,
                &input.capabilities,
                input.link_key.as_deref(),
            )
    })
    .await
    {
        Ok(Ok(device)) => {
            server.publish(None, "devices:changed", json!({}));
            Json(json!({"device":device.device,"token":device.token,"manifest":server.manifest()}))
                .into_response()
        }
        Ok(Err(message)) => failure(StatusCode::FORBIDDEN, message),
        Err(_) => failure(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Unable to pair this device",
        ),
    }
}
async fn manifest(State(server): State<Arc<RemoteServer>>, headers: HeaderMap) -> Response {
    if server.authenticate(&headers).is_none() {
        return unauthorized();
    }
    Json(server.manifest()).into_response()
}
async fn rpc(
    State(server): State<Arc<RemoteServer>>,
    headers: HeaderMap,
    Json(input): Json<RpcRequest>,
) -> Response {
    let device = match server.authenticate(&headers) {
        Some(device) => device,
        None => return unauthorized(),
    };
    if let Err(error) = input.command.validate() {
        return failure(StatusCode::BAD_REQUEST, error);
    }
    // An authenticated caller can be paired with more than one computer.
    // Reject a crossed route before handing the request to any host.
    if let crate::RemoteCommand::StartFastTurn {
        target_id: Some(target),
        ..
    } = &input.command
    {
        if target != &server.server_id() {
            return failure(StatusCode::FORBIDDEN, "The paired computer target changed");
        }
    }
    if let crate::RemoteCommand::PhoneControlResult {
        request_id,
        session_id,
        result,
    } = &input.command
    {
        return match server.device_control.complete(
            &device.id,
            session_id,
            request_id,
            result.clone(),
        ) {
            Ok(()) => Json(json!({"id":input.id,"result":{}})).into_response(),
            Err(error) => failure(StatusCode::BAD_REQUEST, error),
        };
    }
    if matches!(&input.command, crate::RemoteCommand::Workspace { .. })
        && !device
            .capabilities
            .iter()
            .any(|cap| cap == crate::WORKSPACE_CAPABILITY)
    {
        return failure(
            StatusCode::FORBIDDEN,
            "Pair again with workspace sharing enabled",
        );
    }
    if matches!(
        &input.command,
        crate::RemoteCommand::SyncConnections { .. }
            | crate::RemoteCommand::ServiceCredentials { .. }
    ) && !device
        .capabilities
        .iter()
        .any(|capability| capability == crate::MODEL_CONNECTION_SYNC_CAPABILITY)
    {
        return failure(
            StatusCode::FORBIDDEN,
            "Pair this device again to enable model connection sharing",
        );
    }
    let hide_workspace = matches!(&input.command, crate::RemoteCommand::Conversations { .. })
        && !device
            .capabilities
            .iter()
            .any(|cap| cap == crate::WORKSPACE_CAPABILITY);
    let has_step_timeouts = matches!(
        &input.command,
        crate::RemoteCommand::Models {
            external_agent: true,
            ..
        } | crate::RemoteCommand::LiveSummarize { .. }
            | crate::RemoteCommand::LiveStop { .. }
    );
    let request = server.host.execute(&device.id, input.command);
    // The host bounds each discovery step, report batch and speech drain by progress.
    let result = tokio::select! {
        biased;
        _ = server.shutdown.cancelled() => Err("Remote access has stopped".into()),
        _ = server.revoked(&device.id) => Err("Device was revoked".into()),
        _ = tokio::time::sleep(Duration::from_secs(150)), if !has_step_timeouts => Err("Remote request timed out".into()),
        result = request => result,
    };
    if !server
        .auth
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .has_device(&device.id)
    {
        return unauthorized();
    }
    match result {
        Ok(mut value) => {
            if hide_workspace {
                if let Some(items) = value["items"].as_array_mut() {
                    for row in items {
                        if let Some(row) = row.as_object_mut() {
                            row.remove("pinned");
                            row.remove("projectId");
                        }
                    }
                }
            }
            Json(json!({"id":input.id,"result":value})).into_response()
        }
        Err(error) => failure(StatusCode::BAD_REQUEST, error),
    }
}
async fn socket_ticket(State(server): State<Arc<RemoteServer>>, headers: HeaderMap) -> Response {
    let Some(device) = server.authenticate(&headers) else {
        return unauthorized();
    };
    let key = uuid::Uuid::new_v4().simple().to_string();
    let now = std::time::Instant::now();
    let mut tickets = server
        .socket_tickets
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    tickets.retain(|_, (_, issued)| now.duration_since(*issued) < Duration::from_secs(15));
    if tickets.values().filter(|(id, _)| id == &device.id).count() >= 24 {
        return failure(
            StatusCode::TOO_MANY_REQUESTS,
            "Too many pending socket tickets",
        );
    }
    tickets.insert(key.clone(), (device.id, now));
    Json(json!({"ticket": key})).into_response()
}

async fn events(
    State(server): State<Arc<RemoteServer>>,
    headers: HeaderMap,
    upgrade: WebSocketUpgrade,
) -> Response {
    if headers.get(header::ORIGIN).is_none() {
        return failure(StatusCode::FORBIDDEN, "WebSocket origin is required");
    }
    // A one-use ticket admits browser clients to the authenticated lane.
    // Native clients can send Authorization. Older phones authenticate in their first frame.
    let ticket = headers
        .get(header::SEC_WEBSOCKET_PROTOCOL)
        .and_then(|v| v.to_str().ok())
        .and_then(|protocols| {
            protocols
                .split(',')
                .map(str::trim)
                .find_map(|p| p.strip_prefix("nexa-ticket."))
        });
    let ticket_device = ticket.and_then(|key| {
        let mut tickets = server
            .socket_tickets
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let (id, issued) = tickets.remove(key)?;
        (issued.elapsed() < Duration::from_secs(15)).then_some(id)
    });
    let admitted_device = ticket_device.or_else(|| server.authenticate(&headers).map(|d| d.id));
    let lane = if admitted_device.is_some() {
        &server.sockets
    } else {
        &server.handshakes
    };
    let Ok(permit) = lane.clone().try_acquire_owned() else {
        return failure(StatusCode::TOO_MANY_REQUESTS, "Too many remote connections");
    };
    upgrade
        .protocols(["nexa.remote.v1"])
        .max_message_size(768 * 1024)
        .max_frame_size(768 * 1024)
        .write_buffer_size(0)
        .max_write_buffer_size(2 * 768 * 1024)
        .on_upgrade(move |socket| async move {
            socket_session(server, socket, permit, admitted_device).await
        })
        .into_response()
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Authenticate {
    token: String,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PhoneControlHello {
    r#type: String,
    version: u32,
    enabled: bool,
}
async fn socket_session(
    server: Arc<RemoteServer>,
    mut socket: WebSocket,
    admission: tokio::sync::OwnedSemaphorePermit,
    admitted_device: Option<String>,
) {
    let first = tokio::time::timeout(Duration::from_secs(5), socket.recv()).await;
    let device = match first {
        Ok(Some(Ok(Message::Text(text)))) => serde_json::from_str::<Authenticate>(&text)
            .ok()
            .and_then(|input| {
                server
                    .auth
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .authenticate(&input.token)
            }),
        _ => None,
    };
    let Some(device) = device.filter(|d| admitted_device.as_ref().is_none_or(|id| id == &d.id))
    else {
        let _ = socket
            .send(Message::Close(Some(CloseFrame {
                code: close_code::POLICY,
                reason: "Device is not paired or was revoked".into(),
            })))
            .await;
        return;
    };
    let _socket = if admitted_device.is_some() {
        admission
    } else {
        drop(admission);
        let Ok(permit) = server.sockets.clone().try_acquire_owned() else {
            return;
        };
        permit
    };
    let resumed = {
        let mut connections = server.connections.lock().unwrap_or_else(|e| e.into_inner());
        let entry = connections.entry(device.id.clone()).or_default();
        let resumed = entry.0 == 0;
        entry.0 += 1;
        entry.1 += 1;
        resumed
    };
    if resumed {
        server.host.connection_changed(&device.id, true).await;
    }
    let (mut sink, mut source) = socket.split();
    let mut events = server.events.subscribe();
    let control_session = uuid::Uuid::new_v4().to_string();
    let mut control_messages = server.device_control.attach(&device.id, &control_session);
    if sink.send(Message::Text(json!({"event":"connection:ready","payload":{"device":device,"manifest":server.manifest(),"controlSessionId":control_session,"phoneControlVersion":crate::device_control::PHONE_CONTROL_VERSION}}).to_string().into())).await.is_ok() {
        let (replies, mut responses) = tokio::sync::mpsc::channel::<Message>(8);
        let read = async {
            while let Some(Ok(message)) = source.next().await {
                let response = match message {
                    Message::Text(text) => {
                        if !server.auth.lock().unwrap_or_else(|e| e.into_inner()).has_device(&device.id) { break; }
                        let value = if text == "ping" {
                            json!({"event":"connection:pong","payload":{}})
                        } else if let Ok(hello) = serde_json::from_str::<PhoneControlHello>(&text) {
                            if hello.r#type != "phoneControl" || !(1..=crate::device_control::PHONE_CONTROL_VERSION).contains(&hello.version) { continue; }
                            if server.device_control.advertise(&device.id, &control_session, hello.enabled, hello.version) {
                                server.host.phone_control_changed(&device.id, hello.enabled);
                            }
                            json!({"event":"connection:control","payload":{"enabled":server.device_control.enabled(&device.id),"phoneControlVersion":hello.version}})
                        } else {
                            match serde_json::from_str::<RpcRequest>(&text) {
                                Ok(input) if input.command.is_audio() => {
                                    let result = match input.command.validate() {
                                        Ok(()) => server.host.execute(&device.id, input.command).await,
                                        Err(error) => Err(error),
                                    };
                                    match result {
                                        Ok(_) => json!({"event":"connection:ack","payload":{"id":input.id}}),
                                        Err(error) => json!({"event":"connection:input-error","payload":{"id":input.id,"message":error}}),
                                    }
                                }
                                _ => json!({"event":"connection:input-error","payload":{"message":"Only bounded Live audio is accepted on the event channel"}}),
                            }
                        };
                        Message::Text(value.to_string().into())
                    }
                    Message::Ping(bytes) => Message::Pong(bytes),
                    Message::Pong(_) => continue,
                    _ => break,
                };
                if replies.send(response).await.is_err() { break; }
            }
        };
        let write = async {
            let mut heartbeat = tokio::time::interval(Duration::from_secs(5));
            heartbeat.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                let next = tokio::select! {
                    response = responses.recv() => match response { Some(message) => message, None => break },
                    event = events.recv() => match event {
                        Ok(event) if event.owner.as_deref().is_none_or(|owner| owner == device.id) => Message::Text(event.text.clone()),
                        Ok(_) => continue,
                        Err(broadcast::error::RecvError::Lagged(_)) => Message::Text(r#"{"event":"connection:resync","payload":{}}"#.into()),
                        Err(_) => break,
                    },
                    control = control_messages.recv() => match control {
                        Some(message) => Message::Text(message.to_string().into()), None => break,
                    },
                    _ = heartbeat.tick() => Message::Text(r#"{"event":"connection:heartbeat","payload":{}}"#.into()),
                };
                if !matches!(tokio::time::timeout(Duration::from_secs(5), sink.send(next)).await, Ok(Ok(()))) { break; }
            }
        };
        tokio::select! {
            biased;
            _ = server.shutdown.cancelled() => {},
            _ = server.revoked(&device.id) => {},
            _ = read => {},
            _ = write => {},
        }

    }
    server.device_control.detach(&device.id, &control_session);
    if !server
        .auth
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .has_device(&device.id)
    {
        let _ = tokio::time::timeout(
            Duration::from_secs(1),
            sink.send(Message::Close(Some(CloseFrame {
                code: close_code::POLICY,
                reason: "Device was revoked".into(),
            }))),
        )
        .await;
    }
    let (generation, last_connection) = {
        let mut connections = server.connections.lock().unwrap_or_else(|e| e.into_inner());
        let entry = connections.entry(device.id.clone()).or_default();
        entry.0 = entry.0.saturating_sub(1);
        entry.1 += 1;
        (entry.1, entry.0 == 0)
    };
    if last_connection {
        server.host.connection_changed(&device.id, false).await;
    }
    // Network changes are allowed to reconnect without destroying an active Live session.
    tokio::spawn(async move {
        tokio::select! {_=server.shutdown.cancelled()=>{},_=tokio::time::sleep(RECONNECT_GRACE)=>{}}
        if server
            .connections
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&device.id)
            .is_some_and(|entry| entry.0 == 0 && entry.1 == generation)
        {
            server.host.disconnected(&device.id).await;
        }
    });
}
async fn asset(State(server): State<Arc<RemoteServer>>, request: Request) -> Response {
    let path = request.uri().path();
    let target = if matches!(path, "/" | "/phone.html") {
        "phone.html"
    } else if path.starts_with("/assets/")
        && !path.contains('%')
        && !path.contains("..")
        && !path.contains('\\')
    {
        &path[1..]
    } else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let target = target.to_owned();
    let host = server.host.clone();
    match tokio::task::spawn_blocking(move || host.asset(&target)).await {
        Ok(Some(asset)) => Response::builder()
            .header(header::CONTENT_TYPE, asset.mime_type)
            .body(Body::from(asset.bytes))
            .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response()),
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}
