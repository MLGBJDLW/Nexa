use super::{protocol_error, PreparedTurn};
use nexa_core::agent::{AgentEvent, StreamBlockChannel};
use nexa_core::error::CoreError;
use nexa_core::llm::Usage;
use std::collections::{HashMap, HashSet, VecDeque};
use tokio::sync::mpsc;

#[derive(Default)]
pub(super) struct Projection {
    tools: std::sync::Weak<nexa_core::agent::ExternalToolSession>,
    offsets: HashMap<String, usize>,
    completed: HashSet<String>,
    retired: HashSet<String>,
    retired_order: VecDeque<String>,
    drafts: HashMap<String, String>,
    // A wait callback may settle between two deltas of the same block.
    // Never release the suffix of an answer sampled before its evidence.
    held: HashSet<String>,
    draft_order: Vec<String>,
    draft_bytes: usize,
    async_messages: VecDeque<(String, String)>,
    pub(super) answer: String,
    answer_block_ids: Vec<String>,
    pub(super) usage: Usage,
    pub(super) usage_reported: bool,
    pub(super) generation: Option<nexa_core::agent::context::GenerationMetrics>,
    usage_accounting:
        Option<std::sync::Arc<std::sync::Mutex<super::usage_accounting::RuntimeUsageAccounting>>>,
    pub(super) last_prompt_tokens: u32,
    pub(super) context_breakdown: Option<nexa_core::agent::context::ContextUsageBreakdown>,
    pub(super) native_final_fallback: Option<nexa_core::agent::PersistedAssistantMessage>,
    pub(super) completed_command: bool,
    runtime_identity: Option<(String, String)>,
    cancellation: Option<nexa_core::agent::CancellationToken>,
    compactions: HashSet<String>,
    last_network_progress: Option<std::time::Instant>,
    pub(super) retrying: bool,
    reasoning_unavailable_notified: bool,
    readable_reasoning_blocks: HashSet<String>,
    settled_readable_reasoning: bool,
}

impl Projection {
    fn awaiting_workers(&self) -> bool {
        self.tools
            .upgrade()
            .is_some_and(|tools| tools.has_uncollected_workers())
    }

    fn hold_answer(&mut self, id: &str) -> bool {
        if self.awaiting_workers() {
            self.native_final_fallback = None;
            self.held.insert(id.to_owned());
        }
        self.held.contains(id)
    }

    pub(super) async fn join_delegates(
        &mut self,
        turn: &mut PreparedTurn,
        steering: &mut VecDeque<nexa_core::agent::AgentSteeringMessage>,
        allow_images: impl Fn(&nexa_core::agent::AgentSteeringMessage) -> bool,
    ) -> Result<Option<String>, CoreError> {
        let unread = turn.transcript.nexa_tools().has_uncollected_workers();
        let stale = self
            .answer_block_ids
            .iter()
            .any(|id| self.held.contains(id))
            || (self.answer.trim().is_empty()
                && self.native_final_fallback.is_some()
                && turn.transcript.nexa_tools().has_delegated_workers());
        if !unread && !stale {
            return Ok(None);
        }
        // Never promote this provisional answer to history, even on cancel.
        self.discard_provisional_answer();
        if !steering.is_empty() {
            return Ok(None);
        }
        if !unread {
            return Ok(Some(
                "Use the delegated results now available and produce a fresh answer.".into(),
            ));
        }
        // A user correction should interrupt the join, not race an autonomous
        // continuation prompt. The owner retains unread results on interruption.
        let tools = turn.transcript.nexa_tools().clone();
        let join = tools.join_delegated_results();
        tokio::pin!(join);
        loop {
            tokio::select! {
                biased;
                Some(item) = turn.steering.recv() => {
                    if turn.can_deliver_steering(&item, allow_images(&item)).await? {
                        steering.push_back(item);
                        return Ok(None);
                    }
                }
                result = &mut join => {
                    let receipts = result?;
                    // External loops do not pass through the built-in model
                    // step. End the wait before they start the new response.
                    if receipts.is_some() {
                        turn.events.send(AgentEvent::ControllerStatus {
                            code: "model_request_started".into(),
                            content: String::new(),
                            tone: None,
                        }).await.map_err(protocol_error)?;
                    }
                    return Ok(receipts);
                }
            }
        }
    }

    pub(super) async fn reasoning_unavailable(
        &mut self,
        tx: &mpsc::Sender<AgentEvent>,
    ) -> Result<(), CoreError> {
        if self.reasoning_unavailable_notified
            || self.settled_readable_reasoning
            || !self.readable_reasoning_blocks.is_empty()
        {
            return Ok(());
        }
        tx.send(AgentEvent::ControllerStatus {
            code: "external_agent_reasoning_unavailable".into(),
            content: "This response does not include a readable reasoning summary.".into(),
            tone: None,
        })
        .await
        .map_err(protocol_error)?;
        self.reasoning_unavailable_notified = true;
        Ok(())
    }
    pub(super) async fn resume_after_retry(
        &mut self,
        tx: &mpsc::Sender<AgentEvent>,
    ) -> Result<(), CoreError> {
        if self.retrying {
            tx.send(AgentEvent::ControllerStatus {
                code: "external_agent_active".into(),
                content: "The external runtime resumed model or tool progress".into(),
                tone: None,
            })
            .await
            .map_err(protocol_error)?;
            self.retrying = false;
        }
        Ok(())
    }

    pub(super) async fn network_progress(
        &mut self,
        tx: &mpsc::Sender<AgentEvent>,
    ) -> Result<(), CoreError> {
        let now = std::time::Instant::now();
        if self
            .last_network_progress
            .is_some_and(|last| now.duration_since(last).as_secs() < 15)
        {
            return Ok(());
        }
        self.last_network_progress = Some(now);
        tx.send(AgentEvent::ControllerStatus {
            code: "external_agent_network_progress".into(),
            content: "The external runtime is receiving model data".into(),
            tone: None,
        })
        .await
        .map_err(protocol_error)
    }

    pub(super) fn observe_runtime_model(&mut self, model: &str) {
        if model.is_empty() || model.len() > 1024 {
            return;
        }
        if let Some((_, current)) = self.runtime_identity.as_mut() {
            if current != model {
                *current = model.into();
                // A capacity from the previous model is not transferable.
                self.context_breakdown = None;
                self.generation = None;
            }
        }
    }

    pub(super) async fn compaction(
        &mut self,
        tx: &mpsc::Sender<AgentEvent>,
        id: &str,
        status: &str,
    ) -> Result<(), CoreError> {
        if id.is_empty() || id.len() > 1024 {
            return Ok(());
        }
        match status {
            "in_progress" => {
                self.compactions.insert(id.into());
            }
            "completed" | "failed" | "cancelled" => {
                self.compactions.remove(id);
            }
            _ => return Ok(()), // Future presentation metadata cannot fail a prompt.
        }
        let active = !self.compactions.is_empty();
        tx.send(AgentEvent::ControllerStatus {
            code: if active {
                "external_agent_compacting"
            } else {
                "external_agent_compaction_complete"
            }
            .into(),
            content: if active {
                "The external runtime is compacting context in the background"
            } else if status == "failed" {
                "Native context compaction failed; the runtime controls recovery"
            } else {
                "Native context compaction finished"
            }
            .into(),
            tone: if status == "failed" {
                Some("error".into())
            } else {
                None
            },
        })
        .await
        .map_err(protocol_error)
    }

    fn ensure_active(&self) -> Result<(), CoreError> {
        if self
            .cancellation
            .as_ref()
            .is_some_and(|token| token.is_cancelled())
        {
            Err(CoreError::Cancelled(
                "External agent output was cancelled before release".into(),
            ))
        } else {
            Ok(())
        }
    }
    pub(super) fn for_turn(turn: &PreparedTurn) -> Self {
        let provider = turn.runtime.provider();
        Self {
            tools: std::sync::Arc::downgrade(turn.transcript.nexa_tools()),
            usage_accounting: Some(turn.usage_accounting.clone()),
            runtime_identity: Some((
                provider.into(),
                turn.config.model.clone().unwrap_or_default(),
            )),
            cancellation: Some(turn.cancellation.clone()),
            ..Self::default()
        }
    }
    pub(super) async fn context_snapshot(
        &mut self,
        tx: &mpsc::Sender<AgentEvent>,
        used: u32,
        capacity: Option<u32>,
        segments: Vec<nexa_core::agent::context::ContextUsageSegment>,
    ) -> Result<(), CoreError> {
        // Native compaction can decrease occupancy. This is a replacement
        // snapshot, independent of the cumulative billed token counters.
        self.last_prompt_tokens = used;
        self.context_breakdown = Some(nexa_core::agent::context::ContextUsageBreakdown {
            total_tokens: used,
            sample_output_tokens: None,
            generation: None,
            segments,
            budget: None,
            measurement: Some(nexa_core::agent::context::ContextMeasurement::Provider),
            context_window: capacity.filter(|value| *value > 0).or_else(|| {
                self.context_breakdown
                    .as_ref()
                    .and_then(|value| value.context_window)
            }),
            runtime_provider: self
                .runtime_identity
                .as_ref()
                .map(|(provider, _)| provider.clone()),
            runtime_model: self
                .runtime_identity
                .as_ref()
                .map(|(_, model)| model.clone()),
        });
        self.publish_usage(tx).await
    }

    fn context_for_publication(&self) -> Option<nexa_core::agent::context::ContextUsageBreakdown> {
        let mut context = self.context_breakdown.clone().or_else(|| {
            self.runtime_identity.as_ref().map(|(provider, model)| {
                nexa_core::agent::context::ContextUsageBreakdown {
                    total_tokens: self.last_prompt_tokens,
                    sample_output_tokens: None,
                    generation: None,
                    segments: vec![],
                    budget: None,
                    measurement: Some(nexa_core::agent::context::ContextMeasurement::Provider),
                    context_window: None,
                    runtime_provider: Some(provider.clone()),
                    runtime_model: Some(model.clone()),
                }
            })
        })?;
        context.generation.clone_from(&self.generation);
        Some(context)
    }

    pub(super) async fn publish_usage(
        &self,
        tx: &mpsc::Sender<AgentEvent>,
    ) -> Result<(), CoreError> {
        self.publish_usage_for_model(tx, None).await
    }

    pub(super) async fn publish_usage_for_model(
        &self,
        tx: &mpsc::Sender<AgentEvent>,
        reported_model: Option<&str>,
    ) -> Result<(), CoreError> {
        if self.usage_reported {
            if let (Some(accounting), Some((_, model))) =
                (&self.usage_accounting, &self.runtime_identity)
            {
                if let Err(error) = accounting
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .observe(reported_model.unwrap_or(model), &self.usage)
                {
                    log::warn!("Failed to persist external runtime usage: {error}");
                }
            }
        }
        tx.send(AgentEvent::UsageUpdate {
            usage_total: self.usage.clone(),
            last_prompt_tokens: self.last_prompt_tokens,
            context_breakdown: self.context_for_publication(),
        })
        .await
        .map_err(protocol_error)
    }
    pub(super) async fn delta(
        &mut self,
        tx: &mpsc::Sender<AgentEvent>,
        id: &str,
        channel: StreamBlockChannel,
        delta: &str,
    ) -> Result<(), CoreError> {
        self.ensure_active()?;
        if delta.is_empty() || self.completed.contains(id) || self.retired.contains(id) {
            return Ok(());
        }
        if !self.offsets.contains_key(id) && self.offsets.len() >= 2048 {
            return Err(protocol_error(
                "upstream output exceeded the bounded event protocol",
            ));
        }
        let hold = channel == StreamBlockChannel::Answer && self.hold_answer(id);
        let offset = self.offsets.entry(id.to_string()).or_default();
        if *offset + delta.len() > 4 * 1024 * 1024 {
            return Err(protocol_error(
                "upstream output exceeded the bounded event protocol",
            ));
        }
        if channel == StreamBlockChannel::Answer && self.draft_bytes + delta.len() > 4 * 1024 * 1024
        {
            return Err(protocol_error(
                "subscription answer history exceeded its byte budget",
            ));
        }
        if !hold {
            tx.send(AgentEvent::StreamBlockDelta {
                block_id: id.to_string(),
                channel,
                offset: *offset,
                delta: delta.to_string(),
            })
            .await
            .map_err(protocol_error)?;
        }
        *offset += delta.len();
        if channel == StreamBlockChannel::Thinking && !delta.trim().is_empty() {
            self.readable_reasoning_blocks.insert(id.to_string());
        }
        if channel == StreamBlockChannel::Answer {
            if !self.drafts.contains_key(id) {
                self.draft_order.push(id.to_string());
            }
            self.drafts
                .entry(id.to_string())
                .or_default()
                .push_str(delta);
            self.draft_bytes += delta.len();
        }
        Ok(())
    }

    pub(super) async fn complete(
        &mut self,
        tx: &mpsc::Sender<AgentEvent>,
        id: &str,
        text: &str,
    ) -> Result<(), CoreError> {
        self.complete_block(tx, id, text).await?;
        self.select_answer_blocks(vec![id.to_string()])
    }

    pub(super) fn select_answer_blocks(&mut self, ids: Vec<String>) -> Result<(), CoreError> {
        let mut parts = Vec::new();
        for id in &ids {
            if !self.completed.contains(id) {
                return Err(protocol_error(
                    "answer response contains an incomplete block",
                ));
            }
            let text = self
                .drafts
                .get(id)
                .ok_or_else(|| protocol_error("answer response block is missing"))?;
            if !text.is_empty() {
                parts.push(text.as_str());
            }
        }
        let answer = parts.join("\n\n");
        if answer.len() > 4 * 1024 * 1024 {
            return Err(protocol_error("assembled response exceeds its byte budget"));
        }
        self.answer = answer;
        self.answer_block_ids = ids;
        Ok(())
    }

    pub(super) async fn complete_block(
        &mut self,
        tx: &mpsc::Sender<AgentEvent>,
        id: &str,
        text: &str,
    ) -> Result<(), CoreError> {
        self.ensure_active()?;
        if self.retired.contains(id) {
            return Ok(());
        }
        if !self.offsets.contains_key(id) && self.offsets.len() >= 2048 {
            return Err(protocol_error("subscription output-block budget exceeded"));
        }
        if !self.completed.contains(id) && self.completed.len() >= 2048 {
            return Err(protocol_error(
                "subscription completed-block budget exceeded",
            ));
        }
        if text.len() > 4 * 1024 * 1024 {
            return Err(protocol_error(
                "upstream answer exceeded the bounded event protocol",
            ));
        }
        let hold = self.hold_answer(id);
        let draft = self.drafts.get(id).map(String::as_str).unwrap_or_default();
        let previous = draft.len();
        if self.draft_bytes - previous + text.len() > 4 * 1024 * 1024 {
            return Err(protocol_error(
                "subscription answer history exceeded its byte budget",
            ));
        }
        // A byte count alone cannot prove that the full record extends the
        // observed deltas: a middle delta may have been lost or text revised.
        if !self.completed.contains(id) && text.starts_with(draft) {
            self.delta(tx, id, StreamBlockChannel::Answer, &text[previous..])
                .await?;
            // delta already charged the suffix to the draft byte budget.
        } else if draft != text && !hold {
            tx.send(AgentEvent::StreamBlockSnapshot {
                block_id: id.to_string(),
                channel: StreamBlockChannel::Answer,
                text: text.to_string(),
            })
            .await
            .map_err(protocol_error)?;
        }
        self.completed.insert(id.to_string());
        self.offsets.insert(id.to_string(), text.len());
        let previous = self.drafts.get(id).map_or(0, String::len);
        if !self.drafts.contains_key(id) {
            self.draft_order.push(id.to_string());
        }
        self.draft_bytes = self.draft_bytes - previous + text.len();
        self.drafts.insert(id.to_string(), text.to_string());
        Ok(())
    }

    pub(super) fn mark_persisted(&mut self, id: &str) {
        self.held.remove(id);
        // Successful earlier inferences remain visible, but need no per-block
        // bookkeeping. Retries first clear their snapshots and do not settle.
        self.settled_readable_reasoning |= self.readable_reasoning_blocks.remove(id);
        if let Some(text) = self.drafts.remove(id) {
            self.draft_bytes -= text.len();
        }
        self.draft_order.retain(|key| key != id);
        self.offsets.remove(id);
        self.completed.remove(id);
        if self.retired.insert(id.into()) {
            self.retired_order.push_back(id.into());
        }
        while self.retired_order.len() > 2048 {
            if let Some(old) = self.retired_order.pop_front() {
                self.retired.remove(&old);
            }
        }
    }

    pub(super) fn finish_reasoning(&mut self, item_id: &str) {
        let prefix = format!("reasoning:{item_id}:");
        self.offsets.retain(|id, _| !id.starts_with(&prefix));
        self.readable_reasoning_blocks.retain(|id| {
            if id.starts_with(&prefix) {
                self.settled_readable_reasoning = true;
                false
            } else {
                true
            }
        });
    }

    pub(super) async fn complete_reasoning(
        &mut self,
        tx: &mpsc::Sender<AgentEvent>,
        id: &str,
        text: &str,
    ) -> Result<(), CoreError> {
        self.ensure_active()?;
        if self.retired.contains(id) {
            return Ok(());
        }
        if text.len() > 4 * 1024 * 1024
            || (!self.offsets.contains_key(id) && self.offsets.len() >= 2048)
            || (!self.completed.contains(id) && self.completed.len() >= 2048)
        {
            return Err(protocol_error(
                "subscription reasoning-block budget exceeded",
            ));
        }
        // A durable snapshot repairs dropped/revised deltas using the same UI
        // block. Thinking never enters answer drafts or the persisted answer.
        tx.send(AgentEvent::StreamBlockSnapshot {
            block_id: id.to_string(),
            channel: StreamBlockChannel::Thinking,
            text: text.to_string(),
        })
        .await
        .map_err(protocol_error)?;
        self.offsets.insert(id.to_string(), text.len());
        self.completed.insert(id.to_string());
        if text.trim().is_empty() {
            self.readable_reasoning_blocks.remove(id);
        } else {
            self.readable_reasoning_blocks.insert(id.to_string());
        }
        Ok(())
    }

    pub(super) async fn persist_settled(
        &mut self,
        turn: &PreparedTurn,
        ids: Vec<String>,
    ) -> Result<Option<nexa_core::agent::PersistedAssistantMessage>, CoreError> {
        let text = ids
            .iter()
            .filter(|id| !self.held.contains(*id))
            .filter_map(|id| self.drafts.get(id))
            .filter(|text| !text.trim().is_empty())
            .cloned()
            .collect::<Vec<_>>()
            .join("\n\n");
        let persisted = if text.is_empty() {
            None
        } else {
            Some(turn.transcript.persist_intermediate(&text).await?)
        };
        for id in ids {
            self.mark_persisted(&id);
        }
        // This is called after every Copilot event, including mid-reasoning.
        // Reasoning offsets must live until the adapter observes its boundary.
        Ok(persisted)
    }

    /// An upstream retry abandons only this inference's uncommitted output.
    /// Clear memory before delivery so a closed UI channel cannot re-persist it.
    pub(super) async fn discard_answer_blocks(
        &mut self,
        tx: &mpsc::Sender<AgentEvent>,
        ids: Vec<String>,
    ) -> Result<(), CoreError> {
        let ids = ids
            .into_iter()
            .filter(|id| self.drafts.contains_key(id))
            .collect::<Vec<_>>();
        for id in &ids {
            self.mark_persisted(id);
            self.completed.remove(id);
            // A retry may reuse this block ID; it starts from offset zero.
            self.retired.remove(id);
            self.retired_order.retain(|key| key != id);
        }
        self.clear_answer();
        for id in ids {
            tx.send(AgentEvent::StreamBlockSnapshot {
                block_id: id,
                channel: StreamBlockChannel::Answer,
                text: String::new(),
            })
            .await
            .map_err(protocol_error)?;
        }
        Ok(())
    }

    pub(super) fn clear_answer(&mut self) {
        self.answer.clear();
        self.answer_block_ids.clear();
    }

    fn discard_provisional_answer(&mut self) {
        for id in std::mem::take(&mut self.answer_block_ids) {
            self.mark_persisted(&id);
        }
        self.clear_answer();
        self.native_final_fallback = None;
    }

    /// Commit a completed response before a new user input changes the turn.
    /// It is then excluded from failure recovery to avoid a duplicate reply.
    pub(super) async fn persist_completed_answer(
        &mut self,
        turn: &PreparedTurn,
    ) -> Result<Option<nexa_core::agent::PersistedAssistantMessage>, CoreError> {
        turn.privacy_lease.ensure_current()?;
        self.flush_async_messages(turn).await?;
        if self.awaiting_workers()
            || self
                .answer_block_ids
                .iter()
                .any(|id| self.held.contains(id))
        {
            self.discard_provisional_answer();
            return Ok(None);
        }
        if self.answer.trim().is_empty() {
            return Ok(None);
        }
        let message = turn.transcript.persist_answer(&self.answer).await?;
        for id in std::mem::take(&mut self.answer_block_ids) {
            self.mark_persisted(&id);
        }
        self.clear_answer();
        Ok(Some(message))
    }

    pub(super) async fn defer_answer_for_verification(
        &mut self,
        turn: &PreparedTurn,
    ) -> Result<(), CoreError> {
        if !self.answer.trim().is_empty() {
            turn.transcript.persist_intermediate(&self.answer).await?;
            for id in std::mem::take(&mut self.answer_block_ids) {
                self.mark_persisted(&id);
            }
            self.clear_answer();
        }
        Ok(())
    }

    pub(super) fn queue_async_message(&mut self, id: String, text: String) {
        // The adapter explicitly tagged a non-final question or commentary.
        // Do not block that interaction behind a worker waiting for an answer.
        self.async_messages.push_back((id, text));
    }

    /// Called only at a tool boundary; the app-server reader must remain free
    /// to answer native clock requests while a tool waits for approval.
    pub(super) async fn flush_async_messages(
        &mut self,
        turn: &PreparedTurn,
    ) -> Result<(), CoreError> {
        while let Some((id, text)) = self.async_messages.front() {
            if self.held.contains(id) {
                turn.events
                    .send(AgentEvent::StreamBlockSnapshot {
                        block_id: id.clone(),
                        channel: StreamBlockChannel::Answer,
                        text: text.clone(),
                    })
                    .await
                    .map_err(protocol_error)?;
            }
            turn.transcript.persist_intermediate(text).await?;
            let id = id.clone();
            self.async_messages.pop_front();
            self.mark_persisted(&id);
        }
        Ok(())
    }

    pub(super) async fn persist_partial(
        &mut self,
        turn: &PreparedTurn,
        cause: &CoreError,
    ) -> Result<(), CoreError> {
        // Native runtimes cancel child work during error cleanup too. Only
        // the actual turn outcome distinguishes user cancellation from failure.
        self.finish_usage(if matches!(cause, CoreError::Cancelled(_)) {
            "cancelled"
        } else {
            "error"
        });
        turn.privacy_lease.ensure_current()?;
        self.flush_async_messages(turn).await?;
        let text = self
            .draft_order
            .iter()
            .filter(|id| !self.held.contains(*id))
            .filter_map(|id| self.drafts.get(id))
            .filter(|text| !text.trim().is_empty())
            .cloned()
            .collect::<Vec<_>>()
            .join("\n\n");
        if !text.is_empty() && !self.awaiting_workers() {
            turn.transcript.persist_intermediate(&text).await?;
        }
        Ok(())
    }

    fn finish_usage(&self, status: &str) {
        if let (Some(accounting), Some((_, model))) =
            (&self.usage_accounting, &self.runtime_identity)
        {
            let mut accounting = accounting.lock().unwrap_or_else(|e| e.into_inner());
            let result = if self.usage_reported {
                accounting.observe(model, &self.usage)
            } else {
                Ok(())
            }
            .and_then(|_| accounting.finish(model, status));
            if let Err(error) = result {
                log::warn!("Failed to finalize external runtime usage: {error}");
            }
        }
    }

    pub(super) async fn finish(
        mut self,
        turn: &PreparedTurn,
    ) -> Result<nexa_core::llm::Message, CoreError> {
        let result = self.finish_current(turn).await;
        if let Err(error) = &result {
            self.persist_partial(turn, error).await?;
        }
        result
    }

    async fn finish_current(
        &mut self,
        turn: &PreparedTurn,
    ) -> Result<nexa_core::llm::Message, CoreError> {
        turn.privacy_lease.ensure_current()?;
        turn.transcript.ensure_delegated_recovery_clear()?;
        if turn.transcript.nexa_tools().has_uncollected_workers() {
            return Err(protocol_error(
                "External agent completed with unread delegated results",
            ));
        }
        let saved = self.persist_completed_answer(turn).await?;
        let (message, assistant_message_id) = match saved.or_else(|| {
            if self.completed_command {
                None
            } else {
                self.native_final_fallback.take()
            }
        }) {
            Some(saved) => (saved.message, Some(saved.id)),
            None if self.completed_command => (
                nexa_core::llm::Message::text(nexa_core::llm::Role::Assistant, ""),
                None,
            ),
            None => {
                self.finish_usage("error");
                return Err(protocol_error("upstream completed without a final answer"));
            }
        };
        turn.transcript.ensure_delegated_recovery_clear()?;
        self.finish_usage("success");
        let context_breakdown = self.context_for_publication();
        turn.events
            .send(AgentEvent::Done {
                message: message.clone(),
                last_prompt_tokens: self.last_prompt_tokens,
                usage_total: self.usage.clone(),
                context_breakdown,
                assistant_message_id,
                cached: false,
                finish_reason: Some(
                    if turn.transcript.tool_budget_rejected().await {
                        "max_iterations"
                    } else {
                        "stop"
                    }
                    .into(),
                ),
            })
            .await
            .map_err(protocol_error)?;
        Ok(message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nexa_core::tools::{DelegationCompletion, Tool, ToolExecutionContext, ToolResult};
    use std::sync::atomic::{AtomicBool, Ordering};

    struct Batch(AtomicBool);

    #[async_trait::async_trait]
    impl DelegationCompletion for Batch {
        fn outstanding(&self) -> bool {
            self.0.load(Ordering::Acquire)
        }
        async fn collect(&self, wait: bool) -> Result<Vec<serde_json::Value>, CoreError> {
            assert!(wait);
            assert!(self.0.swap(false, Ordering::AcqRel));
            Ok(vec![
                serde_json::json!({"status":"completed","result":"late result"}),
            ])
        }
    }

    #[async_trait::async_trait]
    impl Tool for Batch {
        fn name(&self) -> &str {
            "spawn_subagent_batch"
        }
        fn description(&self) -> &str {
            "Fixture"
        }
        fn parameters_schema(&self) -> serde_json::Value {
            serde_json::json!({"type":"object"})
        }
        fn delegation_completion(&self) -> Option<&dyn DelegationCompletion> {
            Some(self)
        }
        async fn execute(&self, _: ToolExecutionContext<'_>) -> Result<ToolResult, CoreError> {
            unreachable!()
        }
    }

    #[tokio::test]
    async fn assigned_worker_launches_once_and_joins_before_native_synthesis() {
        use super::super::AgentRuntimeKind;
        struct Worker {
            batch: Batch,
        }
        #[async_trait::async_trait]
        impl Tool for Worker {
            fn name(&self) -> &str {
                "spawn_subagent"
            }
            fn description(&self) -> &str {
                "Start a read-only worker"
            }
            fn parameters_schema(&self) -> serde_json::Value {
                // Use the real closed schema. A fixture declaring only the
                // allowlist rejects the host's task, role and evidence fields.
                let mut definition: serde_json::Value = serde_json::from_str(include_str!(
                    "../../../../../crates/core/prompts/tools/spawn_subagent.json"
                ))
                .unwrap();
                let mut schema = definition["parameters"].take();
                schema["properties"]["allowed_tools"]["items"]["enum"] =
                    serde_json::json!(["read_file"]);
                schema
            }
            fn delegation_completion(&self) -> Option<&dyn DelegationCompletion> {
                Some(&self.batch)
            }
            async fn execute(
                &self,
                ctx: ToolExecutionContext<'_>,
            ) -> Result<ToolResult, CoreError> {
                let args: serde_json::Value = serde_json::from_str(ctx.arguments)?;
                assert_eq!(args["role_id"], "researcher");
                assert!(args.get("model").is_none());
                assert!(!ctx.arguments.contains("private extraction"));
                assert_eq!(args["allowed_tools"], serde_json::json!(["read_file"]));
                assert!(!self.batch.0.swap(true, Ordering::AcqRel));
                Ok(ToolResult {
                    call_id: ctx.call_id.into(),
                    content: "queued".into(),
                    is_error: false,
                    artifacts: Some(
                        serde_json::json!({"kind":"subagent_result","id":"subagent-test"}),
                    ),
                })
            }
        }
        for kind in [
            AgentRuntimeKind::Copilot,
            AgentRuntimeKind::Codex,
            AgentRuntimeKind::Acp("opencode".into()),
        ] {
            let (mut request, _rx, _, _) = super::super::tests::fixture(kind, "test");
            let mut user = request
                .db
                .get_messages(&request.conversation_id)
                .unwrap()
                .remove(0);
            user.id = uuid::Uuid::new_v4().to_string();
            user.content = "Use subagents to investigate and fix the Rust function in src/main.rs and test it.".into();
            user.sort_order += 1;
            request.db.add_message(&user).unwrap();
            request.turn_id = request
                .db
                .create_conversation_turn(&request.conversation_id, &user.id, None)
                .unwrap()
                .id;
            request.next_sort_order = user.sort_order + 1;
            request.user_parts = vec![nexa_core::llm::ContentPart::Text {
                text: format!("{}\nprivate extraction", user.content),
            }];
            request.config.assigned_workers.research = true;
            request.dependencies.tools.register(Box::new(Worker {
                batch: Batch(false.into()),
            }));
            let mut turn = request.prepare(false).unwrap();
            let mut steering = VecDeque::new();
            turn.prepare_first_prompt(&mut steering, false, |_| false)
                .await
                .unwrap();
            assert!(
                turn.prompt
                    .contains("researcher accepted, agentId=subagent-test"),
                "{}",
                turn.prompt
            );
            let mut output = Projection::for_turn(&turn);
            let results = output
                .join_delegates(&mut turn, &mut steering, |_| false)
                .await
                .unwrap()
                .unwrap();
            assert!(results.contains("late result"));
            assert!(turn
                .transcript
                .nexa_tools()
                .take_initial_worker_calls()
                .await
                .unwrap()
                .is_empty());
        }
    }

    #[tokio::test]
    async fn delegation_completion_discards_external_drafts_and_continues_with_results_once() {
        let (mut request, mut rx, _, _) =
            super::super::tests::fixture(super::super::AgentRuntimeKind::Codex, "test");
        request
            .dependencies
            .tools
            .register(Box::new(Batch(true.into())));
        let conversation = request.conversation_id.clone();
        let db = request.db.clone();
        let mut turn = request.prepare(false).unwrap();
        let mut steering = VecDeque::new();
        let mut projection = Projection::for_turn(&turn);
        projection
            .complete_block(&turn.events, "before-wait", "stale fallback")
            .await
            .unwrap();
        assert!(projection
            .persist_settled(&turn, vec!["before-wait".into()])
            .await
            .unwrap()
            .is_none());
        projection
            .delta(&turn.events, "old", StreamBlockChannel::Answer, "first")
            .await
            .unwrap();
        projection
            .complete(&turn.events, "old", "premature")
            .await
            .unwrap();
        assert!(turn.transcript.persist_answer("premature").await.is_err());
        // A correction can arrive between item/completed and turn/completed.
        assert!(projection
            .persist_completed_answer(&turn)
            .await
            .unwrap()
            .is_none());
        assert!(projection.answer.is_empty());
        steering.push_back(nexa_core::agent::AgentSteeringMessage::text("change scope"));
        assert!(projection
            .join_delegates(&mut turn, &mut steering, |_| false)
            .await
            .unwrap()
            .is_none());
        assert!(turn.transcript.nexa_tools().has_uncollected_workers());
        assert_eq!(steering.pop_front().unwrap().content, "change scope");
        projection
            .complete(&turn.events, "retry", "also premature")
            .await
            .unwrap();
        let results = projection
            .join_delegates(&mut turn, &mut steering, |_| false)
            .await
            .unwrap()
            .unwrap();
        assert!(results.contains("late result"));
        assert!(projection.answer.is_empty());
        assert!(projection
            .join_delegates(&mut turn, &mut steering, |_| false)
            .await
            .unwrap()
            .is_none());
        projection
            .complete(&turn.events, "new", "verified")
            .await
            .unwrap();
        projection.finish(&turn).await.unwrap();
        let mut answers = vec![];
        let mut phases = vec![];
        while let Ok(event) = rx.try_recv() {
            match event {
                AgentEvent::ControllerStatus { code, .. }
                    if matches!(
                        code.as_str(),
                        "waiting_for_subagents" | "model_request_started"
                    ) =>
                {
                    phases.push(code)
                }
                AgentEvent::StreamBlockDelta {
                    channel: StreamBlockChannel::Answer,
                    delta,
                    ..
                } => answers.push(delta),
                AgentEvent::StreamBlockSnapshot {
                    channel: StreamBlockChannel::Answer,
                    text,
                    ..
                } => answers.push(text),
                _ => {}
            }
        }
        assert_eq!(answers, ["verified"]);
        assert_eq!(phases, ["waiting_for_subagents", "model_request_started"]);
        let history = db.get_messages(&conversation).unwrap();
        assert!(history.iter().all(|m| m.content != "premature"));
        assert_eq!(history.last().unwrap().content, "verified");
    }

    #[tokio::test]
    async fn delegated_recovery_prevents_external_finalization_and_retains_usage() {
        for kind in [
            super::super::AgentRuntimeKind::Codex,
            super::super::AgentRuntimeKind::Copilot,
        ] {
            for completed_command in [false, true] {
                let (request, mut rx, _, _) = super::super::tests::fixture(kind.clone(), "test");
                let db = request.db.clone();
                let conversation = request.conversation_id.clone();
                let saved_turn = db.get_conversation_turn(&request.turn_id).unwrap();
                let run = db
                    .create_agent_task_run(
                        &conversation,
                        &request.turn_id,
                        &saved_turn.user_message_id,
                        "Delegated recovery fixture",
                        Some(kind.provider()),
                        Some("test"),
                    )
                    .unwrap();
                let turn = request.prepare(false).unwrap();
                let mut projection = Projection::for_turn(&turn);
                projection.usage = Usage {
                    prompt_tokens: 10,
                    completion_tokens: 2,
                    total_tokens: 12,
                    ..Default::default()
                };
                projection.usage_reported = true;
                projection.completed_command = completed_command;
                if !completed_command {
                    projection
                        .complete(&turn.events, "answer", "Retained partial reply")
                        .await
                        .unwrap();
                }
                let worker = db
                    .create_agent_subtask_run(&run.id, "worker", "worker", None, None)
                    .unwrap();
                db.finish_agent_subtask_run(&worker.id, "failed", Some(&serde_json::json!({
                    "recoveryRequired": {"actionReconciliation": true, "message": "Hosted action outcome is uncertain"}
                })), None).unwrap();
                assert!(matches!(
                    projection.finish(&turn).await,
                    Err(CoreError::RecoveryRequired {
                        action_reconciliation: true,
                        ..
                    })
                ));
                assert_eq!(
                    db.get_usage_analytics(
                        &nexa_core::usage_analytics::UsageAnalyticsFilter::default()
                    )
                    .unwrap()
                    .totals
                    .total_tokens,
                    12
                );
                let history = db.get_messages(&conversation).unwrap();
                assert!(history.iter().all(|message| message
                    .artifacts
                    .as_ref()
                    .is_none_or(|value| value["phase"] != "final_answer")));
                if !completed_command {
                    assert_eq!(history.last().unwrap().content, "Retained partial reply");
                }
                while let Ok(event) = rx.try_recv() {
                    assert!(!matches!(event, AgentEvent::Done { .. }));
                }
            }
        }
    }

    #[tokio::test]
    async fn compaction_identity_is_independent_of_answer_and_parallel_compactions() {
        let (tx, mut rx) = mpsc::channel(16);
        let mut projection = Projection::default();
        projection
            .compaction(&tx, "first", "in_progress")
            .await
            .unwrap();
        projection
            .delta(&tx, "answer", StreamBlockChannel::Answer, "Still streaming")
            .await
            .unwrap();
        projection
            .compaction(&tx, "second", "in_progress")
            .await
            .unwrap();
        projection
            .compaction(&tx, "first", "completed")
            .await
            .unwrap();
        projection
            .compaction(&tx, "second", "failed")
            .await
            .unwrap();
        let mut statuses = Vec::new();
        let mut saw_answer = false;
        while let Ok(event) = rx.try_recv() {
            match event {
                AgentEvent::ControllerStatus { code, .. } => statuses.push(code),
                AgentEvent::StreamBlockDelta { delta, .. } => {
                    saw_answer |= delta == "Still streaming"
                }
                _ => {}
            }
        }
        assert!(saw_answer);
        assert_eq!(
            statuses,
            [
                "external_agent_compacting",
                "external_agent_compacting",
                "external_agent_compacting",
                "external_agent_compaction_complete"
            ]
        );
    }
    #[tokio::test]
    async fn completed_response_precedes_steering_and_is_not_duplicated_on_failure() {
        let (request, mut rx, _, _) =
            super::super::tests::fixture(super::super::AgentRuntimeKind::Copilot, "test");
        let db = request.db.clone();
        let conversation = request.conversation_id.clone();
        let mut turn = request.prepare(false).unwrap();
        let mut projection = Projection::default();
        projection
            .complete(&turn.events, "first", "first response")
            .await
            .unwrap();
        let mut queue = VecDeque::from([nexa_core::agent::AgentSteeringMessage::text("follow up")]);
        let message = turn
            .persist_next_follow_up(&mut queue, &mut projection, |_| false)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(message.content, "follow up");
        assert!(queue.is_empty());
        assert!(projection
            .persist_completed_answer(&turn)
            .await
            .unwrap()
            .is_none());
        projection
            .delta(
                &turn.events,
                "second",
                StreamBlockChannel::Answer,
                "partial follow-up",
            )
            .await
            .unwrap();
        projection
            .persist_partial(
                &turn,
                &nexa_core::error::CoreError::StreamIncomplete("fixture interruption".into()),
            )
            .await
            .unwrap();
        let history = db.get_messages(&conversation).unwrap();
        assert_eq!(
            history[1..]
                .iter()
                .map(|message| (message.role.clone(), message.content.as_str()))
                .collect::<Vec<_>>(),
            vec![
                (nexa_core::llm::Role::Assistant, "first response"),
                (nexa_core::llm::Role::User, "follow up"),
                (nexa_core::llm::Role::Assistant, "partial follow-up"),
            ]
        );
        while let Ok(event) = rx.try_recv() {
            assert!(
                !matches!(event, AgentEvent::Done { .. }),
                "checkpointing is not a terminal event"
            );
        }
    }

    #[tokio::test]
    async fn retry_cleanup_remains_effective_when_frontend_delivery_is_closed() {
        let (request, rx, _, _) =
            super::super::tests::fixture(super::super::AgentRuntimeKind::Copilot, "test");
        let db = request.db.clone();
        let conversation = request.conversation_id.clone();
        let turn = request.prepare(false).unwrap();
        let mut projection = Projection::default();
        for id in ["a", "b"] {
            projection
                .complete(&turn.events, id, "abandoned")
                .await
                .unwrap();
        }
        drop(rx);
        assert!(projection
            .discard_answer_blocks(&turn.events, vec!["a".into(), "b".into()])
            .await
            .is_err());
        projection
            .persist_partial(
                &turn,
                &nexa_core::error::CoreError::StreamIncomplete("fixture interruption".into()),
            )
            .await
            .unwrap();
        assert_eq!(db.get_messages(&conversation).unwrap().len(), 1);
        assert_eq!(projection.draft_bytes, 0);
    }

    #[tokio::test]
    async fn full_records_replace_corrupt_prefixes_and_repeated_revisions() {
        let (tx, mut rx) = mpsc::channel(16);
        let mut projection = Projection::default();
        projection
            .delta(&tx, "a", StreamBlockChannel::Answer, "你错")
            .await
            .unwrap();
        projection.complete(&tx, "a", "你好🙂").await.unwrap();
        projection.complete(&tx, "a", "修正🙂").await.unwrap();
        assert_eq!(projection.drafts["a"], "修正🙂");
        assert_eq!(projection.draft_bytes, "修正🙂".len());
        assert!(matches!(
            rx.recv().await.unwrap(),
            AgentEvent::StreamBlockDelta { .. }
        ));
        for expected in ["你好🙂", "修正🙂"] {
            let event = rx.recv().await.unwrap();
            assert!(
                matches!(&event, AgentEvent::StreamBlockSnapshot { text, .. } if text == expected)
            );
            let wire = nexa_core::agent_run::AgentRunEvent::from_agent_event(&event);
            assert_eq!(
                wire.kind,
                nexa_core::agent_run::AgentRunEventKind::OutputSnapshot
            );
            assert_eq!(wire.payload["text"], expected);
        }
        projection.complete(&tx, "a", "修正🙂").await.unwrap();
        assert!(
            rx.try_recv().is_err(),
            "identical full records are idempotent"
        );
    }

    #[tokio::test]
    async fn full_record_appends_only_a_verified_prefix_suffix() {
        let (tx, mut rx) = mpsc::channel(16);
        let mut projection = Projection::default();
        projection
            .delta(&tx, "a", StreamBlockChannel::Answer, "你")
            .await
            .unwrap();
        projection.complete(&tx, "a", "你好🙂").await.unwrap();
        rx.recv().await.unwrap();
        assert!(
            matches!(rx.recv().await.unwrap(), AgentEvent::StreamBlockDelta { offset: 3, delta, .. } if delta == "好🙂")
        );
        assert_eq!(projection.draft_bytes, "你好🙂".len());
    }

    #[tokio::test]
    async fn disconnected_answer_deltas_survive_reload_without_reasoning_or_duplicate_questions() {
        let (request, mut rx, _, _) =
            super::super::tests::fixture(super::super::AgentRuntimeKind::Codex, "test");
        let db = request.db.clone();
        let conversation = request.conversation_id.clone();
        let turn = request.prepare(false).unwrap();
        let mut projection = Projection::default();
        projection
            .delta(
                &turn.events,
                "thought",
                StreamBlockChannel::Thinking,
                "private reasoning",
            )
            .await
            .unwrap();
        projection
            .delta(
                &turn.events,
                "question",
                StreamBlockChannel::Answer,
                "already stored question",
            )
            .await
            .unwrap();
        projection.mark_persisted("question");
        projection
            .delta(&turn.events, "answer", StreamBlockChannel::Answer, "半个")
            .await
            .unwrap();
        projection
            .delta(&turn.events, "answer", StreamBlockChannel::Answer, "回答")
            .await
            .unwrap();
        assert!(
            projection.answer.is_empty(),
            "there was no full-message event"
        );
        projection
            .persist_partial(
                &turn,
                &nexa_core::error::CoreError::StreamIncomplete("fixture interruption".into()),
            )
            .await
            .unwrap();
        assert_eq!(
            db.get_messages(&conversation)
                .unwrap()
                .last()
                .unwrap()
                .content,
            "半个回答"
        );
        while let Ok(event) = rx.try_recv() {
            assert!(!matches!(event, AgentEvent::Done { .. }));
        }
    }
}
