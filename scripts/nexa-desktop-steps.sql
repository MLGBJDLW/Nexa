-- Run on a read-only connection to nexa.db. Bind :since/:until as UTC
-- timestamps. The default sample is the latest 50 desktop control turns.
-- No prompts, window titles, coordinates, keys, images, or database IDs.
WITH sample AS MATERIALIZED (
  SELECT r.id, r.started_at,
    CASE WHEN r.status = 'cancelled' OR r.error_message LIKE 'Operation cancelled:%' THEN 'cancelled'
         WHEN r.error_message LIKE '%agent_loop_stopped: Input stopped.%' THEN 'input_fenced'
         WHEN r.status = 'completed' THEN 'completed'
         ELSE 'other' END AS end_state
  FROM agent_task_runs r
  WHERE r.conversation_id GLOB 'fast-control-*' AND r.finished_at IS NOT NULL
    AND (:since IS NULL OR julianday(r.started_at) >= julianday(:since))
    AND (:until IS NULL OR julianday(r.started_at) < julianday(:until))
  ORDER BY r.started_at DESC, r.id DESC LIMIT 50
), steps AS (
  SELECT dense_rank() OVER (ORDER BY s.started_at,s.id) AS task_no,
         row_number() OVER (PARTITION BY s.id ORDER BY e.created_at,e.rowid) AS step_no,
         s.end_state,
         json_extract(e.payload_json,'$.run.isError') AS failed,
         json_extract(e.payload_json,'$.run.durationMs') AS elapsed_ms,
         json_extract(e.payload_json,'$.run.artifacts.code') AS code,
         CASE WHEN json_valid(json_extract(e.payload_json,'$.run.arguments'))
              THEN json_extract(json_extract(e.payload_json,'$.run.arguments'),'$.action')
         END AS action,
         json_extract(e.payload_json,'$.run.artifacts.data') AS d,
         coalesce(json_extract(e.payload_json,'$.run.artifacts.data.pointerDispatch'),
                  json_extract(e.payload_json,'$.run.artifacts.pointerDispatch')) AS pointer
  FROM sample s LEFT JOIN agent_run_events e
    ON e.run_id=s.id AND e.kind='toolCompleted'
    AND typeof(e.payload_json)='text' AND json_valid(e.payload_json)
), view AS (
  SELECT *, json_extract(d,'$.status') AS status,
         json_extract(d,'$.screenChanged') AS changed,
         json_extract(d,'$.sameReceiver') AS same_receiver,
         json_extract(d,'$.inputEpochMatched') AS input_aligned,
         json_extract(d,'$.evidence.uncertain') AS uncertain,
         json_extract(d,'$.evidence.viewCheck') AS proof
  FROM steps
)
SELECT task_no,step_no,end_state,
       CASE WHEN action IN ('click','drag','type','press','scroll','highlight','move','observe','look','list_windows','switch_app','open_app','open_url') THEN action
            WHEN status IN ('inspection','inventory','window_activated','window_switched','input_delivered','submitted','view_unavailable','guide_shown') THEN status
            WHEN failed IS NULL THEN 'no_tool_receipt' ELSE 'other' END AS operation,
       CASE WHEN failed IS NULL THEN 'no_tool_receipt'
            WHEN code IN ('computer_observation_stale','computer_approval_target_stale','invalid_desktop_proposal','invalid_tool_request','computer_action_uncertain','loop_guard_blocked') THEN code
            WHEN code IN ('desktop_target_elevated','desktop_integrity_unavailable','desktop_target_protected','computer_user_takeover') THEN code
            WHEN json_extract(d,'$.captureFailure') IN ('desktop_foreground_protected','desktop_privacy_unavailable','desktop_capture_busy','desktop_foreground_changed','desktop_foreground_unavailable','desktop_observation_superseded','desktop_capture_unavailable')
              THEN json_extract(d,'$.captureFailure')
            WHEN status='view_unavailable' THEN 'view_unavailable'
            WHEN failed=1 THEN 'other_error'
            WHEN uncertain=1 AND same_receiver=0 AND input_aligned=1 THEN 'receiver_changed_unconfirmed'
            WHEN uncertain=1 THEN 'uncertain'
            WHEN proof IN ('shell_transition','taskbar_focused','start_dismissed') THEN proof
            WHEN proof IN ('menu','menu_closed','popup','popup_closed','foreground','verified_foreground','selection_changed','focus_changed','target_changed','menu_changed','no_visible_change','inspect_view','start_visible','visible_app_foreground') THEN proof
            WHEN status='input_delivered' AND changed=0 THEN 'no_visible_change'
            WHEN status='input_delivered' THEN 'inspect_view'
            ELSE 'receipt' END AS check_result,
       CAST(elapsed_ms AS INTEGER) AS ms,CAST(changed AS INTEGER) AS changed,
       CAST(same_receiver AS INTEGER) AS same_receiver,
       CAST(input_aligned AS INTEGER) AS input_aligned,
       CAST(json_extract(d,'$.clickTransitionVerified') AS INTEGER) AS click_transition,
       CAST(json_extract(d,'$.targetRegionChanged') AS INTEGER) AS target_region,
       CAST(json_extract(d,'$.focusChanged') AS INTEGER) AS focus_changed,
       CAST(json_extract(d,'$.menuChanged') AS INTEGER) AS menu_changed,
       CAST(json_extract(d,'$.selectionChanged') AS INTEGER) AS selection_changed,
       CAST(json_extract(d,'$.inventoryRetried') AS INTEGER) AS inventory_retried,
       CAST(json_extract(d,'$.privacyRetried') AS INTEGER) AS privacy_retried,
       CAST(json_extract(d,'$.startTransitionVerified') AS INTEGER) AS start_verified,
       CAST(json_extract(d,'$.startSearchReady') AS INTEGER) AS search_ready,
       CAST(json_extract(d,'$.appForegroundVerified') AS INTEGER) AS app_verified,
       CAST(json_extract(pointer,'$.moveEvents') AS INTEGER) AS moves,
       CAST(json_extract(pointer,'$.buttonDown') AS INTEGER) AS presses,
       CAST(json_extract(pointer,'$.buttonUp') AS INTEGER) AS releases,
       CAST(json_extract(pointer,'$.wheelX') AS INTEGER) AS wheel_x,
       CAST(json_extract(pointer,'$.wheelY') AS INTEGER) AS wheel_y,
       CAST(json_extract(pointer,'$.requestedDelivered') AS INTEGER) AS gesture_delivered,
       CAST(json_extract(pointer,'$.firstButtonDownUs') AS INTEGER) AS first_press_us,
       CAST(json_extract(pointer,'$.firstWheelUs') AS INTEGER) AS first_wheel_us,
       CAST(json_extract(pointer,'$.lastAckUs') AS INTEGER) AS os_ack_us,
       CASE WHEN json_extract(d,'$.delivery')='background' AND json_extract(d,'$.route') IN
             ('invoke_pattern','toggle_pattern','native_checkbox_notification','selection_item_pattern','expand_pattern','collapse_pattern')
            THEN json_extract(d,'$.route')
            WHEN json_extract(pointer,'$.requestedDelivered')=1 THEN 'pointer'
       END AS input_route
FROM view ORDER BY task_no,step_no;
