//! Steering-message integration for active agent turns.

use super::*;
use std::{collections::VecDeque, future::poll_fn, task::Poll};

/// The turn has one receiver. While a tool round owns it, keep incoming
/// messages here until every call has a receipt. A fork or retry request
/// must neither hide the next correction nor interrupt a running tool.
pub(super) struct SteeringInbox(StdMutex<InboxState>);

struct InboxState {
    rx: mpsc::UnboundedReceiver<AgentSteeringMessage>,
    buffered: VecDeque<AgentSteeringMessage>,
}

impl SteeringInbox {
    pub(super) fn new(rx: mpsc::UnboundedReceiver<AgentSteeringMessage>) -> Self {
        Self(StdMutex::new(InboxState {
            rx,
            buffered: VecDeque::new(),
        }))
    }

    fn state(&self) -> std::sync::MutexGuard<'_, InboxState> {
        self.0.lock().unwrap_or_else(|error| error.into_inner())
    }

    pub(super) fn user_pending(&self) -> bool {
        let mut state = self.state();
        // Stop at the first real message. Later arrivals stay in channel order.
        while !state
            .buffered
            .back()
            .is_some_and(AgentExecutor::steering_message_has_effective_content)
        {
            let Ok(message) = state.rx.try_recv() else {
                return false;
            };
            state.buffered.push_back(message);
        }
        true
    }

    async fn wait_for_user(&self) {
        // Only one task polls the receiver, regardless of batch size. The
        // synchronous admission check above never replaces its registered waker.
        poll_fn(|cx| {
            let mut state = self.state();
            while !state
                .buffered
                .back()
                .is_some_and(AgentExecutor::steering_message_has_effective_content)
            {
                let Poll::Ready(Some(message)) = state.rx.poll_recv(cx) else {
                    // A closed channel must not interrupt or spin.
                    return Poll::Pending;
                };
                state.buffered.push_back(message);
            }
            Poll::Ready(())
        })
        .await
    }

    pub(super) async fn recv(&self) -> Option<AgentSteeringMessage> {
        poll_fn(|cx| {
            let mut state = self.state();
            match state.buffered.pop_front() {
                Some(message) => Poll::Ready(Some(message)),
                None => state.rx.poll_recv(cx),
            }
        })
        .await
    }
}

pub(super) struct SteeringDrainContext<'a> {
    pub(super) needs_screen_pixels: &'a mut bool,
    pub(super) db: &'a Database,
    pub(super) conversation_id: Option<&'a str>,
    pub(super) tx: &'a mpsc::Sender<AgentEvent>,
    pub(super) model: &'a str,
    pub(super) sort_order: &'a mut i64,
    pub(super) privacy_cfg: &'a privacy::PrivacyConfig,
}

fn steering_status_preview(text: &str) -> String {
    const MAX_CHARS: usize = 280;

    let compact = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if compact.chars().count() <= MAX_CHARS {
        return compact;
    }

    let mut preview = compact.chars().take(MAX_CHARS).collect::<String>();
    preview.push('…');
    preview
}

fn steering_status_text(text: &str, has_parts: bool) -> String {
    let preview = steering_status_preview(text);
    if preview.is_empty() {
        if has_parts {
            "Attached context received.".to_string()
        } else {
            "Steering received.".to_string()
        }
    } else {
        preview
    }
}

impl AgentExecutor {
    pub(super) fn collect_steering_messages(
        &self,
        initial: Option<AgentSteeringMessage>,
    ) -> Vec<AgentSteeringMessage> {
        let mut drained = Vec::new();
        if let Some(message) = initial {
            drained.push(message);
        }

        let Some(rx) = &self.steering_rx else {
            return drained;
        };

        {
            let mut state = rx.state();
            drained.extend(state.buffered.drain(..));
            while let Ok(message) = state.rx.try_recv() {
                drained.push(message);
            }
        }

        drained
    }

    pub(super) fn steering_message_has_effective_content(message: &AgentSteeringMessage) -> bool {
        message.context_fork.is_none()
            && message.recovery_control.is_none()
            && (!message.content.trim().is_empty()
                || message.parts.iter().any(|part| match part {
                    ContentPart::Text { text } => !text.trim().is_empty(),
                    _ => true,
                }))
    }

    pub(super) fn user_steering_pending(&self) -> bool {
        self.steering_rx
            .as_ref()
            .is_some_and(|rx| rx.user_pending())
    }

    pub(super) async fn wait_for_user_steering(&self) {
        match &self.steering_rx {
            Some(rx) => rx.wait_for_user().await,
            None => std::future::pending().await,
        }
    }

    /// Read-only controller optimizations have no provider tool-call IDs.
    /// Abandon a stale read without consuming the correction or losing any
    /// results that the controller has already collected.
    pub(super) async fn controller_read(
        &self,
        tool: &str,
        context: crate::tools::ToolExecutionContext<'_>,
    ) -> Result<crate::tools::ToolResult, CoreError> {
        let cancel = self.cancel_token.child_token();
        let read = self.tools.execute(
            tool,
            crate::tools::ToolExecutionContext {
                cancel_token: Some(&cancel),
                ..context
            },
        );
        tokio::select! {
            biased;
            _ = self.cancel_token.cancelled() => Err(CoreError::Cancelled("Stopped by user.".into())),
            _ = self.wait_for_user_steering() => {
                cancel.cancel();
                Err(CoreError::Cancelled("Interrupted by new user input.".into()))
            }
            result = read => result,
        }
    }

    pub(super) async fn wait_for_steering_message(&self) -> Option<AgentSteeringMessage> {
        let Some(rx) = &self.steering_rx else {
            return std::future::pending::<Option<AgentSteeringMessage>>().await;
        };

        rx.recv().await
    }

    pub(super) async fn apply_steering_messages(
        &self,
        messages: &mut Vec<Message>,
        ctx: &mut SteeringDrainContext<'_>,
        drained: Vec<AgentSteeringMessage>,
    ) -> Vec<String> {
        if drained.is_empty() {
            return Vec::new();
        }

        // Detached workers do not share the foreground tool token. They
        // must retire on every real correction, including while the parent
        // is sampling or observing a worker, before the next blocking join.
        if drained
            .iter()
            .any(Self::steering_message_has_effective_content)
        {
            if let Some(owner) = self.tools.delegation_completion() {
                owner.interrupt_wait();
            }
        }

        if drained.len() > 1 {
            let _ = ctx
                .tx
                .send(AgentEvent::Status {
                    content: format!(
                        "{} steering messages received; applying them to the next agent step.",
                        drained.len()
                    ),
                    tone: Some("muted".to_string()),
                })
                .await;
        }

        let mut steering_texts = Vec::with_capacity(drained.len());
        for steering in drained {
            if let Some(fork) = steering.context_fork {
                self.queue_context_fork(fork);
                continue;
            }
            if !Self::steering_message_has_effective_content(&steering) {
                continue;
            }
            let text = steering.content.trim().to_string();
            *ctx.needs_screen_pixels |=
                crate::vision_router::NativeImagePolicy::needs_screen_pixels(&text);

            let _ = ctx
                .tx
                .send(AgentEvent::Steering {
                    content: steering_status_text(&text, !steering.parts.is_empty()),
                })
                .await;

            if let Some(cid) = ctx.conversation_id {
                let conv_msg = ConversationMessage {
                    id: Uuid::new_v4().to_string(),
                    conversation_id: cid.to_string(),
                    role: Role::User,
                    content: text.clone(),
                    tool_call_id: None,
                    tool_calls: vec![],
                    artifacts: Some(serde_json::json!({ "kind": "steering" })),
                    token_count: estimate_tokens_for_model(ctx.model, &text),
                    created_at: String::new(),
                    sort_order: *ctx.sort_order,
                    thinking: None,
                    image_attachments: steering.image_attachments.clone(),
                };
                if let Err(e) = ctx.db.add_message(&conv_msg) {
                    warn!("Failed to save steering message: {e}");
                } else {
                    *ctx.sort_order += 1;
                }
            }

            let mut parts = if steering.parts.is_empty() {
                vec![ContentPart::Text { text: text.clone() }]
            } else {
                steering.parts
            };
            if ctx.privacy_cfg.enabled {
                for part in &mut parts {
                    if let ContentPart::Text { text } = part {
                        *text = privacy::redact_content(text, &ctx.privacy_cfg.redact_patterns);
                    }
                }
            }
            messages.push(Message::from(crate::llm::MessageData {
                role: Role::User,
                parts,
                name: None,
                tool_calls: None,
                reasoning_content: None,
                prompt_cache_hint: None,
            }));
            steering_texts.push(text);
        }

        steering_texts
    }

    pub(super) fn expand_tool_defs_for_steering(
        &self,
        tool_defs: &mut Vec<ToolDefinition>,
        steering_texts: &[String],
        has_sources: bool,
    ) {
        if !tool_defs.iter().any(|tool| tool.name == "manage_skill")
            && steering_texts
                .iter()
                .any(|text| text.contains("技能") || text.to_ascii_lowercase().contains("skill"))
        {
            if let Some(tool) = self.tools.definition("manage_skill") {
                tool_defs.push(tool);
            }
        }
        let layout = prompt_layout::PromptLayout::for_cache_profile(
            self.config.provider_type,
            self.config.model.as_deref(),
            &self
                .provider
                .prompt_cache_profile(self.config.model.as_deref().unwrap_or_default()),
        );
        if !layout.effective_dynamic_tool_visibility(self.config.dynamic_tool_visibility) {
            return;
        }

        for text in steering_texts {
            if text.trim().is_empty() {
                continue;
            }
            let selected = self.tools.select_tools(text, has_sources);
            if selected.is_empty() {
                continue;
            }
            *tool_defs = merge_tool_definitions(std::mem::take(tool_defs), selected);
        }
    }

    pub(super) fn reasoning_content_for_iteration(
        &self,
        iteration_thinking: &str,
        _has_tool_calls: bool,
    ) -> Option<String> {
        crate::llm::reasoning_replay::sanitize_reasoning_text(Some(iteration_thinking))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steering_status_preview_compacts_whitespace() {
        assert_eq!(
            steering_status_preview("  please\n\tchange   direction  "),
            "please change direction"
        );
    }

    #[test]
    fn steering_status_preview_truncates_long_text() {
        let long = "a".repeat(400);
        let preview = steering_status_preview(&long);
        assert_eq!(preview.chars().count(), 281);
        assert!(preview.ends_with('…'));
    }

    #[test]
    fn steering_status_text_mentions_attached_context() {
        assert_eq!(steering_status_text("", true), "Attached context received.");
    }
}
