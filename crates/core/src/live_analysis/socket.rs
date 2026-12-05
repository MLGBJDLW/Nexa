use reqwest::{header, Client, StatusCode};
use std::time::Duration;
use tokio_tungstenite::{
    tungstenite::{
        handshake::derive_accept_key,
        http::Request,
        protocol::{Role, WebSocketConfig},
    },
    WebSocketStream,
};

use super::NativeLiveConfig;

pub(super) type Socket = WebSocketStream<reqwest::Upgraded>;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);

pub(super) fn client_builder() -> reqwest::ClientBuilder {
    // A Live connection carries the selected account's credential. Keep the
    // provider's proxy/TLS configuration and bind the upgrade to that origin.
    crate::llm::transport::base_client_builder(CONNECT_TIMEOUT)
        .http1_only()
        .redirect(reqwest::redirect::Policy::none())
}

pub(super) async fn connect(config: &NativeLiveConfig) -> Result<Socket, String> {
    let request = config.request()?;
    let client = client_builder()
        .build()
        .map_err(|_| "Unable to initialize the Live network client")?;
    tokio::time::timeout(CONNECT_TIMEOUT, upgrade(&client, request))
        .await
        .map_err(|_| {
            "The Live WebSocket connection timed out. Check the network and system proxy."
        })?
        .map_err(|error| config.safe_error(&error))
}

pub(super) async fn upgrade(client: &Client, request: Request<()>) -> Result<Socket, String> {
    let (parts, ()) = request.into_parts();
    let mut url =
        reqwest::Url::parse(&parts.uri.to_string()).map_err(|_| "Invalid Live WebSocket URL")?;
    let scheme = match url.scheme() {
        "wss" => "https",
        "ws" => "http",
        _ => return Err("Invalid Live WebSocket scheme".into()),
    };
    url.set_scheme(scheme)
        .map_err(|_| "Invalid Live WebSocket URL")?;
    let key = parts
        .headers
        .get(header::SEC_WEBSOCKET_KEY)
        .ok_or("Missing WebSocket handshake key")?;
    let expected = derive_accept_key(key.as_bytes());
    let mut response = client
        .get(url)
        .headers(parts.headers)
        .send()
        .await
        .map_err(|error| {
            let detail = crate::llm::transport::describe_http_error(&error.without_url());
            format!("Live WebSocket connection failed. {detail}")
        })?;
    let status = response.status();
    if status != StatusCode::SWITCHING_PROTOCOLS {
        let hint = match status.as_u16() {
            401 | 403 => "Check the API key and this account's Live API access.",
            404 => "Check the selected Live endpoint and model availability.",
            407 => "Check the system proxy credentials.",
            429 => "Check the account's Live quota and retry later.",
            _ => "Check that the endpoint and proxy allow WebSocket upgrades.",
        };
        // Some providers return their actionable reason in a small JSON error.
        let mut body = Vec::new();
        let _ = tokio::time::timeout(Duration::from_secs(1), async {
            while let Ok(Some(chunk)) = response.chunk().await {
                if body.len() + chunk.len() > 4096 {
                    break;
                }
                body.extend_from_slice(&chunk);
            }
        })
        .await;
        let message = serde_json::from_slice::<serde_json::Value>(&body).ok();
        let reason = message
            .as_ref()
            .and_then(|v| v.pointer("/error/message"))
            .and_then(|v| v.as_str());
        return Err(format!(
            "Live WebSocket upgrade returned HTTP {status}. {}",
            reason.unwrap_or(hint)
        ));
    }

    let headers = response.headers();
    let has_token = |name: header::HeaderName, token: &str| {
        headers
            .get_all(name)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .flat_map(|v| v.split(','))
            .any(|v| v.trim().eq_ignore_ascii_case(token))
    };
    if !has_token(header::CONNECTION, "upgrade")
        || !has_token(header::UPGRADE, "websocket")
        || headers
            .get(header::SEC_WEBSOCKET_ACCEPT)
            .map(|v| v.as_bytes())
            != Some(expected.as_bytes())
        || headers.contains_key(header::SEC_WEBSOCKET_EXTENSIONS)
        || headers.contains_key(header::SEC_WEBSOCKET_PROTOCOL)
    {
        return Err("The Live endpoint returned an invalid WebSocket handshake.".into());
    }
    let stream = response
        .upgrade()
        .await
        .map_err(|_| "The Live WebSocket upgrade was interrupted")?;
    let limits = WebSocketConfig::default()
        .max_message_size(Some(2 * 1024 * 1024))
        .max_frame_size(Some(2 * 1024 * 1024));
    Ok(WebSocketStream::from_raw_socket(stream, Role::Client, Some(limits)).await)
}
