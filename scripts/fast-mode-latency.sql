-- Read-only SQLite report. Run with a read-only connection to nexa.db.
-- Bind :since and :until to UTC timestamps for a half-open interval.
-- Bind :surface to 'bar' (default), 'device' (phone or paired chat) or 'all'.
-- NULL dates select the latest 50 finished matching turns across all dates.
-- No message text, target names, tool arguments, screenshots or IDs in output.
-- The Python reader substitutes an empty progress relation on pre-v193
-- databases. Coverage then remains unknown, never inferred from chat text.
WITH turns AS MATERIALIZED (
    SELECT r.id, r.turn_id, r.started_at, r.finished_at, r.status,
           CASE WHEN r.conversation_id GLOB 'fast-control-*' THEN 'bar' ELSE 'device' END AS origin,
           CASE WHEN r.error_message LIKE 'Operation cancelled:%' THEN 'cancelled'
                WHEN r.error_message = 'run_event_persistence_failed' THEN 'event_write'
                WHEN r.error_message LIKE 'Agent error: agent_loop_stopped:%' THEN 'loop_stopped'
                WHEN r.error_message IS NOT NULL THEN 'other' END AS failure
    FROM agent_task_runs r JOIN messages m ON m.id = r.user_message_id
    WHERE m.display_artifact_kind = 'fastComputerUse'
      AND (coalesce(:surface, 'bar') = 'all' OR coalesce(:surface, 'bar') =
           CASE WHEN r.conversation_id GLOB 'fast-control-*' THEN 'bar' ELSE 'device' END)
      AND r.started_at IS NOT NULL AND r.finished_at IS NOT NULL
      AND (:since IS NULL OR julianday(r.started_at) >= julianday(:since))
      AND (:until IS NULL OR julianday(r.started_at) < julianday(:until))
    ORDER BY r.started_at DESC, r.rowid DESC LIMIT 50
), progress AS (
    SELECT run_id, resumed, state FROM control_task_progress
), calls AS (
    -- A failed request can lack a run_id and have no timing sample.
    SELECT u.turn_id, count(*) AS requests,
           -- Anonymous grouping within this result only. Multiple configured
           -- routes within a turn cannot be attributed to a single group.
           CASE WHEN count(DISTINCT json_array(u.provider_type, u.model_id)) = 1
                THEN dense_rank() OVER (ORDER BY min(u.provider_type), min(u.model_id))
           END AS model_group,
           count(*) FILTER (WHERE u.request_status = 'error') AS request_errors,
           count(*) FILTER (WHERE u.request_status = 'success') AS inferences,
           count(u.latency_ms) AS timed_calls, sum(u.latency_ms) AS model_ms,
           sum(u.time_to_first_token_ms) AS first_token_sum_ms,
           round(avg(u.time_to_first_token_ms), 1) AS mean_ttft_ms,
           -- Unreported counters are persisted as two zeroes. Such records
           -- have no measurable denominator, even on a provider-billed call.
           count(*) FILTER (WHERE u.usage_source = 'provider' AND
               u.cache_read_tokens + u.cache_miss_tokens > 0) AS cache_samples,
           sum(u.cache_read_tokens) FILTER (WHERE u.usage_source = 'provider' AND
               u.cache_read_tokens + u.cache_miss_tokens > 0) AS cache_read_tokens,
           sum(u.cache_miss_tokens) FILTER (WHERE u.usage_source = 'provider' AND
               u.cache_read_tokens + u.cache_miss_tokens > 0) AS cache_miss_tokens,
           count(*) FILTER (WHERE u.usage_source = 'provider' AND u.cache_read_tokens > 0) AS cache_hits,
           CASE WHEN count(*) = count(u.estimated_cost_micros)
                     AND min(u.currency) = 'USD' AND max(u.currency) = 'USD' AND count(u.currency) = count(*)
                THEN sum(u.estimated_cost_micros) END AS estimated_cost_micro_usd,
           sum(u.completion_tokens) FILTER (WHERE u.usage_source = 'provider') AS output_tokens,
           sum(u.thinking_tokens) FILTER (WHERE u.request_status = 'success') AS thinking_tokens
    FROM ai_usage_records u JOIN turns t ON t.turn_id = u.turn_id
    WHERE u.operation_kind = 'agent_main'
      AND u.occurred_at >= (SELECT min(started_at) FROM turns)
    GROUP BY u.turn_id
), tool_samples AS (
    -- Stock SQLite cannot inflate packed Nexa snapshots. Leave missing
    -- coverage blank rather than inferring a tool draft from the next event.
    SELECT v.id AS turn_id, count(*) AS tool_samples,
           sum(json_extract(i.value, '$.event.completion_tokens')) AS tool_sample_output_tokens
    FROM turns t JOIN conversation_turns v ON v.id = t.turn_id
    CROSS JOIN json_each(CASE WHEN typeof(v.trace_json) = 'text' AND json_valid(v.trace_json)
                              THEN v.trace_json ELSE '{}' END, '$.items') i
    WHERE CASE WHEN i.type = 'object' THEN
        json_extract(i.value, '$.kind') = 'loop'
        AND json_extract(i.value, '$.event.kind') = 'modelStepCompleted'
        AND json_extract(i.value, '$.event.tool_call_count') > 0 END
    GROUP BY v.id
), bounded_events AS (
    -- Drive the lookup from the bounded sample, not every chat output event.
    SELECT e.run_id, e.event_seq, e.kind, e.display_kind, e.phase, e.status, e.visibility,
           unixepoch(e.created_at) - unixepoch(t.started_at) AS elapsed_s,
           CASE WHEN typeof(e.payload_json) = 'text' AND json_valid(e.payload_json)
                THEN e.payload_json END AS payload_json
    FROM turns t CROSS JOIN agent_run_events e
    WHERE e.run_id = t.id AND (e.kind IN ('outputDelta', 'outputSnapshot', 'streamReset', 'toolStarted', 'toolCompleted',
        'approvalRequested', 'approvalResolved', 'done', 'error') OR e.display_kind = 'steering'
        OR e.phase = 'awaiting_user_input' OR e.status = 'awaiting_user_input'
        OR (e.kind = 'status' AND e.visibility = 'developer'))
), events AS (
    SELECT e.run_id, e.event_seq, e.kind, e.elapsed_s,
           CASE WHEN e.kind='status' AND e.visibility='developer'
                THEN json_extract(e.payload_json,'$.code') END AS host_stage,
           CASE WHEN e.kind='streamReset' THEN json_extract(e.payload_json,'$.reason') END AS reset_reason,
           e.display_kind = 'steering' AS steering,
           e.kind IN ('approvalRequested', 'approvalResolved') OR e.display_kind = 'steering'
               OR e.phase = 'awaiting_user_input' OR e.status = 'awaiting_user_input' AS prompted,
           json_extract(e.payload_json, '$.run.callId') AS call_id,
           json_extract(e.payload_json, '$.run.toolName') AS tool_name,
           CASE WHEN e.kind = 'toolStarted' AND json_valid(json_extract(e.payload_json, '$.run.arguments'))
                THEN json_extract(json_extract(e.payload_json, '$.run.arguments'), '$.action') END AS proposal,
           json_extract(e.payload_json, '$.run.durationMs') AS tool_ms,
           json_extract(e.payload_json, '$.run.isError') AS failed,
           json_extract(e.payload_json, '$.run.artifacts.data.status') AS result,
           json_extract(e.payload_json, '$.run.artifacts.data.captureMs') AS capture_ms,
           json_extract(e.payload_json, '$.run.artifacts.data.activationMs') AS activation_ms,
           json_extract(e.payload_json, '$.run.artifacts.data.activationPath') AS activation_path,
           json_extract(e.payload_json, '$.run.artifacts.data.captureFailure') AS capture_failure,
           json_extract(e.payload_json, '$.run.artifacts.data.captureRetried') AS retried,
           json_extract(e.payload_json, '$.run.artifacts.data.foregroundRecovered') AS recovered,
           json_extract(e.payload_json, '$.run.artifacts.data.controlProbeMs') AS probe_ms,
           json_extract(e.payload_json, '$.run.artifacts.data.controlCount') AS controls,
           json_extract(e.payload_json, '$.run.artifacts.data.reusedEncoding') AS reused,
           json_extract(e.payload_json, '$.run.artifacts.data.ageMs') AS frame_age_ms,
           json_extract(e.payload_json, '$.run.artifacts.sequence.total') AS batch_planned,
           json_extract(e.payload_json, '$.run.artifacts.sequence.completed') AS batch_completed,
           json_extract(e.payload_json, '$.run.artifacts.sequence.kind') AS declared_kind,
           json_extract(e.payload_json, '$.run.artifacts.sequence.replay') AS batch_replay,
           CASE WHEN json_type(e.payload_json, '$.run.artifacts.sequence.steps') = 'array'
                THEN json_extract(e.payload_json, '$.run.artifacts.sequence.steps') END AS batch_steps,
           json_extract(e.payload_json, '$.run.artifacts.result.actionPerformed') AS phone_performed,
           json_extract(e.payload_json, '$.run.artifacts.result.actionOutcomeUnknown') AS phone_unknown,
           json_extract(e.payload_json, '$.run.artifacts.code') AS error_code,
           CASE WHEN e.payload_json IS NOT NULL
                THEN coalesce(json_extract(e.payload_json, '$.channel'), 'answer') END AS channel,
           json_extract(e.payload_json, '$.run.artifacts.data.evidence.effectObserved') AS observed,
           json_extract(e.payload_json, '$.run.artifacts.data.evidence.uncertain') AS uncertain,
           json_extract(e.payload_json, '$.run.artifacts.data.evidence.delivery') AS delivery
    FROM bounded_events e
), controls AS (
    -- Count only recognizable input proposals. Reads and screenshots are not
    -- gestures. A batch may end with an observation or stop after a verified prefix.
    SELECT e.*,
           proposal IN ('verified_sequence', 'click', 'move', 'scroll', 'press', 'type', 'drag',
                        'open_app', 'open_url', 'switch_app', 'tap', 'set_text', 'scroll_forward',
                        'scroll_backward', 'back', 'home', 'recents') AS input_proposal,
           CASE WHEN kind = 'toolCompleted' THEN
               CASE WHEN batch_planned IS NOT NULL OR batch_steps IS NOT NULL THEN (
                   SELECT count(*) FROM json_each(batch_steps) step
                   WHERE CASE WHEN step.type = 'object' THEN json_extract(step.value, '$.status') = 'verified'
                         AND json_extract(step.value, '$.action') IN
                             ('move', 'scroll', 'click', 'type', 'set_text', 'scroll_forward', 'scroll_backward') END
               )
               WHEN failed = 0 AND ((delivery = 'delivered' AND uncertain = 0)
                                 OR (phone_performed = 1 AND phone_unknown = 0)) THEN 1
               ELSE 0 END
           END AS confirmed_inputs
    FROM events e
    WHERE e.tool_name IN ('computer_use', 'nexa_desktop', 'phone_control')
      AND e.kind IN ('toolStarted', 'toolCompleted')
), batch_receipts AS (
    -- Only reclassify old receipts with a recognizable first action. A
    -- malformed or missing receipt is never a successfully verified batch.
    SELECT run_id, failed, error_code, batch_replay, batch_planned, batch_completed, batch_steps,
           CASE WHEN declared_kind IN ('form','control_chain','navigation') THEN declared_kind
                WHEN declared_kind IS NULL THEN CASE json_extract(batch_steps,'$[0].action')
                    WHEN 'set_text' THEN 'form' WHEN 'click' THEN 'control_chain'
                    WHEN 'move' THEN 'navigation' WHEN 'scroll' THEN 'navigation'
                    WHEN 'scroll_forward' THEN 'navigation' WHEN 'scroll_backward' THEN 'navigation' END
           END AS category
    FROM controls WHERE kind='toolCompleted' AND (batch_planned IS NOT NULL OR batch_steps IS NOT NULL)
), batches AS (
    SELECT run_id, category,
           CASE WHEN failed=0 AND error_code IS NULL AND batch_replay=0
                 AND batch_planned IN (2,3,4,5,6) AND batch_completed=batch_planned
                 AND json_array_length(batch_steps)=batch_planned
                 AND NOT EXISTS (
                     SELECT 1 FROM json_each(batch_steps) s
                     WHERE CASE WHEN s.type='object' THEN
                         json_extract(s.value,'$.status') IS NOT 'verified' OR
                         CASE category
                           WHEN 'form' THEN json_extract(s.value,'$.action') IS NOT 'set_text'
                           WHEN 'control_chain' THEN
                             coalesce(json_extract(s.value,'$.action'),'') NOT IN ('type','click')
                             OR (json_extract(s.value,'$.action')='type' AND CASE WHEN s.key=0 THEN 1
                                 ELSE json_extract(batch_steps,'$['||(s.key-1)||'].action') IS NOT 'click' END)
                           ELSE 1 END
                         OR json_extract(s.value,'$.check') IS NOT CASE json_extract(s.value,'$.action')
                              WHEN 'type' THEN 'field_value_matched'
                              WHEN 'set_text' THEN 'field_value_matched'
                              WHEN 'click' THEN CASE WHEN json_extract(batch_steps,'$['||(s.key+1)||'].action')='type'
                                                   THEN 'editor_focus_matched' ELSE 'selection_matched' END
                              ELSE 'unsupported' END
                         ELSE 1 END)
                THEN 1 ELSE 0 END AS fully_verified
    FROM batch_receipts
), batch_counts AS (
    SELECT run_id, count(*) AS receipts, count(category) AS classified_receipts,
           count(*) FILTER (WHERE category='form') AS form_receipts,
           count(*) FILTER (WHERE category='control_chain') AS chain_receipts,
           count(*) FILTER (WHERE category='form' AND fully_verified) AS successful_forms,
           count(*) FILTER (WHERE category='control_chain' AND fully_verified) AS successful_chains
    FROM batches GROUP BY run_id
), control_counts AS (
    SELECT run_id, count(*) FILTER (WHERE input_proposal) AS input_proposals,
           count(*) FILTER (WHERE proposal = 'verified_sequence') AS batch_proposals,
           sum(confirmed_inputs) AS confirmed_inputs
    FROM controls GROUP BY run_id
), steering AS (
    -- Persistence timestamps have second precision. Order by sequence and
    -- exclude superseded corrections and actions already in flight.
    SELECT run_id, event_seq, elapsed_s,
           lead(event_seq) OVER (PARTITION BY run_id ORDER BY event_seq) AS superseded
    FROM events WHERE steering
), responses AS (
    -- Use the first subsequently started action with a matching input receipt.
    -- This is event timing, not microphone onset or native dispatch latency.
    SELECT s.run_id, s.event_seq, a.elapsed_s - s.elapsed_s AS delay_s,
           row_number() OVER (PARTITION BY s.run_id, s.event_seq ORDER BY a.event_seq) AS position
    FROM steering s JOIN controls a ON a.run_id = s.run_id AND a.input_proposal
        AND a.event_seq > s.event_seq AND (s.superseded IS NULL OR a.event_seq < s.superseded)
    WHERE EXISTS (SELECT 1 FROM controls c WHERE c.run_id = a.run_id AND c.call_id = a.call_id
                  AND c.event_seq > a.event_seq AND c.confirmed_inputs > 0)
), delays AS (
    SELECT run_id, json_group_array(delay_s) AS steering_to_action_start_s
    FROM responses WHERE position = 1 AND delay_s >= 0 GROUP BY run_id
), receipts AS (
    SELECT run_id, count(*) FILTER (WHERE kind = 'toolCompleted') AS tools,
           max(host_stage IS 'verified_form_eligible') AS form_eligible,
           max(host_stage IS 'verified_chain_eligible') AS chain_eligible,
           max(host_stage IS 'verified_form_proposed') AS form_triggered,
           max(host_stage IS 'verified_chain_proposed') AS chain_triggered,
           max(host_stage IS 'control_checkpoint_restored') AS checkpoint_restored,
           count(*) FILTER (WHERE host_stage='tool_calls_truncated_by_output_limit') AS truncated_tool_drafts,
           count(*) FILTER (WHERE host_stage IN ('malformed_tool_calls_rejected','incomplete_tool_calls_rejected')) AS invalid_tool_drafts,
           count(*) FILTER (WHERE reset_reason IN ('provider_draft_retry','provider_stream_retry')) AS provider_retries,
           count(*) FILTER (WHERE steering) AS corrections,
           count(*) FILTER (WHERE prompted OR (kind = 'toolCompleted' AND failed = 0
                                               AND tool_name = 'request_user_input')) AS prompt_events,
           count(*) FILTER (WHERE kind IN ('done','error')) AS terminal_events,
           count(*) FILTER (WHERE (kind IN ('toolStarted','toolCompleted') AND tool_name IS NULL)
                                  OR (batch_planned IS NOT NULL AND batch_steps IS NULL)) AS unreadable_tools,
           count(*) FILTER (WHERE kind = 'toolCompleted' AND failed = 1) AS tool_errors,
           count(*) FILTER (WHERE kind = 'toolCompleted' AND result = 'inspection') AS inspections,
           count(*) FILTER (WHERE kind = 'toolCompleted' AND result = 'stale_no_input') AS refreshed_without_input,
           count(*) FILTER (WHERE kind = 'toolCompleted' AND uncertain = 1) AS uncertain_receipts,
           sum(tool_ms) FILTER (WHERE kind = 'toolCompleted') AS tool_ms,
           sum(capture_ms) FILTER (WHERE kind = 'toolCompleted') AS capture_ms,
           sum(activation_ms) FILTER (WHERE kind = 'toolCompleted') AS activation_ms,
           count(*) FILTER (WHERE kind = 'toolCompleted' AND activation_path = 'taskbar') AS taskbar_uses,
           count(*) FILTER (WHERE kind = 'toolCompleted' AND activation_path = 'tray') AS tray_uses,
           count(*) FILTER (WHERE kind = 'toolCompleted' AND capture_failure IS NOT NULL) AS unavailable_views,
           count(*) FILTER (WHERE kind = 'toolCompleted' AND capture_failure = 'desktop_foreground_protected') AS protected_views,
           count(*) FILTER (WHERE kind = 'toolCompleted' AND retried = 1) AS capture_retries,
           count(*) FILTER (WHERE kind = 'toolCompleted' AND recovered = 1) AS recovered_views,
           sum(probe_ms) FILTER (WHERE kind = 'toolCompleted') AS control_probe_ms,
           sum(controls) FILTER (WHERE kind = 'toolCompleted') AS control_hints,
           sum(reused) FILTER (WHERE kind = 'toolCompleted') AS reused_encodings,
           round(avg(frame_age_ms) FILTER (WHERE kind = 'toolCompleted'),1) AS average_frame_age_ms,
           count(batch_planned) FILTER (WHERE kind = 'toolCompleted') AS batches,
           sum(batch_planned) FILTER (WHERE kind = 'toolCompleted') AS planned_actions,
           sum(batch_completed) FILTER (WHERE kind = 'toolCompleted') AS verified_actions,
           count(*) FILTER (WHERE kind='toolCompleted' AND error_code='verified_sequence_stopped') AS interrupted_batches,
           min(elapsed_s) FILTER (WHERE kind = 'toolStarted') AS first_proposal_s,
           min(elapsed_s) FILTER (WHERE kind = 'toolCompleted' AND failed = 0) AS first_success_s,
           min(elapsed_s) FILTER (WHERE kind = 'toolCompleted' AND delivery = 'delivered') AS first_delivery_s,
           min(elapsed_s) FILTER (WHERE kind = 'toolCompleted' AND observed = 1) AS first_readback_s,
           min(elapsed_s) FILTER (WHERE kind IN ('outputDelta','outputSnapshot')
                                  AND channel = 'answer') AS first_text_event_s
    FROM events GROUP BY run_id
)
SELECT row_number() OVER (ORDER BY t.started_at, t.id) AS sample, t.origin, t.status, t.failure,
       unixepoch(t.finished_at) - unixepoch(t.started_at) AS elapsed_s,
       coalesce(c.requests, 0) AS requests, coalesce(c.request_errors, 0) AS request_errors,
       coalesce(c.timed_calls, 0) AS timed_calls, c.model_ms, c.first_token_sum_ms,
       c.thinking_tokens, coalesce(a.tools, 0) AS tools, coalesce(a.tool_errors, 0) AS tool_errors,
       coalesce(a.inspections, 0) AS inspections, coalesce(a.refreshed_without_input,0) AS refreshed_without_input,
       coalesce(a.uncertain_receipts,0) AS uncertain_receipts, a.tool_ms, a.first_proposal_s,
       a.first_delivery_s, a.first_readback_s, a.first_text_event_s,
       c.model_group, c.mean_ttft_ms, c.cache_read_tokens, c.cache_miss_tokens,
       c.cache_samples, c.cache_hits, c.estimated_cost_micro_usd,
       round(1.0 * c.cache_read_tokens / nullif(c.cache_read_tokens + c.cache_miss_tokens, 0), 4) AS cache_token_hit_rate,
       a.truncated_tool_drafts, a.invalid_tool_drafts, a.provider_retries,
       c.output_tokens, s.tool_samples, s.tool_sample_output_tokens, a.first_success_s,
       a.capture_ms, a.control_probe_ms, a.control_hints, a.reused_encodings,
       a.activation_ms, a.taskbar_uses, a.tray_uses, a.unavailable_views, a.protected_views, a.capture_retries, a.recovered_views,
       a.average_frame_age_ms, a.batches, a.planned_actions, a.verified_actions, a.interrupted_batches,
       coalesce(c.inferences, 0) AS inferences,
       i.input_proposals, i.batch_proposals, i.confirmed_inputs,
       round(1.0 * i.batch_proposals / nullif(i.input_proposals, 0), 4) AS batch_proposal_fraction,
       CASE WHEN a.terminal_events > 0 AND coalesce(t.failure, '') <> 'event_write'
                 AND a.unreadable_tools = 0 AND c.inferences > 0
            THEN round(1.0 * coalesce(i.confirmed_inputs, 0) / c.inferences, 4) END AS inputs_per_inference,
       CASE WHEN a.terminal_events > 0 AND coalesce(t.failure, '') <> 'event_write'
            THEN t.status = 'completed' AND a.prompt_events = 0 END AS completed_without_further_input,
       a.corrections, d.steering_to_action_start_s,
       a.form_eligible, a.chain_eligible, a.form_triggered, a.chain_triggered,
       b.receipts AS batch_receipts, b.classified_receipts,
       b.form_receipts, b.chain_receipts, b.successful_forms, b.successful_chains,
       a.checkpoint_restored, p.resumed AS resumed_task,
       CASE WHEN p.state IS NOT NULL THEN p.state='done' END AS task_done
FROM turns t LEFT JOIN calls c ON c.turn_id = t.turn_id
LEFT JOIN tool_samples s ON s.turn_id = t.turn_id
LEFT JOIN receipts a ON a.run_id = t.id
LEFT JOIN control_counts i ON i.run_id = t.id
LEFT JOIN batch_counts b ON b.run_id = t.id
LEFT JOIN progress p ON p.run_id = t.id
LEFT JOIN delays d ON d.run_id = t.id
ORDER BY sample;
