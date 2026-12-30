-- Read-only sample of 100 completed or interrupted runs with a finish timestamp.
-- Uses a Nexa-compatible connection. NULL means missing evidence. No message
-- text, tool arguments, screenshots, identifiers or model names are returned.
WITH recent AS MATERIALIZED (
  SELECT row_number() OVER (ORDER BY r.started_at DESC, r.rowid DESC) AS n,
         r.id, r.turn_id, r.status, m.display_artifact_kind = 'fastComputerUse' AS fast,
         r.conversation_id GLOB 'fast-control-*' AS panel, r.provider, r.model
  FROM agent_task_runs r JOIN messages m ON r.user_message_id = m.id
  WHERE r.started_at IS NOT NULL AND r.finished_at IS NOT NULL
  ORDER BY r.started_at DESC, r.rowid DESC LIMIT 100
), sample AS MATERIALIZED (
  -- Only the configured route, not necessarily the final fallback.
  -- Group numbers are deliberately local to one invocation.
  SELECT n,id,turn_id,status,fast,panel,
    CASE WHEN provider IS NOT NULL THEN dense_rank() OVER (ORDER BY provider) END AS provider_group,
    CASE WHEN provider IS NOT NULL AND model IS NOT NULL
         THEN dense_rank() OVER (ORDER BY provider,model) END AS model_group
  FROM recent
), events AS (
  SELECT s.n, e.kind, e.visibility,
         CASE WHEN typeof(e.payload_json)='text' AND json_valid(e.payload_json)
              THEN e.payload_json END AS j
  FROM sample s CROSS JOIN agent_run_events e
  WHERE e.run_id=s.id AND e.turn_id=s.turn_id
    AND e.kind IN ('status','toolStarted','toolCompleted','approvalRequested','streamReset')
), metrics AS (
  SELECT n, json_extract(j,'$.stage') AS stage, json_extract(j,'$.elapsedMs') AS ms
  FROM events WHERE kind='status' AND visibility='internal'
    AND json_extract(j,'$.kind')='turnLaunchMetric'
    AND json_type(j,'$.elapsedMs') IN ('integer','real') AND json_extract(j,'$.elapsedMs') >= 0
), stages AS (
  SELECT n,
    min(ms) FILTER (WHERE stage='history_load_ms') AS history_ms,
    min(ms) FILTER (WHERE stage='context_build_ms') AS context_ms,
    min(ms) FILTER (WHERE stage='tool_registry_ms') AS registry_ms,
    min(ms) FILTER (WHERE stage='mcp_sync_ms') AS mcp_within_registry_ms,
    min(ms) FILTER (WHERE stage='attachment_prepare_ms') AS attachments_ms,
    min(ms) FILTER (WHERE stage='model_request_start_ms') AS request_at,
    min(ms) FILTER (WHERE stage='first_decoded_event_ms') AS decoded_at,
    min(ms) FILTER (WHERE stage='first_visible_token_ms') AS visible_at,
    min(ms) FILTER (WHERE stage='first_answer_text_ms') AS answer_at,
    min(ms) FILTER (WHERE stage='first_control_receipt_ms') AS first_control_receipt_ms,
    min(ms) FILTER (WHERE stage='first_input_receipt_ms') AS first_input_receipt_ms,
    min(ms) FILTER (WHERE stage='first_verified_effect_ms') AS first_verified_effect_ms,
    count(*) FILTER (WHERE stage='model_request_start_ms') AS starts
  FROM metrics GROUP BY n
), tools AS (
  SELECT n, count(*) FILTER (WHERE kind='approvalRequested') AS approvals,
    count(*) FILTER (WHERE kind='streamReset') AS resets,
    count(*) FILTER (WHERE kind='toolStarted') AS tools_started,
    count(*) FILTER (WHERE kind IN ('toolStarted','toolCompleted') AND
      json_extract(j,'$.run.toolName') IN ('computer_use','computer_observe','computer_control',
        'browser_session','phone_control','nexa_desktop')) AS control_events
  FROM events GROUP BY n
), paint_events AS (
  SELECT s.n, s.turn_id, e.label, CASE WHEN typeof(e.payload_json)='text' AND json_valid(e.payload_json)
                            THEN e.payload_json END AS j
  FROM sample s CROSS JOIN agent_task_run_events e
  WHERE e.run_id=s.id AND e.event_type='telemetry'
    AND e.label IN ('frontend_first_paint_ms','frontend_first_answer_paint_ms')
), paint AS (
  SELECT n,
    min(json_extract(j,'$.elapsedMs')) FILTER (WHERE label='frontend_first_paint_ms') AS visible_ui_ms,
    min(json_extract(j,'$.elapsedMs')) FILTER (WHERE label='frontend_first_answer_paint_ms') AS answer_ui_ms
  FROM paint_events
  WHERE json_extract(j,'$.kind')='turnLaunchMetric' AND json_extract(j,'$.turnId')=turn_id
    AND json_type(j,'$.elapsedMs') IN ('integer','real') AND json_extract(j,'$.elapsedMs') >= 0
  GROUP BY n
)
SELECT s.n, CASE WHEN fast AND panel THEN 'nexa_bar' WHEN fast THEN 'nexa_device'
  WHEN control_events>0 THEN 'control_tool' WHEN tools_started>0 THEN 'other_tools'
  WHEN request_at IS NOT NULL THEN 'no_tool_observed' ELSE 'unknown' END AS surface,
  s.status,s.provider_group,s.model_group,history_ms, context_ms, registry_ms, mcp_within_registry_ms, attachments_ms,
  request_at AS launch_to_request_ms, decoded_at AS launch_to_decoded_ms,
  visible_at AS launch_to_visible_event_ms, answer_at AS launch_to_first_answer_event_ms,
  CASE WHEN starts=1 AND decoded_at >= request_at THEN decoded_at-request_at END AS request_to_decoded_ms,
  visible_ui_ms AS frontend_first_visible_ms, answer_ui_ms AS frontend_first_answer_paint_ms,
  first_control_receipt_ms, first_input_receipt_ms, first_verified_effect_ms, tools_started, approvals, resets
FROM sample s LEFT JOIN stages USING(n) LEFT JOIN tools USING(n) LEFT JOIN paint USING(n)
ORDER BY s.n;
