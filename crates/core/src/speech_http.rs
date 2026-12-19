//! Shared diagnostics for speech synthesis, voice discovery and transcription.

use std::io::Read;

use crate::error::CoreError;
use crate::llm::transport::{read_provider_error_body, sanitized_error_field};

const MAX_ERROR_BYTES: usize = 16 * 1024;

/// Synthesis and voice discovery treat transport failures as transient.
pub(crate) async fn send(
    request: reqwest::RequestBuilder,
    provider: &str,
    credential: &str,
) -> Result<reqwest::Response, CoreError> {
    let response = request.send().await.map_err(|error| {
        CoreError::TransientLlm(format!(
            "{provider} request failed: {}",
            error.without_url()
        ))
    })?;
    check_response(response, provider, credential).await
}

pub(crate) async fn check_response(
    response: reqwest::Response,
    provider: &str,
    credential: &str,
) -> Result<reqwest::Response, CoreError> {
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    let body = read_provider_error_body(response, MAX_ERROR_BYTES).await;
    Err(provider_error(provider, status, body, credential))
}

pub(crate) fn check_blocking_response(
    response: reqwest::blocking::Response,
    provider: &str,
    credential: &str,
) -> Result<reqwest::blocking::Response, CoreError> {
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    let body = read_blocking_error_body(response);
    Err(provider_error(provider, status, body, credential))
}

fn read_blocking_error_body(response: reqwest::blocking::Response) -> Option<Vec<u8>> {
    if response
        .content_length()
        .is_some_and(|len| len > MAX_ERROR_BYTES as u64)
    {
        return None;
    }
    let mut bytes = Vec::new();
    response
        .take((MAX_ERROR_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() <= MAX_ERROR_BYTES).then_some(bytes)
}

fn provider_error(
    provider: &str,
    status: reqwest::StatusCode,
    body: Option<Vec<u8>>,
    credential: &str,
) -> CoreError {
    // Gateways can echo speech text, audio and headers. Never include an
    // unrecognized body or a prefix, even when a read failed partway through.
    let detail = body
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .and_then(|value| {
            error_detail(
                &value,
                &[
                    "/error/message",
                    "/detail/message",
                    "/base_resp/status_msg",
                    "/message",
                    "/error",
                    "/detail",
                    "/error/code",
                    "/code",
                ],
                credential,
            )
        });
    let mut message = format!("{provider} returned HTTP {status}");
    if let Some(detail) = detail {
        message.push_str(": ");
        message.push_str(&detail);
    }
    CoreError::Llm(message)
}

pub(crate) fn error_detail(
    value: &serde_json::Value,
    paths: &[&str],
    credential: &str,
) -> Option<String> {
    paths.iter().find_map(|path| {
        // A successful HTTP envelope may still contain a large error or a
        // second gateway response inside a message field.
        let raw = value.pointer(path)?.as_str()?;
        if raw.len() > MAX_ERROR_BYTES || raw.trim_start().starts_with(['<', '{', '[']) {
            return None;
        }
        sanitized_error_field(value, &[*path], Some(credential.trim()))
    })
}

#[cfg(test)]
#[tokio::test]
async fn speech_failures_only_show_complete_redacted_messages_in_both_clients() {
    use tokio_tungstenite::tungstenite::http::Response;

    fn response(body: String) -> Response<reqwest::Body> {
        // No Content-Length. Both readers must enforce their own decoded limit.
        let chunks = futures::stream::iter([Ok::<_, std::io::Error>(body.into_bytes())]);
        Response::builder()
            .status(502)
            .body(reqwest::Body::wrap_stream(chunks))
            .unwrap()
    }
    let failure = async |body: String| {
        let asynchronous = check_response(response(body.clone()).into(), "Speech", " fixture-key ")
            .await
            .unwrap_err();
        let blocking = tokio::task::spawn_blocking(move || {
            check_blocking_response(response(body).into(), "Speech", " fixture-key ").unwrap_err()
        })
        .await
        .unwrap();
        let (CoreError::Llm(message), CoreError::Llm(other)) = (asynchronous, blocking) else {
            panic!("expected a speech provider HTTP error")
        };
        assert_eq!(message, other);
        message
    };
    let status = "Speech returned HTTP 502 Bad Gateway";
    let message = failure(serde_json::json!({
        "request": "private audio",
        "detail": {"message": "Voice unavailable for fixture-key https://example.test/file?signature=private"}
    }).to_string()).await;
    assert!(message.starts_with(&format!("{status}: Voice unavailable")));
    assert!(!message.contains("private") && !message.contains("fixture-key"));
    for body in [
        "<html>private audio</html>",
        "private audio",
        r#"{"request":"private audio"}"#,
        r#"{"error":{"message":"private audio"}"#,
        r#"{"message":"<html>private audio</html>"}"#,
        r#"{"message":"{\"request\":\"private audio\"}"}"#,
    ] {
        assert_eq!(failure(body.into()).await, status);
    }
    // A complete JSON prefix padded beyond the limit must also be suppressed.
    let oversized = format!(
        r#"{{"message":"private audio"}}{}"#,
        " ".repeat(MAX_ERROR_BYTES)
    );
    assert_eq!(failure(oversized).await, status);
}
