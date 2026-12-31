//! One model sampling step: request construction, streaming, recovery, and stream-time steering.

use super::final_answer_hygiene::FinalAnswerHygieneScope;
use super::steering::SteeringDrainContext;
use super::streaming_context::StreamingOutput;
use super::*;
use crate::llm::native_search::NativeSearchPlan;
use crate::llm::FinishReason;

fn request_tools_with_native_search_plan(
    tool_defs: &[ToolDefinition],
    plan: crate::llm::native_search::NativeSearchPlan,
) -> Result<Vec<ToolDefinition>, CoreError> {
    let has_exposed_search = tool_defs
        .iter()
        .any(|tool| tool.name == crate::llm::native_search::LOCAL_WEB_SEARCH_TOOL);
    let mut request_tools = tool_defs
        .iter()
        .filter(|tool| !crate::llm::native_search::is_native_marker(tool))
        .cloned()
        .collect::<Vec<_>>();
    if has_exposed_search {
        plan.validate()?;
        request_tools.extend(plan.marker());
    }
    Ok(request_tools)
}

fn effective_sample_replay_policy(
    route_policy: ReasoningReplayPolicy,
    iteration_thinking: &str,
    output_payload: &crate::llm::provider_turn::ProviderReplayPayload,
    tool_calls: &[ToolCallRequest],
) -> ReasoningReplayPolicy {
    let sample_contains_reasoning_state = !iteration_thinking.trim().is_empty()
        || output_payload.is_present()
        || tool_calls.iter().any(|call| {
            call.thought_signature
                .as_deref()
                .is_some_and(|signature| !signature.trim().is_empty())
        });

    if !tool_calls.is_empty()
        && matches!(
            route_policy,
            ReasoningReplayPolicy::Unknown | ReasoningReplayPolicy::Forbidden
        )
        && !sample_contains_reasoning_state
    {
        ReasoningReplayPolicy::NotRequired
    } else {
        route_policy
    }
}

fn stream_chunk_has_semantic_output(chunk: &crate::llm::StreamChunk) -> bool {
    !chunk.delta.is_empty() || chunk.tool_call_delta.is_some()
}

fn completion_has_semantic_output(response: &crate::llm::CompletionResponse) -> bool {
    !response.content.is_empty()
        || response
            .tool_calls
            .as_ref()
            .is_some_and(|tool_calls| !tool_calls.is_empty())
}

fn request_reasoning_was_requested(request: &CompletionRequest) -> bool {
    request.reasoning_enabled != Some(false)
        && request.reasoning_effort != Some(ReasoningEffort::None)
}

enum ModelStepWaitSignal {
    Progress(Box<model_attempt::ModelAttemptProgress>),
    Steering(Option<AgentSteeringMessage>),
    Cancellation,
}

#[derive(Clone, Copy)]
pub(super) struct ModelStepRequestOptions<'a> {
    pub(super) native_search_plan: NativeSearchPlan,
    pub(super) model: &'a str,
    pub(super) conversation_id: Option<&'a str>,
    pub(super) max_response_tokens: u32,
    pub(super) wire_max_response_tokens: Option<u32>,
    pub(super) force_answer_only: bool,
    pub(super) reasoning_disabled_for_tool_loop: bool,
}

pub(super) struct ModelStepContext<'a> {
    pub(super) correction_frame: Option<u64>,
    pub(super) control_offer: &'a mut Option<observed_controls::ControlOffer>,
    pub(super) needs_screen_pixels: &'a mut bool,
    pub(super) native_search_plan: NativeSearchPlan,
    pub(super) db: &'a Database,
    pub(super) tx: &'a mpsc::Sender<AgentEvent>,
    pub(super) conversation_id: Option<&'a str>,
    pub(super) turn_id: Option<&'a str>,
    pub(super) route_kind: AgentRouteKind,
    pub(super) model: &'a str,
    pub(super) max_response_tokens: u32,
    pub(super) wire_max_response_tokens: Option<u32>,
    pub(super) has_sources: bool,
    pub(super) privacy_cfg: &'a privacy::PrivacyConfig,
    pub(super) messages: &'a mut Vec<Message>,
    pub(super) active_request: &'a Message,
    /// Exact canonical message projection used for the initial physical
    /// request. Context-recovery rebuilds replace this snapshot in-place.
    pub(super) request_messages: Vec<Message>,
    pub(super) final_answer_hygiene_scope: &'a mut FinalAnswerHygieneScope,
    pub(super) tool_defs: &'a mut Vec<ToolDefinition>,
    pub(super) accumulated_content: &'a mut String,
    pub(super) persisted_trace_items: &'a mut Vec<PersistedTraceItem>,
    pub(super) trace: &'a mut Option<AgentTrace>,
    pub(super) sort_order: &'a mut i64,
    pub(super) context_recovery_attempts: &'a mut u32,
    pub(super) force_non_streaming_llm: &'a mut bool,
    pub(super) reasoning_disabled_for_tool_loop: &'a mut bool,
    pub(super) force_answer_only: bool,
    pub(super) suppress_tools: bool,
    /// Recovery samples buffer answer text until the terminal policy accepts
    /// and de-duplicates it. Thinking and tool protocol events remain live.
    pub(super) buffer_answer_projection: bool,
    pub(super) output_recovery: &'a super::output_recovery::OutputRecovery,
    pub(super) total_usage: &'a mut Usage,
    pub(super) context_window: context_window::ContextWindow,
    pub(super) last_prompt_tokens: &'a mut u32,
    pub(super) last_context_breakdown: &'a mut Option<context::ContextUsageBreakdown>,
}

pub(super) enum ModelStepOutcome {
    Completed(Box<ModelStepOutput>),
    Restart {
        prompt_was_compacted: bool,
        steering_texts: Vec<String>,
    },
}

pub(super) struct ModelStepOutput {
    pub(super) context_breakdown: context::ContextUsageBreakdown,
    pub(super) full_content: String,
    pub(super) tool_calls: Vec<ToolCallRequest>,
    pub(super) tool_call_assembly_rejected: bool,
    pub(super) provider_replay: Option<crate::llm::provider_turn::ProviderReplayPayload>,
    pub(super) chunk_usage: Option<Usage>,
    pub(super) iteration_thinking: String,
    pub(super) answer_delta_seen: bool,
    pub(super) thinking_delta_seen: bool,
    pub(super) finish_reason: Option<FinishReason>,
    pub(super) tool_run_started_ids: HashSet<String>,
    pub(super) prompt_cache_observation: Option<prompt_cache::PromptCacheTraceObservation>,
    pub(super) request_latency_ms: u64,
    pub(super) time_to_first_token_ms: Option<u64>,
    pub(super) sample_id: String,
    pub(super) route_snapshot: crate::llm::provider_turn::RouteSnapshot,
    pub(super) reasoning_was_requested: bool,
    pub(super) discarded_sample_tokens: u32,
}

/// A controller proposal follows the normal tool-call validation, persistence,
/// permission, cancellation and evidence path. There is no provider sample to
/// bill for it. Only the host capability can route the resulting public call.
pub(super) enum ControllerStep {
    AssignedWorkers(Vec<ToolCallRequest>),
    Read(crate::nexa_mode::hybrid::Read),
    Observe { local_phone: bool },
    Gesture(serde_json::Value),
    Report(String),
}

pub(super) fn fast_controller_step(
    step: ControllerStep,
    model: &str,
    context_breakdown: context::ContextUsageBreakdown,
) -> ModelStepOutcome {
    let (full_content, tool_calls, finish) = match step {
        ControllerStep::AssignedWorkers(calls) => (String::new(), calls, FinishReason::ToolCalls),
        ControllerStep::Read(read) => (
            String::new(),
            vec![ToolCallRequest { id:format!("bar-read-{}",Uuid::new_v4()),name:read.name.to_owned(),
                arguments:read.args.to_string(),thought_signature:None }],
            FinishReason::ToolCalls,
        ),
        ControllerStep::Observe {local_phone} => (
            String::new(),
            vec![ToolCallRequest {
                id: format!("bar-view-{}", Uuid::new_v4()),
                name: crate::tools::unified_control::TOOL_NAME.to_owned(),
                arguments: if local_phone{
                     serde_json::json!({"action":"observe","target":{"kind":"phone","device_id":"local"}})
                }else{
                     serde_json::json!({"action":"observe"})
                }.to_string(),
                thought_signature: None,
            }],
            FinishReason::ToolCalls,
        ),
        ControllerStep::Gesture(args)=>(
            String::new(),
            vec![ToolCallRequest{
                id:format!("bar-{}-{}",match args["action"].as_str(){ Some("press")=>"key",Some("type")=>"search", _=>"guide"},Uuid::new_v4()),
                name:crate::tools::unified_control::TOOL_NAME.to_owned(),
                arguments:args.to_string(),
                thought_signature: None,
            }],
            FinishReason::ToolCalls,
        ),
        ControllerStep::Report(reply) => (reply, Vec::new(), FinishReason::Stop),
    };
    ModelStepOutcome::Completed(Box::new(ModelStepOutput {
        context_breakdown,
        full_content,
        tool_calls,
        tool_call_assembly_rejected: false,
        provider_replay: None,
        chunk_usage: None,
        iteration_thinking: String::new(),
        answer_delta_seen: false,
        thinking_delta_seen: false,
        finish_reason: Some(finish),
        tool_run_started_ids: HashSet::new(),
        prompt_cache_observation: None,
        request_latency_ms: 0,
        time_to_first_token_ms: None,
        sample_id: Uuid::new_v4().to_string(),
        route_snapshot: crate::llm::provider_turn::RouteSnapshot::unknown(
            "nexaController",
            model,
            ReasoningReplayPolicy::NotRequired,
        ),
        reasoning_was_requested: false,
        discarded_sample_tokens: 0,
    }))
}

struct InterruptedProviderDraftCapture<'a> {
    accepted: &'a model_attempt::AcceptedModelAttempt,
    sample_content: &'a str,
    iteration_thinking: &'a str,
    reasoning_was_requested: bool,
    output_recovery: Option<&'a super::output_recovery::OutputRecovery>,
}

struct AdmittedInterruptedProviderDraft {
    message: Message,
    reasoning_content: Option<String>,
}

enum InterruptedProviderDraftAdmission {
    Absent,
    Quarantined,
    Admitted(AdmittedInterruptedProviderDraft),
}

#[allow(clippy::too_many_arguments)]
fn reset_iteration_capture_for_new_sample(
    accumulated_content: &mut String,
    accumulated_len_before_iteration: usize,
    full_content: &mut String,
    tool_calls: &mut Vec<ToolCallRequest>,
    tool_call_assembly_rejected: &mut bool,
    provider_replay: &mut Option<crate::llm::provider_turn::ProviderReplayPayload>,
    chunk_usage: &mut Option<Usage>,
    iteration_thinking: &mut String,
    answer_delta_seen: &mut bool,
    thinking_delta_seen: &mut bool,
    finish_reason: &mut Option<FinishReason>,
    tool_input_session: &mut tool_input_session::ToolInputSession,
    tool_run_started_ids: &mut HashSet<String>,
    chunk_count: &mut usize,
    streamed_output: &mut StreamingOutput,
) {
    accumulated_content.truncate(accumulated_len_before_iteration);
    full_content.clear();
    tool_calls.clear();
    *tool_call_assembly_rejected = false;
    *provider_replay = None;
    *chunk_usage = None;
    iteration_thinking.clear();
    *answer_delta_seen = false;
    *thinking_delta_seen = false;
    *finish_reason = None;
    tool_input_session.reset();
    tool_run_started_ids.clear();
    *chunk_count = 0;
    *streamed_output = StreamingOutput::default();
}

impl AgentExecutor {
    /// Build the request once through the same controls for admission and sampling.
    pub(super) fn prepare_model_step_request(
        &self,
        request_messages: Vec<Message>,
        tool_defs: &[ToolDefinition],
        options: ModelStepRequestOptions<'_>,
    ) -> Result<CompletionRequest, CoreError> {
        let ModelStepRequestOptions {
            native_search_plan,
            model,
            conversation_id,
            max_response_tokens,
            wire_max_response_tokens,
            force_answer_only,
            reasoning_disabled_for_tool_loop,
        } = options;
        let mut request_tools =
            request_tools_with_native_search_plan(tool_defs, native_search_plan)?;
        if self.config.native_vision != Some(false)
            && super::deepseek_grounding::uses_grid(self.config.provider_type, model)
        {
            super::deepseek_grounding::describe(&mut request_tools);
        }
        let cumulative_budget_requires_low_reasoning =
            self.config.max_actual_tokens_per_run.is_some() && max_response_tokens <= 4_096;
        // An explicit native Off is already the lowest possible effort and
        // must survive continuation and budget recovery as well as normal turns.
        let explicit_off = self
            .config
            .reasoning_effort
            .as_ref()
            .is_some_and(ReasoningEffort::disables_thinking);
        let forced_progress_controls = (!explicit_off
            && !self.config.request_kind.wants_fast_minimum()
            && (force_answer_only
                || reasoning_disabled_for_tool_loop
                || cumulative_budget_requires_low_reasoning))
            .then(|| {
                if force_answer_only
                    && !reasoning_disabled_for_tool_loop
                    && self.config.catalog_limits_authoritative.unwrap_or(true)
                {
                    model_recovery::continuation_controls(self.config.provider_type, model)
                } else {
                    model_recovery::recovery_controls(self.config.provider_type, model)
                }
            });
        let mut configured_thinking_budget = self
            .config
            .reasoning_enabled
            .unwrap_or(false)
            .then_some(self.config.thinking_budget)
            .flatten();
        let configured_reasoning_effort = self.config.reasoning_effort.clone();
        let effort_budget_exclusive = self.fast_profile.map_or_else(
            || {
                self.config
                    .provider_type
                    .and_then(|provider| {
                        crate::provider_catalog::model_capabilities_from_catalog(provider, model)
                    })
                    .and_then(|capabilities| capabilities.reasoning)
                    .is_some_and(|reasoning| reasoning.effort_budget_exclusive)
            },
            |profile| profile.effort_budget_exclusive,
        );
        if effort_budget_exclusive && configured_reasoning_effort.is_some() {
            configured_thinking_budget = None;
        }
        if self.config.max_actual_tokens_per_run.is_some() {
            configured_thinking_budget = configured_thinking_budget
                .map(|budget| budget.min(max_response_tokens.saturating_sub(4_096)));
        }
        Ok(CompletionRequest {
            model: model.to_string(),
            messages: request_messages,
            temperature: self.config.temperature,
            // Local context accounting always has a deterministic reserve.
            // A self-hosted route can also bound the reply using the remaining
            // space in its allocated context.
            max_tokens: wire_max_response_tokens,
            tools: if request_tools.is_empty() {
                None
            } else {
                Some(request_tools)
            },
            stop: None,
            thinking_budget: forced_progress_controls
                .as_ref()
                .map_or(configured_thinking_budget, |controls| {
                    controls.thinking_budget
                }),
            reasoning_enabled: forced_progress_controls
                .as_ref()
                .map_or(self.config.reasoning_enabled, |controls| {
                    controls.reasoning_enabled
                }),
            reasoning_effort: forced_progress_controls
                .as_ref()
                .map_or(configured_reasoning_effort, |controls| {
                    controls.reasoning_effort.clone()
                }),
            provider_type: self.config.provider_type,
            service_tier: self.config.service_tier,
            routing_session_id: conversation_id
                .filter(|_| {
                    self.fast_profile
                        .is_none_or(|profile| profile.routing_session_affinity)
                        || self
                            .config
                            .reasoning_effort
                            .as_ref()
                            .is_some_and(ReasoningEffort::is_persistent)
                })
                .and_then(crate::llm::prompt_cache::privacy_preserving_routing_session_id),
            parallel_tool_calls: !self.config.request_kind.is_fast_computer_use(),
        })
    }

    async fn admit_interrupted_provider_draft(
        &self,
        capture: InterruptedProviderDraftCapture<'_>,
        final_answer_hygiene_scope: &FinalAnswerHygieneScope,
        tx: &mpsc::Sender<AgentEvent>,
        persisted_trace_items: &mut Vec<PersistedTraceItem>,
    ) -> InterruptedProviderDraftAdmission {
        if delegation::outstanding(&self.tools) {
            return InterruptedProviderDraftAdmission::Absent;
        }
        let full_content = match capture.output_recovery {
            Some(recovery) => recovery.canonical_interrupted_content(capture.sample_content),
            None => capture.sample_content.to_string(),
        };
        if full_content.trim().is_empty() && capture.iteration_thinking.trim().is_empty() {
            return InterruptedProviderDraftAdmission::Absent;
        }
        if let Some(marker) = final_answer_hygiene_scope.contamination_marker(&full_content) {
            append_developer_persisted_trace_status(
                persisted_trace_items,
                &format!(
                    "discarded interrupted assistant draft containing reserved internal marker: {marker}"
                ),
                "warning",
            );
            let _ = tx
                .send(AgentEvent::StreamReset {
                    reason: "contaminated_interrupted_answer".to_string(),
                    discard_sample: true,
                })
                .await;
            return InterruptedProviderDraftAdmission::Quarantined;
        }

        let draft_reasoning =
            self.reasoning_content_for_iteration(capture.iteration_thinking, false);
        let mut draft_message = Message::from(crate::llm::MessageData {
            role: Role::Assistant,
            parts: vec![ContentPart::Text { text: full_content }],
            name: None,
            tool_calls: None,
            reasoning_content: draft_reasoning.clone(),
            prompt_cache_hint: None,
        });
        let mut draft_envelope = crate::llm::provider_turn::ProviderTurnEnvelope::capture(
            Uuid::new_v4().to_string(),
            capture.accepted.sample_id.clone(),
            capture.accepted.route_snapshot.clone(),
            draft_message.text_content(),
            crate::llm::reasoning_replay::sanitize_reasoning_text(Some(capture.iteration_thinking))
                .as_deref(),
            draft_reasoning.as_deref(),
            Vec::new(),
            capture.reasoning_was_requested,
        );
        draft_envelope.capture_status = ReasoningCaptureStatus::Interrupted;
        draft_message.set_provider_turn(draft_envelope);
        InterruptedProviderDraftAdmission::Admitted(AdmittedInterruptedProviderDraft {
            message: draft_message,
            reasoning_content: draft_reasoning,
        })
    }

    fn persist_admitted_interrupted_provider_draft(
        &self,
        ctx: assistant_turn::AssistantTurnPersistenceContext<'_>,
        draft: AdmittedInterruptedProviderDraft,
        iteration_thinking: &str,
    ) {
        let AdmittedInterruptedProviderDraft {
            message,
            reasoning_content,
        } = draft;
        self.persist_stream_interrupted_assistant_draft(
            ctx,
            &message,
            reasoning_content,
            iteration_thinking,
        );
    }

    async fn persist_interrupted_provider_draft(
        &self,
        ctx: assistant_turn::AssistantTurnPersistenceContext<'_>,
        capture: InterruptedProviderDraftCapture<'_>,
        final_answer_hygiene_scope: &FinalAnswerHygieneScope,
        tx: &mpsc::Sender<AgentEvent>,
    ) -> bool {
        let iteration_thinking = capture.iteration_thinking;
        let admitted = self
            .admit_interrupted_provider_draft(
                capture,
                final_answer_hygiene_scope,
                tx,
                &mut *ctx.persisted_trace_items,
            )
            .await;
        match admitted {
            InterruptedProviderDraftAdmission::Admitted(draft) => {
                self.persist_admitted_interrupted_provider_draft(ctx, draft, iteration_thinking);
                true
            }
            InterruptedProviderDraftAdmission::Absent
            | InterruptedProviderDraftAdmission::Quarantined => false,
        }
    }

    pub(super) async fn run_model_step(
        &self,
        ctx: ModelStepContext<'_>,
    ) -> Result<ModelStepOutcome, CoreError> {
        let ModelStepContext {
            correction_frame,
            control_offer,
            needs_screen_pixels,
            native_search_plan,
            db,
            tx,
            conversation_id,
            turn_id,
            route_kind,
            model,
            max_response_tokens,
            wire_max_response_tokens,
            has_sources,
            privacy_cfg,
            messages,
            active_request,
            request_messages,
            final_answer_hygiene_scope,
            tool_defs,
            accumulated_content,
            persisted_trace_items,
            trace,
            sort_order,
            context_recovery_attempts,
            force_non_streaming_llm,
            reasoning_disabled_for_tool_loop,
            force_answer_only,
            suppress_tools,
            buffer_answer_projection,
            output_recovery,
            total_usage,
            context_window,
            last_prompt_tokens,
            last_context_breakdown,
        } = ctx;

        // -- 4a. Project one model attempt -----------------------------------
        let context_recovery_policy = StreamRecoveryPolicy::default();
        let mut current_request = self.prepare_model_step_request(
            request_messages,
            if suppress_tools { &[] } else { tool_defs },
            ModelStepRequestOptions {
                native_search_plan,
                model,
                conversation_id,
                max_response_tokens,
                wire_max_response_tokens,
                force_answer_only,
                reasoning_disabled_for_tool_loop: *reasoning_disabled_for_tool_loop,
            },
        )?;
        // A user steering message is still part of this turn. Only a new
        // turn should reset the provider's persistent deadline.
        current_request.bind_persistent_turn(turn_id);
        let mut current_request = std::sync::Arc::new(current_request);
        let occupancy_route = self.provider.route_snapshot(&current_request);
        let mut request_context =
            self.request_context_usage(&current_request, context_window, None);
        *last_prompt_tokens = request_context.total_tokens;
        *last_context_breakdown = Some(request_context.clone());
        let _ = tx
            .send(AgentEvent::UsageUpdate {
                usage_total: total_usage.clone(),
                last_prompt_tokens: *last_prompt_tokens,
                context_breakdown: Some(request_context.clone()),
            })
            .await;
        // Cumulative output limits can also change reasoning controls. Validate
        // the final request with those exact controls before opening a sample.
        context_window.validate_request(
            &current_request.messages,
            Some(active_request),
            *last_prompt_tokens,
        )?;
        // The attempt seam owns route-specific replay projection. Keep this
        // request unprojected so an automatic fallback can select a concrete
        // route without inheriting a lossy primary-route projection.
        let mut reasoning_was_requested = request_reasoning_was_requested(&current_request);
        let mut accepted_attempt: Option<model_attempt::AcceptedModelAttempt> = None;
        self.begin_prompt_cache_observation(model, &current_request.messages, tool_defs);
        let accumulated_len_before_iteration = accumulated_content.len();
        let mut full_content = String::new();
        let mut tool_calls: Vec<ToolCallRequest> = Vec::new();
        let mut tool_call_assembly_rejected = false;
        let mut provider_replay = None;
        let mut chunk_usage: Option<Usage> = None;
        let mut streamed_output = StreamingOutput::default();
        let mut refresh_request_context = false;
        let mut iteration_thinking = String::new();
        let mut answer_delta_seen = false;
        let mut thinking_delta_seen = false;
        let mut finish_reason: Option<FinishReason> = None;
        let mut tool_input_session = tool_input_session::ToolInputSession::default();
        let mut tool_run_started_ids: HashSet<String> = HashSet::new();
        let mut chunk_count: usize = 0;
        let mut discarded_sample_tokens = 0_u32;
        let mut stream_interrupted_by_steering: Option<AgentSteeringMessage> = None;
        let mut steering_closed = false;

        let mut pending_procedures = (!self.config.procedural_memory_ids.is_empty()
            && self.config.delegated_task.is_none())
        .then_some(&self.config.procedural_memory_ids);
        let mut model_attempt = model_attempt::ModelAttempt::new(
            self.provider.as_ref(),
            current_request.clone(),
            tx,
            *force_non_streaming_llm,
        )
        .with_cancel_token(self.cancel_token.clone());
        macro_rules! bind_accepted_attempt {
            ($next:expr, $first_for_sample:expr) => {{
                let next: &model_attempt::AcceptedModelAttempt = &$next;
                let sample_changed = accepted_attempt
                    .as_ref()
                    .is_some_and(|current| current.sample_id.as_str() != next.sample_id.as_str());
                if sample_changed {
                    reset_iteration_capture_for_new_sample(
                        accumulated_content,
                        accumulated_len_before_iteration,
                        &mut full_content,
                        &mut tool_calls,
                        &mut tool_call_assembly_rejected,
                        &mut provider_replay,
                        &mut chunk_usage,
                        &mut iteration_thinking,
                        &mut answer_delta_seen,
                        &mut thinking_delta_seen,
                        &mut finish_reason,
                        &mut tool_input_session,
                        &mut tool_run_started_ids,
                        &mut chunk_count,
                        &mut streamed_output,
                    );
                }
                let newly_bound = $first_for_sample || accepted_attempt.is_none() || sample_changed;
                if newly_bound {
                    if let (Some(chat), Some(turn), Some(ids)) =
                        (conversation_id, turn_id, pending_procedures.take())
                    {
                        if let Err(error) = db.record_delivered_procedures(
                            chat,
                            turn,
                            ids,
                            &current_request.messages,
                        ) {
                            warn!("Could not record procedural memory delivery: {error}");
                        }
                    }
                }
                let previous_occupancy_route = accepted_attempt
                    .as_ref()
                    .map(|attempt| &attempt.route_snapshot)
                    .unwrap_or(&occupancy_route);
                if newly_bound
                    && (std::mem::take(&mut refresh_request_context)
                        || sample_changed
                        || !previous_occupancy_route.same_route_identity(&next.route_snapshot)
                        || previous_occupancy_route.replay_policy
                            != next.route_snapshot.replay_policy)
                {
                    request_context = self.request_context_usage(
                        &current_request,
                        context_window,
                        Some(&next.route_snapshot),
                    );
                    *last_prompt_tokens = request_context.total_tokens;
                    *last_context_breakdown = Some(request_context.clone());
                    let _ = tx
                        .send(AgentEvent::UsageUpdate {
                            usage_total: total_usage.clone(),
                            last_prompt_tokens: *last_prompt_tokens,
                            context_breakdown: Some(request_context.clone()),
                        })
                        .await;
                }
                if newly_bound && next.replay_projection_omitted_units > 0 {
                    append_developer_persisted_trace_status(
                        persisted_trace_items,
                        &format!(
                            "provider_replay_boundary: omitted_units={}, provider={}, api_style={}",
                            next.replay_projection_omitted_units,
                            next.route_snapshot.provider_family,
                            next.route_snapshot.api_style_id()
                        ),
                        "warning",
                    );
                }
                if newly_bound {
                    accepted_attempt = Some(next.clone());
                }
            }};
        }

        // Transport setup, the first decoded event and the first semantic
        // token are different milestones. Never wait on diagnostics.
        let report_timing = self.config.request_kind.is_main_agent() && turn_id.is_some();
        let report_launch = |code: &str| {
            if report_timing {
                let _ = tx.try_send(AgentEvent::ControllerStatus {
                    code: code.to_owned(),
                    content: String::new(),
                    tone: None,
                });
            }
        };
        report_launch("model_request_started");
        // The bar may present complete sentences only from a model step
        // without any available action, never a provisional tool round.
        if self.config.request_kind.is_fast_computer_use()
            && current_request.tools.is_none()
            && !buffer_answer_projection
        {
            let _ = tx
                .send(AgentEvent::ControllerStatus {
                    code: "fast_answer_only".into(),
                    content: "Answering without tools".into(),
                    tone: Some("muted".into()),
                })
                .await;
        }
        let mut first_decoded = false;
        let attempt_timing = 'model_attempt: loop {
            let next = async {
                if model_attempt.accepts_steering()
                    && self.steering_rx.is_some()
                    && !steering_closed
                {
                    tokio::select! {
                        biased;
                        _ = self.cancel_token.cancelled() => ModelStepWaitSignal::Cancellation,
                        maybe_steering = self.wait_for_steering_message() => {
                            ModelStepWaitSignal::Steering(maybe_steering)
                        }
                        progress = model_attempt.next() => ModelStepWaitSignal::Progress(Box::new(progress)),
                    }
                } else {
                    tokio::select! {
                        biased;
                        _ = self.cancel_token.cancelled() => ModelStepWaitSignal::Cancellation,
                        progress = model_attempt.next() => ModelStepWaitSignal::Progress(Box::new(progress)),
                    }
                }
            };
            let signal = if let Some((voice, frame)) =
                self.config.voice_correction.as_ref().zip(correction_frame)
            {
                match voice.wait(frame, &self.cancel_token, next).await {
                    Ok(signal) => signal,
                    Err(Some(text)) => {
                        ModelStepWaitSignal::Steering(Some(AgentSteeringMessage::text(text)))
                    }
                    Err(None) => {
                        return Err(CoreError::Cancelled("Desktop voice input stopped.".into()))
                    }
                }
            } else {
                next.await
            };

            let progress = match signal {
                ModelStepWaitSignal::Steering(Some(steering)) => {
                    if let Some(fork) = steering.context_fork {
                        self.queue_context_fork(fork);
                        continue 'model_attempt;
                    }
                    if steering.recovery_control
                        == Some(AgentRecoveryControl::LowerReasoningAndRetry)
                    {
                        let discarded_prompt = self
                            .context_usage_breakdown(
                                model,
                                &current_request.messages,
                                tool_defs,
                                None,
                            )
                            .total_tokens;
                        let discarded_output =
                            crate::conversation::memory::estimate_tokens_for_model(
                                model,
                                &format!("{iteration_thinking}{full_content}"),
                            );
                        discarded_sample_tokens = discarded_sample_tokens
                            .saturating_add(discarded_prompt.saturating_add(discarded_output));
                        let controls = model_recovery::recovery_controls(
                            current_request.provider_type,
                            &current_request.model,
                        );
                        let request = std::sync::Arc::make_mut(&mut current_request);
                        request.reasoning_enabled = controls.reasoning_enabled;
                        request.reasoning_effort = controls.reasoning_effort;
                        request.thinking_budget = controls.thinking_budget;
                        reasoning_was_requested = request_reasoning_was_requested(&current_request);
                        reset_iteration_capture_for_new_sample(
                            accumulated_content,
                            accumulated_len_before_iteration,
                            &mut full_content,
                            &mut tool_calls,
                            &mut tool_call_assembly_rejected,
                            &mut provider_replay,
                            &mut chunk_usage,
                            &mut iteration_thinking,
                            &mut answer_delta_seen,
                            &mut thinking_delta_seen,
                            &mut finish_reason,
                            &mut tool_input_session,
                            &mut tool_run_started_ids,
                            &mut chunk_count,
                            &mut streamed_output,
                        );
                        accepted_attempt = None;
                        refresh_request_context = true;
                        let reason = format!(
                            "User requested a retry with {}; restarting the current model sample.",
                            controls.description,
                        );
                        let _ = tx
                            .send(AgentEvent::StreamReset {
                                reason: "user_requested_model_retry".to_string(),
                                discard_sample: true,
                            })
                            .await;
                        append_internal_persisted_trace_status(
                            persisted_trace_items,
                            &reason,
                            "info",
                        );
                        model_attempt = model_attempt::ModelAttempt::new(
                            self.provider.as_ref(),
                            current_request.clone(),
                            tx,
                            *force_non_streaming_llm,
                        )
                        .with_cancel_token(self.cancel_token.clone());

                        continue 'model_attempt;
                    }
                    stream_interrupted_by_steering = Some(steering);
                    break 'model_attempt None;
                }
                ModelStepWaitSignal::Steering(None) => {
                    steering_closed = true;
                    continue 'model_attempt;
                }
                ModelStepWaitSignal::Cancellation => model_attempt.next().await,
                ModelStepWaitSignal::Progress(progress) => *progress,
            };

            if !first_decoded
                && matches!(&progress, model_attempt::ModelAttemptProgress::Provider(_))
            {
                first_decoded = true;
                report_launch("provider_event_decoded");
            }
            match progress {
                model_attempt::ModelAttemptProgress::StreamOpened => {
                    report_launch("provider_stream_opened")
                }
                model_attempt::ModelAttemptProgress::Provider(
                    model_attempt::ModelAttemptProviderEvent {
                        event: model_attempt::AcceptedProviderEvent::Chunk(chunk),
                        accepted,
                        first_for_sample,
                    },
                ) => {
                    let api_style = accepted.route_snapshot.api_style;
                    if first_for_sample || accepted_attempt.is_none() {
                        bind_accepted_attempt!(accepted, first_for_sample);
                    }
                    let context_changed = chunk.usage.is_some()
                        || chunk.thinking_delta.as_ref().is_some_and(|s| !s.is_empty())
                        || stream_chunk_has_semantic_output(&chunk);
                    if stream_chunk_has_semantic_output(&chunk) {
                        *context_recovery_attempts = 0;
                    }
                    chunk_count += 1;
                    // Keep late reasoning for provider replay/accounting, but
                    // never reopen the live thinking phase after visible text
                    // in this sample. A new model step starts with fresh state.
                    if let Some(ref thinking) = chunk.thinking_delta {
                        if !thinking.is_empty() {
                            thinking_delta_seen = true;
                            iteration_thinking.push_str(thinking);
                            if buffer_answer_projection || !answer_delta_seen {
                                let _ = tx
                                    .send(AgentEvent::Thinking {
                                        content: thinking.clone(),
                                    })
                                    .await;
                            }
                        }
                    }
                    // Forward text deltas.
                    if !chunk.delta.is_empty() {
                        answer_delta_seen = true;
                        full_content.push_str(&chunk.delta);
                        if !buffer_answer_projection {
                            accumulated_content.push_str(&chunk.delta);
                            let _ = tx.send(AgentEvent::TextDelta { delta: chunk.delta }).await;
                        }
                    }
                    // Accumulate tool-call deltas.
                    if let Some(ref tc_delta) = chunk.tool_call_delta {
                        if !streamed_output.accumulate_tool_call(&mut tool_calls, tc_delta) {
                            tool_call_assembly_rejected = true;
                        }

                        // Emit a stable preparing signal while arguments are
                        // still being assembled. Do not stream partial
                        // generic arguments to the UI; they are often
                        // invalid JSON until the provider finishes the call.
                        if let Some((_, tc)) = resolve_delta_target(&tool_calls, tc_delta) {
                            let first_preparing =
                                !tc.name.is_empty() && tool_run_started_ids.insert(tc.id.clone());
                            let should_project = !tc.name.is_empty()
                                && !tc_delta.arguments_delta.is_empty()
                                && tool_input_session.should_project(&tc.id, tc.arguments.len());
                            if first_preparing || should_project {
                                let partial_args_value =
                                    serde_json::from_str::<serde_json::Value>(&tc.arguments)
                                        .unwrap_or(serde_json::Value::Null);
                                let capabilities =
                                    self.tools.run_capabilities(&tc.name, &partial_args_value);
                                let preview_arguments = if matches!(
                                    capabilities.input_streaming,
                                    ToolInputStreamingMode::UiPreview
                                        | ToolInputStreamingMode::ToolConsumesPartial
                                ) {
                                    Some(tc.arguments.as_str())
                                } else {
                                    None
                                };

                                if first_preparing {
                                    let _ = tx
                                        .send(AgentEvent::ToolRunStarted {
                                            run: build_tool_run_item(
                                                &self.tools,
                                                &tc.id,
                                                &tc.name,
                                                ToolRunStatus::Preparing,
                                                preview_arguments,
                                                None,
                                                None,
                                                None,
                                                None,
                                                None,
                                            ),
                                        })
                                        .await;
                                } else if preview_arguments.is_some() {
                                    let _ = tx
                                        .send(AgentEvent::ToolRunUpdated {
                                            run: build_tool_run_item(
                                                &self.tools,
                                                &tc.id,
                                                &tc.name,
                                                ToolRunStatus::Preparing,
                                                preview_arguments,
                                                None,
                                                None,
                                                None,
                                                None,
                                                None,
                                            ),
                                        })
                                        .await;
                                }
                            }
                        }
                    }
                    if let Some(ref fr) = chunk.finish_reason {
                        finish_reason = Some(fr.clone());
                    }
                    if let Some(u) = chunk.usage {
                        request_context.observe_input(u.context_input_tokens(api_style));
                        if let Some(tokens) = u.context_output_tokens(api_style) {
                            streamed_output.observe(
                                tokens,
                                &iteration_thinking,
                                &full_content,
                                &tool_calls,
                            );
                        }
                        chunk_usage = Some(u);
                    }
                    if finish_reason.is_none()
                        && context_changed
                        && streamed_output.publication_due()
                    {
                        let runtime_model =
                            request_context.runtime_model.as_deref().unwrap_or(model);
                        let mut live = request_context.clone();
                        streamed_output
                            .output(
                                runtime_model,
                                &iteration_thinking,
                                &full_content,
                                &tool_calls,
                            )
                            .apply(&mut live);
                        *last_prompt_tokens = live.total_tokens;
                        *last_context_breakdown = Some(live.clone());
                        let _ = tx
                            .send(AgentEvent::UsageUpdate {
                                usage_total: total_usage.clone(),
                                last_prompt_tokens: live.total_tokens,
                                context_breakdown: Some(live),
                            })
                            .await;
                    }
                }
                model_attempt::ModelAttemptProgress::Provider(
                    model_attempt::ModelAttemptProviderEvent {
                        event: model_attempt::AcceptedProviderEvent::HostedTool(tool),
                        accepted,
                        first_for_sample,
                    },
                ) => {
                    if first_for_sample || accepted_attempt.is_none() {
                        bind_accepted_attempt!(accepted, first_for_sample);
                    }

                    *context_recovery_attempts = 0;
                    let status = tool.status;
                    let run = build_provider_hosted_tool_run_item(&self.tools, &tool);
                    match status {
                        ProviderHostedToolStatus::Running => {
                            let event = if tool_run_started_ids.insert(run.call_id.clone()) {
                                AgentEvent::ToolRunStarted { run }
                            } else {
                                AgentEvent::ToolRunUpdated { run }
                            };
                            let _ = tx.send(event).await;
                        }
                        ProviderHostedToolStatus::Completed | ProviderHostedToolStatus::Failed => {
                            if tool_run_started_ids.insert(run.call_id.clone()) {
                                let mut started = run.clone();
                                started.status = ToolRunStatus::Running;
                                started.content = None;
                                started.is_error = None;
                                let _ = tx.send(AgentEvent::ToolRunStarted { run: started }).await;
                            }
                            append_persisted_trace_tool_run(persisted_trace_items, &run);
                            let _ = tx.send(AgentEvent::ToolRunCompleted { run }).await;
                        }
                    }
                }
                model_attempt::ModelAttemptProgress::Provider(
                    model_attempt::ModelAttemptProviderEvent {
                        event: model_attempt::AcceptedProviderEvent::ReplayState(replay),
                        accepted,
                        first_for_sample,
                    },
                ) => {
                    if first_for_sample || accepted_attempt.is_none() {
                        bind_accepted_attempt!(accepted, first_for_sample);
                    }
                    *context_recovery_attempts = 0;
                    if provider_replay
                        .as_ref()
                        .is_some_and(|existing| existing != replay.as_ref())
                    {
                        tool_call_assembly_rejected = true;
                    } else {
                        provider_replay = Some(*replay);
                    }
                }
                model_attempt::ModelAttemptProgress::StreamComplete { accepted, timing } => {
                    bind_accepted_attempt!(accepted, false);

                    info!(
                        "Stream complete: {chunk_count} chunks, {} chars",
                        full_content.len()
                    );
                    break 'model_attempt Some(timing);
                }
                model_attempt::ModelAttemptProgress::Completion(completion) => {
                    let model_attempt::ModelAttemptCompletion {
                        response,
                        accepted,
                        timing,
                        switched_to_non_streaming,
                    } = completion;
                    let api_style = accepted.route_snapshot.api_style;
                    bind_accepted_attempt!(accepted, true);
                    if completion_has_semantic_output(&response) {
                        *context_recovery_attempts = 0;
                    }
                    *force_non_streaming_llm |= switched_to_non_streaming;

                    accumulated_content.truncate(accumulated_len_before_iteration);
                    provider_replay = response.provider_replay;
                    full_content = response.content;
                    answer_delta_seen = !full_content.is_empty();
                    if !buffer_answer_projection {
                        accumulated_content.push_str(&full_content);
                    }
                    iteration_thinking = response.thinking.unwrap_or_default();
                    thinking_delta_seen = !iteration_thinking.is_empty();
                    tool_calls = response.tool_calls.unwrap_or_default();
                    tool_run_started_ids.clear();
                    streamed_output = StreamingOutput::default();
                    if let Some(tokens) = response.usage.context_output_tokens(api_style) {
                        streamed_output.observe(
                            tokens,
                            &iteration_thinking,
                            &full_content,
                            &tool_calls,
                        );
                    }
                    chunk_usage = Some(response.usage);
                    finish_reason = Some(response.finish_reason);

                    if !iteration_thinking.is_empty() {
                        let _ = tx
                            .send(AgentEvent::Thinking {
                                content: iteration_thinking.clone(),
                            })
                            .await;
                    }
                    if !buffer_answer_projection && !full_content.is_empty() {
                        let _ = tx
                            .send(AgentEvent::TextDelta {
                                delta: full_content.clone(),
                            })
                            .await;
                    }
                    for tool_call in &tool_calls {
                        if tool_call.name.is_empty() {
                            continue;
                        }
                        let args_value =
                            serde_json::from_str::<serde_json::Value>(&tool_call.arguments)
                                .unwrap_or(serde_json::Value::Null);
                        let capabilities =
                            self.tools.run_capabilities(&tool_call.name, &args_value);
                        let preview_arguments = if matches!(
                            capabilities.input_streaming,
                            ToolInputStreamingMode::UiPreview
                                | ToolInputStreamingMode::ToolConsumesPartial
                        ) {
                            Some(tool_call.arguments.as_str())
                        } else {
                            None
                        };
                        if tool_run_started_ids.insert(tool_call.id.clone()) {
                            let _ = tx
                                .send(AgentEvent::ToolRunStarted {
                                    run: build_tool_run_item(
                                        &self.tools,
                                        &tool_call.id,
                                        &tool_call.name,
                                        ToolRunStatus::Preparing,
                                        preview_arguments,
                                        None,
                                        None,
                                        None,
                                        None,
                                        None,
                                    ),
                                })
                                .await;
                        }
                    }
                    info!(
                        "Completion complete: {} chars, {} tool calls",
                        full_content.len(),
                        tool_calls.len()
                    );
                    break 'model_attempt Some(timing);
                }
                model_attempt::ModelAttemptProgress::InterruptedAfterReplayBarrier(
                    interruption,
                ) => {
                    let model_attempt::ModelAttemptInterruption {
                        accepted,
                        user_message,
                        trace_message,
                        timing: _timing,
                    } = interruption;
                    bind_accepted_attempt!(accepted, false);
                    warn!("LLM stream interrupted after visible output: {trace_message}");
                    let accepted = accepted_attempt
                        .as_ref()
                        .expect("interrupted visible output has accepted provenance");
                    self.persist_interrupted_provider_draft(
                        assistant_turn::AssistantTurnPersistenceContext {
                            db,
                            conversation_id,
                            turn_id,
                            model,
                            route_kind,
                            persisted_trace_items: &mut *persisted_trace_items,
                            sort_order: &mut *sort_order,
                        },
                        InterruptedProviderDraftCapture {
                            accepted,
                            sample_content: &full_content,
                            iteration_thinking: &iteration_thinking,
                            reasoning_was_requested,
                            output_recovery: buffer_answer_projection.then_some(output_recovery),
                        },
                        final_answer_hygiene_scope,
                        tx,
                    )
                    .await;
                    return Err(emit_recovery_required(
                        tx,
                        db,
                        turn_id,
                        route_kind,
                        persisted_trace_items,
                        user_message,
                        true,
                    )
                    .await);
                }
                model_attempt::ModelAttemptProgress::NeedsContextCompaction(overflow) => {
                    let model_attempt::ModelAttemptContextOverflow {
                        error,
                        timing: _timing,
                    } = overflow;
                    match context_recovery_policy
                        .decide_after_context_overflow(*context_recovery_attempts, &error)
                    {
                        ContextOverflowRecoveryDecision::Compact {
                            attempt,
                            status_message,
                        } => {
                            *context_recovery_attempts = attempt;
                            let _ = tx
                                .send(AgentEvent::Status {
                                    content: status_message,
                                    tone: Some("muted".to_string()),
                                })
                                .await;
                            let recovered = self
                                .recover_context_overflow(
                                    messages,
                                    model,
                                    tx,
                                    context_compaction::CompactionRunContext {
                                        db,
                                        conversation_id,
                                        turn_id,
                                        active_request: Some(active_request),
                                    },
                                    total_usage,
                                )
                                .await?;
                            if !recovered {
                                emit_error_and_finalize_turn(
                                    tx,
                                    db,
                                    trace,
                                    turn_id,
                                    route_kind,
                                    persisted_trace_items,
                                    TurnErrorMessages {
                                        frontend_message: format!(
                                            "Context overflow could not be reduced further: {error}"
                                        ),
                                        trace_message: error.to_string(),
                                    },
                                )
                                .await;
                                return Err(error);
                            }
                            if accepted_attempt.is_some() {
                                reset_iteration_capture_for_new_sample(
                                    accumulated_content,
                                    accumulated_len_before_iteration,
                                    &mut full_content,
                                    &mut tool_calls,
                                    &mut tool_call_assembly_rejected,
                                    &mut provider_replay,
                                    &mut chunk_usage,
                                    &mut iteration_thinking,
                                    &mut answer_delta_seen,
                                    &mut thinking_delta_seen,
                                    &mut finish_reason,
                                    &mut tool_input_session,
                                    &mut tool_run_started_ids,
                                    &mut chunk_count,
                                    &mut streamed_output,
                                );
                            }
                            accepted_attempt = None;
                            refresh_request_context = true;
                            let request = std::sync::Arc::make_mut(&mut current_request);
                            request.messages =
                                prompt_ir::messages_for_model_step(messages, force_answer_only);
                            observed_controls::ControlOffer::reconcile(
                                control_offer,
                                request,
                                tool_defs,
                            );
                            model_attempt = model_attempt::ModelAttempt::new(
                                self.provider.as_ref(),
                                current_request.clone(),
                                tx,
                                *force_non_streaming_llm,
                            )
                            .with_cancel_token(self.cancel_token.clone());

                            continue 'model_attempt;
                        }
                        ContextOverflowRecoveryDecision::GiveUp { user_message } => {
                            emit_error_and_finalize_turn(
                                tx,
                                db,
                                trace,
                                turn_id,
                                route_kind,
                                persisted_trace_items,
                                TurnErrorMessages {
                                    frontend_message: user_message,
                                    trace_message: error.to_string(),
                                },
                            )
                            .await;
                            return Err(error);
                        }
                    }
                }
                model_attempt::ModelAttemptProgress::Failed(failure) => {
                    let model_attempt::ModelAttemptFailure {
                        stage: _stage,
                        error,
                        user_message,
                        trace_message,
                        accepted,
                        timing: _timing,
                    } = failure;
                    if matches!(
                        error,
                        CoreError::StreamIncomplete(_)
                            | CoreError::TransientLlm(_)
                            | CoreError::RateLimited { .. }
                            | CoreError::ProviderUnavailable { .. }
                    ) {
                        if let Some(accepted) = accepted.as_ref() {
                            self.persist_interrupted_provider_draft(
                                assistant_turn::AssistantTurnPersistenceContext {
                                    db,
                                    conversation_id,
                                    turn_id,
                                    model,
                                    route_kind,
                                    persisted_trace_items: &mut *persisted_trace_items,
                                    sort_order: &mut *sort_order,
                                },
                                InterruptedProviderDraftCapture {
                                    accepted,
                                    sample_content: &full_content,
                                    iteration_thinking: &iteration_thinking,
                                    reasoning_was_requested,
                                    output_recovery: buffer_answer_projection
                                        .then_some(output_recovery),
                                },
                                final_answer_hygiene_scope,
                                tx,
                            )
                            .await;
                        }
                        return Err(emit_recovery_required(tx, db, turn_id, route_kind,
                            persisted_trace_items,
                            format!("{user_message} Completed work was kept. Resume this task to continue from its checkpoint."), false).await);
                    }
                    error!("LLM model attempt failed: {trace_message}");
                    emit_error_and_finalize_turn(
                        tx,
                        db,
                        trace,
                        turn_id,
                        route_kind,
                        persisted_trace_items,
                        TurnErrorMessages {
                            frontend_message: user_message,
                            trace_message,
                        },
                    )
                    .await;
                    return Err(error);
                }
                model_attempt::ModelAttemptProgress::Cancelled(cancellation) => {
                    let model_attempt::ModelAttemptCancellation {
                        message,
                        accepted,
                        timing: _timing,
                    } = cancellation;
                    if let Some(accepted) = accepted {
                        bind_accepted_attempt!(accepted, false);
                        let accepted = accepted_attempt
                            .as_ref()
                            .expect("accepted cancellation preserves provider provenance");
                        self.persist_interrupted_provider_draft(
                            assistant_turn::AssistantTurnPersistenceContext {
                                db,
                                conversation_id,
                                turn_id,
                                model,
                                route_kind,
                                persisted_trace_items: &mut *persisted_trace_items,
                                sort_order: &mut *sort_order,
                            },
                            InterruptedProviderDraftCapture {
                                accepted,
                                sample_content: &full_content,
                                iteration_thinking: &iteration_thinking,
                                reasoning_was_requested,
                                output_recovery: buffer_answer_projection
                                    .then_some(output_recovery),
                            },
                            final_answer_hygiene_scope,
                            tx,
                        )
                        .await;
                    }
                    warn!("LLM model attempt cancelled: {message}");
                    emit_error_and_finalize_turn(
                        tx,
                        db,
                        trace,
                        turn_id,
                        route_kind,
                        persisted_trace_items,
                        TurnErrorMessages {
                            frontend_message: message.clone(),
                            trace_message: message.clone(),
                        },
                    )
                    .await;
                    return Err(CoreError::Cancelled(message));
                }
            }
        };

        drop(model_attempt);
        if let Some(steering) = stream_interrupted_by_steering {
            let steering_messages = self.collect_steering_messages(Some(steering));
            let has_effective_steering = steering_messages
                .iter()
                .any(Self::steering_message_has_effective_content);
            if !full_content.trim().is_empty() {
                let accepted = accepted_attempt
                    .as_ref()
                    .expect("visible steering draft has accepted provenance");
                let admitted = self
                    .admit_interrupted_provider_draft(
                        InterruptedProviderDraftCapture {
                            accepted,
                            sample_content: &full_content,
                            iteration_thinking: &iteration_thinking,
                            reasoning_was_requested,
                            output_recovery: buffer_answer_projection.then_some(output_recovery),
                        },
                        final_answer_hygiene_scope,
                        tx,
                        persisted_trace_items,
                    )
                    .await;
                if let InterruptedProviderDraftAdmission::Admitted(draft) = admitted {
                    messages.push(draft.message.clone());
                    if has_effective_steering {
                        self.persist_admitted_interrupted_provider_draft(
                            assistant_turn::AssistantTurnPersistenceContext {
                                db,
                                conversation_id,
                                turn_id,
                                model,
                                route_kind,
                                persisted_trace_items: &mut *persisted_trace_items,
                                sort_order: &mut *sort_order,
                            },
                            draft,
                            &iteration_thinking,
                        );
                    }
                }
            }
            let steering_texts = {
                let mut steering_ctx = SteeringDrainContext {
                    needs_screen_pixels,
                    db,
                    conversation_id,
                    tx,
                    model,
                    sort_order,
                    privacy_cfg,
                };
                self.apply_steering_messages(messages, &mut steering_ctx, steering_messages)
                    .await
            };
            if steering_texts.is_empty() {
                return Ok(ModelStepOutcome::Restart {
                    prompt_was_compacted: false,
                    steering_texts,
                });
            }
            final_answer_hygiene_scope.observe_user_texts(&steering_texts);
            let _ = tx
                .send(AgentEvent::StreamReset {
                    reason: "steering_restart".to_string(),
                    discard_sample: true,
                })
                .await;
            accumulated_content.truncate(accumulated_len_before_iteration);
            self.expand_tool_defs_for_steering(tool_defs, &steering_texts, has_sources);
            append_internal_persisted_trace_status(
                persisted_trace_items,
                "Applied user steering during streaming and restarted the model response.",
                "info",
            );
            if let Some(tid) = turn_id {
                let trace = build_turn_trace(route_kind, persisted_trace_items);
                let _ = db.update_conversation_turn_progress(
                    tid,
                    Some(&format!("{:?}", route_kind)),
                    Some(&trace),
                );
            }
            // Restart with intact evidence; the shared pre-request window
            // preparation owns all summary/history reduction decisions.
            return Ok(ModelStepOutcome::Restart {
                prompt_was_compacted: false,
                steering_texts,
            });
        }

        let mut attempt_timing =
            attempt_timing.expect("completed model attempt must report timing");
        let accepted_attempt = accepted_attempt.ok_or_else(|| {
            CoreError::Internal(
                "Completed model attempt did not bind provider provenance".to_string(),
            )
        })?;
        let mut accepted_sample_id = accepted_attempt.sample_id;
        let mut accepted_replay_omitted_units = accepted_attempt.replay_projection_omitted_units;
        let mut accepted_route_snapshot = accepted_attempt.route_snapshot;

        let captured_output_payload = crate::llm::provider_turn::ProviderReplayPayload::capture(
            &accepted_route_snapshot,
            Some(&iteration_thinking),
            &tool_calls,
        );
        let output_payload = provider_replay
            .clone()
            .filter(crate::llm::provider_turn::ProviderReplayPayload::is_present)
            .unwrap_or(captured_output_payload);
        // DeepSeek can return an exact tool batch without reasoning, including
        // after the adapter's same-route history repair. Continue the tool loop
        // without requiring reasoning state the provider confirms never existed.
        if accepted_route_snapshot.replay_policy == ReasoningReplayPolicy::OpaqueSignature
            && iteration_thinking.trim().is_empty()
            && provider_replay.as_ref().is_some_and(|replay| {
                replay
                    .attests_deepseek_calls_without_reasoning(&accepted_route_snapshot, &tool_calls)
            })
        {
            accepted_route_snapshot.replay_policy = ReasoningReplayPolicy::NotRequired;
            *reasoning_disabled_for_tool_loop = true;
        }
        let effective_replay_policy = effective_sample_replay_policy(
            accepted_route_snapshot.replay_policy,
            &iteration_thinking,
            &output_payload,
            &tool_calls,
        );
        if effective_replay_policy != accepted_route_snapshot.replay_policy {
            accepted_route_snapshot.replay_policy = effective_replay_policy;
            append_developer_persisted_trace_status(
                    persisted_trace_items,
                    "provider_replay_sample: no reasoning state was present, so this tool sample requires no reasoning replay",
                    "info",
                );
        }
        let current_accepted_route = &accepted_route_snapshot;
        let unsafe_tool_turn = !tool_calls.is_empty()
            && !current_accepted_route
                .replay_policy
                .authorizes_tool_call(output_payload.is_present());
        if unsafe_tool_turn {
            let rejected_stream_sample = crate::llm::provider_turn::ProviderTurnEnvelope::capture(
                Uuid::new_v4().to_string(),
                accepted_sample_id.clone(),
                current_accepted_route.clone(),
                full_content.clone(),
                crate::llm::reasoning_replay::sanitize_reasoning_text(Some(&iteration_thinking))
                    .as_deref(),
                None,
                tool_calls.clone(),
                reasoning_was_requested,
            );
            self.persist_provider_sample_without_message(
                db,
                conversation_id,
                turn_id,
                &rejected_stream_sample,
            )?;
            append_developer_persisted_trace_status(
                    persisted_trace_items,
                    "reasoning_replay_recovery: tool calls omitted required replay payload; starting a new reasoning-disabled sample before dispatch",
                    "warning",
                );
            let _ = tx
                    .send(AgentEvent::ControllerStatus {
                        code: "reasoning_replay_recovery".to_string(),
                        content: "The provider omitted replay state required for a safe tool turn. Restarting this step before any tool runs.".to_string(),
                        tone: Some("warning".to_string()),
                    })
                    .await;

            let required_route = current_accepted_route.clone();
            let mut safe_request = current_request.as_ref().clone();
            let safe_controls =
                model_recovery::recovery_controls(safe_request.provider_type, &safe_request.model);
            safe_request.reasoning_enabled = safe_controls.reasoning_enabled;
            safe_request.reasoning_effort = safe_controls.reasoning_effort;
            safe_request.thinking_budget = safe_controls.thinking_budget;
            let safe_reasoning_was_requested = request_reasoning_was_requested(&safe_request);
            let safe_completion = loop {
                let mut safe_attempt = model_attempt::ModelAttempt::new(
                    self.provider.as_ref(),
                    safe_request.clone(),
                    tx,
                    true,
                )
                .with_cancel_token(self.cancel_token.clone());
                let safe_progress = tokio::select! {
                    biased;
                    _ = self.cancel_token.cancelled() => safe_attempt.next().await,
                    _ = self.wait_for_user_steering() => {
                        // None of the rejected sample's previews were admitted.
                        accumulated_content.truncate(accumulated_len_before_iteration);
                        let _ = tx.send(AgentEvent::StreamReset {
                            reason: "steering_restart".into(),
                            discard_sample: true,
                        }).await;
                        return Ok(ModelStepOutcome::Restart {
                            prompt_was_compacted: false,
                            steering_texts: Vec::new(),
                        });
                    }
                    progress = safe_attempt.next() => progress,
                };
                match safe_progress {
                    model_attempt::ModelAttemptProgress::Completion(completion) => {
                        break completion;
                    }
                    model_attempt::ModelAttemptProgress::NeedsContextCompaction(overflow) => {
                        let model_attempt::ModelAttemptContextOverflow {
                            error,
                            timing: _timing,
                        } = overflow;
                        match context_recovery_policy
                            .decide_after_context_overflow(*context_recovery_attempts, &error)
                        {
                            ContextOverflowRecoveryDecision::Compact {
                                attempt,
                                status_message,
                            } => {
                                *context_recovery_attempts = attempt;
                                let _ = tx
                                    .send(AgentEvent::Status {
                                        content: status_message,
                                        tone: Some("muted".to_string()),
                                    })
                                    .await;
                                let recovered = match self
                                    .recover_context_overflow(
                                        messages,
                                        model,
                                        tx,
                                        context_compaction::CompactionRunContext {
                                            db,
                                            conversation_id,
                                            turn_id,
                                            active_request: Some(active_request),
                                        },
                                        total_usage,
                                    )
                                    .await
                                {
                                    Ok(recovered) => recovered,
                                    Err(recovery_error) => {
                                        let trace_message = format!(
                                            "reasoning_replay_safe_restart_context_recovery_failed: {recovery_error}"
                                        );
                                        append_developer_persisted_trace_status(
                                            persisted_trace_items,
                                            &trace_message,
                                            "error",
                                        );
                                        emit_error_and_finalize_turn(
                                            tx,
                                            db,
                                            trace,
                                            turn_id,
                                            route_kind,
                                            persisted_trace_items,
                                            TurnErrorMessages {
                                                frontend_message: "Context recovery failed while preparing a replay-safe tool step. No tools were executed.".to_string(),
                                                trace_message,
                                            },
                                        )
                                        .await;
                                        return Err(recovery_error);
                                    }
                                };
                                if !recovered {
                                    emit_error_and_finalize_turn(
                                        tx,
                                        db,
                                        trace,
                                        turn_id,
                                        route_kind,
                                        persisted_trace_items,
                                        TurnErrorMessages {
                                            frontend_message: format!(
                                                "Context overflow could not be reduced for the replay-safe tool step: {error}"
                                            ),
                                            trace_message: error.to_string(),
                                        },
                                    )
                                    .await;
                                    return Err(error);
                                }
                                safe_request.messages =
                                    prompt_ir::messages_for_model_step(messages, force_answer_only);
                                observed_controls::ControlOffer::reconcile(
                                    control_offer,
                                    &mut safe_request,
                                    tool_defs,
                                );
                            }
                            ContextOverflowRecoveryDecision::GiveUp { user_message } => {
                                emit_error_and_finalize_turn(
                                    tx,
                                    db,
                                    trace,
                                    turn_id,
                                    route_kind,
                                    persisted_trace_items,
                                    TurnErrorMessages {
                                        frontend_message: user_message,
                                        trace_message: error.to_string(),
                                    },
                                )
                                .await;
                                return Err(error);
                            }
                        }
                    }
                    model_attempt::ModelAttemptProgress::Failed(failure) => {
                        let model_attempt::ModelAttemptFailure {
                            stage,
                            error,
                            user_message,
                            trace_message: provider_trace_message,
                            accepted: _accepted,
                            timing: _timing,
                        } = failure;
                        if matches!(
                            error,
                            CoreError::StreamIncomplete(_)
                                | CoreError::TransientLlm(_)
                                | CoreError::RateLimited { .. }
                                | CoreError::ProviderUnavailable { .. }
                        ) {
                            return Err(emit_recovery_required(
                                tx,
                                db,
                                turn_id,
                                route_kind,
                                persisted_trace_items,
                                user_message,
                                false,
                            )
                            .await);
                        }
                        let trace_message = format!(
                            "reasoning_replay_safe_restart_failed: provider={}, model={}, stage={stage:?}, error={provider_trace_message}",
                            self.provider.name(),
                            model
                        );
                        append_developer_persisted_trace_status(
                            persisted_trace_items,
                            &trace_message,
                            "error",
                        );
                        emit_error_and_finalize_turn(
                            tx,
                            db,
                            trace,
                            turn_id,
                            route_kind,
                            persisted_trace_items,
                            TurnErrorMessages {
                                frontend_message: "The provider could not safely restart the incomplete tool step. No tools were executed.".to_string(),
                                trace_message: trace_message.clone(),
                            },
                        )
                        .await;
                        return Err(CoreError::Agent(trace_message));
                    }
                    model_attempt::ModelAttemptProgress::Cancelled(cancellation) => {
                        let model_attempt::ModelAttemptCancellation {
                            message,
                            accepted: _accepted,
                            timing: _timing,
                        } = cancellation;
                        let trace_message =
                            format!("reasoning_replay_safe_restart_cancelled: {message}");
                        append_developer_persisted_trace_status(
                            persisted_trace_items,
                            &trace_message,
                            "error",
                        );
                        emit_error_and_finalize_turn(
                            tx,
                            db,
                            trace,
                            turn_id,
                            route_kind,
                            persisted_trace_items,
                            TurnErrorMessages {
                                frontend_message: message.clone(),
                                trace_message,
                            },
                        )
                        .await;
                        return Err(CoreError::Cancelled(message));
                    }
                    unexpected => {
                        let progress_kind = match &unexpected {
                            model_attempt::ModelAttemptProgress::StreamOpened => "stream_opened",
                            model_attempt::ModelAttemptProgress::Provider(_) => "provider_output",
                            model_attempt::ModelAttemptProgress::StreamComplete { .. } => {
                                "stream_complete"
                            }
                            model_attempt::ModelAttemptProgress::InterruptedAfterReplayBarrier(
                                _,
                            ) => "interrupted_after_replay_barrier",
                            model_attempt::ModelAttemptProgress::Completion(_) => "completion",
                            model_attempt::ModelAttemptProgress::NeedsContextCompaction(_) => {
                                "context_compaction"
                            }
                            model_attempt::ModelAttemptProgress::Failed(_) => "failed",
                            model_attempt::ModelAttemptProgress::Cancelled(_) => "cancelled",
                        };
                        let trace_message = format!(
                            "reasoning_replay_safe_restart_unexpected_progress: {progress_kind}"
                        );
                        append_developer_persisted_trace_status(
                            persisted_trace_items,
                            &trace_message,
                            "error",
                        );
                        emit_error_and_finalize_turn(
                            tx,
                            db,
                            trace,
                            turn_id,
                            route_kind,
                            persisted_trace_items,
                            TurnErrorMessages {
                                frontend_message: "The provider returned an invalid state while preparing a replay-safe tool step. No tools were executed.".to_string(),
                                trace_message: trace_message.clone(),
                            },
                        )
                        .await;
                        return Err(CoreError::Internal(trace_message));
                    }
                }
            };

            let model_attempt::ModelAttemptCompletion {
                response,
                accepted: safe_accepted,
                timing: safe_timing,
                switched_to_non_streaming: _switched_to_non_streaming,
            } = safe_completion;
            let safe_route = safe_accepted.route_snapshot.clone();
            if !required_route.same_route_identity(&safe_route) {
                let route_changed_sample =
                    crate::llm::provider_turn::ProviderTurnEnvelope::capture_with_replay_payload(
                        Uuid::new_v4().to_string(),
                        safe_accepted.sample_id.clone(),
                        safe_route.clone(),
                        response.content.clone(),
                        response.thinking.as_deref(),
                        response.thinking.as_deref(),
                        response.tool_calls.clone().unwrap_or_default(),
                        safe_reasoning_was_requested,
                        response.provider_replay.clone(),
                    );
                self.persist_provider_sample_without_message(
                    db,
                    conversation_id,
                    turn_id,
                    &route_changed_sample,
                )?;
                let trace_message = format!(
                    "reasoning_replay_safe_restart_route_changed: from={}:{} to={}:{}",
                    required_route.provider_family,
                    required_route.api_style_id(),
                    safe_route.provider_family,
                    safe_route.api_style_id()
                );
                emit_error_and_finalize_turn(
                    tx,
                    db,
                    trace,
                    turn_id,
                    route_kind,
                    persisted_trace_items,
                    TurnErrorMessages {
                        frontend_message: "The provider could not safely restart the tool step on the same route. No tools were executed.".to_string(),
                        trace_message: trace_message.clone(),
                    },
                )
                .await;
                return Err(CoreError::Agent(trace_message));
            }
            let safe_tool_calls = response.tool_calls.as_deref().unwrap_or_default();
            let safe_payload = response
                .provider_replay
                .clone()
                .filter(crate::llm::provider_turn::ProviderReplayPayload::is_present)
                .unwrap_or_else(|| {
                    crate::llm::provider_turn::ProviderReplayPayload::capture(
                        &safe_route,
                        response.thinking.as_deref(),
                        safe_tool_calls,
                    )
                });
            if !safe_tool_calls.is_empty()
                && !safe_route
                    .replay_policy
                    .authorizes_tool_call(safe_payload.is_present())
            {
                let rejected_safe_restart =
                    crate::llm::provider_turn::ProviderTurnEnvelope::capture(
                        Uuid::new_v4().to_string(),
                        safe_accepted.sample_id.clone(),
                        safe_route.clone(),
                        response.content.clone(),
                        response.thinking.as_deref(),
                        None,
                        safe_tool_calls.to_vec(),
                        safe_reasoning_was_requested,
                    );
                self.persist_provider_sample_without_message(
                    db,
                    conversation_id,
                    turn_id,
                    &rejected_safe_restart,
                )?;
                let trace_message = format!(
                    "reasoning_replay_safe_restart_payload_missing: provider={}, model={}, api_style={}",
                    safe_route.provider_family,
                    safe_route.model_id,
                    safe_route.api_style_id()
                );
                emit_error_and_finalize_turn(
                    tx,
                    db,
                    trace,
                    turn_id,
                    route_kind,
                    persisted_trace_items,
                    TurnErrorMessages {
                        frontend_message: "The provider's safe restart was still missing mandatory signed replay state. No tools were executed.".to_string(),
                        trace_message: trace_message.clone(),
                    },
                )
                .await;
                return Err(CoreError::Agent(trace_message));
            }
            if safe_accepted.replay_projection_omitted_units > 0 {
                append_developer_persisted_trace_status(
                    persisted_trace_items,
                    &format!(
                        "provider_replay_boundary: omitted_units={}, provider={}, api_style={}",
                        safe_accepted.replay_projection_omitted_units,
                        safe_route.provider_family,
                        safe_route.api_style_id()
                    ),
                    "warning",
                );
            }
            accepted_sample_id = safe_accepted.sample_id;
            accepted_replay_omitted_units = safe_accepted.replay_projection_omitted_units;
            accepted_route_snapshot = safe_route;
            attempt_timing = safe_timing;
            request_context = self.request_context_usage(
                &safe_request,
                context_window,
                Some(&accepted_route_snapshot),
            );
            let request = std::sync::Arc::make_mut(&mut current_request);
            request.messages = safe_request.messages;
            request.tools = safe_request.tools;
            if completion_has_semantic_output(&response) {
                *context_recovery_attempts = 0;
            }
            *reasoning_disabled_for_tool_loop = true;
            reasoning_was_requested = safe_reasoning_was_requested;
            let reset_trace = format!(
                "The provider omitted required replay state, so Nexa safely restarted the same route with {} before any tool ran.",
                safe_controls.description
            );
            append_developer_persisted_trace_status(persisted_trace_items, &reset_trace, "warning");

            provider_replay = response.provider_replay;
            let recovered_tool_calls = response.tool_calls.unwrap_or_default();
            let recovered_thinking =
                crate::llm::reasoning_replay::sanitize_reasoning_text(response.thinking.as_deref());
            let _ = tx
                .send(AgentEvent::StreamReset {
                    reason: "provider_replay_safe_restart".to_string(),
                    discard_sample: true,
                })
                .await;
            accumulated_content.truncate(accumulated_len_before_iteration);
            full_content = response.content;
            answer_delta_seen = !full_content.is_empty();
            if !buffer_answer_projection {
                accumulated_content.push_str(&full_content);
            }
            iteration_thinking = recovered_thinking.unwrap_or_default();
            thinking_delta_seen = !iteration_thinking.is_empty();
            tool_calls = recovered_tool_calls;
            tool_run_started_ids.clear();
            streamed_output = StreamingOutput::default();
            if let Some(tokens) = response
                .usage
                .context_output_tokens(accepted_route_snapshot.api_style)
            {
                streamed_output.observe(tokens, &iteration_thinking, &full_content, &tool_calls);
            }
            chunk_usage = Some(response.usage);
            finish_reason = Some(response.finish_reason);
            if !iteration_thinking.is_empty() {
                let _ = tx
                    .send(AgentEvent::Thinking {
                        content: iteration_thinking.clone(),
                    })
                    .await;
            }
            if !buffer_answer_projection && !full_content.is_empty() {
                let _ = tx
                    .send(AgentEvent::TextDelta {
                        delta: full_content.clone(),
                    })
                    .await;
            }
        }

        self.refresh_prompt_cache_observation(
            model,
            &current_request.messages,
            current_request.tools.as_deref().unwrap_or_default(),
        );
        let primary_route = self.provider.route_snapshot(&current_request);
        if primary_route.same_route_identity(&accepted_route_snapshot) {
            self.observe_projected_context_input(
                &current_request,
                &primary_route,
                chunk_usage
                    .as_ref()
                    .map(|usage| usage.context_input_tokens(accepted_route_snapshot.api_style)),
            );
        }
        let calibration_tokens = if primary_route.same_route_identity(&accepted_route_snapshot)
            && accepted_replay_omitted_units == 0
            && matches!(
                self.provider.replay_history_projection(&current_request),
                crate::llm::ReplayHistoryProjection::Caller(_)
            ) {
            chunk_usage
                .as_ref()
                .map(|usage| usage.context_input_tokens(accepted_route_snapshot.api_style))
        } else {
            None
        };
        self.observe_context_input_tokens(
            model,
            &current_request.messages,
            current_request.tools.as_deref().unwrap_or_default(),
            calibration_tokens,
        );

        let prompt_cache_observation =
            self.complete_prompt_cache_observation(chunk_usage.as_ref(), None);

        // Some otherwise OpenAI-compatible providers close a successful tool
        // stream without repeating a finish reason. A clean transport close
        // plus a fully sealable batch is still an unambiguous tool boundary.
        // Malformed, duplicate, oversized, or ambiguous assemblies remain
        // quarantined by the canonical seal in the turn loop.
        if finish_reason.is_none()
            && !tool_calls.is_empty()
            && VerifiedToolCallBatch::seal(tool_calls.clone(), tool_call_assembly_rejected, true)
                .is_ok()
        {
            finish_reason = Some(FinishReason::ToolCalls);
        }

        if let Some(usage) = &chunk_usage {
            request_context
                .observe_input(usage.context_input_tokens(accepted_route_snapshot.api_style));
        }
        streamed_output
            .output(
                &accepted_route_snapshot.model_id,
                &iteration_thinking,
                &full_content,
                &tool_calls,
            )
            .apply(&mut request_context);
        Ok(ModelStepOutcome::Completed(Box::new(ModelStepOutput {
            context_breakdown: request_context,
            full_content,
            tool_calls,
            tool_call_assembly_rejected,
            provider_replay,
            chunk_usage,
            iteration_thinking,
            answer_delta_seen,
            thinking_delta_seen,
            finish_reason,
            tool_run_started_ids,
            prompt_cache_observation,
            request_latency_ms: attempt_timing.request_latency_ms,
            time_to_first_token_ms: attempt_timing.time_to_first_token_ms,
            sample_id: accepted_sample_id,
            route_snapshot: accepted_route_snapshot,
            reasoning_was_requested,
            discarded_sample_tokens,
        })))
    }
}

#[cfg(test)]
impl AgentExecutor {
    pub(crate) fn normal_request_for_test(
        provider: Box<dyn LlmProvider>,
        provider_type: ProviderType,
        model: &str,
        effort: Option<ReasoningEffort>,
    ) -> CompletionRequest {
        let executor = Self::new(
            provider,
            ToolRegistry::new(),
            AgentConfig {
                model: Some(model.into()),
                provider_type: Some(provider_type),
                reasoning_effort: effort,
                ..Default::default()
            },
        );
        executor
            .prepare_model_step_request(
                vec![Message::text(Role::User, "Hello")],
                &[],
                ModelStepRequestOptions {
                    native_search_plan: Default::default(),
                    model,
                    conversation_id: None,
                    max_response_tokens: 8192,
                    wire_max_response_tokens: None,
                    force_answer_only: false,
                    reasoning_disabled_for_tool_loop: false,
                },
            )
            .unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_sample_without_reasoning_state_does_not_require_replay() {
        let tool_call = ToolCallRequest {
            id: "call-1".to_string(),
            name: "read_file".to_string(),
            arguments: r#"{"path":"README.md"}"#.to_string(),
            thought_signature: None,
        };

        assert_eq!(
            effective_sample_replay_policy(
                ReasoningReplayPolicy::Unknown,
                "",
                &crate::llm::provider_turn::ProviderReplayPayload::None,
                std::slice::from_ref(&tool_call),
            ),
            ReasoningReplayPolicy::NotRequired
        );
        assert_eq!(
            effective_sample_replay_policy(
                ReasoningReplayPolicy::Unknown,
                "visible reasoning",
                &crate::llm::provider_turn::ProviderReplayPayload::None,
                std::slice::from_ref(&tool_call),
            ),
            ReasoningReplayPolicy::Unknown
        );

        let signed_call = ToolCallRequest {
            thought_signature: Some("unverified-signature".to_string()),
            ..tool_call
        };
        assert_eq!(
            effective_sample_replay_policy(
                ReasoningReplayPolicy::Forbidden,
                "",
                &crate::llm::provider_turn::ProviderReplayPayload::None,
                &[signed_call],
            ),
            ReasoningReplayPolicy::Forbidden
        );
    }

    fn tool(name: &str) -> ToolDefinition {
        ToolDefinition {
            name: name.to_string(),
            description: name.to_string(),
            parameters: serde_json::json!({"type": "object"}),
        }
    }

    #[test]
    fn native_search_plan_is_validated_only_for_an_exposed_search_tool() {
        let unsupported = crate::llm::native_search::NativeSearchPlan {
            mode: crate::llm::native_search::SearchExecutionMode::ProviderNative,
            ..crate::llm::native_search::NativeSearchPlan::default()
        };
        let hidden = request_tools_with_native_search_plan(&[tool("read_file")], unsupported)
            .expect("ordinary routes must not validate a hidden search capability");
        assert!(!hidden
            .iter()
            .any(crate::llm::native_search::is_native_marker));
        assert_eq!(hidden[0].name, "read_file");

        let error = request_tools_with_native_search_plan(
            &[tool(crate::llm::native_search::LOCAL_WEB_SEARCH_TOOL)],
            unsupported,
        )
        .expect_err("an exposed provider-native search must remain fail-closed");
        assert!(error.to_string().contains("unavailable"));

        let supported = crate::llm::native_search::NativeSearchPlan {
            mode: crate::llm::native_search::SearchExecutionMode::ProviderNative,
            dialect: Some(crate::llm::native_search::NativeSearchDialect::OpenAiResponses),
            capability: Some(crate::model_catalog::NativeWebSearchCapability {
                dialect: crate::llm::native_search::NativeSearchDialect::OpenAiResponses,
                supports_domains: true,
                supports_recency: false,
                supports_locale: false,
                supports_location: true,
                supports_citations: true,
                supports_stream_events: true,
                can_mix_client_tools: true,
            }),
            trusted_endpoint: true,
            provider_engine: crate::llm::native_search::ProviderNativeSearchEngine::Auto,
        };
        let visible = request_tools_with_native_search_plan(
            &[tool(crate::llm::native_search::LOCAL_WEB_SEARCH_TOOL)],
            supported,
        )
        .expect("trusted exposed search");
        assert!(visible
            .iter()
            .any(crate::llm::native_search::is_native_marker));
    }

    #[test]
    fn multiple_source_turns_prefer_router_search_only_in_auto_mode() {
        use crate::llm::native_search::{is_native_marker, SearchExecutionMode};

        let tools = [tool("web_search"), tool("web_research_context")];
        for mode in [
            SearchExecutionMode::Auto,
            SearchExecutionMode::ProviderNative,
            SearchExecutionMode::NexaRouter,
            SearchExecutionMode::Hybrid,
        ] {
            let plan =
                NativeSearchPlan::resolve(mode, ProviderType::DeepSeek, None, "deepseek-flash");
            for (min_sources, query, research) in [
                (1, "Quickly check the latest release online.", false),
                (
                    1,
                    "Search the web and compare three independent sources.",
                    true,
                ),
                (1, "请联网查三家独立来源并交叉验证。", true),
                (3, "Look up the release online.", true),
            ] {
                let prefer_research =
                    min_sources > 1 || route::requests_multi_source_research(query);
                let projected = request_tools_with_native_search_plan(
                    &tools,
                    plan.for_research(prefer_research),
                )
                .unwrap();
                assert_eq!(
                    projected.iter().any(is_native_marker),
                    mode != SearchExecutionMode::NexaRouter
                        && !(mode == SearchExecutionMode::Auto && research)
                );
                assert!(projected
                    .iter()
                    .any(|tool| tool.name == "web_research_context"));
            }
        }
    }
}
