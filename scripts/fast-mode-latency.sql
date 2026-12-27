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
      AND (:since IS NULL OR r.started_at >= :since)
      AND (:until IS NULL OR r.started_at < :until)
    ORDER BY r.started_at DESC, r.rowid DESC LIMIT 50
), calls AS (
    -- A failed request can lack a run_id and have no timing sample.
    SELECT u.turn_id, count(*) AS requests,
           count(*) FILTER (WHERE u.request_status = 'error') AS request_errors,
           count(u.latency_ms) AS timed_calls, sum(u.latency_ms) AS model_ms,
           sum(u.time_to_first_token_ms) AS first_token_sum_ms,
           sum(u.thinking_tokens) FILTER (WHERE u.request_status = 'success') AS thinking_tokens
    FROM ai_usage_records u JOIN turns t ON t.turn_id = u.turn_id
    WHERE u.operation_kind = 'agent_main'
      AND u.occurred_at >= (SELECT min(started_at) FROM turns)
    GROUP BY u.turn_id
), events AS (
    SELECT e.run_id, e.kind, unixepoch(e.created_at) - unixepoch(t.started_at) AS elapsed_s,
           json_extract(e.payload_json, '$.run.durationMs') AS tool_ms,
           json_extract(e.payload_json, '$.run.isError') AS failed,
           json_extract(e.payload_json, '$.run.artifacts.data.status') AS result,
           json_extract(e.payload_json, '$.channel') AS channel,
           json_extract(e.payload_json, '$.run.artifacts.data.evidence.effectObserved') AS observed,
           json_extract(e.payload_json, '$.run.artifacts.data.evidence.uncertain') AS uncertain,
           json_extract(e.payload_json, '$.run.artifacts.data.evidence.delivery') AS delivery
    -- Drive the lookup from the bounded sample, not every chat output event.
    FROM turns t CROSS JOIN agent_run_events e
    WHERE e.run_id = t.id AND e.kind IN ('outputDelta', 'outputSnapshot', 'toolStarted', 'toolCompleted')
), receipts AS (
    SELECT run_id, count(*) FILTER (WHERE kind = 'toolCompleted') AS tools,
           count(*) FILTER (WHERE kind = 'toolCompleted' AND failed = 1) AS tool_errors,
           count(*) FILTER (WHERE kind = 'toolCompleted' AND result = 'inspection') AS inspections,
           count(*) FILTER (WHERE kind = 'toolCompleted' AND result = 'stale_no_input') AS refreshed_without_input,
           count(*) FILTER (WHERE kind = 'toolCompleted' AND uncertain = 1) AS uncertain_receipts,
           sum(tool_ms) FILTER (WHERE kind = 'toolCompleted') AS tool_ms,
           min(elapsed_s) FILTER (WHERE kind = 'toolStarted') AS first_proposal_s,
           min(elapsed_s) FILTER (WHERE kind = 'toolCompleted' AND delivery = 'delivered') AS first_delivery_s,
           min(elapsed_s) FILTER (WHERE kind = 'toolCompleted' AND observed = 1) AS first_readback_s,
           min(elapsed_s) FILTER (WHERE kind IN ('outputDelta','outputSnapshot')
                                  AND coalesce(channel,'answer') = 'answer') AS first_text_event_s
    FROM events GROUP BY run_id
)
SELECT row_number() OVER (ORDER BY t.started_at, t.id) AS sample, t.origin, t.status, t.failure,
       unixepoch(t.finished_at) - unixepoch(t.started_at) AS elapsed_s,
       coalesce(c.requests, 0) AS requests, coalesce(c.request_errors, 0) AS request_errors,
       coalesce(c.timed_calls, 0) AS timed_calls, c.model_ms, c.first_token_sum_ms,
       c.thinking_tokens, coalesce(a.tools, 0) AS tools, coalesce(a.tool_errors, 0) AS tool_errors,
       coalesce(a.inspections, 0) AS inspections, coalesce(a.refreshed_without_input,0) AS refreshed_without_input,
       coalesce(a.uncertain_receipts,0) AS uncertain_receipts, a.tool_ms, a.first_proposal_s,
       a.first_delivery_s, a.first_readback_s, a.first_text_event_s
FROM turns t LEFT JOIN calls c ON c.turn_id = t.turn_id
LEFT JOIN receipts a ON a.run_id = t.id
ORDER BY sample;
