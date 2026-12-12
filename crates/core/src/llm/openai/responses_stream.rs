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
use tokio::time::Instant;

async fn dispatch_responses_sse_data(
    data_lines: &mut Vec<String>,
    tx: &mpsc::Sender<ProviderStreamEvent>,
    projection: &mut ResponsesAssembler,
    dialect: NativeSearchDialect,
    capability: NativeWebSearchCapability,
    last_progress: &mut Option<Instant>,
) -> Result<bool, CoreError> {
    if data_lines.is_empty() {
        return Ok(false);
    }
    let payload = if data_lines.len() == 1 {
        data_lines.pop().unwrap_or_default()
    } else {
        let joined = data_lines.join("\n");
        data_lines.clear();
        joined
    };
    let data = payload.trim();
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
    drop(payload);
    // Some native items, including encrypted reasoning, only enter replay
    // state. They still count as progress even without a visible delta.
    let native_item = value["type"] == "response.output_item.done";
    let events = project_responses_stream_event(value, projection, dialect, capability)?;
    let advanced = native_item || !events.is_empty();
    for event in events {
        if tx.send(event).await.is_err() {
            return Ok(true);
        }
    }
    if advanced && last_progress.is_some() {
        *last_progress = Some(Instant::now());
    }
    Ok(projection.terminal_seen)
}

pub(super) async fn parse_responses_sse_stream(
    mut byte_stream: impl futures::Stream<Item = Result<bytes::Bytes, reqwest::Error>> + Unpin,
    tx: mpsc::Sender<ProviderStreamEvent>,
    dialect: NativeSearchDialect,
    capability: NativeWebSearchCapability,
    stream_idle_timeout: Duration,
    persistent: bool,
    mut projection: ResponsesAssembler,
) -> Result<(), CoreError> {
    let mut buffer = Vec::new();
    let mut data_lines = Vec::new();

    // An active step may finish after the provider's 24h cutoff. Keep
    // receiving progress, but never let heartbeats alone sustain a dead job.
    let mut last_progress = persistent.then(Instant::now);
    let max_silence = super::PERSISTENT_IDLE.max(stream_idle_timeout);
    loop {
        let read = next_stream_item_with_idle_timeout(
            &mut byte_stream,
            stream_idle_timeout,
            "Responses SSE stream",
        );
        let next = if let Some(at) = last_progress.and_then(|t| t.checked_add(max_silence)) {
            tokio::select! {
                biased;
                _ = tokio::time::sleep_until(at) => return Err(CoreError::TransientLlm(format!(
                    "Persistent Responses stream made no progress for {}s", max_silence.as_secs()
                ))),
                next = read => next?,
            }
        } else {
            read.await?
        };
        let Some(chunk_result) = next else { break };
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
                    &mut last_progress,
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
    if dispatch_responses_sse_data(
        &mut data_lines,
        &tx,
        &mut projection,
        dialect,
        capability,
        &mut last_progress,
    )
    .await?
        || projection.terminal_seen
    {
        return Ok(());
    }
    Err(CoreError::StreamIncomplete(
        "Responses stream ended without a terminal response event".to_string(),
    ))
}
