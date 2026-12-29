//! Versioned storage boundary for machine-derived chat copies. The same field
//! projections backfill old rows and guard INSERT/UPDATE/restore/late writes.
use crate::error::CoreError;
use rusqlite::Connection;

pub(super) const POLICY: &str = "(SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1)";

struct Projection {
    name: &'static str,
    table: &'static str,
    condition: &'static str,
    scope_columns: &'static [&'static str],
    fields: &'static [(&'static str, &'static str)],
}

const PROJECTIONS: &[Projection] = &[
    Projection { name: "message_text", table: "messages", condition: "{row}role!='user'", scope_columns: &["role"], fields: &[("content","text"),("thinking","text"),("tool_calls_json","calls")] },
    Projection { name: "message_artifacts", table: "messages", condition: "1", scope_columns: &[], fields: &[("artifacts_json","json")] },
    Projection { name: "archive_text", table: "archived_messages", condition: "1", scope_columns: &["role"], fields: &[("content","text"),("tool_calls_json","calls")] },
    Projection { name: "archive_artifacts", table: "archived_messages", condition: "1", scope_columns: &[], fields: &[("artifacts_json","json")] },
    Projection { name: "turn_trace", table: "conversation_turns", condition: "1", scope_columns: &[], fields: &[("trace_json","turn_trace")] },
    Projection { name: "run", table: "agent_task_runs", condition: "1", scope_columns: &[], fields: &[("summary","text"),("error_message","text"),("plan_json","json"),("artifacts_json","json")] },
    Projection { name: "run_event", table: "agent_run_events", condition: "1", scope_columns: &[], fields: &[("label","text"),("payload_json","event_payload")] },
    Projection { name: "task_event", table: "agent_task_run_events", condition: "1", scope_columns: &[], fields: &[("label","text"),("payload_json","json")] },
    Projection { name: "subtask", table: "agent_subtask_runs", condition: "1", scope_columns: &[], fields: &[("input_json","json"),("output_json","json"),("error_message","text")] },
    Projection { name: "trace", table: "agent_traces", condition: "1", scope_columns: &[], fields: &[("trace_json","json"),("error_message","text")] },
    Projection { name: "resume", table: "task_resume_checkpoints", condition: "1", scope_columns: &[], fields: &[("state_json","json"),("resume_prompt","text")] },
    Projection { name: "compaction", table: "context_compactions", condition: "1", scope_columns: &[], fields: &[("summary","text")] },
    Projection { name: "context_notes", table: "context_history_windows", condition: "1", scope_columns: &[], fields: &[("notes","text")] },
    Projection { name: "context_item", table: "context_history_items", condition: "1", scope_columns: &["role"], fields: &[("content","text")] },
    Projection { name: "scratchpad", table: "agent_scratchpad", condition: "1", scope_columns: &[], fields: &[("content","text")] },
    Projection { name: "task_artifact", table: "agent_task_artifacts", condition: "{row}source!='manual'", scope_columns: &["source"], fields: &[("title","text"),("summary","text"),("content","text"),("payload_json","json")] },
    Projection { name: "artifact_version", table: "agent_task_artifact_versions", condition: "COALESCE((SELECT source FROM agent_task_artifacts a WHERE a.id={row}artifact_id),'manual')!='manual'", scope_columns: &["artifact_id"], fields: &[("title","text"),("summary","text"),("content","text"),("payload_json","json")] },
    Projection { name: "trajectory", table: "agent_trajectories", condition: "1", scope_columns: &[], fields: &[("trajectory_json","json"),("user_input_summary","text")] },
    Projection { name: "episode", table: "conversation_episodes", condition: "1", scope_columns: &[], fields: &[("summary","text"),("evidence_json","json")] },
    Projection { name: "project_event", table: "project_events", condition: "json_extract({row}provenance_json,'$.author')='assistant'", scope_columns: &["provenance_json"], fields: &[("title","text"),("summary","text"),("provenance_json","json")] },
    Projection { name: "project_item", table: "project_workspace_items", condition: "json_extract({row}provenance_json,'$.author')='assistant'", scope_columns: &["provenance_json"], fields: &[("title","unique_title"),("summary","text"),("evidence_json","json")] },
    Projection { name: "learned_success", table: "learned_successes", condition: "1", scope_columns: &[], fields: &[("user_query","text"),("response_summary","text")] },
    Projection { name: "user_memory", table: "user_memories", condition: "{row}source!='manual'", scope_columns: &["source"], fields: &[("content","text")] },
    Projection { name: "project_memory", table: "project_memories", condition: "{row}source!='manual'", scope_columns: &["source"], fields: &[("title","text"),("content","text")] },
    Projection { name: "procedural_memory", table: "agent_procedural_memories", condition: "{row}source!='manual'", scope_columns: &["source"], fields: &[("title","text"),("content","text"),("tags_json","json")] },
    Projection { name: "activity_event", table: "activity_events", condition: "1", scope_columns: &[], fields: &[("event_json","json")] },
    Projection { name: "knowledge_excerpt", table: "knowledge_evidence", condition: "{row}document_id IS NOT NULL", scope_columns: &["document_id"], fields: &[("excerpt","text")] },
];

fn local_history_enabled(conn: &Connection) -> rusqlite::Result<bool> {
    conn.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='view' AND name='personal_note_files')",[],|r| r.get(0))
}

fn assignments(
    projection: &Projection,
    row: &str,
    update: bool,
    snapshots: bool,
    local_history: bool,
) -> String {
    projection
        .fields
        .iter()
        .map(|(column, kind)| {
            let extra = match *kind {
                "calls" => format!("{row}artifacts_json"),
                "unique_title" => format!("{row}id"),
                "event_payload" => format!("json_object('kind',{row}kind,'stale',COALESCE((SELECT privacy_revision FROM agent_task_runs WHERE id={row}run_id),'initial')!=(SELECT revision FROM privacy_chat_state WHERE id=1))"),
                _ => "NULL".to_owned(),
            };
            // Journals can contain cold frames. Never run a compressor on the live
            // streaming writer, but preserve a frame on a same-value rewrite.
            let live_pack = snapshots && crate::snapshot_store::packed_field(projection.table, column);
            let packed = live_pack || (snapshots && crate::snapshot_store::JOURNAL_FIELDS.contains(&(projection.table, column)));
            let owner = match (projection.name,*column) {
                _ if !local_history => None,
                ("archive_text","content") => Some(format!("{row}conversation_id,{row}id,'archive.content'")),
                ("context_item","content") => Some(format!("{row}window_id,CAST({row}ordinal AS TEXT),'history.content'")),
                ("context_notes","notes") => Some(format!("{row}conversation_id,{row}id,'history.notes'")),
                ("trace",_) => Some(format!("{row}conversation_id,{row}id,'trace.{column}'")),
                ("trajectory","trajectory_json") => Some(format!("'trajectory',{row}trajectory_id,'trajectory.json'")),
                ("trajectory","user_input_summary") => Some(format!("'trajectory',{row}trajectory_id,'trajectory.summary'")),
                _ => None,
            };
            let raw = if let Some(keys) = &owner {
                format!("nexa_read_history({keys},{row}{column})")
            } else if packed { format!("nexa_snapshot_json_v1({row}{column})") } else { format!("{row}{column}") };
            let mut safe = format!("nexa_chat_privacy_v1({POLICY},'{kind}',{raw},{extra})");
            if local_history && matches!((projection.name, *column),
                ("message_text", "content" | "thinking") | ("message_artifacts" | "archive_artifacts", "artifacts_json")) {
                safe = format!("CASE WHEN {row}conversation_id GLOB 'fast-control-*'
                    THEN nexa_control_privacy_v1({POLICY},{row}conversation_id,{row}id,'{column}',{raw})
                    ELSE {safe} END");
            }
            if let Some(keys) = owner {
                if matches!(projection.name,"archive_text"|"context_item") {
                    // Another AFTER trigger can have replaced a row in the
                    // same statement. Never resurrect NEW's stale input and
                    // accidentally validate a corrupted checkpoint at readback.
                    safe = format!("CASE WHEN {row}role='user' THEN nexa_read_history({keys},{column}) ELSE {safe} END");
                }
                safe = format!("nexa_seal_history({keys},{safe})");
            } else if local_history && projection.name == "archive_text" {
                safe = format!("CASE WHEN {row}role='user' THEN {column} ELSE {safe} END");
            }
            let unchanged = if update {
                let was_in_scope = if local_history && matches!(projection.name,"archive_text"|"context_item") {
                    "(OLD.role='user')=(NEW.role='user')".to_owned()
                } else {projection.condition.replace("{row}", "OLD.")};
                let same = if packed {
                    format!("CASE WHEN OLD.{column} IS NEW.{column} THEN 1 ELSE nexa_snapshot_same_v1(OLD.{column},NEW.{column}) END")
                } else { format!("OLD.{column} IS NEW.{column}") };
                format!("({same}) AND COALESCE(({was_in_scope}),0)")
            } else { "0".to_owned() };
            let retained = if update && packed { format!("OLD.{column}") } else { format!("{row}{column}") };
            let preview = if snapshots {
                match (projection.table, *column) {
                    ("conversation_turns", "trace_json") => Some(("display_trace_flags", include_str!("turn_trace_flags.sql"))),
                    ("agent_task_runs", "artifacts_json") => Some(("artifacts_preview_json", "nexa_task_artifacts_preview_v1(snapshot.json)")),
                    ("agent_subtask_runs", "output_json") => Some(("output_preview_json", "nexa_subtask_output_preview_v1(snapshot.json)")),
                    _ => None,
                }
            } else { None };
            if let Some((preview_column, preview_expression)) = preview {
                // Materialize the privacy projection once. Non-idempotent rules
                // must not be applied again to derive the presentation copy.
                // An unrelated status update preserves both snapshot and preview
                // without inflating, parsing, or recompressing the old payload.
                let stored = if packed { "nexa_snapshot_pack_v1(snapshot.json)" } else { "snapshot.json" };
                let retained_preview = if update && packed { format!("OLD.{preview_column}") } else { format!("{row}{preview_column}") };
                format!("({column},{preview_column})=(WITH snapshot AS MATERIALIZED (SELECT CASE WHEN {unchanged} THEN NULL ELSE {safe} END AS json) SELECT CASE WHEN {unchanged} THEN {retained} ELSE {stored} END, CASE WHEN {unchanged} THEN {retained_preview} ELSE {preview_expression} END FROM snapshot)")
            } else {
                let stored = if *column == "user_query" && projection.name == "learned_success" {
                    // Project before clipping so a sensitive value at the
                    // excerpt boundary cannot leak a partial match.
                    format!("substr({safe},1,{})", crate::learning::LEARNED_TEXT_MAX_CHARS)
                } else if live_pack {
                    format!("nexa_snapshot_pack_v1({safe})")
                } else if packed && row.is_empty() {
                    // When an edited privacy policy reprojects the whole table,
                    // retain compression only for previously packed journals.
                    format!("CASE WHEN typeof({column})='blob' THEN nexa_journal_pack_v1({safe}) ELSE {safe} END")
                } else { safe };
                format!("{column}=CASE WHEN {unchanged} THEN {retained} ELSE {stored} END")
            }
        })
        .collect::<Vec<_>>()
        .join(",")
}

fn ledger_assignments(row: &str) -> String {
    let fields = [
        ("turnItemId", "turn_item_id"),
        ("sampleId", "sample_id"),
        ("visibleContent", "visible_content"),
        ("captureStatus", "capture_status"),
        ("requestId", "request_id"),
        ("responseId", "response_id"),
        ("rawResponseDigest", "raw_response_digest"),
        ("privacyFingerprint", "privacy_fingerprint"),
    ]
    .iter()
    .map(|(key, column)| format!("'{key}',{row}{column}"));
    let route = [
        ("providerEndpointId", "provider_endpoint_id"),
        ("providerFamily", "provider_family"),
        ("apiStyle", "api_style"),
        ("modelId", "model_id"),
        ("reasoningProfileId", "reasoning_profile_id"),
        ("reasoningProfileVersion", "reasoning_profile_version"),
        ("replayPolicy", "replay_policy"),
    ]
    .iter()
    .map(|(key, column)| format!("'{key}',{row}{column}"))
    .collect::<Vec<_>>()
    .join(",");
    let json_fields = [
        ("providerItems", "provider_items_json"),
        ("replayPayload", "replay_payload_json"),
        ("toolCalls", "tool_calls_json"),
    ]
    .iter()
    .map(|(key, column)| format!("'{key}',json({row}{column})"))
    .collect::<Vec<_>>()
    .join(",");
    let envelope = format!(
        "json_object({},'route',json_object({route}),{json_fields})",
        fields.collect::<Vec<_>>().join(",")
    );
    let safe = format!("nexa_chat_privacy_v1({POLICY},'json',{envelope},NULL)");
    let projected_fields = [
        ("visible_content", "visibleContent"),
        ("provider_items_json", "providerItems"),
        ("replay_payload_json", "replayPayload"),
        ("tool_calls_json", "toolCalls"),
        ("capture_status", "captureStatus"),
        ("raw_response_digest", "rawResponseDigest"),
        ("privacy_fingerprint", "privacyFingerprint"),
    ];
    let columns = projected_fields.map(|(column, _)| column).join(",");
    let values = projected_fields
        .map(|(_, key)| format!("json_extract(envelope.json,'$.{key}')"))
        .join(",");
    // Project the entire provider envelope once so each derived field observes
    // the same privacy pass, even when it contains large native tool payloads.
    format!("({columns})=(WITH envelope AS MATERIALIZED (SELECT {safe} AS json) SELECT {values} FROM envelope)")
}

fn install_trigger(
    conn: &Connection,
    name: &str,
    table: &str,
    event: &str,
    watched_columns: &str,
    condition: &str,
    assignments: &str,
) -> Result<(), CoreError> {
    let trigger_event = if event == "UPDATE" {
        format!("UPDATE OF {watched_columns}")
    } else {
        event.to_owned()
    };
    // The guard belongs to the statement transaction. It prevents recursive
    // re-application even for valid non-idempotent replacements such as a->aa.
    // Errors roll back both the payload mutation and this guard.
    conn.execute_batch(&format!(
        "CREATE TRIGGER privacy_chat_{name}_{event} AFTER {trigger_event} ON {table}
        WHEN (SELECT guard FROM privacy_chat_state WHERE id=1)=0
          AND ({condition})
        BEGIN
          UPDATE privacy_chat_state SET guard=1 WHERE id=1;
          UPDATE {table} SET {assignments} WHERE rowid=NEW.rowid;
          UPDATE privacy_chat_state SET guard=0 WHERE id=1;
        END;"
    ))?;
    Ok(())
}

fn install_projection(conn: &Connection, projection: &Projection) -> Result<(), CoreError> {
    let snapshots = crate::snapshot_store::enabled(conn)?;
    let condition = projection.condition.replace("{row}", "NEW.");
    let history = local_history_enabled(conn)?;
    let insert_assignments = assignments(projection, "NEW.", false, snapshots, history);
    install_trigger(
        conn,
        projection.name,
        projection.table,
        "INSERT",
        "",
        &condition,
        &insert_assignments,
    )?;
    let changed = projection
        .fields
        .iter()
        .map(|(column, _)| format!("OLD.{column} IS NOT NEW.{column}"))
        .collect::<Vec<_>>()
        .join(" OR ");
    // Some writers bind provenance only after inserting the content. A
    // transition into derived/document-backed scope must project existing
    // fields even when the content itself has not changed.
    let was_in_scope = if history && matches!(projection.name, "archive_text" | "context_item") {
        "(OLD.role='user')=(NEW.role='user')".to_owned()
    } else {
        projection.condition.replace("{row}", "OLD.")
    };
    install_trigger(
        conn,
        projection.name,
        projection.table,
        "UPDATE",
        &projection
            .fields
            .iter()
            .map(|(column, _)| *column)
            .chain(projection.scope_columns.iter().copied())
            .collect::<Vec<_>>()
            .join(","),
        &format!("({condition}) AND (({changed}) OR NOT COALESCE(({was_in_scope}),0))"),
        &assignments(projection, "NEW.", true, snapshots, history),
    )?;
    Ok(())
}

pub(crate) fn install_snapshot_projections(conn: &Connection) -> Result<(), CoreError> {
    refresh_projections(conn, &["turn_trace", "run", "subtask"])
}

pub(crate) fn install_journal_projections(conn: &Connection) -> Result<(), CoreError> {
    refresh_projections(conn, &["run_event", "activity_event"])
}

pub(crate) fn install_local_history(conn: &Connection) -> Result<(), CoreError> {
    refresh_projections(
        conn,
        &[
            "archive_text",
            "trace",
            "trajectory",
            "context_item",
            "context_notes",
        ],
    )
}

pub(crate) fn install_control_privacy(conn: &Connection) -> Result<(), CoreError> {
    refresh_projections(
        conn,
        &["message_text", "message_artifacts", "archive_artifacts"],
    )
}

pub(crate) fn install_learning_projection(conn: &Connection) -> Result<(), CoreError> {
    refresh_projections(conn, &["learned_success"])
}

fn refresh_projections(conn: &Connection, names: &[&str]) -> Result<(), CoreError> {
    for projection in PROJECTIONS
        .iter()
        .filter(|projection| names.contains(&projection.name))
    {
        conn.execute_batch(&format!(
            "DROP TRIGGER IF EXISTS privacy_chat_{}_INSERT;
             DROP TRIGGER IF EXISTS privacy_chat_{}_UPDATE;",
            projection.name, projection.name,
        ))?;
        install_projection(conn, projection)?;
    }
    Ok(())
}

pub(crate) fn install_turn_trace_projection(
    conn: &Connection,
    is_upgrade: bool,
) -> Result<(), CoreError> {
    install_projection(
        conn,
        PROJECTIONS
            .iter()
            .find(|projection| projection.name == "turn_trace")
            .expect("host turn-trace projection"),
    )?;
    // A candidate or older integration may already have persisted business
    // resultId values under the previous broad exemption. Reproject those
    // derived copies and invalidate stale replay through the existing owner.
    if is_upgrade && super::load_config_on(conn)?.enabled {
        revoke(conn)?;
    }
    Ok(())
}

pub(crate) fn install_ledger_projection(conn: &Connection) -> Result<(), CoreError> {
    conn.execute_batch(
        "DROP TRIGGER IF EXISTS privacy_chat_provider_ledger_INSERT;
        DROP TRIGGER IF EXISTS privacy_chat_provider_ledger_UPDATE;",
    )?;
    for event in ["INSERT", "UPDATE"] {
        install_trigger(
            conn,
            "provider_ledger",
            "provider_turn_envelopes",
            event,
            "visible_content,provider_items_json,replay_payload_json,tool_calls_json,capture_status,raw_response_digest,privacy_fingerprint",
            "1",
            &ledger_assignments("NEW."),
        )?;
    }
    Ok(())
}

pub(crate) fn install(conn: &Connection, is_upgrade: bool) -> Result<(), CoreError> {
    // The UI/runtime treats an absent row as enabled defaults. Persist that
    // same default before installing SQL guards; NULL must not disable them.
    conn.execute(
        "INSERT OR IGNORE INTO privacy_config(key,value) VALUES ('privacy_config',?1)",
        [serde_json::to_string(&super::PrivacyConfig::default())?],
    )?;
    for projection in PROJECTIONS {
        // Preserve the original v148 installation and v168 bootstrap. Both
        // upgrade paths replace this pair of triggers together in v186.
        if matches!(projection.name, "archive_text" | "context_item")
            && !local_history_enabled(conn)?
        {
            install_projection(
                conn,
                &Projection {
                    condition: "{row}role!='user'",
                    ..*projection
                },
            )?;
        } else if projection.name == "trajectory" && !local_history_enabled(conn)? {
            install_projection(
                conn,
                &Projection {
                    fields: &[("trajectory_json", "json")],
                    ..*projection
                },
            )?;
        } else if projection.name == "learned_success" {
            install_projection(
                conn,
                &Projection {
                    fields: &[("response_summary", "text")],
                    ..*projection
                },
            )?;
        } else {
            install_projection(conn, projection)?;
        }
    }
    install_ledger_projection(conn)?;
    // Upgrade users whose policy is already enabled need the same backfill even
    // when they never open Settings or save that identical policy again.
    if is_upgrade && super::load_config_on(conn)?.enabled {
        revoke(conn)?;
    }
    Ok(())
}

pub(crate) fn revoke(conn: &Connection) -> Result<(), CoreError> {
    let snapshots = crate::snapshot_store::enabled(conn)?;
    let history = local_history_enabled(conn)?;
    conn.execute(
        "UPDATE privacy_chat_state SET revision=lower(hex(randomblob(16))),guard=1 WHERE id=1",
        [],
    )?;
    for projection in PROJECTIONS {
        conn.execute(
            &format!(
                "UPDATE {} SET {} WHERE {}",
                projection.table,
                assignments(projection, "", false, snapshots, history),
                (if !history && matches!(projection.name, "archive_text" | "context_item") {
                    "{row}role!='user'"
                } else {
                    projection.condition
                })
                .replace("{row}", &format!("{}.", projection.table))
            ),
            [],
        )?;
    }
    conn.execute(
        &format!(
            "UPDATE provider_turn_envelopes SET {}",
            ledger_assignments("")
        ),
        [],
    )?;
    // These views carry content digests and must be rebuilt from the redacted
    // messages, not silently retain provenance for a different input snapshot.
    conn.execute("DELETE FROM context_history_windows", [])?;
    conn.execute(
        "UPDATE conversations SET active_context_compaction_id=NULL",
        [],
    )?;
    conn.execute("DELETE FROM context_compactions", [])?;
    conn.execute("UPDATE privacy_chat_state SET guard=0 WHERE id=1", [])?;
    Ok(())
}
