//! RunShellTool — execute argv-style commands with a configurable shell access
//! policy.
//!
//! The model-facing contract and validation constants live in
//! `run_shell_contract`; this module implements that contract. Keep any rule
//! that affects prompts, schema, recoverable errors, or validation in the
//! contract module first, then consume it here.

mod environment;
mod file_tracking;
mod native_fs;
mod parser;
mod policy;
mod shell_adapter;
mod tool_impl;
use crate::shell_environment::wsl_process;

pub(crate) use tool_impl::observe_managed_service;
pub use tool_impl::{
    managed_loopback_permits, ManagedLoopbackPermit, ManagedLoopbackPermitIssuer, RunShellTool,
};

/// Keep the cursor, exit result and complete text close together for the model.
/// The UI retains the individual events and their ordering in the artifact.
pub(super) fn observation_content(
    observation: &crate::activity::ActivityObservation,
    after_seq: u64,
) -> String {
    use crate::activity::ActivityEventKind;
    let mut stdout = shell_adapter::OutputBuffer::default();
    let mut stderr = shell_adapter::OutputBuffer::default();
    let mut metadata = Vec::new();
    for event in &observation.events {
        let buffer = match event.kind {
            ActivityEventKind::StdoutChunk => &mut stdout,
            ActivityEventKind::StderrChunk => &mut stderr,
            ActivityEventKind::CommandStarted | ActivityEventKind::Started => continue,
            _ => {
                metadata.push(&event.payload);
                continue;
            }
        };
        if let Some(data) = event.payload["data"].as_str() {
            buffer.append(data);
        }
    }
    let mut text = serde_json::json!({
        "activityId": observation.record.activity_id,
        "state": observation.record.state,
        "cursor": observation.cursor,
        "timedOut": observation.timed_out,
        "historyTruncated": observation.events.first().is_some_and(|e| e.seq > after_seq.saturating_add(1)),
        "events": metadata,
    }).to_string();
    for (name, buffer) in [("stdout", stdout), ("stderr", stderr)] {
        let (output, _) = buffer.snapshot();
        if !output.is_empty() {
            text.push_str(&format!("\n── {name} ──\n{output}"));
        }
    }
    text
}

pub(crate) async fn execute_tracked_command<R: Send + 'static>(
    paths: Vec<std::path::PathBuf>,
    cwd: std::path::PathBuf,
    scope: Option<crate::turn_file_changes::FileChangeScope>,
    call_id: String,
    cancel: tokio_util::sync::CancellationToken,
    work: impl std::future::Future<Output = Result<R, crate::error::CoreError>> + Send + 'static,
) -> Result<R, crate::error::CoreError> {
    file_tracking::execute_tracked_native(paths, cwd, scope, call_id, cancel, work)
        .await
        .map(|(value, _)| value)
}

pub(crate) fn uses_managed_background(parsed_args: &serde_json::Value) -> bool {
    let Ok(parsed) = serde_json::from_value::<parser::RunShellArgs>(parsed_args.clone()) else {
        return false;
    };
    if !parsed
        .service_action
        .as_deref()
        .unwrap_or("run")
        .trim()
        .eq_ignore_ascii_case("run")
    {
        return false;
    }
    if parsed.isolation_sandbox.is_some() || parsed.mode.as_deref() == Some("sync") {
        return false;
    }
    if parsed.stdin.is_some() && parsed.mode.as_deref() != Some("async") {
        return false;
    }
    if let Some(program) = parsed.program.as_deref() {
        return !native_fs::is_native_filesystem_program(program);
    }
    parsed.command.as_deref().is_some_and(|command| {
        shell_adapter::parse_shell_selector(parsed.shell.as_ref())
            .ok()
            .flatten()
            .is_some()
            || parser::split_simple_command_string(command).map_or(true, |parts| {
                parts
                    .first()
                    .is_some_and(|program| !native_fs::is_native_filesystem_program(program))
            })
    })
}

#[cfg(test)]
use std::path::{Path, PathBuf};

#[cfg(test)]
use std::time::{Duration, Instant};

#[cfg(test)]
use super::run_shell_contract::{DEFAULT_TIMEOUT_SECS, MAX_OUTPUT_BYTES, MAX_STDIN_BYTES};
#[cfg(test)]
use super::Tool;
#[cfg(test)]
use crate::app_settings::ShellAccessMode;
#[cfg(test)]
use crate::execution_environment::{ExecutionDecisionKind, ExecutionEnvironment, ExecutionRequest};
#[cfg(test)]
use crate::models::Source;
#[cfg(test)]
use environment::LocalRunShellExecutionEnvironment;
#[cfg(test)]
use native_fs::execute_native_filesystem;
#[cfg(test)]
use parser::parse_run_shell_args;
#[cfg(test)]
use policy::{
    collect_positional_args, normalize_run_shell_invocation, validate_args, validate_program,
    validate_scoped_args, validate_stdin,
};
#[cfg(test)]
use serde_json::json;
#[cfg(test)]
use shell_adapter::{
    build_env_from, bytes_to_clamped_string, clamp_timeout, execute_inner, format_output,
    resolve_program, spawn_error_message, RunShellOutput,
};
#[cfg(test)]
use tool_impl::{
    belongs_to_conversation, infer_ready_url_from_invocation, looks_like_persistent_service,
    managed_wait_budget_secs,
};

#[cfg(test)]
mod tests;
