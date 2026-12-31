use super::*;

pub async fn run_desktop_agent_turn(request: DesktopAgentTurnRequest) -> DesktopAgentTurnOutcome {
    let DesktopAgentTurnRequest {
        backend,
        advisors,
        dependencies,
        executor_config,
        cancel_token,
        steering_rx,
        steering_readiness,
        approval_runtime,
        summarization_provider,
        tool_visual_interpreter,
        history,
        user_parts,
        db,
        conversation_id,
        turn_id,
        assistant_sort_order,
        runtime,
        stream,
    } = request;

    let approval_cb = build_desktop_approval_callback(DesktopApprovalCallbackInput {
        db: Arc::clone(&db),
        task_run_id: stream.task_run_id.clone(),
        approval_runtime,
        cancellation: cancel_token.clone(),
        desktop_stop: nexa_core::tools::computer_use_tool::desktop_session_stop_token(
            Some(&conversation_id),
            Some(&turn_id),
        ),
    });

    let (events_tx, events_rx) = mpsc::channel::<AgentEvent>(64);
    if let Some(runtime) = dependencies.delegation_runtime.as_ref() {
        runtime.set_execution_services(
            approval_cb.clone(),
            tool_visual_interpreter.clone(),
            events_tx.downgrade(),
        );
    }
    let advisors = advisors.map(|group| {
        let events = events_tx.downgrade();
        let run_id = stream.task_run_id.clone();
        let native = matches!(&backend, DesktopAgentBackend::Runtime { .. });
        let db = db.clone();
        let conversation = conversation_id.clone();
        let turn = turn_id.clone();
        let cancel = cancel_token.clone();
        // Never publish a running row unless the same channel can also
        // deliver its terminal state during a burst of tool events.
        let terminal_slots = std::sync::Mutex::new(
            HashMap::<String, mpsc::OwnedPermit<AgentEvent>>::new(),
        );
        group.with_progress(move |progress| {
            use nexa_core::mixture_of_agents::MoaProgress;
            let (code, content, review) = match progress {
                MoaProgress::Started(review) => (
                    "moa_review_started",
                    format!("Consulting {} advisors", review.receipts.len()),
                    review,
                ),
                MoaProgress::Settled {
                    review,
                    slot,
                    usage,
                    accepted,
                } => {
                    // API actors include advisor usage in the virtual provider.
                    // Native actors only report their own usage.
                    if native {
                        if let Err(error) = crate::agent_runtime::advisor::record_usage(
                            &db,
                            &conversation,
                            &turn,
                            &cancel,
                            slot,
                            usage,
                            accepted,
                        ) {
                            warn!("Could not record advisor usage: {error}");
                        }
                    }
                    let status = if accepted { "complete" } else { "unavailable" };
                    (
                        "moa_review_settled",
                        format!("Advisor {} {status}", slot.id),
                        review,
                    )
                }
                MoaProgress::Finished {
                    accepted,
                    timed_out,
                    review,
                } => {
                    use nexa_core::task_timeline::{TaskTimelineEvent, TaskTimelineEventKind};
                    let cancelled = review.receipts.iter().any(|receipt| {
                        receipt.status == nexa_core::mixture_of_agents::AdvisorStatus::Cancelled
                    });
                    let status = if cancelled {
                        "cancelled"
                    } else if accepted == 0 {
                        "failed"
                    } else if accepted < review.receipts.len() {
                        "partial"
                    } else {
                        "completed"
                    };
                    let event = TaskTimelineEvent::new(
                        TaskTimelineEventKind::AdvisorReview,
                        &format!("Advisor review · {accepted}/{}", review.receipts.len()),
                        Some(status),
                        Some(&serde_json::json!(review)),
                    );
                    if let Err(error) = nexa_core::task_run::AgentTaskRuntime::new(&db)
                        .record_timeline_event(&run_id, &event)
                    {
                        warn!("Could not record advisor review: {error}");
                    }
                    if native {
                        // ACP has a single pre-prompt pass and no API agent trace builder.
                        let append = || -> Result<(), CoreError> {
                            let mut trace = db.get_conversation_turn(&turn)?.trace
                                .unwrap_or_else(|| serde_json::json!({"kind":"turnTrace","items":[]}));
                            if let Some(items) = trace["items"].as_array_mut() {
                                items.push(serde_json::json!({
                                    "kind":"status","text":"Advisor review","tone":"muted",
                                    "displayKind":"status","visibility":"user","advisorReview":review
                                }));
                                db.update_conversation_turn_trace(&turn, Some(&trace))?;
                            }
                            Ok(())
                        };
                        if let Err(error) = append() {
                            warn!("Could not persist ACP advisor review: {error}");
                        }
                    }
                    let content = if cancelled {
                        "Advisor review interrupted".into()
                    } else if accepted == 0 {
                        "No usable reviews. Continuing with the main model.".into()
                    } else {
                        let suffix = if timed_out { " (deadline reached)" } else { "" };
                        format!("Continuing with {accepted} advisor replies{suffix}")
                    };
                    ("moa_review_finished", content, review)
                }
            };
            if let Some(events) = events.upgrade() {
                let event = AgentEvent::AdvisorReview {
                    code: code.into(),
                    content,
                    review: review.clone(),
                };
                let mut slots = terminal_slots.lock().unwrap_or_else(|e| e.into_inner());
                if code == "moa_review_finished" {
                    if let Some(permit) = slots.remove(&review.review_id) {
                        permit.send(event);
                        return;
                    }
                } else if !slots.contains_key(&review.review_id) {
                    let Ok(permit) = events.clone().try_reserve_owned() else {
                        return;
                    };
                    slots.insert(review.review_id.clone(), permit);
                }
                drop(slots);
                if let Err(error) = events.try_send(event) {
                    warn!("Could not publish advisor progress: {error}");
                }
            }
        })
    });
    let event_forwarder = AgentStreamForwarder::new(
        conversation_id.clone(),
        stream.task_run_id.clone(),
        turn_id.clone(),
        stream.event_seq.as_ref().clone(),
        stream.launch_started,
    )
    .run(events_rx);

    let bar_control =
        executor_config.nexa_mode_control() && conversation_id.starts_with("fast-control-");
    let run_cancel = cancel_token.clone();
    let run_conversation = conversation_id.clone();
    let run_turn = turn_id.clone();
    let run_future: std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Message, CoreError>> + Send>,
    > = match backend {
        DesktopAgentBackend::Nexa(provider) => Box::pin(async move {
            let activity = nexa_core::activity::ActivityRuntime::with_database((*db).clone())?;
            let provider: Box<dyn LlmProvider> = match advisors {
                Some(group) => Box::new(nexa_core::mixture_of_agents::MoaProvider::from_group(
                    Arc::from(provider),
                    group,
                )),
                None => provider,
            };
            let mut executor = AgentExecutor::new(provider, dependencies.tools, executor_config)
                .with_activity_runtime(activity)
                .with_cancel_token(run_cancel)
                .with_steering_receiver(steering_rx)
                .with_approval_callback(approval_cb)
                .with_tool_visual_interpreter(tool_visual_interpreter)
                .with_skills_override(dependencies.selected_skills)
                .with_auto_loaded_skills_override(dependencies.auto_loaded_skills);
            if let Some(provider) = summarization_provider {
                executor = executor.with_summarization_provider(provider);
            }
            executor
                .run(
                    history,
                    user_parts,
                    db.as_ref(),
                    Some(&run_conversation),
                    Some(&run_turn),
                    events_tx,
                    assistant_sort_order,
                )
                .await
        }),
        DesktopAgentBackend::Runtime { kind, external } => Box::pin(crate::agent_runtime::run(
            crate::agent_runtime::AgentRuntimeTurnRequest {
                kind,
                advisors,
                external,
                config: executor_config,
                dependencies,
                db,
                conversation_id: run_conversation,
                turn_id: run_turn,
                tool_scope: None,
                usage_owner: None,
                next_sort_order: assistant_sort_order,
                history,
                user_parts,
                events: events_tx,
                cancellation: run_cancel,
                steering: steering_rx,
                steering_readiness,
                approval: approval_cb,
                visual_interpreter: tool_visual_interpreter,
            },
        )),
    };

    // The same run owns its driver and ordered publication consumer. Renderer
    // navigation cannot replace either backend or replay the user request.
    let run_driver = async {
        let mut run_future = run_future;
        let mut turn_timeout = (runtime.timeout_secs > 0).then(|| {
            Box::pin(tokio::time::sleep(Duration::from_secs(
                runtime.timeout_secs,
            )))
        });
        let mut keepalive =
            tokio::time::interval(Duration::from_secs(runtime.keepalive_interval_secs.max(1)));
        keepalive.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        keepalive.tick().await;

        let stop_pair = nexa_core::tools::computer_use_tool::wait_for_desktop_stop_gesture();
        tokio::pin!(stop_pair);
        let (result, timed_out) = loop {
            tokio::select! {
                biased;
                run_result = &mut run_future => break (Some(run_result), false),
                _ = &mut stop_pair, if bar_control && !cancel_token.is_cancelled() => {
                    nexa_core::tools::computer_use_tool::stop_desktop_session(&conversation_id,&turn_id);
                    cancel_token.cancel();
                }
                _ = async {
                    if let Some(timeout) = turn_timeout.as_mut() {
                        timeout.as_mut().await;
                    } else {
                        std::future::pending::<()>().await;
                    }
                } => break (None, true),
                _ = keepalive.tick() => {
                    emit_main_window_event(
                        &stream.app_handle,
                        "agent://heartbeat",
                        &serde_json::json!({
                            "conversationId": conversation_id,
                            "runId": stream.task_run_id,
                            "turnId": turn_id,
                            "durableHighWater": stream.event_seq.durable_high_water(),
                        }),
                    );
                }
            }
        };

        if timed_out {
            let _ = stream
                .event_seq
                .submit_wait(AgentRunEvent::terminal_error(
                    &stream.task_run_id,
                    Some(&turn_id),
                    0,
                    "Agent execution timed out.",
                    "timed_out",
                    Some(&serde_json::json!({ "reason": "agent_timeout" })),
                ))
                .await;
            cancel_token.cancel();
            // Drive cooperative cancellation to its tool/model boundary before
            // dropping the executor. Browser receipt guards then persist an
            // uncertain terminal, while computer workers retain ownership and
            // finish their worker-owned receipts independently.
            let _ = tokio::time::timeout(Duration::from_secs(5), &mut run_future).await;
        }

        drop(run_future);
        drop(turn_timeout);
        (result, timed_out)
    };

    let ((mut result, timed_out), ()) = tokio::join!(run_driver, event_forwarder);
    // The producer and publication consumer have both stopped. Reuse the
    // existing atomic pause/checkpoint boundary; no second recovery engine or
    // terminal error may race this resumable state.
    if let Some(reason) = result
        .as_ref()
        .and_then(|result| result.as_ref().err())
        .and_then(CoreError::recovery_checkpoint_reason)
    {
        if let Err(error) = stream
            .event_seq
            .pause_with_checkpoint(&turn_id, reason)
            .await
        {
            result = Some(Err(CoreError::Internal(format!(
                "Could not preserve interrupted task: {error}"
            ))));
        }
    }

    DesktopAgentTurnOutcome { result, timed_out }
}
