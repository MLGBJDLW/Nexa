-- Read-only SQLite report. Run with a read-only connection to nexa.db.
-- Bind :since and :until to UTC timestamps for a half-open interval.
-- Bind :surface to 'bar' (default), 'device' (phone or paired chat) or 'all'.
-- NULL dates select the latest 50 finished matching turns across all dates.
-- No message text, target names, tool arguments, screenshots or IDs in output.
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
), calls AS (
    -- A failed request can lack a run_id and have no timing sample.
    SELECT u.turn_id, count(*) AS requests,
           -- Anonymous grouping within this result only. Multiple configured
           -- routes within a turn cannot be attributed to a single group.
           CASE WHEN count(DISTINCT json_array(u.provider_type, u.model_id)) = 1
                THEN dense_rank() OVER (ORDER BY min(u.provider_type), min(u.model_id))
           END AS model_group,
           count(*) FILTER (WHERE u.request_status = 'error') AS request_errors,
           count(u.latency_ms) AS timed_calls, sum(u.latency_ms) AS model_ms,
           sum(u.time_to_first_token_ms) AS first_token_sum_ms,
           round(avg(u.time_to_first_token_ms), 1) AS mean_ttft_ms,
           sum(u.cache_read_tokens) FILTER (WHERE u.usage_source = 'provider') AS cache_read_tokens,
           sum(u.cache_miss_tokens) FILTER (WHERE u.usage_source = 'provider') AS cache_miss_tokens,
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
    SELECT e.run_id, e.kind, unixepoch(e.created_at) - unixepoch(t.started_at) AS elapsed_s,
           CASE WHEN typeof(e.payload_json) = 'text' AND json_valid(e.payload_json)
                THEN e.payload_json END AS payload_json
    FROM turns t CROSS JOIN agent_run_events e
    WHERE e.run_id = t.id AND e.kind IN ('outputDelta', 'outputSnapshot', 'toolStarted', 'toolCompleted')
), events AS (
    SELECT e.run_id, e.kind, e.elapsed_s,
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
           CASE WHEN e.payload_json IS NOT NULL
                THEN coalesce(json_extract(e.payload_json, '$.channel'), 'answer') END AS channel,
           json_extract(e.payload_json, '$.run.artifacts.data.evidence.effectObserved') AS observed,
           json_extract(e.payload_json, '$.run.artifacts.data.evidence.uncertain') AS uncertain,
           json_extract(e.payload_json, '$.run.artifacts.data.evidence.delivery') AS delivery
    FROM bounded_events e
), receipts AS (
    SELECT run_id, count(*) FILTER (WHERE kind = 'toolCompleted') AS tools,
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
       c.output_tokens, s.tool_samples, s.tool_sample_output_tokens, a.first_success_s,
       a.capture_ms, a.control_probe_ms, a.control_hints, a.reused_encodings,
       a.activation_ms, a.taskbar_uses, a.tray_uses, a.unavailable_views, a.protected_views, a.capture_retries, a.recovered_views
FROM turns t LEFT JOIN calls c ON c.turn_id = t.turn_id
LEFT JOIN tool_samples s ON s.turn_id = t.turn_id
LEFT JOIN receipts a ON a.run_id = t.id
ORDER BY sample;
