use super::*;
use nexa_core::workspace::worker::WorkerIsolationMode;
use std::path::{Component, Path, PathBuf};

pub(super) fn configure_batch(args: &mut SpawnSubagentBatchArgs) -> Result<(), CoreError> {
    if args.strategy == BatchStrategy::Parallel {
        return Ok(());
    }
    let invalid = |s: &str| CoreError::InvalidInput(s.into());
    if args.tasks.len() < 2 {
        return Err(invalid(
            "An arena or sharded batch needs at least two workers",
        ));
    }
    if args.strategy == BatchStrategy::Arena
        && (args.batch_goal.is_none()
            || args.tasks.iter().any(|t| !t.depends_on.is_empty())
            || args
                .completion_policy
                .as_deref()
                .is_some_and(|p| p != "all"))
    {
        return Err(invalid("Arena requires a shared batch_goal and independent workers with all-results completion"));
    }
    let mut assigned = Vec::<(usize, PathBuf)>::new();
    for (index, task) in args.tasks.iter_mut().enumerate() {
        if task.route.isolation == Some(WorkerIsolationMode::Inherit) {
            return Err(invalid("Arena and sharded workers need private checkouts. Omit isolation or select a private mode."));
        }
        if task.route.isolation.is_none() && task.route.staged_files.is_empty() {
            task.route.isolation = Some(WorkerIsolationMode::GitWorktree);
        }
        match args.strategy {
            BatchStrategy::Arena => {
                task.task = format!(
                    "{}\n\nCandidate instructions:\n{}",
                    args.batch_goal.as_deref().unwrap_or_default(),
                    task.task
                );
            }
            BatchStrategy::Sharded => {
                if task.route.owned_paths.is_empty() {
                    return Err(invalid("Each shard must declare its owned_paths"));
                }
                for raw in &task.route.owned_paths {
                    let path = Path::new(raw);
                    if raw.is_empty() || raw.contains(['\\',':']) || !path.components().all(|c| matches!(c,Component::Normal(name) if !name.eq_ignore_ascii_case(".git"))) {
                        return Err(invalid("Shard ownership requires relative file or directory paths with forward slashes"));
                    }
                    // Reject aliases across case-sensitive and case-insensitive host filesystems.
                    let key = PathBuf::from(raw.to_lowercase());
                    if assigned.iter().any(|(owner, p)| {
                        *owner != index && (key.starts_with(p) || p.starts_with(&key))
                    }) {
                        return Err(invalid("Two shards claim overlapping paths"));
                    }
                    assigned.push((index, key));
                }
                task.task.push_str(&format!(
                    "\n\nOnly change these assigned paths: {}",
                    task.route.owned_paths.join(", ")
                ));
            }
            BatchStrategy::Parallel => unreachable!(),
        }
    }
    Ok(())
}

pub(super) fn candidate_review(
    capture: &EventCapture,
    started: Instant,
    provider: ProviderType,
    required_checks: &[String],
) -> nexa_core::workspace::worker::review::CandidateReview {
    use nexa_core::workspace::worker::review::{CandidateCheck, CandidateReview};
    let (cost, currency, _) = nexa_core::usage_analytics::usage_cost_metadata(Some(provider));
    let completed = capture
        .tool_events
        .iter()
        .filter(|event| event["phase"] == "runCompleted")
        .map(|event| &event["run"])
        .collect::<Vec<_>>();
    let last_write = completed
        .iter()
        .rposition(|run| match run["toolName"].as_str() {
            Some("edit_file" | "create_file") => true,
            Some("office_artifact") => run["arguments"]
                .as_str()
                .and_then(|v| serde_json::from_str::<serde_json::Value>(v).ok())
                .is_some_and(|v| matches!(v["action"].as_str(), Some("execute" | "decide"))),
            Some("run_shell") => nexa_core::workflow_ir::WorkflowIr::command_verification_receipt(
                false,
                run.get("artifacts"),
            )
            .is_none(),
            _ => false,
        });
    let checks = completed
        .into_iter()
        .enumerate()
        .filter_map(|(index, run)| {
            let tool = run["toolName"].as_str()?;
            if !matches!(tool, "run_shell" | "office_artifact") || run["providerExecuted"] == true {
                return None;
            }
            let status = if run["isError"] == true {
                "failed"
            } else {
                run["status"].as_str()?
            };
            let (gates, status) = if tool == "run_shell" {
                let (gates, passed, _) =
                    nexa_core::workflow_ir::WorkflowIr::command_verification_receipt(
                        status != "completed",
                        run.get("artifacts"),
                    )?;
                (
                    gates.into_iter().map(str::to_owned).collect(),
                    if passed { "completed" } else { "failed" },
                )
            } else {
                let arguments =
                    serde_json::from_str::<serde_json::Value>(run["arguments"].as_str()?).ok()?;
                if arguments["action"] != "assess" {
                    return None;
                }
                let assessment = &run["artifacts"];
                let ready = status == "completed"
                    && assessment["ready"] == true
                    && assessment["blockers"].as_array().is_none_or(Vec::is_empty);
                (
                    vec!["office".to_string()],
                    if ready { "completed" } else { "failed" },
                )
            };
            Some(CandidateCheck {
                detail: None,
                tool: tool.into(),
                gates,
                status: if last_write.is_some_and(|write| index < write) {
                    "stale"
                } else {
                    status
                }
                .into(),
                duration_ms: run["durationMs"].as_u64(),
            })
        })
        .collect();
    CandidateReview {
        duration_ms: instant_elapsed_ms(started),
        total_tokens: (capture.usage_total.total_tokens > 0)
            .then_some(capture.usage_total.total_tokens),
        estimated_cost_micros: cost,
        currency: currency.map(str::to_owned),
        checks,
        required_checks: required_checks.to_vec(),
        ..Default::default()
    }
}

pub(super) async fn judge_arena(
    runtime: &DelegationRuntime,
    runs: &[SubagentRunArtifact],
    goal: Option<&str>,
    context: nexa_core::tools::ToolExecutionContext<'_>,
) -> serde_json::Value {
    let candidates = runs.iter().filter(|r| !r.is_error).map(|run| {
        let receipts: Vec<_> = run.tool_events.iter().filter(|e| e["phase"] == "runCompleted" && matches!(e["run"]["toolName"].as_str(),Some("run_shell" | "office_artifact"))).map(|e| {
            let r = &e["run"];
            serde_json::json!({"tool":r["toolName"],"status":r["status"],"isError":r["isError"],"durationMs":r["durationMs"],"output":r["content"].as_str().map(|s| truncate_excerpt(s,2000))})
        }).collect();
        serde_json::json!({"id":run.id,"label":run.name,"result":run.result,
            "evidenceSummary":serde_json::json!({"diffStat":run.candidate.as_ref().map(|c| &c.summary),"usage":run.usage_total,"receipts":receipts}).to_string()})
    }).collect::<Vec<_>>();
    if candidates.len() < 2 {
        return serde_json::json!({"status":"insufficient_candidates"});
    }
    if !context
        .tool_registry
        .is_some_and(|registry| registry.contains("judge_subagent_results"))
    {
        return serde_json::json!({"status":"judge_unavailable"});
    }
    let arguments = serde_json::json!({"task":goal,"candidates":candidates,"decision_mode":"single_best","rubric":["Compare correctness and evidence from actual checks; identify unverified claims."]}).to_string();
    let judge = JudgeSubagentResultsTool::from_runtime(runtime.clone());
    let call_id = format!("{}:judge", context.call_id);
    let result = judge
        .execute(nexa_core::tools::ToolExecutionContext {
            call_id: &call_id,
            arguments: &arguments,
            ..context
        })
        .await;
    match result {
        Ok(result) if !result.is_error => {
            let detail = result.artifacts.unwrap_or_default();
            serde_json::json!({"status":"reviewed","summary":result.content,"winnerIds":detail["winnerIds"],
                "verdict":detail["verdict"],"rationale":detail["rationale"],"confidence":detail["confidence"]})
        }
        Ok(result) => serde_json::json!({"status":"failed","message":result.content}),
        Err(error) => serde_json::json!({"status":"failed","message":error.to_string()}),
    }
}
