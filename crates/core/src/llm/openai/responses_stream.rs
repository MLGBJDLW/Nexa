//! Read Responses SSE events and verify their terminal response before closing the stream.
use super::{project_responses_stream_event, ResponsesAssembler};
use crate::error::CoreError;
use crate::llm::{
    native_search::NativeSearchDialect, next_stream_item_with_idle_timeout,
    streaming::push_sse_chunk, transport, ProviderStreamEvent,
};
use crate::model_catalog::NativeWebSearchCapability;
use std::time::Duration;
use tokio::sync::mpsc;

async fn dispatch_responses_sse_data(
    data_lines: &mut Vec<String>,
    tx: &mpsc::Sender<ProviderStreamEvent>,
    projection: &mut ResponsesAssembler,
    dialect: NativeSearchDialect,
    capability: NativeWebSearchCapability,
) -> Result<bool, CoreError> {
    if data_lines.is_empty() {
        return Ok(false);
    }
    let data = data_lines.join("\n");
    data_lines.clear();
    let data = data.trim();
    if data == "[DONE]" {
        return if projection.terminal_seen {
            Ok(true)
        } else {
            Err(CoreError::StreamIncomplete(
                "Responses stream ended before a terminal response event".to_string(),
            ))
        };
    }
    let value = serde_json::from_str::<serde_json::Value>(data)
        .map_err(|error| CoreError::Llm(format!("Responses SSE JSON parse error: {error}")))?;
    let events = project_responses_stream_event(value, projection, dialect, capability)?;
    for event in events {
        if tx.send(event).await.is_err() {
            return Ok(true);
        }
    }
    Ok(projection.terminal_seen)
}

pub(super) async fn parse_responses_sse_stream(
    response: reqwest::Response,
    tx: mpsc::Sender<ProviderStreamEvent>,
    dialect: NativeSearchDialect,
    capability: NativeWebSearchCapability,
    stream_idle_timeout: Duration,
    mut projection: ResponsesAssembler,
) -> Result<(), CoreError> {
    let mut byte_stream = response.bytes_stream();
    let mut buffer = Vec::new();
    let mut data_lines = Vec::new();

    while let Some(chunk_result) = next_stream_item_with_idle_timeout(
        &mut byte_stream,
        stream_idle_timeout,
        "Responses SSE stream",
    )
    .await?
    {
        let chunk = chunk_result.map_err(|error| {
            let message = transport::describe_http_error(&error);
            if transport::is_retriable_http_error(&error) {
                CoreError::TransientLlm(format!("Responses stream interrupted: {message}"))
            } else {
                CoreError::Llm(format!("Responses stream read error: {message}"))
            }
        })?;
        for line in push_sse_chunk(&mut buffer, &chunk) {
            if line.is_empty() {
                if dispatch_responses_sse_data(
                    &mut data_lines,
                    &tx,
                    &mut projection,
                    dialect,
                    capability,
                )
                .await?
                {
                    return Ok(());
                }
                continue;
            }
            if let Some(data) = line
                .strip_prefix("data: ")
                .or_else(|| line.strip_prefix("data:"))
            {
                data_lines.push(data.to_string());
            }
        }
    }

    if !buffer.is_empty() {
        let line = String::from_utf8_lossy(&buffer);
        if let Some(data) = line
            .strip_prefix("data: ")
            .or_else(|| line.strip_prefix("data:"))
        {
            data_lines.push(data.to_string());
        }
    }
    if dispatch_responses_sse_data(&mut data_lines, &tx, &mut projection, dialect, capability)
        .await?
        || projection.terminal_seen
    {
        return Ok(());
    }
    Err(CoreError::StreamIncomplete(
        "Responses stream ended without a terminal response event".to_string(),
    ))
}
