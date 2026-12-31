#[cfg(test)]
use std::time::Duration;
use std::time::Instant;

use nexa_core::agent::{AgentEvent, StreamBlockChannel, ToolRunStatus};
use nexa_core::agent_run::{AgentRunEvent, AgentRunEventPersistence, AgentRunPhase};
use nexa_core::runtime::{AgentRunEventOutbox, TurnLaunchStage};
use tokio::sync::mpsc;

use crate::agent_stream::{
    agent_event_rotates_stream_blocks, prepare_agent_run_event_for_frontend, PendingStreamDelta,
    StreamBlockEmitter,
};
use crate::agent_task_events::record_internal_agent_run_status_event;
use crate::tool_preview_journal::ToolPreviewJournal;

#[derive(Default)]
struct ControlTimings {
    first_receipt: bool,
    first_delivery: bool,
    first_verified: bool,
}

impl ControlTimings {
    // Host receipt arrival, never the native down/up instant. A view and
    // even a successful tool call do not establish a delivered input.
    fn observe(&mut self, run: &nexa_core::agent::ToolRunItem) -> [Option<&'static str>; 3] {
        if run.provider_executed
            || run.status != ToolRunStatus::Completed
            || run.is_error == Some(true)
            || !matches!(
                run.tool_name.as_str(),
                "computer_use"
                    | "computer_observe"
                    | "computer_control"
                    | "browser_session"
                    | "phone_control"
                    | "nexa_desktop"
            )
        {
            return [None; 3];
        }
        let mut result = [None; 3];
        if !std::mem::replace(&mut self.first_receipt, true) {
            result[0] = Some("first_control_receipt_ms");
        }
        let Some(a) = run.artifacts.as_ref() else {
            return result;
        };
        let d = &a["data"];
        let proof = &d["evidence"];
        if proof["uncertain"] == true
            || d["deliveryStatus"] == "uncertain"
            || a["result"]["actionOutcomeUnknown"] == true
        {
            return result;
        }
        let confirmed = proof["delivery"] == "delivered" && proof["uncertain"] == false;
        let sent = confirmed
            || d["interaction"]["delivery"] == "inputSent"
            || a["interaction"]["delivery"] == "inputSent"
            || a["result"]["actionPerformed"] == true
                && a["result"]["actionOutcomeUnknown"] == false;
        if sent && !std::mem::replace(&mut self.first_delivery, true) {
            result[1] = Some("first_input_receipt_ms");
        }
        if confirmed
            && proof["effectVerified"] == true
            && !std::mem::replace(&mut self.first_verified, true)
        {
            result[2] = Some("first_verified_effect_ms");
        }
        result
    }
}

fn is_current_turn_visual_evidence(run: &nexa_core::agent::ToolRunItem) -> bool {
    run.artifacts.as_ref().is_some_and(|artifacts| {
        artifacts.get("kind").and_then(serde_json::Value::as_str) == Some("toolVisualEvidence")
            && artifacts
                .get("persistence")
                .and_then(serde_json::Value::as_str)
                == Some("currentTurnOnly")
    })
}

pub(crate) struct AgentStreamForwarder {
    conversation_id: String,
    task_run_id: String,
    turn_id: String,
    event_outbox: AgentRunEventOutbox,
    launch_started: Instant,
}

impl AgentStreamForwarder {
    pub(crate) fn new(
        conversation_id: String,
        task_run_id: String,
        turn_id: String,
        event_outbox: AgentRunEventOutbox,
        launch_started: Instant,
    ) -> Self {
        Self {
            conversation_id,
            task_run_id,
            turn_id,
            event_outbox,
            launch_started,
        }
    }

    pub(crate) async fn run(self, mut rx: mpsc::Receiver<AgentEvent>) {
        let mut pending_delta: Option<PendingStreamDelta> = None;
        let mut pending_tool_updates = ToolPreviewJournal::default();
        let mut stream_emitter = StreamBlockEmitter::new(self.event_outbox.clone());
        let mut reasoning_phase_recorded = false;
        let mut generating_phase_recorded = false;
        let mut waiting_for_answer_text = true;
        let mut request_started = false;
        let mut first_decoded_recorded = false;
        let mut provider_connected_recorded = false;
        let mut first_sse_byte_recorded = false;
        let mut first_visible_token_recorded = false;
        let mut control_timings = ControlTimings::default();
        let mut tick = tokio::time::interval(nexa_core::stream_projection::STREAM_FRAME);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        tick.tick().await;

        loop {
            if matches!(&pending_delta, Some(PendingStreamDelta::Text(text) | PendingStreamDelta::Thinking(text) | PendingStreamDelta::Native { text, .. }) if text.len() >= 32 * 1024)
            {
                self.flush_pending(&mut stream_emitter, &mut pending_delta)
                    .await;
            }
            tokio::select! {
                biased;
                _ = tick.tick(), if pending_delta.is_some() || pending_tool_updates.has_pending() => {
                    if !self.event_outbox.is_closed_for_submission() {
                        self.flush_pending(&mut stream_emitter, &mut pending_delta).await;
                        self.flush_tool_preview_events(
                            &stream_emitter,
                            pending_tool_updates.drain_due(Instant::now()),
                        ).await;
                    }
                }
                maybe_event = rx.recv() => {
                    match maybe_event {
                        Some(event) => {
                            if let AgentEvent::ControllerStatus { code, .. } = &event {
                                match code.as_str() {
                                    "model_request_started" => {
                                        self.record_progress_phase("awaiting_model", "Waiting for model").await;
                                        reasoning_phase_recorded = false;
                                        generating_phase_recorded = false;
                                        waiting_for_answer_text = true;
                                        if !request_started {
                                            request_started = true;
                                            self.record_timing("model_request_start_ms").await;
                                        }
                                        continue;
                                    }
                                    "provider_stream_opened" => {
                                        if !provider_connected_recorded {
                                            provider_connected_recorded=true;
                                            self.record_launch_metric(TurnLaunchStage::ProviderConnectMs).await;
                                        }
                                        continue;
                                    }
                                    "provider_event_decoded" => {
                                        if !first_decoded_recorded {
                                            first_decoded_recorded=true;
                                            self.record_timing("first_decoded_event_ms").await;
                                        }
                                        continue;
                                    }
                                    _ => {}
                                }
                            }
                            if matches!(
                                &event,
                                AgentEvent::ControllerStatus { code, .. }
                                    if code == "provider_connected"
                            ) && !provider_connected_recorded {
                                provider_connected_recorded = true;
                                self.record_launch_metric(TurnLaunchStage::ProviderConnectMs).await;
                            } else if provider_connected_recorded
                                && !first_sse_byte_recorded
                                && event_marks_provider_response_byte(&event)
                            {
                                first_sse_byte_recorded = true;
                                self.record_launch_metric(TurnLaunchStage::FirstSseByteMs).await;
                            }

                            if provider_connected_recorded
                                && !first_visible_token_recorded
                                && event_has_visible_token(&event)
                            {
                                first_visible_token_recorded = true;
                                self.record_launch_metric(TurnLaunchStage::FirstVisibleTokenMs).await;
                            }

                            match event {
                                AgentEvent::TextDelta { delta } => {
                                    if delta.is_empty() || self.event_outbox.is_closed_for_submission() {
                                        continue;
                                    }
                                    let first_text = !generating_phase_recorded;
                                    // A provider may emit formatting (e.g. a newline
                                    // or code indentation) as a separate first delta.
                                    // Keep its original bytes and also flush the first
                                    // substantive answer without a presentation tick.
                                    let first_content = waiting_for_answer_text && !delta.trim().is_empty();
                                    if first_text {
                                        generating_phase_recorded = true;
                                        self.record_progress_phase("generating", "Generating answer").await;
                                    }
                                    match &mut pending_delta {
                                        Some(PendingStreamDelta::Text(text)) => text.push_str(&delta),
                                        Some(_) => {
                                            self.flush_pending(&mut stream_emitter, &mut pending_delta).await;
                                            pending_delta = Some(PendingStreamDelta::Text(delta));
                                        }
                                        None => pending_delta = Some(PendingStreamDelta::Text(delta)),
                                    }
                                    if first_text || first_content {
                                        self.flush_pending(&mut stream_emitter, &mut pending_delta).await;
                                    }
                                    if first_content {
                                        waiting_for_answer_text = false;
                                        self.record_timing("first_answer_text_ms").await;
                                    }
                                }
                                AgentEvent::Thinking { content } => {
                                    if content.is_empty() || self.event_outbox.is_closed_for_submission() {
                                        continue;
                                    }
                                    let first_thinking = !reasoning_phase_recorded;
                                    if first_thinking {
                                        reasoning_phase_recorded = true;
                                        self.record_progress_phase("reasoning", "Reasoning").await;
                                    }
                                    match &mut pending_delta {
                                        Some(PendingStreamDelta::Thinking(thinking)) => {
                                            thinking.push_str(&content)
                                        }
                                        Some(_) => {
                                            self.flush_pending(&mut stream_emitter, &mut pending_delta).await;
                                            pending_delta = Some(PendingStreamDelta::Thinking(content));
                                        }
                                        None => pending_delta = Some(PendingStreamDelta::Thinking(content)),
                                    }
                                    if first_thinking {
                                        self.flush_pending(&mut stream_emitter, &mut pending_delta).await;
                                    }
                                }
                                AgentEvent::StreamBlockDelta { block_id, channel, offset, delta } => {
                                    if delta.is_empty() || self.event_outbox.is_closed_for_submission() {
                                        continue;
                                    }
                                    // Preserve native block identities and provider byte offsets.
                                    // A discontinuity is an independent record for replay repair.
                                    if channel == StreamBlockChannel::Answer && offset == 0 {
                                        waiting_for_answer_text = true;
                                    }
                                    let first_answer = channel == StreamBlockChannel::Answer
                                        && waiting_for_answer_text && !delta.trim().is_empty();
                                    if let Some(PendingStreamDelta::Native { id, channel: prior, offset: begin, text }) = &mut pending_delta {
                                        if *id == block_id && *prior == channel
                                            && begin.checked_add(text.len()) == Some(offset)
                                        {
                                            text.push_str(&delta);
                                            if !first_answer { continue; }
                                        } else {
                                            self.flush_pending(&mut stream_emitter, &mut pending_delta).await;
                                        }
                                    } else if pending_delta.is_some() {
                                        self.flush_pending(&mut stream_emitter, &mut pending_delta).await;
                                    }
                                    pending_delta.get_or_insert(PendingStreamDelta::Native {
                                        id: block_id, channel, offset, text: delta,
                                    });
                                    if offset == 0 || first_answer {
                                        self.flush_pending(&mut stream_emitter, &mut pending_delta).await;
                                    }
                                    if first_answer {
                                        waiting_for_answer_text = false;
                                        self.record_timing("first_answer_text_ms").await;
                                    }
                                }
                                AgentEvent::ToolCallPreparing { .. }
                                | AgentEvent::ToolCallArgsDelta { .. }
                                | AgentEvent::ToolCallStart { .. }
                                | AgentEvent::ToolCallProgress { .. }
                                | AgentEvent::ToolCallResult { .. } => {
                                    // ToolRun is the only public tool lifecycle.
                                }
                                AgentEvent::ToolRunUpdated { run }
                                    if run.status == ToolRunStatus::Preparing =>
                                {
                                    if self.event_outbox.is_closed_for_submission() {
                                        continue;
                                    }
                                    self.flush_pending(&mut stream_emitter, &mut pending_delta).await;
                                    pending_tool_updates.queue(
                                        AgentEvent::ToolRunUpdated { run },
                                        Instant::now(),
                                    );
                                }
                                AgentEvent::ToolRunUpdated { run }
                                    if is_current_turn_visual_evidence(&run) =>
                                {
                                    if self.event_outbox.is_closed_for_submission() {
                                        continue;
                                    }
                                    self.flush_pending(&mut stream_emitter, &mut pending_delta).await;
                                    let event = AgentEvent::ToolRunUpdated { run };
                                    let mut run_event = AgentRunEvent::from_agent_event(&event)
                                        .with_context(
                                            Some(&self.task_run_id),
                                            Some(&self.turn_id),
                                            Some(0),
                                        );
                                    drop(event);
                                    run_event.persistence = AgentRunEventPersistence::Ephemeral;
                                    stream_emitter.emit_event(&self.conversation_id, run_event).await;
                                }
                                other => {
                                    self.flush_pending(&mut stream_emitter, &mut pending_delta).await;
                                    if let AgentEvent::ToolRunCompleted { run } = &other {
                                        for stage in control_timings.observe(run).into_iter().flatten() {
                                            self.record_timing(stage).await;
                                        }
                                    }
                                    match &other {
                                        AgentEvent::StreamReset { .. } => {
                                            pending_tool_updates.reset();
                                        }
                                        AgentEvent::ToolRunStarted { run }
                                        | AgentEvent::ToolRunCompleted { run } => {
                                            pending_tool_updates.retire(&run.call_id);
                                        }
                                        AgentEvent::ToolRunUpdated { run } => {
                                            pending_tool_updates.retire(&run.call_id);
                                        }
                                        _ => self.flush_tool_preview_events(
                                            &stream_emitter,
                                            pending_tool_updates.drain_due(Instant::now()),
                                        ).await,
                                    }
                                    let (frontend_event, run_event) =
                                        prepare_agent_run_event_for_frontend(
                                            &self.task_run_id,
                                            Some(&self.turn_id),
                                            other,
                                        );
                                    let rotates_blocks = agent_event_rotates_stream_blocks(&frontend_event);
                                    drop(frontend_event);
                                    if !run_event.is_terminal()
                                        && self.event_outbox.is_closed_for_submission()
                                    {
                                        continue;
                                    }
                                    stream_emitter.emit_event(
                                        &self.conversation_id,
                                        run_event,
                                    ).await;
                                    if rotates_blocks {
                                        waiting_for_answer_text = true;
                                        stream_emitter.rotate_blocks();
                                    }
                                }
                            }
                        }
                        None => {
                            if !self.event_outbox.is_closed_for_submission() {
                                self.flush_pending(&mut stream_emitter, &mut pending_delta).await;
                                self.flush_tool_preview_events(
                                    &stream_emitter,
                                    pending_tool_updates.drain_all(),
                                ).await;
                            }
                            break;
                        }
                    }
                }

            }
        }
    }

    async fn record_progress_phase(&self, phase: &str, label: &str) {
        let payload = serde_json::json!({ "phase": phase });
        record_internal_agent_run_status_event(
            &self.conversation_id,
            &self.task_run_id,
            Some(&self.turn_id),
            &self.event_outbox,
            AgentRunPhase::Responding,
            label,
            Some("running"),
            Some(&payload),
        )
        .await;
    }

    async fn record_launch_metric(&self, stage: TurnLaunchStage) {
        self.record_timing(stage.as_str()).await;
    }

    async fn record_timing(&self, stage: &str) {
        let elapsed_ms = self
            .launch_started
            .elapsed()
            .as_millis()
            .min(u128::from(u64::MAX)) as u64;
        let payload = serde_json::json!({
            "kind": "turnLaunchMetric",
            "stage": stage,
            "elapsedMs": elapsed_ms,
        });
        record_internal_agent_run_status_event(
            &self.conversation_id,
            &self.task_run_id,
            Some(&self.turn_id),
            &self.event_outbox,
            AgentRunPhase::Routing,
            stage,
            None,
            Some(&payload),
        )
        .await;
    }

    async fn flush_pending(
        &self,
        stream_emitter: &mut StreamBlockEmitter,
        pending_delta: &mut Option<PendingStreamDelta>,
    ) {
        stream_emitter
            .flush_pending(
                pending_delta,
                &self.conversation_id,
                &self.task_run_id,
                Some(&self.turn_id),
            )
            .await;
    }

    async fn flush_tool_preview_events(
        &self,
        stream_emitter: &StreamBlockEmitter,
        events: Vec<AgentEvent>,
    ) {
        for event in events {
            let (_, mut run_event) =
                prepare_agent_run_event_for_frontend(&self.task_run_id, Some(&self.turn_id), event);
            run_event.persistence = AgentRunEventPersistence::Ephemeral;
            stream_emitter
                .emit_event(&self.conversation_id, run_event)
                .await;
        }
    }
}

pub(crate) fn event_marks_provider_response_byte(event: &AgentEvent) -> bool {
    matches!(
        event,
        AgentEvent::TextDelta { .. }
            | AgentEvent::StreamBlockDelta { .. }
            | AgentEvent::StreamBlockSnapshot { .. }
            | AgentEvent::Thinking { .. }
            | AgentEvent::ToolCallPreparing { .. }
            | AgentEvent::ToolCallArgsDelta { .. }
            | AgentEvent::ToolCallStart { .. }
            | AgentEvent::ToolRunStarted { .. }
            | AgentEvent::ToolRunUpdated { .. }
            | AgentEvent::ToolRunCompleted { .. }
            | AgentEvent::UsageUpdate { .. }
            | AgentEvent::Done { .. }
    )
}

pub(crate) fn event_has_visible_token(event: &AgentEvent) -> bool {
    match event {
        AgentEvent::TextDelta { delta } | AgentEvent::StreamBlockDelta { delta, .. } => {
            !delta.is_empty()
        }
        AgentEvent::StreamBlockSnapshot { text, .. } => !text.is_empty(),
        AgentEvent::Thinking { content } => !content.is_empty(),
        AgentEvent::ToolCallStart { .. } => true,
        AgentEvent::ToolRunStarted { .. } | AgentEvent::ToolRunCompleted { .. } => true,
        AgentEvent::Done { message, .. } => !message.text_content().is_empty(),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nexa_core::agent::ToolRunItem;
    use nexa_core::llm::{Message, Role, Usage};
    use nexa_core::tools::{
        ToolInputStreamingMode, ToolInterruptBehavior, ToolRenderKind, ToolRunCapabilities,
    };

    #[tokio::test(start_paused = true)]
    async fn a_large_output_batch_flushes_before_the_timer_or_end_of_stream() {
        assert_output_precedes_timers("x".repeat(32 * 1024), "seed", true, false).await;
    }

    #[test]
    fn control_timings_separate_inspection_delivery_and_verified_effect() {
        let mut times = ControlTimings::default();
        let observe = |evidence| visual_run(serde_json::json!({"data":{"evidence":evidence}}));
        assert_eq!(
            times.observe(&observe(serde_json::json!({}))),
            [Some("first_control_receipt_ms"), None, None]
        );
        for uncertain in [serde_json::json!(true), serde_json::Value::Null] {
            assert_eq!(times.observe(&observe(serde_json::json!({"delivery":"delivered","uncertain":uncertain,"effectVerified":true}))), [None;3]);
        }
        let sent = observe(
            serde_json::json!({"delivery":"delivered","uncertain":false,"effectObserved":true}),
        );
        assert_eq!(
            times.observe(&sent),
            [None, Some("first_input_receipt_ms"), None]
        );
        let verified = observe(
            serde_json::json!({"delivery":"delivered","uncertain":false,"effectVerified":true}),
        );
        assert_eq!(
            times.observe(&verified),
            [None, None, Some("first_verified_effect_ms")]
        );
        assert_eq!(times.observe(&verified), [None; 3]);
    }

    #[tokio::test(start_paused = true)]
    async fn first_output_is_committed_and_delivered_without_waiting_for_batch_timers() {
        assert_output_precedes_timers("first".into(), "", false, false).await;
    }

    #[tokio::test(start_paused = true)]
    async fn first_answer_after_whitespace_skips_both_timers_and_keeps_utf8_offsets() {
        for native in [false, true] {
            assert_output_precedes_timers("正文 🙂".into(), "\n\u{3000}    ", false, native).await;
        }
    }

    async fn assert_output_precedes_timers(
        delta: String,
        prefix: &str,
        force_journal: bool,
        native: bool,
    ) {
        use nexa_core::{
            conversation::{ConversationMessage, CreateConversationInput},
            db::Database,
            db_executor::DatabaseExecutor,
            run_event_outbox::{AgentRunEventDelivery, AgentRunEventOutboxes},
        };
        let delivered = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        struct Delivery(std::sync::Arc<std::sync::atomic::AtomicBool>);
        impl AgentRunEventDelivery for Delivery {
            fn deliver_run_event(&self, _: &str, event: &AgentRunEvent) {
                if event.kind == nexa_core::agent_run::AgentRunEventKind::OutputDelta
                    && event.payload["delta"]
                        .as_str()
                        .is_some_and(|d| !d.trim().is_empty())
                {
                    self.0.store(true, std::sync::atomic::Ordering::SeqCst);
                }
            }
            fn deliver_task_run_snapshot(&self, _: &str, _: nexa_core::conversation::AgentTaskRun) {
            }
        }
        let db = Database::open_memory().unwrap();
        let conversation = db
            .create_conversation(&CreateConversationInput {
                provider: "test".into(),
                model: "test".into(),
                system_prompt: None,
                collection_context: None,
                project_id: None,
                persona_id: None,
            })
            .unwrap();
        let message = ConversationMessage {
            id: "input".into(),
            conversation_id: conversation.id.clone(),
            role: Role::User,
            content: "test".into(),
            tool_call_id: None,
            tool_calls: vec![],
            artifacts: None,
            token_count: 1,
            created_at: String::new(),
            sort_order: 0,
            thinking: None,
            image_attachments: None,
        };
        db.add_message(&message).unwrap();
        let turn = db
            .create_conversation_turn(&conversation.id, &message.id, None)
            .unwrap();
        let run = db
            .create_agent_task_run(
                &conversation.id,
                &turn.id,
                &message.id,
                "test",
                Some("test"),
                Some("test"),
            )
            .unwrap();
        db.mark_agent_task_run_started(&run.id, "responding")
            .unwrap();
        let outboxes = AgentRunEventOutboxes::new(
            DatabaseExecutor::new(db.clone(), 8).unwrap(),
            std::sync::Arc::new(Delivery(delivered.clone())),
        );
        let outbox = outboxes.open(&conversation.id, &run.id).await.unwrap();
        // Keep virtual time fixed while the blocking database reader works.
        let clock_guard = tokio::spawn(async {
            loop {
                tokio::task::yield_now().await;
            }
        });
        let (tx, rx) = mpsc::channel(4);
        let forwarding = tokio::spawn(
            AgentStreamForwarder::new(
                conversation.id,
                run.id.clone(),
                turn.id.clone(),
                outbox.as_ref().clone(),
                Instant::now(),
            )
            .run(rx),
        );
        let fragment = |offset, delta| {
            if native {
                AgentEvent::StreamBlockDelta {
                    block_id: "upstream".into(),
                    channel: StreamBlockChannel::Answer,
                    offset,
                    delta,
                }
            } else {
                AgentEvent::TextDelta { delta }
            }
        };
        let expected_delta = delta.clone();
        if !prefix.is_empty() {
            tx.send(fragment(0, prefix.into())).await.unwrap();
            while tx.capacity() < 4 {
                tokio::task::yield_now().await;
            }
        }
        tx.send(fragment(prefix.len(), delta)).await.unwrap();
        while tx.capacity() < 4 {
            tokio::task::yield_now().await;
        }
        if force_journal {
            // Preserve the existing byte-limit regression independently of the
            // journal's first-block fast path.
            outbox
                .submit(
                    AgentRunEvent::from_agent_event(&AgentEvent::Status {
                        content: "test barrier".into(),
                        tone: None,
                    })
                    .with_context(Some(&run.id), Some(&turn.id), None),
                )
                .unwrap();
            outbox.flush().await.unwrap();
        } else {
            let deadline = Instant::now() + Duration::from_secs(1);
            while !delivered.load(std::sync::atomic::Ordering::SeqCst) && Instant::now() < deadline
            {
                tokio::task::yield_now().await;
            }
        }
        let mut output = String::new();
        let mut offsets_valid = true;
        for event in db.list_agent_run_events(&run.id).unwrap() {
            if event.kind == nexa_core::agent_run::AgentRunEventKind::OutputDelta {
                if native {
                    assert_eq!(event.payload["blockId"], "upstream");
                }
                offsets_valid &= event.payload["offset"].as_u64() == Some(output.len() as u64);
                output.push_str(event.payload["delta"].as_str().unwrap());
            }
        }
        let expected = format!("{prefix}{expected_delta}");
        let visible = output == expected;
        drop(tx);
        forwarding.await.unwrap();
        clock_guard.abort();
        assert!(offsets_valid, "the published block remains contiguous");
        assert!(visible, "the complete output must be durable while the provider stream is still open and before the timer");
    }

    fn visual_run(artifacts: serde_json::Value) -> ToolRunItem {
        ToolRunItem {
            call_id: "browser-call".to_string(),
            tool_name: "browser_session".to_string(),
            owner: nexa_core::plugins::capability_owner_for_tool("browser_session"),
            provider_executed: false,
            status: ToolRunStatus::Completed,
            arguments: None,
            render_kind: ToolRenderKind::Generic,
            capabilities: ToolRunCapabilities {
                input_streaming: ToolInputStreamingMode::None,
                render_kind: ToolRenderKind::Generic,
                read_only: true,
                destructive: false,
                concurrency_safe: false,
                interrupt_behavior: ToolInterruptBehavior::Cancel,
                resource_keys: Vec::new(),
            },
            content: None,
            is_error: None,
            artifacts: Some(artifacts),
            progress_note: None,
            duration_ms: None,
        }
    }

    #[test]
    fn only_explicit_current_turn_visual_artifacts_cross_the_ephemeral_seam() {
        assert!(is_current_turn_visual_evidence(&visual_run(
            serde_json::json!({
                "kind": "toolVisualEvidence",
                "persistence": "currentTurnOnly",
                "evidence": { "mimeType": "image/png", "base64": "aGVsbG8=" }
            })
        )));
        assert!(!is_current_turn_visual_evidence(&visual_run(
            serde_json::json!({
                "kind": "toolVisualEvidence",
                "persistence": "durable"
            })
        )));
        assert!(!is_current_turn_visual_evidence(&visual_run(
            serde_json::json!({ "kind": "browserObservation" })
        )));
    }

    #[test]
    fn provider_byte_and_visible_output_contracts_are_distinct() {
        let preparing = AgentEvent::ToolCallPreparing {
            call_id: "call-1".into(),
            tool_name: "search".into(),
            args_bytes: 1,
            index: 0,
        };
        assert!(event_marks_provider_response_byte(&preparing));
        assert!(!event_has_visible_token(&preparing));

        let tool_start = AgentEvent::ToolCallStart {
            call_id: "call-1".into(),
            tool_name: "search".into(),
            arguments: "{}".into(),
        };
        assert!(event_marks_provider_response_byte(&tool_start));
        assert!(event_has_visible_token(&tool_start));

        let done = AgentEvent::Done {
            message: Message::text(Role::Assistant, "cached answer"),
            usage_total: Usage::default(),
            last_prompt_tokens: 0,
            context_breakdown: None,
            assistant_message_id: None,
            cached: true,
            finish_reason: Some("stop".into()),
        };
        assert!(event_has_visible_token(&done));
    }
}
