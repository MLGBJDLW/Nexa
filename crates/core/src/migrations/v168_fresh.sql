-- Fresh databases only. Generated from the v168 migration chain.
-- Regenerate with the ignored regenerate_fresh_v168_baseline test.

CREATE TABLE sources (
    id TEXT PRIMARY KEY NOT NULL,
    kind TEXT NOT NULL DEFAULT 'local_folder',
    root_path TEXT NOT NULL UNIQUE,
    include_globs TEXT NOT NULL DEFAULT '[]',
    exclude_globs TEXT NOT NULL DEFAULT '[]',
    watch_enabled INTEGER NOT NULL DEFAULT 1,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE documents (
    id TEXT PRIMARY KEY NOT NULL,
    source_id TEXT NOT NULL REFERENCES sources(id) ON DELETE CASCADE,
    path TEXT NOT NULL,
    title TEXT,
    mime_type TEXT NOT NULL DEFAULT 'text/plain',
    file_size INTEGER NOT NULL DEFAULT 0,
    modified_at TEXT NOT NULL,
    content_hash TEXT NOT NULL,
    indexed_at TEXT NOT NULL DEFAULT (datetime('now')),
    metadata TEXT NOT NULL DEFAULT '{}', index_revision TEXT NOT NULL DEFAULT '',
    UNIQUE(source_id, path)
);

CREATE TABLE chunks (
    id TEXT PRIMARY KEY NOT NULL,
    document_id TEXT NOT NULL REFERENCES documents(id) ON DELETE CASCADE,
    chunk_index INTEGER NOT NULL,
    kind TEXT NOT NULL DEFAULT 'text',
    content TEXT NOT NULL,
    start_offset INTEGER NOT NULL,
    end_offset INTEGER NOT NULL,
    line_start INTEGER NOT NULL,
    line_end INTEGER NOT NULL,
    content_hash TEXT NOT NULL,
    metadata_json TEXT DEFAULT '{}',
    UNIQUE(document_id, chunk_index)
);

CREATE TABLE playbooks (
    id TEXT PRIMARY KEY NOT NULL,
    title TEXT NOT NULL,
    body_md TEXT NOT NULL DEFAULT '',
    goal TEXT DEFAULT '',
    prerequisites TEXT DEFAULT '',
    notes TEXT DEFAULT '',
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE playbook_citations (
    id TEXT PRIMARY KEY NOT NULL,
    playbook_id TEXT NOT NULL REFERENCES playbooks(id) ON DELETE CASCADE,
    chunk_id TEXT NOT NULL REFERENCES chunks(id) ON DELETE CASCADE,
    sort_order INTEGER NOT NULL DEFAULT 0,
    annotation TEXT DEFAULT '',
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    UNIQUE(playbook_id, chunk_id)
);

CREATE TABLE query_logs (
    id TEXT PRIMARY KEY NOT NULL,
    query_text TEXT NOT NULL,
    filters_json TEXT DEFAULT '{}',
    result_count INTEGER NOT NULL DEFAULT 0,
    clicked_chunk_ids TEXT DEFAULT '[]',
    pinned_chunk_ids TEXT DEFAULT '[]',
    excluded_chunk_ids TEXT DEFAULT '[]',
    duration_ms INTEGER DEFAULT 0,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE embeddings (
    id TEXT PRIMARY KEY,
    chunk_id TEXT NOT NULL REFERENCES chunks(id) ON DELETE CASCADE,
    model TEXT NOT NULL DEFAULT 'tfidf-v1',
    vector BLOB NOT NULL,
    dimensions INTEGER NOT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now')), revision INTEGER NOT NULL DEFAULT 0,
    UNIQUE(chunk_id, model)
);

CREATE TABLE feedback (
    id TEXT PRIMARY KEY,
    chunk_id TEXT NOT NULL REFERENCES chunks(id) ON DELETE CASCADE,
    query_text TEXT NOT NULL,
    action TEXT NOT NULL CHECK(action IN ('upvote', 'downvote', 'pin')),
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE privacy_config (
    key TEXT PRIMARY KEY NOT NULL,
    value TEXT NOT NULL,
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE user_memories (
    id TEXT PRIMARY KEY NOT NULL,
    content TEXT NOT NULL,
    source TEXT NOT NULL DEFAULT 'manual',
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE embedder_config (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

CREATE TABLE conversations (
    id          TEXT PRIMARY KEY,
    title       TEXT NOT NULL DEFAULT '',
    provider    TEXT NOT NULL,
    model       TEXT NOT NULL,
    system_prompt TEXT NOT NULL DEFAULT '',
    collection_context_json TEXT,
    created_at  TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at  TEXT NOT NULL DEFAULT (datetime('now'))
, project_id TEXT REFERENCES projects(id) ON DELETE SET NULL, title_is_auto INTEGER NOT NULL DEFAULT 1, persona_id TEXT DEFAULT NULL, archived_at TEXT, active_context_compaction_id TEXT, system_prompt_origin TEXT NOT NULL DEFAULT 'legacy', parent_conversation_id TEXT REFERENCES conversations(id) ON DELETE CASCADE, agent_config_id TEXT, model_selection_json TEXT);

CREATE TABLE messages (
    id              TEXT PRIMARY KEY,
    conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
    role            TEXT NOT NULL,
    content         TEXT NOT NULL DEFAULT '',
    tool_call_id    TEXT,
    tool_calls_json TEXT,
    artifacts_json  TEXT,
    token_count     INTEGER NOT NULL DEFAULT 0,
    created_at      TEXT NOT NULL DEFAULT (datetime('now')),
    sort_order      INTEGER NOT NULL DEFAULT 0,
    thinking        TEXT
, image_attachments_json TEXT, display_artifact_kind TEXT, display_reasoning_candidate INTEGER NOT NULL DEFAULT 0, display_legacy_trace_flags INTEGER);

CREATE TABLE conversation_turns (
    id TEXT PRIMARY KEY,
    conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
    user_message_id TEXT NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
    assistant_message_id TEXT REFERENCES messages(id) ON DELETE SET NULL,
    status TEXT NOT NULL DEFAULT 'running',
    route_kind TEXT,
    trace_json TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now')),
    finished_at TEXT
, launch_project_id TEXT REFERENCES projects(id) ON DELETE SET NULL, display_revision INTEGER NOT NULL DEFAULT 0, display_trace_flags INTEGER);

CREATE TABLE agent_run_events (
    run_id TEXT NOT NULL,
    turn_id TEXT NOT NULL,
    event_seq INTEGER NOT NULL,
    version INTEGER NOT NULL,
    kind TEXT NOT NULL,
    phase TEXT NOT NULL,
    label TEXT NOT NULL DEFAULT '',
    status TEXT,
    payload_json TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now')), visibility TEXT NOT NULL DEFAULT 'user', persistence TEXT NOT NULL DEFAULT 'durable', display_kind TEXT NOT NULL DEFAULT 'status', importance TEXT NOT NULL DEFAULT 'normal',
    PRIMARY KEY (run_id, event_seq)
);

CREATE TABLE agent_trajectories (
    trajectory_id TEXT PRIMARY KEY NOT NULL,
    schema_version INTEGER NOT NULL,
    source_kind TEXT NOT NULL,
    source_run_id TEXT,
    user_input_summary TEXT NOT NULL DEFAULT '',
    outcome TEXT,
    event_count INTEGER NOT NULL DEFAULT 0,
    tool_call_count INTEGER NOT NULL DEFAULT 0,
    approval_count INTEGER NOT NULL DEFAULT 0,
    task_run_count INTEGER NOT NULL DEFAULT 0,
    redaction_profile TEXT NOT NULL,
    trajectory_json TEXT NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE agent_configs (
    id          TEXT PRIMARY KEY,
    name        TEXT NOT NULL,
    provider    TEXT NOT NULL,
    api_key     TEXT NOT NULL DEFAULT '',
    base_url    TEXT,
    model       TEXT NOT NULL,
    temperature REAL DEFAULT 0.3,
    max_tokens  INTEGER DEFAULT NULL,
    is_default  INTEGER NOT NULL DEFAULT 0,
    created_at  TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at  TEXT NOT NULL DEFAULT (datetime('now')),
    context_window          INTEGER DEFAULT NULL,
    reasoning_enabled       BOOLEAN DEFAULT NULL,
    thinking_budget         INTEGER DEFAULT NULL,
    reasoning_effort        TEXT DEFAULT NULL,
    max_iterations          INTEGER,
    summarization_model     TEXT DEFAULT NULL,
    summarization_provider  TEXT DEFAULT NULL,
    image_generation_model  TEXT DEFAULT NULL,
    subagent_allowed_tools_json TEXT DEFAULT NULL,
    subagent_allowed_skill_ids_json TEXT DEFAULT NULL,
    subagent_max_parallel INTEGER DEFAULT NULL,
    subagent_max_calls_per_turn INTEGER DEFAULT NULL,
    subagent_token_budget INTEGER DEFAULT NULL
, tool_timeout_secs INTEGER DEFAULT NULL, agent_timeout_secs INTEGER DEFAULT NULL, provider_endpoint_id TEXT, model_id TEXT, delegation_limits_v2_json TEXT, provider_streaming_json TEXT);

CREATE TABLE conversation_sources (
    conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
    source_id TEXT NOT NULL REFERENCES sources(id) ON DELETE CASCADE,
    created_at DATETIME DEFAULT (datetime('now')),
    PRIMARY KEY (conversation_id, source_id)
);

CREATE TABLE ocr_config (
    key TEXT PRIMARY KEY NOT NULL,
    value TEXT NOT NULL,
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE conversation_checkpoints (
    id TEXT PRIMARY KEY,
    conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
    label TEXT NOT NULL DEFAULT '',
    message_count INTEGER NOT NULL,
    estimated_tokens INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE archived_messages (
    id TEXT PRIMARY KEY,
    checkpoint_id TEXT NOT NULL REFERENCES conversation_checkpoints(id) ON DELETE CASCADE,
    conversation_id TEXT NOT NULL,
    role TEXT NOT NULL,
    content TEXT NOT NULL DEFAULT '',
    tool_call_id TEXT,
    tool_calls_json TEXT,
    artifacts_json TEXT,
    token_count INTEGER NOT NULL DEFAULT 0,
    original_sort_order INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE skills (
          id TEXT PRIMARY KEY NOT NULL,
          name TEXT NOT NULL,
          content TEXT NOT NULL,
          enabled INTEGER NOT NULL DEFAULT 1,
          created_at TEXT NOT NULL DEFAULT (datetime('now')),
          updated_at TEXT NOT NULL DEFAULT (datetime('now'))
      , description TEXT NOT NULL DEFAULT '', resource_bundle_json TEXT DEFAULT NULL, canonical_name TEXT);

CREATE TABLE mcp_servers (
          id TEXT PRIMARY KEY NOT NULL,
          name TEXT NOT NULL,
          transport TEXT NOT NULL DEFAULT 'stdio',
          command TEXT,
          args TEXT,
          url TEXT,
          env_json TEXT,
          headers_json TEXT,
          enabled INTEGER NOT NULL DEFAULT 1,
          created_at TEXT NOT NULL DEFAULT (datetime('now')),
          updated_at TEXT NOT NULL DEFAULT (datetime('now'))
      , builtin_id TEXT, oauth_epoch INTEGER NOT NULL DEFAULT 0);

CREATE TABLE video_config (
          key TEXT PRIMARY KEY,
          value TEXT NOT NULL
      );

CREATE TABLE agent_traces (
            id TEXT PRIMARY KEY,
            conversation_id TEXT NOT NULL,
            started_at TEXT NOT NULL,
            finished_at TEXT,
            model_id TEXT NOT NULL,
            total_iterations INTEGER NOT NULL DEFAULT 0,
            total_tool_calls INTEGER NOT NULL DEFAULT 0,
            total_input_tokens INTEGER NOT NULL DEFAULT 0,
            total_output_tokens INTEGER NOT NULL DEFAULT 0,
            peak_context_usage_pct REAL NOT NULL DEFAULT 0.0,
            tools_offered INTEGER NOT NULL DEFAULT 0,
            cache_hit INTEGER NOT NULL DEFAULT 0,
            outcome TEXT NOT NULL DEFAULT 'success',
            error_message TEXT,
            trace_json TEXT NOT NULL,
            created_at TEXT NOT NULL DEFAULT (datetime('now'))
        );

CREATE VIRTUAL TABLE fts_messages USING fts5(
            content,
            conversation_id UNINDEXED,
            message_id UNINDEXED,
            role UNINDEXED,
            tokenize='unicode61 remove_diacritics 2'
        );

CREATE TABLE scan_errors (
            source_id TEXT NOT NULL REFERENCES sources(id) ON DELETE CASCADE,
            path TEXT NOT NULL,
            error_message TEXT NOT NULL,
            error_count INTEGER NOT NULL DEFAULT 1,
            first_failed_at TEXT NOT NULL DEFAULT (datetime('now')),
            last_failed_at TEXT NOT NULL DEFAULT (datetime('now')), input_fingerprint TEXT NOT NULL DEFAULT '',
            PRIMARY KEY (source_id, path)
        );

CREATE TABLE "document_summaries" (
            id TEXT PRIMARY KEY NOT NULL,
            document_id TEXT NOT NULL REFERENCES documents(id) ON DELETE CASCADE,
            summary TEXT NOT NULL,
            key_points TEXT NOT NULL DEFAULT '[]',
            tags TEXT NOT NULL DEFAULT '[]',
            model_used TEXT NOT NULL DEFAULT '',
            compiled_at TEXT NOT NULL DEFAULT (datetime('now')),
            updated_at TEXT NOT NULL DEFAULT (datetime('now'))
        , input_revision TEXT NOT NULL DEFAULT '', coverage_json TEXT NOT NULL DEFAULT '{}');

CREATE TABLE "entities" (
            id TEXT PRIMARY KEY NOT NULL,
            name TEXT NOT NULL,
            entity_type TEXT NOT NULL,
            description TEXT NOT NULL DEFAULT '',
            first_seen_doc TEXT REFERENCES documents(id) ON DELETE SET NULL,
            mention_count INTEGER NOT NULL DEFAULT 1,
            created_at TEXT NOT NULL DEFAULT (datetime('now')),
            updated_at TEXT NOT NULL DEFAULT (datetime('now'))
        );

CREATE TABLE "document_entities" (
            document_id TEXT NOT NULL REFERENCES documents(id) ON DELETE CASCADE,
            entity_id TEXT NOT NULL REFERENCES entities(id) ON DELETE CASCADE,
            relevance REAL NOT NULL DEFAULT 1.0,
            context_snippet TEXT NOT NULL DEFAULT '',
            PRIMARY KEY(document_id, entity_id)
        );

CREATE TABLE "entity_links" (
            id TEXT PRIMARY KEY NOT NULL,
            source_entity_id TEXT NOT NULL REFERENCES entities(id) ON DELETE CASCADE,
            target_entity_id TEXT NOT NULL REFERENCES entities(id) ON DELETE CASCADE,
            relation_type TEXT NOT NULL,
            strength REAL NOT NULL DEFAULT 1.0,
            evidence_doc_id TEXT REFERENCES documents(id) ON DELETE SET NULL,
            evidence_snippet TEXT NOT NULL DEFAULT '',
            confidence REAL,
            created_at TEXT NOT NULL DEFAULT (datetime('now'))
        );

CREATE TABLE "health_checks" (
            id TEXT PRIMARY KEY NOT NULL,
            check_type TEXT NOT NULL,
            severity TEXT NOT NULL DEFAULT 'info',
            target_doc_id TEXT REFERENCES documents(id) ON DELETE CASCADE,
            target_entity_id TEXT REFERENCES entities(id) ON DELETE CASCADE,
            description TEXT NOT NULL,
            suggestion TEXT NOT NULL DEFAULT '',
            resolved INTEGER NOT NULL DEFAULT 0,
            checked_at TEXT NOT NULL DEFAULT (datetime('now'))
        );

CREATE TABLE projects (
            id          TEXT PRIMARY KEY,
            name        TEXT NOT NULL,
            description TEXT NOT NULL DEFAULT '',
            icon        TEXT NOT NULL DEFAULT '',
            color       TEXT NOT NULL DEFAULT '',
            system_prompt TEXT NOT NULL DEFAULT '',
            source_scope_json TEXT,
            archived    INTEGER NOT NULL DEFAULT 0,
            created_at  TEXT NOT NULL DEFAULT (datetime('now')),
            updated_at  TEXT NOT NULL DEFAULT (datetime('now'))
        , workspace_roots_json TEXT);

CREATE TABLE agent_scratchpad (
            conversation_id TEXT PRIMARY KEY,
            content TEXT NOT NULL DEFAULT '',
            updated_at TEXT NOT NULL DEFAULT (datetime('now'))
        );

CREATE TABLE message_feedback (
            id TEXT PRIMARY KEY,
            message_id TEXT NOT NULL,
            conversation_id TEXT NOT NULL,
            rating INTEGER NOT NULL,
            note TEXT,
            created_at TEXT NOT NULL DEFAULT (datetime('now')),
            FOREIGN KEY (message_id) REFERENCES messages(id) ON DELETE CASCADE,
            FOREIGN KEY (conversation_id) REFERENCES conversations(id) ON DELETE CASCADE,
            UNIQUE(message_id)
        );

CREATE TABLE learned_successes (
            id TEXT PRIMARY KEY,
            user_query TEXT NOT NULL,
            response_summary TEXT NOT NULL,
            source_message_id TEXT NOT NULL,
            query_embedding BLOB,
            created_at TEXT NOT NULL DEFAULT (datetime('now')),
            FOREIGN KEY (source_message_id) REFERENCES messages(id) ON DELETE CASCADE
        );

CREATE TABLE agent_procedural_memories (
            id TEXT PRIMARY KEY NOT NULL,
            title TEXT NOT NULL,
            content TEXT NOT NULL,
            tags_json TEXT NOT NULL DEFAULT '[]',
            source TEXT NOT NULL DEFAULT 'agent',
            confidence REAL NOT NULL DEFAULT 0.7,
            created_at TEXT NOT NULL DEFAULT (datetime('now')),
            updated_at TEXT NOT NULL DEFAULT (datetime('now'))
        );

CREATE VIRTUAL TABLE fts_agent_procedural_memories USING fts5(
            title,
            content,
            tags,
            memory_id UNINDEXED,
            tokenize='unicode61 remove_diacritics 2'
        );

CREATE TABLE skill_change_proposals (
            id TEXT PRIMARY KEY NOT NULL,
            action TEXT NOT NULL CHECK(action IN ('create', 'patch')),
            skill_id TEXT,
            name TEXT NOT NULL,
            description TEXT NOT NULL DEFAULT '',
            content TEXT NOT NULL,
            resource_bundle_json TEXT,
            rationale TEXT NOT NULL DEFAULT '',
            warnings_json TEXT NOT NULL DEFAULT '[]',
            status TEXT NOT NULL DEFAULT 'pending'
                CHECK(status IN ('pending', 'applied', 'rejected')),
            conversation_id TEXT REFERENCES conversations(id) ON DELETE SET NULL,
            created_at TEXT NOT NULL DEFAULT (datetime('now')),
            updated_at TEXT NOT NULL DEFAULT (datetime('now')),
            applied_at TEXT,
            rejected_at TEXT
        , source TEXT NOT NULL DEFAULT 'manual', confidence REAL NOT NULL DEFAULT 0.7, evidence_json TEXT NOT NULL DEFAULT '[]');

CREATE TABLE agent_evolution_events (
            id TEXT PRIMARY KEY NOT NULL,
            kind TEXT NOT NULL,
            severity TEXT NOT NULL DEFAULT 'info',
            summary TEXT NOT NULL,
            conversation_id TEXT REFERENCES conversations(id) ON DELETE SET NULL,
            trace_id TEXT,
            metadata_json TEXT NOT NULL DEFAULT '{}',
            status TEXT NOT NULL DEFAULT 'open',
            created_at TEXT NOT NULL DEFAULT (datetime('now'))
        );

CREATE TABLE agent_task_runs (
            id TEXT PRIMARY KEY,
            conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
            turn_id TEXT NOT NULL REFERENCES conversation_turns(id) ON DELETE CASCADE,
            user_message_id TEXT NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
            status TEXT NOT NULL DEFAULT 'queued',
            phase TEXT NOT NULL DEFAULT 'queued',
            title TEXT NOT NULL DEFAULT '',
            route_kind TEXT,
            summary TEXT,
            error_message TEXT,
            provider TEXT,
            model TEXT,
            plan_json TEXT,
            artifacts_json TEXT,
            created_at TEXT NOT NULL DEFAULT (datetime('now')),
            updated_at TEXT NOT NULL DEFAULT (datetime('now')),
            started_at TEXT,
            finished_at TEXT
        , idempotency_key TEXT, privacy_revision TEXT NOT NULL DEFAULT 'initial', artifacts_preview_json TEXT);

CREATE TABLE agent_task_run_events (
            id TEXT PRIMARY KEY,
            run_id TEXT NOT NULL REFERENCES agent_task_runs(id) ON DELETE CASCADE,
            event_type TEXT NOT NULL,
            label TEXT NOT NULL DEFAULT '',
            status TEXT,
            payload_json TEXT,
            created_at TEXT NOT NULL DEFAULT (datetime('now'))
        );

CREATE TABLE file_checkpoints (
            id TEXT PRIMARY KEY,
            conversation_id TEXT REFERENCES conversations(id) ON DELETE SET NULL,
            tool_call_id TEXT NOT NULL,
            tool_name TEXT NOT NULL,
            operation TEXT NOT NULL,
            path TEXT NOT NULL,
            absolute_path TEXT NOT NULL,
            existed_before INTEGER NOT NULL DEFAULT 0,
            content_before BLOB,
            bytes_before INTEGER NOT NULL DEFAULT 0,
            hash_before TEXT,
            created_at TEXT NOT NULL DEFAULT (datetime('now'))
        , compressed_before BLOB);

CREATE TABLE project_memories (
            id TEXT PRIMARY KEY,
            project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
            kind TEXT NOT NULL DEFAULT 'note',
            title TEXT NOT NULL DEFAULT '',
            content TEXT NOT NULL,
            source TEXT NOT NULL DEFAULT 'manual',
            pinned INTEGER NOT NULL DEFAULT 0,
            archived INTEGER NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL DEFAULT (datetime('now')),
            updated_at TEXT NOT NULL DEFAULT (datetime('now'))
        , confidence REAL NOT NULL DEFAULT 0.75, expires_at TEXT DEFAULT NULL, conflict_status TEXT NOT NULL DEFAULT 'clear');

CREATE TABLE personas (
            id TEXT PRIMARY KEY NOT NULL,
            name TEXT NOT NULL,
            description TEXT NOT NULL DEFAULT '',
            instructions TEXT NOT NULL,
            enabled INTEGER NOT NULL DEFAULT 1,
            default_skill_ids_json TEXT NOT NULL DEFAULT '[]',
            created_at TEXT NOT NULL DEFAULT (datetime('now')),
            updated_at TEXT NOT NULL DEFAULT (datetime('now'))
        );

CREATE TABLE agent_subtask_runs (
            id TEXT PRIMARY KEY,
            parent_run_id TEXT NOT NULL REFERENCES agent_task_runs(id) ON DELETE CASCADE,
            label TEXT NOT NULL DEFAULT '',
            role TEXT NOT NULL DEFAULT '',
            status TEXT NOT NULL DEFAULT 'queued',
            phase TEXT NOT NULL DEFAULT 'queued',
            input_json TEXT,
            output_json TEXT,
            error_message TEXT,
            token_budget INTEGER,
            created_at TEXT NOT NULL DEFAULT (datetime('now')),
            updated_at TEXT NOT NULL DEFAULT (datetime('now')),
            started_at TEXT,
            finished_at TEXT
        , output_preview_json TEXT);

CREATE TABLE agent_task_artifacts (
            id TEXT PRIMARY KEY,
            run_id TEXT NOT NULL REFERENCES agent_task_runs(id) ON DELETE CASCADE,
            kind TEXT NOT NULL DEFAULT 'artifact',
            title TEXT NOT NULL DEFAULT '',
            summary TEXT,
            content TEXT NOT NULL DEFAULT '',
            paths_json TEXT NOT NULL DEFAULT '[]',
            payload_json TEXT,
            source TEXT NOT NULL DEFAULT 'manual',
            created_at TEXT NOT NULL DEFAULT (datetime('now')),
            updated_at TEXT NOT NULL DEFAULT (datetime('now'))
        );

CREATE TABLE agent_task_artifact_versions (
            id TEXT PRIMARY KEY,
            artifact_id TEXT NOT NULL REFERENCES agent_task_artifacts(id) ON DELETE CASCADE,
            version INTEGER NOT NULL,
            title TEXT NOT NULL DEFAULT '',
            summary TEXT,
            content TEXT NOT NULL DEFAULT '',
            paths_json TEXT NOT NULL DEFAULT '[]',
            payload_json TEXT,
            created_at TEXT NOT NULL DEFAULT (datetime('now')),
            UNIQUE(artifact_id, version)
        );

CREATE TABLE tool_permission_policies (
            permission_key TEXT PRIMARY KEY NOT NULL,
            tool_name TEXT NOT NULL,
            target_kind TEXT NOT NULL,
            target_value TEXT NOT NULL,
            decision TEXT NOT NULL,
            created_at TEXT NOT NULL DEFAULT (datetime('now'))
        );

CREATE TABLE workflow_automations (
            id TEXT PRIMARY KEY NOT NULL,
            name TEXT NOT NULL,
            description TEXT NOT NULL DEFAULT '',
            workflow_template_id TEXT NOT NULL,
            prompt TEXT NOT NULL,
            trigger_json TEXT NOT NULL,
            trigger_kind TEXT NOT NULL,
            source_scope_json TEXT NOT NULL DEFAULT '[]',
            approval_policy_json TEXT NOT NULL DEFAULT '{}',
            enabled INTEGER NOT NULL DEFAULT 1,
            status TEXT NOT NULL DEFAULT 'ready',
            last_run_at TEXT DEFAULT NULL,
            next_run_at TEXT DEFAULT NULL,
            created_at TEXT NOT NULL DEFAULT (datetime('now')),
            updated_at TEXT NOT NULL DEFAULT (datetime('now'))
        , recipe_json TEXT);

CREATE TABLE workflow_automation_runs (
            id TEXT PRIMARY KEY NOT NULL,
            automation_id TEXT NOT NULL REFERENCES workflow_automations(id) ON DELETE CASCADE,
            task_run_id TEXT REFERENCES agent_task_runs(id) ON DELETE SET NULL,
            status TEXT NOT NULL DEFAULT 'queued',
            summary TEXT,
            created_at TEXT NOT NULL DEFAULT (datetime('now')),
            finished_at TEXT DEFAULT NULL
        , occurrence_id TEXT
                 REFERENCES workflow_automation_occurrences(id) ON DELETE SET NULL, scheduled_for TEXT, definition_revision INTEGER NOT NULL DEFAULT 1, attempt INTEGER NOT NULL DEFAULT 1);

CREATE TABLE task_resume_checkpoints (
            id TEXT PRIMARY KEY NOT NULL,
            run_id TEXT NOT NULL REFERENCES agent_task_runs(id) ON DELETE CASCADE,
            reason TEXT NOT NULL DEFAULT '',
            status TEXT NOT NULL,
            phase TEXT NOT NULL,
            state_json TEXT NOT NULL,
            resume_prompt TEXT NOT NULL,
            created_at TEXT NOT NULL DEFAULT (datetime('now'))
        , launch_idempotency_key TEXT, response_message_id TEXT REFERENCES messages(id));

CREATE TABLE skill_usage_events (
            id TEXT PRIMARY KEY NOT NULL,
            skill_id TEXT NOT NULL,
            conversation_id TEXT REFERENCES conversations(id) ON DELETE SET NULL,
            task_run_id TEXT REFERENCES agent_task_runs(id) ON DELETE SET NULL,
            outcome TEXT NOT NULL,
            evidence_json TEXT NOT NULL DEFAULT '{}',
            created_at TEXT NOT NULL DEFAULT (datetime('now'))
        );

CREATE TABLE memory_injection_events (
            id TEXT PRIMARY KEY NOT NULL,
            memory_id TEXT NOT NULL,
            conversation_id TEXT REFERENCES conversations(id) ON DELETE SET NULL,
            turn_id TEXT REFERENCES conversation_turns(id) ON DELETE SET NULL,
            query TEXT NOT NULL DEFAULT '',
            reason TEXT NOT NULL DEFAULT '',
            score REAL,
            created_at TEXT NOT NULL DEFAULT (datetime('now'))
        );

CREATE TABLE browser_evidence_captures (
            id TEXT PRIMARY KEY NOT NULL,
            url TEXT NOT NULL,
            final_url TEXT NOT NULL,
            title TEXT NOT NULL DEFAULT '',
            excerpt TEXT NOT NULL DEFAULT '',
            method TEXT NOT NULL,
            payload_json TEXT NOT NULL,
            created_at TEXT NOT NULL DEFAULT (datetime('now'))
        );

CREATE TABLE package_host_state (
            package_id TEXT PRIMARY KEY NOT NULL,
            lifecycle_state TEXT NOT NULL,
            health_state TEXT NOT NULL,
            updated_at TEXT NOT NULL DEFAULT (datetime('now'))
        );

CREATE TABLE workflow_automation_scheduler_events (
            id TEXT PRIMARY KEY NOT NULL,
            automation_id TEXT REFERENCES workflow_automations(id) ON DELETE CASCADE,
            run_id TEXT REFERENCES workflow_automation_runs(id) ON DELETE SET NULL,
            event_type TEXT NOT NULL,
            status TEXT,
            summary TEXT NOT NULL DEFAULT '',
            payload_json TEXT NOT NULL DEFAULT '{}',
            created_at TEXT NOT NULL DEFAULT (datetime('now'))
        );

CREATE TABLE dream_runs (
            id TEXT PRIMARY KEY,
            trigger_kind TEXT NOT NULL,
            scope_json TEXT NOT NULL,
            status TEXT NOT NULL,
            phase TEXT,
            summary TEXT,
            stats_json TEXT NOT NULL DEFAULT '{}',
            error TEXT,
            created_at TEXT NOT NULL DEFAULT (datetime('now')),
            started_at TEXT,
            finished_at TEXT
        );

CREATE TABLE dream_run_events (
            id TEXT PRIMARY KEY,
            run_id TEXT NOT NULL REFERENCES dream_runs(id) ON DELETE CASCADE,
            event_type TEXT NOT NULL,
            status TEXT,
            summary TEXT,
            payload_json TEXT NOT NULL DEFAULT '{}',
            created_at TEXT NOT NULL DEFAULT (datetime('now'))
        );

CREATE TABLE dream_artifacts (
            id TEXT PRIMARY KEY,
            run_id TEXT NOT NULL REFERENCES dream_runs(id) ON DELETE CASCADE,
            kind TEXT NOT NULL,
            status TEXT NOT NULL,
            title TEXT NOT NULL,
            summary TEXT NOT NULL,
            payload_json TEXT NOT NULL,
            evidence_json TEXT NOT NULL,
            application_json TEXT NOT NULL DEFAULT '{}',
            confidence REAL NOT NULL,
            review_required INTEGER NOT NULL DEFAULT 1,
            created_at TEXT NOT NULL DEFAULT (datetime('now')),
            applied_at TEXT,
            rejected_at TEXT,
            undone_at TEXT
        );

CREATE TABLE entity_aliases (
            entity_id TEXT NOT NULL REFERENCES entities(id) ON DELETE CASCADE,
            alias TEXT NOT NULL,
            normalized_alias TEXT NOT NULL,
            entity_type TEXT NOT NULL,
            created_at TEXT NOT NULL DEFAULT (datetime('now')),
            PRIMARY KEY(entity_id, normalized_alias)
        );

CREATE TABLE conversation_goals (
            conversation_id TEXT PRIMARY KEY REFERENCES conversations(id) ON DELETE CASCADE,
            id TEXT NOT NULL,
            objective TEXT NOT NULL,
            status TEXT NOT NULL CHECK(status IN ('active', 'blocked', 'complete')),
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL,
            completed_at TEXT
        );

CREATE TABLE ai_usage_records (
            id TEXT PRIMARY KEY NOT NULL,
            invocation_id TEXT NOT NULL UNIQUE,
            occurred_at TEXT NOT NULL DEFAULT (datetime('now')),
            provider_id TEXT NOT NULL DEFAULT 'unknown',
            provider_type TEXT NOT NULL DEFAULT 'unknown',
            model_id TEXT NOT NULL DEFAULT 'unknown',
            raw_model_id TEXT,
            modality TEXT NOT NULL DEFAULT 'language_model',
            operation_kind TEXT NOT NULL DEFAULT 'agent_main',
            conversation_id TEXT,
            turn_id TEXT,
            run_id TEXT,
            subtask_run_id TEXT,
            project_id TEXT,
            prompt_tokens INTEGER NOT NULL DEFAULT 0 CHECK(prompt_tokens >= 0),
            completion_tokens INTEGER NOT NULL DEFAULT 0 CHECK(completion_tokens >= 0),
            thinking_tokens INTEGER NOT NULL DEFAULT 0 CHECK(thinking_tokens >= 0),
            total_tokens INTEGER NOT NULL DEFAULT 0 CHECK(total_tokens >= 0),
            cache_read_tokens INTEGER NOT NULL DEFAULT 0 CHECK(cache_read_tokens >= 0),
            cache_miss_tokens INTEGER NOT NULL DEFAULT 0 CHECK(cache_miss_tokens >= 0),
            cache_creation_tokens INTEGER NOT NULL DEFAULT 0 CHECK(cache_creation_tokens >= 0),
            usage_source TEXT NOT NULL DEFAULT 'provider',
            request_status TEXT NOT NULL DEFAULT 'success',
            latency_ms INTEGER,
            estimated_cost_micros INTEGER,
            currency TEXT,
            pricing_version TEXT,
            provider_raw_json TEXT NOT NULL DEFAULT '{}'
        , time_to_first_token_ms INTEGER, upstream_provider_id TEXT, cache_outcome_reason TEXT);

CREATE TABLE ai_model_pricing (
            id TEXT PRIMARY KEY NOT NULL,
            provider_id TEXT NOT NULL,
            model_id TEXT NOT NULL,
            effective_from TEXT NOT NULL,
            effective_to TEXT,
            input_micros_per_million INTEGER,
            output_micros_per_million INTEGER,
            cache_read_micros_per_million INTEGER,
            cache_write_micros_per_million INTEGER,
            currency TEXT NOT NULL DEFAULT 'USD',
            pricing_version TEXT NOT NULL,
            UNIQUE(provider_id, model_id, effective_from)
        );

CREATE TABLE activity_records (
            activity_id TEXT PRIMARY KEY NOT NULL,
            state TEXT NOT NULL,
            conversation_id TEXT,
            task_run_id TEXT,
            updated_at TEXT NOT NULL,
            record_json TEXT NOT NULL
        );

CREATE TABLE activity_events (
            activity_id TEXT NOT NULL REFERENCES activity_records(activity_id) ON DELETE CASCADE,
            seq INTEGER NOT NULL CHECK(seq > 0),
            kind TEXT NOT NULL,
            timestamp TEXT NOT NULL,
            event_json TEXT NOT NULL,
            PRIMARY KEY(activity_id, seq)
        );

CREATE TABLE context_compactions (
             id TEXT PRIMARY KEY NOT NULL,
             operation_id TEXT NOT NULL UNIQUE,
             conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
             idempotency_key TEXT NOT NULL,
             snapshot_high_watermark INTEGER NOT NULL,
             snapshot_hash TEXT NOT NULL,
             summary TEXT NOT NULL,
             retained_tail_json TEXT NOT NULL,
             retained_start_sort_order INTEGER NOT NULL,
             tokens_before INTEGER NOT NULL,
             tokens_after INTEGER NOT NULL,
             provider TEXT NOT NULL,
             model TEXT NOT NULL,
             usage_json TEXT,
             status TEXT NOT NULL CHECK(status IN ('completed', 'invalidated')),
             created_at TEXT NOT NULL DEFAULT (datetime('now')), source_message_ids_json TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(source_message_ids_json)), source_start_sort_order INTEGER NOT NULL DEFAULT 0, source_boundary_sort_order INTEGER NOT NULL DEFAULT 0, source_digest TEXT NOT NULL DEFAULT '', checkpoint_generation INTEGER NOT NULL DEFAULT 1 CHECK (checkpoint_generation > 0),
             UNIQUE(conversation_id, idempotency_key)
         );

CREATE TABLE interaction_queue_clock (
             sequence INTEGER PRIMARY KEY AUTOINCREMENT,
             created_at TEXT NOT NULL DEFAULT (datetime('now'))
         );

CREATE TABLE interaction_requests (
             id TEXT PRIMARY KEY NOT NULL,
             conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
             turn_id TEXT NOT NULL REFERENCES conversation_turns(id) ON DELETE CASCADE,
             run_id TEXT NOT NULL REFERENCES agent_task_runs(id) ON DELETE CASCADE,
             tool_call_id TEXT,
             idempotency_key TEXT NOT NULL,
             kind TEXT NOT NULL CHECK(kind IN (
                 'user_input',
                 'approval',
                 'high_risk_confirmation',
                 'credential_request',
                 'conflict_resolution'
             )),
             title TEXT NOT NULL,
             description TEXT,
             questions_json TEXT NOT NULL,
             required INTEGER NOT NULL DEFAULT 1 CHECK(required IN (0, 1)),
             status TEXT NOT NULL CHECK(status IN (
                 'pending',
                 'presented',
                 'partially_answered',
                 'submitted',
                 'acknowledged',
                 'cancelled',
                 'expired',
                 'superseded',
                 'failed'
             )),
             risk_priority INTEGER NOT NULL DEFAULT 0,
             queue_sequence INTEGER NOT NULL UNIQUE,
             resume_token TEXT NOT NULL UNIQUE,
             expires_at TEXT,
             created_at TEXT NOT NULL DEFAULT (datetime('now')),
             updated_at TEXT NOT NULL DEFAULT (datetime('now')),
             UNIQUE(conversation_id, turn_id, idempotency_key)
         );

CREATE TABLE interaction_events (
             id INTEGER PRIMARY KEY AUTOINCREMENT,
             interaction_id TEXT NOT NULL REFERENCES interaction_requests(id) ON DELETE CASCADE,
             from_status TEXT,
             to_status TEXT NOT NULL,
             reason TEXT,
             created_at TEXT NOT NULL DEFAULT (datetime('now'))
         );

CREATE TABLE interaction_responses (
             id TEXT PRIMARY KEY NOT NULL,
             interaction_id TEXT NOT NULL UNIQUE REFERENCES interaction_requests(id) ON DELETE CASCADE,
             answers_json TEXT NOT NULL,
             submitted_at TEXT NOT NULL DEFAULT (datetime('now'))
         , launch_idempotency_key TEXT, response_message_id TEXT REFERENCES messages(id));

CREATE TABLE settings_profiles_v2 (
             id TEXT PRIMARY KEY NOT NULL,
             schema_version INTEGER NOT NULL CHECK (schema_version = 2),
             revision INTEGER NOT NULL DEFAULT 1 CHECK (revision > 0),
             scope_kind TEXT NOT NULL CHECK (
                 scope_kind IN ('application', 'workspace', 'agent', 'task')
             ),
             scope_id TEXT NOT NULL DEFAULT '',
             name TEXT NOT NULL,
             preset_id TEXT,
             preset_version INTEGER,
             preset_hash TEXT,
             document_json TEXT NOT NULL CHECK (json_valid(document_json)),
             managed_by TEXT,
             legacy_source_id TEXT,
             source_fingerprint TEXT,
             created_at TEXT NOT NULL DEFAULT (datetime('now')),
             updated_at TEXT NOT NULL DEFAULT (datetime('now')),
             UNIQUE(scope_kind, scope_id)
         );

CREATE TABLE settings_schema_state (
             singleton_id INTEGER PRIMARY KEY NOT NULL DEFAULT 1
                 CHECK (singleton_id = 1),
             active_version INTEGER NOT NULL CHECK (active_version IN (1, 2)),
             migration_id TEXT,
             activated_at TEXT,
             updated_at TEXT NOT NULL DEFAULT (datetime('now'))
         );

CREATE TABLE settings_schema_migration_journal (
             id TEXT PRIMARY KEY NOT NULL,
             migration_run_id TEXT NOT NULL,
             migration_key TEXT NOT NULL,
             source_kind TEXT NOT NULL,
             source_id TEXT NOT NULL,
             source_fingerprint TEXT NOT NULL,
             target_profile_id TEXT NOT NULL,
             status TEXT NOT NULL CHECK (
                 status IN ('applied', 'rolled_back', 'superseded')
             ),
             source_snapshot_ciphertext TEXT NOT NULL,
             source_hash TEXT NOT NULL,
             target_hash TEXT NOT NULL,
             round_trip_verified INTEGER NOT NULL DEFAULT 0
                 CHECK (round_trip_verified IN (0, 1)),
             applied_at TEXT NOT NULL DEFAULT (datetime('now')),
             rolled_back_at TEXT
         );

CREATE TABLE provider_connections (
             id TEXT PRIMARY KEY NOT NULL,
             schema_version INTEGER NOT NULL CHECK (schema_version = 1),
             revision INTEGER NOT NULL CHECK (revision > 0),
             provider_id TEXT NOT NULL,
             adapter_provider_id TEXT NOT NULL,
             endpoint_id TEXT NOT NULL,
             base_url TEXT NOT NULL,
             endpoint_fingerprint TEXT NOT NULL,
             credential_ref TEXT,
             enabled INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0, 1)),
             health_status TEXT NOT NULL DEFAULT 'unknown' CHECK (
                 health_status IN ('unknown', 'configured', 'missing', 'invalid', 'expired')
             ),
             source_kind TEXT NOT NULL,
             source_id TEXT NOT NULL,
             source_revision INTEGER NOT NULL,
             source_fingerprint TEXT NOT NULL,
             created_at TEXT NOT NULL DEFAULT (datetime('now')),
             updated_at TEXT NOT NULL DEFAULT (datetime('now')),
             UNIQUE(endpoint_fingerprint, credential_ref)
         );

CREATE TABLE model_targets (
             id TEXT PRIMARY KEY NOT NULL,
             connection_id TEXT NOT NULL REFERENCES provider_connections(id),
             model_definition_id TEXT REFERENCES model_definitions(id),
             upstream_model_id TEXT NOT NULL,
             availability TEXT NOT NULL DEFAULT 'unknown' CHECK (
                 availability IN ('unknown', 'unavailable', 'discoverable', 'callable', 'product_ready')
             ),
             revision INTEGER NOT NULL CHECK (revision > 0),
             source_kind TEXT NOT NULL,
             source_id TEXT NOT NULL,
             created_at TEXT NOT NULL DEFAULT (datetime('now')),
             updated_at TEXT NOT NULL DEFAULT (datetime('now')),
             UNIQUE(connection_id, upstream_model_id)
         );

CREATE TABLE capability_bindings (
             id TEXT PRIMARY KEY NOT NULL,
             capability_id TEXT NOT NULL,
             scope_kind TEXT NOT NULL CHECK (
                 scope_kind IN ('application', 'workspace', 'agent', 'task')
             ),
             scope_id TEXT NOT NULL DEFAULT '',
             revision INTEGER NOT NULL CHECK (revision > 0),
             primary_target_id TEXT REFERENCES model_targets(id),
             fallback_target_ids_json TEXT NOT NULL DEFAULT '[]'
                 CHECK (json_valid(fallback_target_ids_json)),
             fallback_mode TEXT NOT NULL DEFAULT 'disabled' CHECK (
                 fallback_mode IN ('disabled', 'ask', 'automatic')
             ),
             route_json TEXT NOT NULL CHECK (json_valid(route_json)),
             route_hash TEXT NOT NULL,
             created_at TEXT NOT NULL DEFAULT (datetime('now')),
             updated_at TEXT NOT NULL DEFAULT (datetime('now')),
             UNIQUE(capability_id, scope_kind, scope_id)
         );

CREATE TABLE model_catalog_snapshots (
             id TEXT PRIMARY KEY NOT NULL,
             source_id TEXT NOT NULL,
             connection_id TEXT REFERENCES provider_connections(id),
             connection_revision INTEGER,
             schema_version INTEGER NOT NULL,
             content_hash TEXT NOT NULL,
             model_count INTEGER NOT NULL CHECK (model_count >= 0),
             validation_status TEXT NOT NULL CHECK (
                 validation_status IN ('valid', 'rejected')
             ),
             snapshot_json TEXT NOT NULL CHECK (json_valid(snapshot_json)),
             created_at TEXT NOT NULL DEFAULT (datetime('now')),
             UNIQUE(source_id, content_hash, connection_id)
         );

CREATE TABLE registry_activation_state (
             capability_id TEXT NOT NULL,
             scope_kind TEXT NOT NULL CHECK (
                 scope_kind IN ('application', 'workspace', 'agent', 'task')
             ),
             scope_id TEXT NOT NULL DEFAULT '',
             read_mode TEXT NOT NULL DEFAULT 'legacy' CHECK (
                 read_mode IN ('legacy', 'registry')
             ),
             registry_revision INTEGER NOT NULL DEFAULT 0,
             parity_status TEXT NOT NULL DEFAULT 'pending' CHECK (
                 parity_status IN ('pending', 'matched', 'mismatched', 'blocked')
             ),
             parity_json TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(parity_json)),
             activated_at TEXT,
             rolled_back_at TEXT,
             updated_at TEXT NOT NULL DEFAULT (datetime('now')),
             PRIMARY KEY(capability_id, scope_kind, scope_id)
         );

CREATE TABLE agent_task_registry_snapshots (
             run_id TEXT NOT NULL REFERENCES agent_task_runs(id) ON DELETE CASCADE,
             capability_id TEXT NOT NULL,
             schema_version INTEGER NOT NULL CHECK (schema_version = 1),
             snapshot_hash TEXT NOT NULL,
             snapshot_json TEXT NOT NULL CHECK (json_valid(snapshot_json)),
             created_at TEXT NOT NULL DEFAULT (datetime('now')),
             PRIMARY KEY(run_id, capability_id)
         );

CREATE TABLE vision_observation_cache (
             attachment_hash TEXT NOT NULL CHECK (length(attachment_hash) = 64),
             profile_hash TEXT NOT NULL CHECK (length(profile_hash) = 64),
             schema_version INTEGER NOT NULL CHECK (schema_version = 1),
             observation_json TEXT NOT NULL CHECK (json_valid(observation_json)),
             created_at_epoch INTEGER NOT NULL,
             expires_at_epoch INTEGER NOT NULL CHECK (expires_at_epoch > created_at_epoch),
             last_accessed_at_epoch INTEGER NOT NULL,
             PRIMARY KEY(attachment_hash, profile_hash)
         );

CREATE TABLE media_jobs (
             id TEXT PRIMARY KEY,
             idempotency_key TEXT NOT NULL UNIQUE,
             request_fingerprint_sha256 TEXT NOT NULL CHECK (length(request_fingerprint_sha256) = 64),
             project_id TEXT,
             conversation_id TEXT,
             provider_id TEXT NOT NULL,
             provider_source TEXT NOT NULL,
             model_id TEXT NOT NULL,
             api_version TEXT,
             operation TEXT NOT NULL CHECK (operation IN (
                 'text_to_video', 'image_to_video', 'video_to_video', 'extend',
                 'edit', 'first_last_frame', 'motion_transfer', 'lip_sync',
                 'upscale', 'audio_generation'
             )),
             input_asset_ids_json TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(input_asset_ids_json)),
             state TEXT NOT NULL CHECK (state IN (
                 'draft', 'validating', 'uploading_assets', 'submitting', 'queued',
                 'running', 'post_processing', 'completed', 'failed', 'cancelled',
                 'expired', 'provider_unknown'
             )),
             revision INTEGER NOT NULL DEFAULT 0 CHECK (revision >= 0),
             raw_parameters_json TEXT NOT NULL CHECK (json_valid(raw_parameters_json)),
             normalized_parameters_json TEXT NOT NULL CHECK (json_valid(normalized_parameters_json)),
             provider_extras_json TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(provider_extras_json)),
             observation_mode TEXT NOT NULL CHECK (observation_mode IN ('polling', 'webhook', 'hybrid')),
             current_attempt_id TEXT,
             current_provider_task_id TEXT,
             retry_count INTEGER NOT NULL DEFAULT 0 CHECK (retry_count >= 0),
             max_attempts INTEGER NOT NULL DEFAULT 3 CHECK (max_attempts BETWEEN 1 AND 10),
             estimated_cost_micros INTEGER CHECK (estimated_cost_micros >= 0),
             final_cost_micros INTEGER CHECK (final_cost_micros >= 0),
             currency TEXT,
             data_region TEXT,
             remote_retention_expires_at TEXT,
             cancellation_requested_at TEXT,
             cancellation_reason TEXT,
             allow_cross_provider_fallback INTEGER NOT NULL DEFAULT 0 CHECK (allow_cross_provider_fallback IN (0, 1)),
             watermark_present INTEGER CHECK (watermark_present IN (0, 1)),
             provenance_json TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(provenance_json)),
             last_provider_observed_at TEXT,
             created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
             updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
             completed_at TEXT,
             expires_at TEXT
         );

CREATE TABLE media_job_attempts (
             id TEXT PRIMARY KEY,
             job_id TEXT NOT NULL REFERENCES media_jobs(id) ON DELETE CASCADE,
             attempt_number INTEGER NOT NULL CHECK (attempt_number >= 1),
             idempotency_key TEXT NOT NULL,
             provider_id TEXT NOT NULL,
             provider_source TEXT NOT NULL,
             model_id TEXT NOT NULL,
             api_version TEXT,
             data_region TEXT,
             remote_retention_expires_at TEXT,
             cross_provider_fallback_authorized INTEGER NOT NULL DEFAULT 0 CHECK (cross_provider_fallback_authorized IN (0, 1)),
             provider_task_id TEXT,
             state TEXT NOT NULL CHECK (state IN (
                 'created', 'submitting', 'accepted', 'observing', 'succeeded',
                 'failed', 'cancelled', 'expired', 'provider_unknown'
             )),
             error_json TEXT CHECK (error_json IS NULL OR json_valid(error_json)),
             retry_classification TEXT,
             next_eligible_at TEXT,
             cancellation_requested_at TEXT,
             cancellation_result_json TEXT CHECK (cancellation_result_json IS NULL OR json_valid(cancellation_result_json)),
             remote_deletion_requested_at TEXT,
             remote_deletion_status TEXT NOT NULL DEFAULT 'not_requested' CHECK (remote_deletion_status IN (
                 'not_requested', 'requested', 'confirmed', 'unsupported', 'failed'
             )),
             remote_deletion_completed_at TEXT,
             remote_deletion_error_json TEXT CHECK (remote_deletion_error_json IS NULL OR json_valid(remote_deletion_error_json)),
             submitted_at TEXT,
             last_observed_at TEXT,
             completed_at TEXT,
             created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
             updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
             UNIQUE(job_id, attempt_number),
             UNIQUE(job_id, idempotency_key)
         );

CREATE TABLE media_assets (
             id TEXT PRIMARY KEY CHECK (length(id) = 64),
             content_hash_sha256 TEXT NOT NULL UNIQUE CHECK (length(content_hash_sha256) = 64),
             content_verified_at TEXT NOT NULL,
             media_type TEXT NOT NULL,
             byte_length INTEGER NOT NULL CHECK (byte_length > 0),
             storage_kind TEXT NOT NULL CHECK (storage_kind IN ('managed_local', 'provider_remote', 'external')),
             storage_key TEXT NOT NULL,
             width INTEGER CHECK (width IS NULL OR width > 0),
             height INTEGER CHECK (height IS NULL OR height > 0),
             duration_ms INTEGER CHECK (duration_ms IS NULL OR duration_ms >= 0),
             local_state TEXT NOT NULL DEFAULT 'available' CHECK (local_state IN (
                 'available', 'deletion_requested', 'deleted'
             )),
             local_deletion_requested_at TEXT,
             local_deletion_completed_at TEXT,
             created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
             updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now'))
         );

CREATE TABLE media_asset_relations (
             id TEXT PRIMARY KEY,
             job_id TEXT NOT NULL REFERENCES media_jobs(id) ON DELETE CASCADE,
             attempt_id TEXT NOT NULL REFERENCES media_job_attempts(id) ON DELETE RESTRICT,
             asset_id TEXT NOT NULL REFERENCES media_assets(id) ON DELETE RESTRICT,
             parent_asset_id TEXT REFERENCES media_assets(id) ON DELETE RESTRICT,
             relation_type TEXT NOT NULL CHECK (relation_type IN (
                 'input', 'output', 'derived_from', 'variant_of', 'extends',
                 'edits', 'audio_track', 'export'
             )),
             ordinal INTEGER NOT NULL DEFAULT 0 CHECK (ordinal >= 0),
             local_retention_policy TEXT NOT NULL DEFAULT 'retain_until_deleted' CHECK (
                 local_retention_policy IN ('retain_until_deleted', 'delete_after_expiry')
             ),
             local_retention_expires_at TEXT,
             metadata_json TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(metadata_json)),
             created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
             CHECK (parent_asset_id IS NULL OR parent_asset_id <> asset_id),
             CHECK (
                 (local_retention_policy = 'retain_until_deleted' AND local_retention_expires_at IS NULL)
                 OR (local_retention_policy = 'delete_after_expiry' AND local_retention_expires_at IS NOT NULL)
             )
         );

CREATE TABLE media_provider_events (
             id TEXT PRIMARY KEY,
             job_id TEXT NOT NULL REFERENCES media_jobs(id) ON DELETE CASCADE,
             attempt_id TEXT NOT NULL REFERENCES media_job_attempts(id) ON DELETE CASCADE,
             sequence INTEGER NOT NULL CHECK (sequence >= 1),
             provider_id TEXT NOT NULL,
             event_source TEXT NOT NULL,
             deduplication_key TEXT NOT NULL,
             event_kind TEXT NOT NULL,
             payload_json TEXT NOT NULL CHECK (json_valid(payload_json)),
             provider_created_at TEXT,
             observed_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
             UNIQUE(event_source, deduplication_key),
             UNIQUE(job_id, sequence)
         );

CREATE TABLE media_exports (
             id TEXT PRIMARY KEY,
             job_id TEXT REFERENCES media_jobs(id) ON DELETE SET NULL,
             asset_id TEXT REFERENCES media_assets(id) ON DELETE RESTRICT,
             state TEXT NOT NULL CHECK (state IN ('draft', 'rendering', 'completed', 'failed', 'cancelled')),
             format TEXT NOT NULL,
             settings_json TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(settings_json)),
             output_storage_key TEXT,
             error_json TEXT CHECK (error_json IS NULL OR json_valid(error_json)),
             created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
             updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
             completed_at TEXT
         );

CREATE TABLE conversation_episodes (
             id TEXT PRIMARY KEY,
             project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
             conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
             turn_id TEXT NOT NULL,
             run_id TEXT NOT NULL,
             summary TEXT NOT NULL,
             evidence_json TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(evidence_json)),
             created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
             updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
             UNIQUE(project_id, turn_id)
         );

CREATE TABLE project_events (
             id TEXT PRIMARY KEY,
             project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
             conversation_id TEXT REFERENCES conversations(id) ON DELETE SET NULL,
             turn_id TEXT,
             event_type TEXT NOT NULL,
             title TEXT NOT NULL,
             summary TEXT NOT NULL DEFAULT '',
             provenance_json TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(provenance_json)),
             confidence REAL NOT NULL DEFAULT 1.0 CHECK (confidence >= 0.0 AND confidence <= 1.0),
             review_state TEXT NOT NULL DEFAULT 'observed' CHECK (
                 review_state IN ('observed', 'needs_review', 'accepted', 'rejected')
             ),
             valid_from TEXT,
             valid_to TEXT,
             created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
             updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
             UNIQUE(project_id, event_type, turn_id)
         );

CREATE TABLE knowledge_events (
             id TEXT PRIMARY KEY,
             project_id TEXT REFERENCES projects(id) ON DELETE CASCADE,
             event_kind TEXT NOT NULL,
             title TEXT NOT NULL,
             description TEXT NOT NULL DEFAULT '',
             confidence REAL NOT NULL DEFAULT 0.75 CHECK (confidence >= 0.0 AND confidence <= 1.0),
             review_state TEXT NOT NULL DEFAULT 'needs_review' CHECK (
                 review_state IN ('needs_review', 'accepted', 'rejected')
             ),
             valid_from TEXT,
             valid_to TEXT,
             provenance_json TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(provenance_json)),
             created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
             updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now'))
         );

CREATE TABLE knowledge_claims (
             id TEXT PRIMARY KEY,
             project_id TEXT REFERENCES projects(id) ON DELETE CASCADE,
             subject TEXT NOT NULL,
             predicate TEXT NOT NULL,
             object TEXT NOT NULL,
             claim_status TEXT NOT NULL DEFAULT 'active' CHECK (
                 claim_status IN ('active', 'contested', 'superseded')
             ),
             review_state TEXT NOT NULL DEFAULT 'needs_review' CHECK (
                 review_state IN ('needs_review', 'accepted', 'rejected')
             ),
             confidence REAL NOT NULL DEFAULT 0.75 CHECK (confidence >= 0.0 AND confidence <= 1.0),
             valid_from TEXT,
             valid_to TEXT,
             provenance_json TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(provenance_json)),
             created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
             updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now'))
         );

CREATE TABLE knowledge_edges (
             id TEXT PRIMARY KEY,
             project_id TEXT REFERENCES projects(id) ON DELETE CASCADE,
             source_kind TEXT NOT NULL CHECK (source_kind IN ('claim', 'event', 'entity')),
             source_id TEXT NOT NULL,
             target_kind TEXT NOT NULL CHECK (target_kind IN ('claim', 'event', 'entity')),
             target_id TEXT NOT NULL,
             relation_type TEXT NOT NULL CHECK (
                 relation_type IN ('supports', 'opposes', 'supersedes', 'causes', 'precedes', 'mentions')
             ),
             confidence REAL NOT NULL DEFAULT 0.75 CHECK (confidence >= 0.0 AND confidence <= 1.0),
             review_state TEXT NOT NULL DEFAULT 'needs_review' CHECK (
                 review_state IN ('needs_review', 'accepted', 'rejected')
             ),
             provenance_json TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(provenance_json)),
             created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now'))
         );

CREATE TABLE knowledge_evidence (
             id TEXT PRIMARY KEY,
             project_id TEXT REFERENCES projects(id) ON DELETE CASCADE,
             claim_id TEXT REFERENCES knowledge_claims(id) ON DELETE CASCADE,
             event_id TEXT REFERENCES knowledge_events(id) ON DELETE CASCADE,
             source_type TEXT NOT NULL,
             source_ref TEXT NOT NULL,
             excerpt TEXT NOT NULL DEFAULT '',
             locator_json TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(locator_json)),
             created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')), document_id TEXT, document_revision TEXT, stale INTEGER NOT NULL DEFAULT 0,
             CHECK ((claim_id IS NOT NULL) <> (event_id IS NOT NULL))
         );

CREATE TABLE graph_versions (
             id TEXT PRIMARY KEY,
             project_id TEXT REFERENCES projects(id) ON DELETE CASCADE,
             version INTEGER NOT NULL CHECK (version > 0),
             change_summary TEXT NOT NULL,
             provenance_json TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(provenance_json)),
             created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
             UNIQUE(project_id, version)
         );

CREATE TABLE entity_merge_candidates (
             id TEXT PRIMARY KEY,
             project_id TEXT REFERENCES projects(id) ON DELETE CASCADE,
             left_entity_id TEXT NOT NULL,
             right_entity_id TEXT NOT NULL,
             score REAL NOT NULL CHECK (score >= 0.0 AND score <= 1.0),
             review_state TEXT NOT NULL DEFAULT 'needs_review' CHECK (
                 review_state IN ('needs_review', 'accepted', 'rejected')
             ),
             evidence_json TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(evidence_json)),
             created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
             UNIQUE(project_id, left_entity_id, right_entity_id),
             CHECK (left_entity_id <> right_entity_id)
         );

CREATE TABLE project_workspace_items (
             id TEXT PRIMARY KEY,
             project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
             conversation_id TEXT REFERENCES conversations(id) ON DELETE SET NULL,
             turn_id TEXT,
             run_id TEXT,
             item_kind TEXT NOT NULL CHECK (
                 item_kind IN ('decision', 'constraint', 'task', 'artifact', 'open_question', 'source')
             ),
             item_status TEXT NOT NULL DEFAULT 'active' CHECK (
                 item_status IN ('active', 'open', 'completed', 'superseded')
             ),
             title TEXT NOT NULL,
             summary TEXT NOT NULL DEFAULT '',
             evidence_json TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(evidence_json)),
             provenance_json TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(provenance_json)),
             review_state TEXT NOT NULL DEFAULT 'observed' CHECK (
                 review_state IN ('observed', 'needs_review', 'accepted', 'rejected')
             ),
             created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
             updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
             UNIQUE(project_id, item_kind, turn_id, title)
         );

CREATE TABLE provider_turn_envelopes (
             turn_item_id TEXT PRIMARY KEY,
             sample_id TEXT NOT NULL UNIQUE,
             scope_id TEXT NOT NULL,
             conversation_id TEXT REFERENCES conversations(id) ON DELETE SET NULL,
             conversation_turn_id TEXT REFERENCES conversation_turns(id) ON DELETE SET NULL,
             run_id TEXT,
             subtask_run_id TEXT,
             message_id TEXT UNIQUE REFERENCES messages(id) ON DELETE CASCADE,
             provider_endpoint_id TEXT NOT NULL,
             provider_family TEXT NOT NULL,
             api_style TEXT NOT NULL,
             model_id TEXT NOT NULL,
             reasoning_profile_id TEXT NOT NULL,
             reasoning_profile_version INTEGER NOT NULL CHECK (reasoning_profile_version > 0),
             replay_policy TEXT NOT NULL,
             visible_content TEXT NOT NULL DEFAULT '',
             provider_items_json TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(provider_items_json)),
             replay_payload_json TEXT NOT NULL CHECK (json_valid(replay_payload_json)),
             tool_calls_json TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(tool_calls_json)),
             capture_status TEXT NOT NULL CHECK (capture_status IN (
                 'captured', 'notRequested', 'notRequired', 'omittedByProvider',
                 'missingFromLegacyHistory', 'interrupted', 'truncated', 'redacted'
             )),
             request_id TEXT,
             response_id TEXT,
             raw_response_digest TEXT NOT NULL,
             created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now'))
         , privacy_fingerprint TEXT);

CREATE TABLE provider_turn_legacy_boundaries (
             message_id TEXT PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,
             reason TEXT NOT NULL DEFAULT 'provider_turn_envelope_missing',
             created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now'))
         );

CREATE TABLE workflow_automation_schedule_configs (
             automation_id TEXT PRIMARY KEY NOT NULL
                 REFERENCES workflow_automations(id) ON DELETE CASCADE,
             config_json TEXT NOT NULL,
             revision INTEGER NOT NULL DEFAULT 1,
             created_at TEXT NOT NULL DEFAULT (datetime('now')),
             updated_at TEXT NOT NULL DEFAULT (datetime('now'))
         );

CREATE TABLE workflow_automation_occurrences (
             id TEXT PRIMARY KEY NOT NULL,
             automation_id TEXT NOT NULL
                 REFERENCES workflow_automations(id) ON DELETE CASCADE,
             definition_revision INTEGER NOT NULL,
             scheduled_for TEXT NOT NULL,
             status TEXT NOT NULL DEFAULT 'planned',
             attempt_count INTEGER NOT NULL DEFAULT 0,
             retry_at TEXT,
             last_error TEXT,
             lease_token TEXT,
             lease_expires_at TEXT,
             created_at TEXT NOT NULL DEFAULT (datetime('now')),
             updated_at TEXT NOT NULL DEFAULT (datetime('now')),
             UNIQUE(automation_id, definition_revision, scheduled_for)
         );

CREATE TABLE workflow_automation_definition_revisions (
             automation_id TEXT NOT NULL
                 REFERENCES workflow_automations(id) ON DELETE CASCADE,
             revision INTEGER NOT NULL,
             name TEXT NOT NULL,
             description TEXT NOT NULL DEFAULT '',
             workflow_template_id TEXT NOT NULL,
             prompt TEXT NOT NULL,
             trigger_json TEXT NOT NULL,
             trigger_kind TEXT NOT NULL,
             source_scope_json TEXT NOT NULL DEFAULT '[]',
             approval_policy_json TEXT NOT NULL DEFAULT '{}',
             schedule_config_json TEXT NOT NULL,
             created_at TEXT NOT NULL DEFAULT (datetime('now')), recipe_json TEXT,
             PRIMARY KEY (automation_id, revision)
         );

CREATE TABLE workflow_automation_occurrence_approvals (
             occurrence_id TEXT PRIMARY KEY NOT NULL
                 REFERENCES workflow_automation_occurrences(id) ON DELETE CASCADE,
             state TEXT NOT NULL DEFAULT 'pending'
                 CHECK (state IN ('not_required', 'pending', 'approved', 'denied')),
             requested_at TEXT,
             resolved_at TEXT,
             updated_at TEXT NOT NULL DEFAULT (datetime('now'))
         );

CREATE TABLE workspace_isolation_ownership (
             id TEXT PRIMARY KEY NOT NULL,
             owner_turn_id TEXT REFERENCES conversation_turns(id) ON DELETE SET NULL,
             original_repo_root TEXT NOT NULL,
             worktree_root TEXT NOT NULL UNIQUE,
             isolated_source_root TEXT NOT NULL,
             source_id TEXT,
             state TEXT NOT NULL DEFAULT 'preparing'
                 CHECK (state IN ('preparing', 'active')),
             created_at TEXT NOT NULL DEFAULT (datetime('now')),
             updated_at TEXT NOT NULL DEFAULT (datetime('now'))
         );

CREATE TABLE turn_file_changes (
            conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
            turn_id TEXT NOT NULL,
            absolute_path TEXT NOT NULL,
            display_path TEXT NOT NULL,
            before_content BLOB,
            after_content BLOB,
            before_hash TEXT,
            after_hash TEXT,
            existed_before INTEGER NOT NULL,
            exists_after INTEGER NOT NULL,
            additions INTEGER,
            deletions INTEGER,
            content_kind TEXT NOT NULL,
            partial INTEGER NOT NULL DEFAULT 0,
            revision INTEGER NOT NULL DEFAULT 1,
            PRIMARY KEY(conversation_id, turn_id, absolute_path)
        );

CREATE TABLE turn_file_change_events (
            id INTEGER PRIMARY KEY,
            conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
            turn_id TEXT NOT NULL,
            mutation_id TEXT NOT NULL,
            partial INTEGER NOT NULL DEFAULT 0,
            pending INTEGER NOT NULL DEFAULT 0, absolute_path TEXT, before_hash TEXT, after_hash TEXT,
            UNIQUE(conversation_id, turn_id, mutation_id)
        );

CREATE TABLE live_records (id TEXT PRIMARY KEY NOT NULL, owner TEXT NOT NULL, started_at TEXT NOT NULL, record_json TEXT NOT NULL);

CREATE TABLE context_history_windows (
    id TEXT PRIMARY KEY NOT NULL,
    conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
    turn_id TEXT,
    notes TEXT NOT NULL,
    source_digest TEXT NOT NULL,
    message_count INTEGER NOT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE context_history_items (
    window_id TEXT NOT NULL REFERENCES context_history_windows(id) ON DELETE CASCADE,
    ordinal INTEGER NOT NULL,
    role TEXT NOT NULL,
    content TEXT NOT NULL,
    has_images INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (window_id, ordinal)
);

CREATE TABLE vector_store_config (
    singleton INTEGER PRIMARY KEY CHECK (singleton = 1),
    owner_id TEXT NOT NULL,
    config_json TEXT NOT NULL,
    last_error TEXT
);

CREATE TABLE vector_store_receipts (
    store_id TEXT NOT NULL,
    space_id TEXT NOT NULL,
    chunk_id TEXT NOT NULL,
    source_id TEXT NOT NULL,
    embedding_id TEXT NOT NULL,
    revision INTEGER NOT NULL,
    acknowledged INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (store_id, space_id, chunk_id)
);

CREATE TABLE project_hooks (
  id TEXT PRIMARY KEY NOT NULL,
  project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
  config_json TEXT NOT NULL,
  created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE project_hook_runs (
  id TEXT PRIMARY KEY NOT NULL,
  project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
  hook_id TEXT NOT NULL,
  conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
  turn_id TEXT NOT NULL REFERENCES conversation_turns(id) ON DELETE CASCADE,
  event TEXT NOT NULL,
  revision TEXT NOT NULL,
  status TEXT NOT NULL CHECK(status IN ('running','passed','failed','cancelled')),
  detail TEXT NOT NULL DEFAULT '',
  created_at TEXT NOT NULL DEFAULT (datetime('now')), completed_file_revision INTEGER,
  UNIQUE(hook_id, conversation_id, turn_id, event, revision)
);

CREATE TABLE mcp_oauth (
    connector_id TEXT PRIMARY KEY REFERENCES mcp_servers(id) ON DELETE CASCADE,
    config_json TEXT NOT NULL,
    credential_id TEXT,
    expires_at INTEGER,
    scopes TEXT NOT NULL DEFAULT '',
    status TEXT NOT NULL DEFAULT 'signed_out',
    detail TEXT,
    login_id TEXT
);

CREATE TABLE mcp_oauth_cleanup (credential_id TEXT PRIMARY KEY);

CREATE TABLE chat_worktrees (
    conversation_id TEXT PRIMARY KEY NOT NULL,
    record_json TEXT NOT NULL
);

CREATE TABLE code_reviews (
    id TEXT PRIMARY KEY NOT NULL,
    conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
    record_json TEXT NOT NULL
);

CREATE TABLE code_review_versions (
    review_id TEXT NOT NULL REFERENCES code_reviews(id) ON DELETE CASCADE,
    revision TEXT NOT NULL,
    snapshot_json TEXT NOT NULL,
    PRIMARY KEY(review_id, revision)
);

CREATE TABLE conversation_code_reviews (
    conversation_id TEXT PRIMARY KEY NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
    review_id TEXT NOT NULL REFERENCES code_reviews(id) ON DELETE CASCADE
);

CREATE TABLE knowledge_jobs (
    id TEXT PRIMARY KEY NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('scan', 'scan-all', 'embed', 'rebuild-embeddings', 'compile', 'research')),
    source_id TEXT REFERENCES sources(id) ON DELETE CASCADE,
    status TEXT NOT NULL CHECK (status IN ('running', 'completed', 'failed', 'interrupted')),
    progress_json TEXT NOT NULL DEFAULT '{}',
    error TEXT,
    revision INTEGER NOT NULL DEFAULT 1,
    started_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    finished_at TEXT
);

CREATE VIRTUAL TABLE fts_chunks USING fts5(
    content, content='fts_chunk_content', content_rowid='rowid',
    tokenize='unicode61 remove_diacritics 2'
);

CREATE TABLE evidence_snapshots (
    chunk_id TEXT NOT NULL,
    document_id TEXT NOT NULL,
    source_id TEXT NOT NULL REFERENCES sources(id) ON DELETE CASCADE,
    revision TEXT NOT NULL,
    document_hash TEXT NOT NULL,
    block_hash TEXT NOT NULL,
    document_path TEXT NOT NULL,
    document_title TEXT,
    document_metadata TEXT NOT NULL,
    content TEXT NOT NULL,
    chunk_index INTEGER NOT NULL,
    kind TEXT NOT NULL,
    metadata_json TEXT NOT NULL,
    archived_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
    PRIMARY KEY (chunk_id, revision, block_hash)
);

CREATE TABLE document_section_compilations (
    document_id TEXT NOT NULL REFERENCES documents(id) ON DELETE CASCADE,
    revision TEXT NOT NULL,
    route_key TEXT NOT NULL,
    section_index INTEGER NOT NULL,
    input_hash TEXT NOT NULL,
    char_count INTEGER NOT NULL,
    output_json TEXT NOT NULL CHECK(json_valid(output_json)),
    compiled_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
    PRIMARY KEY(document_id,revision,route_key,section_index)
);

CREATE TABLE source_index_state (
    source_id TEXT PRIMARY KEY NOT NULL REFERENCES sources(id) ON DELETE CASCADE,
    result_json TEXT NOT NULL CHECK(json_valid(result_json)),
    scanned_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now'))
);

CREATE TABLE entity_link_support (
    source_entity_id TEXT NOT NULL REFERENCES entities(id) ON DELETE CASCADE,
    target_entity_id TEXT NOT NULL REFERENCES entities(id) ON DELETE CASCADE,
    relation_type TEXT NOT NULL,
    document_id TEXT NOT NULL REFERENCES documents(id) ON DELETE CASCADE,
    revision TEXT NOT NULL,
    strength REAL NOT NULL,
    snippet TEXT NOT NULL,
    confidence REAL,
    PRIMARY KEY(source_entity_id,target_entity_id,relation_type,document_id)
);

CREATE TABLE knowledge_service_config (
    key TEXT PRIMARY KEY NOT NULL,
    value TEXT NOT NULL,
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE research_sets (
    id TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    questions_json TEXT NOT NULL CHECK(json_valid(questions_json)),
    revision INTEGER NOT NULL DEFAULT 1,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now')),
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ','now'))
);

CREATE TABLE research_documents (
    set_id TEXT NOT NULL REFERENCES research_sets(id) ON DELETE CASCADE,
    document_id TEXT NOT NULL,
    source_id TEXT NOT NULL REFERENCES sources(id) ON DELETE CASCADE,
    title TEXT NOT NULL,
    path TEXT NOT NULL,
    reference_json TEXT NOT NULL CHECK(json_valid(reference_json)),
    PRIMARY KEY(set_id,document_id)
);

CREATE TABLE research_cells (
    set_id TEXT NOT NULL,
    document_id TEXT NOT NULL,
    question_index INTEGER NOT NULL,
    document_revision TEXT NOT NULL DEFAULT '',
    review_state TEXT NOT NULL DEFAULT 'pending' CHECK(review_state IN ('pending','needs_review','supported','not_found','conflict')),
    note TEXT NOT NULL DEFAULT '',
    evidence_json TEXT NOT NULL DEFAULT '[]' CHECK(json_valid(evidence_json)),
    PRIMARY KEY(set_id,document_id,question_index),
    FOREIGN KEY(set_id,document_id) REFERENCES research_documents(set_id,document_id) ON DELETE CASCADE
);

CREATE TABLE privacy_chat_state (
    id INTEGER PRIMARY KEY CHECK (id=1),
    revision TEXT NOT NULL,
    guard INTEGER NOT NULL DEFAULT 0 CHECK (guard IN (0,1))
);

CREATE TABLE "workflow_automation_occurrence_origins" (
    occurrence_id TEXT PRIMARY KEY NOT NULL REFERENCES workflow_automation_occurrences(id) ON DELETE CASCADE,
    origin TEXT NOT NULL DEFAULT 'schedule' CHECK (origin IN ('schedule', 'manual_run_now', 'folder_event')),
    resume_next_run_at TEXT,
    folder_cutoff_at TEXT,
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    CHECK ((origin = 'folder_event' AND folder_cutoff_at IS NOT NULL) OR (origin != 'folder_event' AND folder_cutoff_at IS NULL))
);

CREATE TABLE workflow_automation_folder_cursors (
    automation_id TEXT NOT NULL REFERENCES workflow_automations(id) ON DELETE CASCADE,
    definition_revision INTEGER NOT NULL,
    observed_through TEXT,
    updated_at TEXT NOT NULL DEFAULT (datetime('now')),
    PRIMARY KEY (automation_id, definition_revision),
    FOREIGN KEY (automation_id, definition_revision) REFERENCES workflow_automation_definition_revisions(automation_id, revision) ON DELETE CASCADE
);

CREATE TABLE workflow_automation_run_snapshots (
    run_id TEXT PRIMARY KEY NOT NULL REFERENCES workflow_automation_runs(id) ON DELETE CASCADE,
    version INTEGER NOT NULL,
    snapshot_json TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE workflow_automation_launch_requests (
    request_id TEXT PRIMARY KEY NOT NULL,
    automation_id TEXT NOT NULL REFERENCES workflow_automations(id) ON DELETE CASCADE,
    occurrence_id TEXT NOT NULL REFERENCES workflow_automation_occurrences(id) ON DELETE CASCADE,
    payload_digest TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE "model_definitions" (
    id TEXT PRIMARY KEY NOT NULL,
    schema_version INTEGER NOT NULL CHECK (schema_version = 2),
    provider_id TEXT NOT NULL,
    canonical_model_id TEXT NOT NULL,
    descriptor_json TEXT NOT NULL CHECK (json_valid(descriptor_json)),
    descriptor_hash TEXT NOT NULL,
    source TEXT NOT NULL,
    revision INTEGER NOT NULL CHECK (revision > 0),
    created_at TEXT NOT NULL DEFAULT (datetime('now')),
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE embedding_performance (
    space_id TEXT PRIMARY KEY NOT NULL,
    chars_per_second REAL NOT NULL CHECK(chars_per_second > 0),
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE workflow_automation_delivery_targets (
    automation_id TEXT PRIMARY KEY NOT NULL REFERENCES workflow_automations(id) ON DELETE CASCADE,
    conversation_id TEXT NOT NULL,
    created_at TEXT NOT NULL DEFAULT (datetime('now'))
, owns_conversation INTEGER NOT NULL DEFAULT 0 CHECK (owns_conversation IN (0, 1)));

CREATE TABLE builtin_skill_state (
    skill_id TEXT PRIMARY KEY NOT NULL,
    enabled INTEGER NOT NULL CHECK (enabled IN (0, 1)),
    updated_at TEXT NOT NULL DEFAULT (datetime('now'))
);

CREATE TABLE shared_model_connections (
    sync_id TEXT PRIMARY KEY NOT NULL,
    config_id TEXT UNIQUE REFERENCES agent_configs(id) ON DELETE SET NULL
);

CREATE TABLE evidence_collections (
    id TEXT PRIMARY KEY NOT NULL,
    title TEXT NOT NULL
);

CREATE TABLE evidence_collection_items (
    collection_id TEXT NOT NULL REFERENCES evidence_collections(id) ON DELETE CASCADE,
    source_id TEXT NOT NULL REFERENCES sources(id) ON DELETE CASCADE,
    block_id TEXT NOT NULL,
    revision TEXT NOT NULL,
    reference_json TEXT NOT NULL,
    assessment TEXT NOT NULL DEFAULT 'unreviewed'
        CHECK (assessment IN ('unreviewed','supports','uncertain','conflicts')),
    PRIMARY KEY (collection_id, block_id, revision)
);

CREATE TABLE conversation_pins (
    conversation_id TEXT PRIMARY KEY REFERENCES conversations(id) ON DELETE CASCADE
);

CREATE TABLE workspace_handoffs (
    transfer_id TEXT PRIMARY KEY, digest TEXT NOT NULL,
    conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE
);

CREATE TABLE pocket_evidence (
    id INTEGER PRIMARY KEY, host TEXT NOT NULL, block_id TEXT NOT NULL, revision TEXT NOT NULL,
    reference TEXT NOT NULL, title TEXT NOT NULL, content TEXT NOT NULL, original TEXT NOT NULL,
    UNIQUE(host, block_id, revision)
);

CREATE VIRTUAL TABLE pocket_evidence_fts USING fts5(title, content, content='pocket_fts_content', content_rowid='id');

CREATE TABLE workspace_offers (
    id TEXT PRIMARY KEY, device_id TEXT NOT NULL, kind TEXT NOT NULL, source_id TEXT NOT NULL, title TEXT NOT NULL,
    UNIQUE(device_id,kind,source_id)
);

CREATE TABLE workspace_offer_items (
    offer TEXT NOT NULL REFERENCES workspace_offers(id) ON DELETE CASCADE,
    block_id TEXT NOT NULL, revision TEXT NOT NULL, document_hash TEXT NOT NULL, block_hash TEXT NOT NULL
);

CREATE TABLE workspace_asset_inbox (
    id TEXT PRIMARY KEY, sender TEXT NOT NULL, payload TEXT NOT NULL
);

CREATE TABLE pocket_pack_members (
    host TEXT NOT NULL, collection_id TEXT NOT NULL, title TEXT NOT NULL,
    evidence_id INTEGER NOT NULL REFERENCES pocket_evidence(id) ON DELETE CASCADE,
    PRIMARY KEY(host,collection_id,evidence_id)
);

CREATE TABLE pocket_originals(hash TEXT PRIMARY KEY);

CREATE TABLE pocket_original_parts(
    hash TEXT NOT NULL REFERENCES pocket_originals ON DELETE CASCADE,
    part INTEGER NOT NULL, data BLOB NOT NULL, PRIMARY KEY(hash,part)
) WITHOUT ROWID;

CREATE TABLE pocket_files(
    evidence_id INTEGER PRIMARY KEY REFERENCES pocket_evidence ON DELETE CASCADE,
    token TEXT NOT NULL UNIQUE, leaf TEXT NOT NULL,
    status TEXT NOT NULL CHECK(status IN ('available','protected','unavailable')),
    hash TEXT REFERENCES pocket_originals, legacy_path TEXT
);

CREATE INDEX idx_documents_source ON documents(source_id);

CREATE INDEX idx_documents_path ON documents(path);

CREATE INDEX idx_documents_modified ON documents(modified_at);

CREATE INDEX idx_chunks_document ON chunks(document_id);

CREATE INDEX idx_chunks_hash ON chunks(content_hash);

CREATE INDEX idx_playbooks_title ON playbooks(title);

CREATE INDEX idx_pb_citations_playbook ON playbook_citations(playbook_id);

CREATE INDEX idx_query_logs_created ON query_logs(created_at);

CREATE INDEX idx_embeddings_chunk ON embeddings(chunk_id);

CREATE INDEX idx_embeddings_model ON embeddings(model);

CREATE INDEX idx_feedback_chunk ON feedback(chunk_id);

CREATE INDEX idx_feedback_query ON feedback(query_text);

CREATE INDEX idx_messages_conversation
    ON messages(conversation_id, sort_order);

CREATE INDEX idx_conversation_turns_conversation
    ON conversation_turns(conversation_id, created_at);

CREATE INDEX idx_agent_run_events_turn
    ON agent_run_events(turn_id, event_seq);

CREATE INDEX idx_agent_run_events_kind
    ON agent_run_events(kind, created_at);

CREATE INDEX idx_agent_trajectories_source
    ON agent_trajectories(source_kind, source_run_id);

CREATE INDEX idx_agent_trajectories_created
    ON agent_trajectories(created_at);

CREATE INDEX idx_agent_trajectories_outcome
    ON agent_trajectories(outcome, created_at);

CREATE INDEX idx_agent_traces_conversation ON agent_traces(conversation_id);

CREATE INDEX idx_agent_traces_created ON agent_traces(created_at);

CREATE UNIQUE INDEX idx_doc_summaries_doc ON document_summaries(document_id);

CREATE UNIQUE INDEX idx_entities_name_type ON entities(name, entity_type);

CREATE INDEX idx_entities_type ON entities(entity_type);

CREATE UNIQUE INDEX idx_entity_links_unique ON entity_links(source_entity_id, target_entity_id, relation_type);

CREATE INDEX idx_entity_links_source ON entity_links(source_entity_id);

CREATE INDEX idx_entity_links_target ON entity_links(target_entity_id);

CREATE INDEX idx_health_checks_type ON health_checks(check_type);

CREATE INDEX idx_health_checks_resolved ON health_checks(resolved);

CREATE INDEX idx_projects_name ON projects(name);

CREATE INDEX idx_projects_archived ON projects(archived);

CREATE INDEX idx_conversations_project ON conversations(project_id);

CREATE INDEX idx_agent_scratchpad_updated ON agent_scratchpad(updated_at);

CREATE INDEX idx_message_feedback_conv ON message_feedback(conversation_id);

CREATE INDEX idx_message_feedback_rating ON message_feedback(rating, created_at);

CREATE INDEX idx_learned_successes_created ON learned_successes(created_at);

CREATE INDEX idx_agent_procedural_memories_updated
            ON agent_procedural_memories(updated_at);

CREATE INDEX idx_skill_change_proposals_status
            ON skill_change_proposals(status, created_at);

CREATE INDEX idx_agent_evolution_events_status
            ON agent_evolution_events(status, created_at);

CREATE INDEX idx_agent_evolution_events_trace
            ON agent_evolution_events(trace_id);

CREATE UNIQUE INDEX idx_agent_task_runs_turn
            ON agent_task_runs(turn_id);

CREATE INDEX idx_agent_task_runs_conversation
            ON agent_task_runs(conversation_id, created_at);

CREATE INDEX idx_agent_task_run_events_run
            ON agent_task_run_events(run_id, created_at);

CREATE INDEX idx_file_checkpoints_conversation
            ON file_checkpoints(conversation_id, created_at);

CREATE INDEX idx_file_checkpoints_path
            ON file_checkpoints(absolute_path, created_at);

CREATE INDEX idx_project_memories_project
            ON project_memories(project_id, archived, pinned, updated_at);

CREATE INDEX idx_project_memories_kind
            ON project_memories(project_id, kind);

CREATE INDEX idx_personas_enabled
            ON personas(enabled, created_at);

CREATE INDEX idx_agent_subtask_runs_parent
            ON agent_subtask_runs(parent_run_id, created_at);

CREATE INDEX idx_agent_subtask_runs_status
            ON agent_subtask_runs(status, created_at);

CREATE INDEX idx_project_memories_lifecycle
            ON project_memories(project_id, archived, expires_at, conflict_status);

CREATE INDEX idx_agent_task_artifacts_run
            ON agent_task_artifacts(run_id, updated_at);

CREATE INDEX idx_agent_task_artifacts_kind
            ON agent_task_artifacts(run_id, kind);

CREATE INDEX idx_agent_task_artifact_versions_artifact
            ON agent_task_artifact_versions(artifact_id, version DESC);

CREATE INDEX idx_tool_permission_policies_tool
            ON tool_permission_policies(tool_name, target_kind, target_value);

CREATE INDEX idx_skill_change_proposals_source
            ON skill_change_proposals(source, created_at);

CREATE INDEX idx_workflow_automations_due
            ON workflow_automations(enabled, trigger_kind, next_run_at);

CREATE INDEX idx_workflow_automations_template
            ON workflow_automations(workflow_template_id, updated_at);

CREATE INDEX idx_workflow_automation_runs_automation
            ON workflow_automation_runs(automation_id, created_at);

CREATE INDEX idx_workflow_automation_runs_task
            ON workflow_automation_runs(task_run_id);

CREATE INDEX idx_task_resume_checkpoints_run
            ON task_resume_checkpoints(run_id, created_at);

CREATE INDEX idx_skill_usage_events_skill
            ON skill_usage_events(skill_id, created_at);

CREATE INDEX idx_skill_usage_events_task
            ON skill_usage_events(task_run_id);

CREATE INDEX idx_memory_injection_events_memory
            ON memory_injection_events(memory_id, created_at);

CREATE INDEX idx_memory_injection_events_turn
            ON memory_injection_events(turn_id);

CREATE INDEX idx_browser_evidence_captures_url
            ON browser_evidence_captures(final_url, created_at);

CREATE INDEX idx_package_host_state_lifecycle
            ON package_host_state(lifecycle_state, health_state);

CREATE INDEX idx_workflow_scheduler_events_automation
            ON workflow_automation_scheduler_events(automation_id, created_at);

CREATE INDEX idx_workflow_scheduler_events_run
            ON workflow_automation_scheduler_events(run_id, created_at);

CREATE INDEX idx_workflow_scheduler_events_type
            ON workflow_automation_scheduler_events(event_type, created_at);

CREATE INDEX idx_dream_runs_status
            ON dream_runs(status, created_at);

CREATE INDEX idx_dream_runs_trigger
            ON dream_runs(trigger_kind, created_at);

CREATE INDEX idx_dream_run_events_run
            ON dream_run_events(run_id, created_at);

CREATE INDEX idx_dream_run_events_type
            ON dream_run_events(event_type, created_at);

CREATE INDEX idx_dream_artifacts_run
            ON dream_artifacts(run_id, created_at);

CREATE INDEX idx_dream_artifacts_status
            ON dream_artifacts(status, created_at);

CREATE INDEX idx_dream_artifacts_kind
            ON dream_artifacts(kind, status, created_at);

CREATE INDEX idx_entity_aliases_lookup
            ON entity_aliases(normalized_alias, entity_type);

CREATE INDEX idx_conversations_archived_at
            ON conversations(archived_at);

CREATE INDEX idx_conversation_goals_status
            ON conversation_goals(status, updated_at);

CREATE UNIQUE INDEX idx_agent_task_runs_idempotency
            ON agent_task_runs(conversation_id, idempotency_key)
            WHERE idempotency_key IS NOT NULL;

CREATE INDEX idx_ai_usage_occurred_at
            ON ai_usage_records(occurred_at);

CREATE INDEX idx_ai_usage_provider_model
            ON ai_usage_records(provider_id, model_id, occurred_at);

CREATE INDEX idx_ai_usage_operation
            ON ai_usage_records(operation_kind, occurred_at);

CREATE INDEX idx_ai_usage_run
            ON ai_usage_records(run_id);

CREATE INDEX idx_ai_model_pricing_lookup
            ON ai_model_pricing(provider_id, model_id, effective_from, effective_to);

CREATE INDEX idx_activity_records_conversation
            ON activity_records(conversation_id, updated_at);

CREATE INDEX idx_activity_records_task_run
            ON activity_records(task_run_id, updated_at);

CREATE INDEX idx_activity_records_state
            ON activity_records(state, updated_at);

CREATE INDEX idx_activity_events_timestamp
            ON activity_events(timestamp);

CREATE INDEX idx_agent_task_runs_recency
             ON agent_task_runs(updated_at DESC, created_at DESC, id DESC);

CREATE INDEX idx_agent_task_runs_status_recency
             ON agent_task_runs(status, updated_at DESC, created_at DESC, id DESC);

CREATE INDEX idx_context_compactions_conversation
             ON context_compactions(conversation_id, created_at DESC);

CREATE INDEX idx_context_compactions_snapshot
             ON context_compactions(conversation_id, snapshot_high_watermark);

CREATE INDEX idx_interaction_requests_queue
             ON interaction_requests(status, risk_priority DESC, queue_sequence);

CREATE INDEX idx_interaction_requests_conversation
             ON interaction_requests(conversation_id, status, risk_priority DESC, queue_sequence);

CREATE INDEX idx_interaction_events_request
             ON interaction_events(interaction_id, id);

CREATE INDEX idx_interaction_responses_launch_key
             ON interaction_responses(launch_idempotency_key)
             WHERE launch_idempotency_key IS NOT NULL;

CREATE UNIQUE INDEX idx_interaction_responses_message
             ON interaction_responses(response_message_id)
             WHERE response_message_id IS NOT NULL;

CREATE INDEX idx_settings_profiles_v2_scope
             ON settings_profiles_v2(scope_kind, scope_id);

CREATE INDEX idx_settings_profiles_v2_legacy_source
             ON settings_profiles_v2(managed_by, legacy_source_id)
             WHERE legacy_source_id IS NOT NULL;

CREATE INDEX idx_settings_schema_migration_source
             ON settings_schema_migration_journal(
                 migration_key, source_kind, source_id, applied_at
             );

CREATE INDEX idx_provider_connections_provider
             ON provider_connections(provider_id, enabled);

CREATE INDEX idx_model_targets_connection
             ON model_targets(connection_id, availability);

CREATE INDEX idx_capability_bindings_scope
             ON capability_bindings(scope_kind, scope_id, capability_id);

CREATE INDEX idx_vision_observation_cache_expiry
             ON vision_observation_cache(expires_at_epoch);

CREATE INDEX idx_media_jobs_recovery
             ON media_jobs(state, updated_at);

CREATE INDEX idx_media_jobs_project_created
             ON media_jobs(project_id, created_at DESC);

CREATE UNIQUE INDEX idx_media_job_attempt_provider_task
             ON media_job_attempts(provider_source, provider_task_id)
             WHERE provider_task_id IS NOT NULL;

CREATE INDEX idx_media_job_attempt_remote_deletion
             ON media_job_attempts(remote_deletion_status, updated_at)
             WHERE remote_deletion_status = 'requested';

CREATE INDEX idx_media_asset_relations_job
             ON media_asset_relations(job_id, relation_type, ordinal);

CREATE INDEX idx_media_asset_relations_parent
             ON media_asset_relations(parent_asset_id);

CREATE INDEX idx_media_provider_events_job
             ON media_provider_events(job_id, observed_at);

CREATE UNIQUE INDEX idx_context_compactions_generation
             ON context_compactions(conversation_id, checkpoint_generation);

CREATE INDEX idx_conversation_episodes_project_recent
             ON conversation_episodes(project_id, created_at DESC);

CREATE INDEX idx_conversation_episodes_conversation
             ON conversation_episodes(conversation_id, created_at DESC);

CREATE INDEX idx_project_events_project_recent
             ON project_events(project_id, created_at DESC);

CREATE INDEX idx_project_events_review
             ON project_events(project_id, review_state, created_at DESC);

CREATE INDEX idx_knowledge_events_project_time
             ON knowledge_events(project_id, valid_from, created_at DESC);

CREATE INDEX idx_knowledge_claims_project_review
             ON knowledge_claims(project_id, review_state, claim_status, updated_at DESC);

CREATE INDEX idx_knowledge_claims_subject
             ON knowledge_claims(project_id, subject, predicate);

CREATE INDEX idx_knowledge_edges_source
             ON knowledge_edges(project_id, source_kind, source_id);

CREATE INDEX idx_knowledge_edges_target
             ON knowledge_edges(project_id, target_kind, target_id);

CREATE INDEX idx_knowledge_evidence_claim
             ON knowledge_evidence(project_id, claim_id);

CREATE INDEX idx_knowledge_evidence_event
             ON knowledge_evidence(project_id, event_id);

CREATE INDEX idx_project_workspace_items_project_kind
             ON project_workspace_items(project_id, item_kind, item_status, updated_at DESC);

CREATE INDEX idx_project_workspace_items_conversation
             ON project_workspace_items(conversation_id, updated_at DESC);

CREATE INDEX idx_conversation_turns_launch_project
             ON conversation_turns(launch_project_id, created_at DESC);

CREATE INDEX idx_provider_turn_envelopes_conversation
             ON provider_turn_envelopes(conversation_id, created_at);

CREATE INDEX idx_provider_turn_envelopes_subtask
             ON provider_turn_envelopes(subtask_run_id, created_at);

CREATE INDEX idx_task_resume_checkpoints_launch_key
             ON task_resume_checkpoints(launch_idempotency_key)
             WHERE launch_idempotency_key IS NOT NULL;

CREATE UNIQUE INDEX idx_task_resume_checkpoints_response_message
             ON task_resume_checkpoints(response_message_id)
             WHERE response_message_id IS NOT NULL;

CREATE INDEX idx_workflow_occurrences_due
             ON workflow_automation_occurrences(status, retry_at, lease_expires_at);

CREATE UNIQUE INDEX idx_workflow_automation_run_attempt
             ON workflow_automation_runs(occurrence_id, attempt)
             WHERE occurrence_id IS NOT NULL;

CREATE INDEX idx_workspace_isolation_owner
             ON workspace_isolation_ownership(owner_turn_id, state);

CREATE UNIQUE INDEX idx_skills_canonical_name
             ON skills(canonical_name COLLATE NOCASE)
             WHERE canonical_name IS NOT NULL AND canonical_name != '';

CREATE INDEX idx_turn_file_change_events ON turn_file_change_events(conversation_id, turn_id);

CREATE INDEX idx_live_records_owner_started ON live_records(owner, started_at DESC);

CREATE INDEX idx_context_history_conversation ON context_history_windows(conversation_id, created_at);

CREATE INDEX idx_messages_timeline_roots
ON messages(conversation_id, sort_order, id)
WHERE role = 'user'
  AND COALESCE(display_artifact_kind, '')
      NOT IN ('steering', 'questionResponse', 'checkpointContinuation');

CREATE INDEX idx_messages_conversation_role_order
ON messages(conversation_id, role, sort_order, id);

CREATE INDEX idx_messages_conversation_order
ON messages(conversation_id, sort_order, id);

CREATE INDEX idx_conversation_turns_user
ON conversation_turns(conversation_id, user_message_id, created_at, id);

CREATE INDEX idx_agent_task_runs_conversation_user
ON agent_task_runs(conversation_id, user_message_id, created_at, id);

CREATE INDEX idx_project_hooks_project ON project_hooks(project_id);

CREATE INDEX idx_project_hook_runs_project ON project_hook_runs(project_id, created_at DESC);

CREATE INDEX code_reviews_conversation ON code_reviews(conversation_id);

CREATE INDEX idx_knowledge_jobs_status ON knowledge_jobs(status, started_at DESC);

CREATE UNIQUE INDEX idx_knowledge_active_compile ON knowledge_jobs(kind) WHERE kind='compile' AND status='running';

CREATE INDEX idx_evidence_snapshot_document ON evidence_snapshots(document_id, revision, chunk_index);

CREATE INDEX idx_knowledge_evidence_revision ON knowledge_evidence(document_id,document_revision);

CREATE UNIQUE INDEX idx_knowledge_active_research ON knowledge_jobs(kind) WHERE kind='research' AND status='running';

CREATE INDEX idx_model_definitions_provider_model ON model_definitions(provider_id, canonical_model_id);

CREATE INDEX idx_conversations_parent ON conversations(parent_conversation_id);

CREATE INDEX idx_agent_run_events_terminal
ON agent_run_events(run_id)
WHERE kind = 'error'
   OR (kind = 'done' AND COALESCE(status, '') <> 'paused');

CREATE INDEX idx_agent_run_events_history
ON agent_run_events(run_id, julianday(created_at) DESC, event_seq DESC)
WHERE kind NOT IN ('outputDelta', 'outputSnapshot', 'thinking', 'usageUpdated')
  AND visibility != 'internal';

CREATE UNIQUE INDEX idx_health_finding_identity
ON health_checks(check_type, COALESCE(target_doc_id, ''), COALESCE(target_entity_id, ''), description);

CREATE INDEX idx_conversations_history_page
ON conversations((archived_at IS NOT NULL), updated_at DESC, id DESC)
WHERE parent_conversation_id IS NULL;

CREATE INDEX evidence_collection_source ON evidence_collection_items(source_id);

CREATE INDEX workspace_offer_page ON workspace_offer_items(offer);

CREATE INDEX pocket_files_hash ON pocket_files(hash);

CREATE INDEX pocket_files_legacy ON pocket_files(legacy_path) WHERE legacy_path IS NOT NULL;

CREATE INDEX pocket_members_by_evidence ON pocket_pack_members(evidence_id);

CREATE VIEW timeline_message_trace_flags AS
SELECT id, (
    SELECT max(CASE WHEN json_extract(item.value, '$.kind') = 'thinking'
                       AND json_type(item.value, '$.text') = 'text'
                       AND trim(json_extract(item.value, '$.text'), CAST(X'090A0B0C0D20C2A0E19A80E28080E28081E28082E28083E28084E28085E28086E28087E28088E28089E2808AE280A8E280A9E280AFE2819FE38080EFBBBF' AS TEXT)) <> ''
                    THEN 1 ELSE 0 END)
         + 2 * max(CASE WHEN json_extract(item.value, '$.kind') = 'reply'
                           AND json_type(item.value, '$.text') = 'text'
                           AND trim(json_extract(item.value, '$.text'), CAST(X'090A0B0C0D20C2A0E19A80E28080E28081E28082E28083E28084E28085E28086E28087E28088E28089E2808AE280A8E280A9E280AFE2819FE38080EFBBBF' AS TEXT)) <> ''
                        THEN 1 ELSE 0 END)
    FROM json_each(CASE WHEN json_valid(artifacts_json) THEN
        CASE WHEN json_extract(artifacts_json, '$.kind') = 'traceTimeline'
                   AND json_type(artifacts_json, '$.items') = 'array'
             THEN artifacts_json ELSE '{"items":[]}' END
        ELSE '{"items":[]}' END, '$.items') item
    WHERE CASE WHEN item.type = 'object' THEN
        CASE json_extract(item.value, '$.kind')
            WHEN 'thinking' THEN json_type(item.value, '$.text') = 'text'
            WHEN 'reply' THEN json_type(item.value, '$.text') = 'text'
            WHEN 'status' THEN json_type(item.value, '$.text') = 'text'
            WHEN 'tool' THEN CASE
                WHEN json_type(item.value, '$.toolCall') = 'object' THEN
                    json_type(item.value, '$.toolCall.callId') = 'text'
                    AND json_type(item.value, '$.toolCall.toolName') = 'text'
                WHEN json_type(item.value, '$.tool_call') = 'object' THEN
                    json_type(item.value, '$.tool_call.callId') = 'text'
                    AND json_type(item.value, '$.tool_call.toolName') = 'text'
                ELSE 0 END
            WHEN 'skillSelection' THEN EXISTS (
                SELECT 1 FROM json_each(CASE
                    WHEN json_type(item.value, '$.skills') = 'array'
                    THEN json_extract(item.value, '$.skills') ELSE '[]' END) skill
                WHERE CASE WHEN skill.type = 'object' THEN
                    (json_type(skill.value, '$.id') = 'text'
                     AND trim(json_extract(skill.value, '$.id'), CAST(X'090A0B0C0D20C2A0E19A80E28080E28081E28082E28083E28084E28085E28086E28087E28088E28089E2808AE280A8E280A9E280AFE2819FE38080EFBBBF' AS TEXT)) <> '')
                    OR (json_type(skill.value, '$.name') = 'text'
                        AND trim(json_extract(skill.value, '$.name'), CAST(X'090A0B0C0D20C2A0E19A80E28080E28081E28082E28083E28084E28085E28086E28087E28088E28089E2808AE280A8E280A9E280AFE2819FE38080EFBBBF' AS TEXT)) <> '')
                    OR (json_type(skill.value, '$.displayName') = 'text'
                        AND trim(json_extract(skill.value, '$.displayName'), CAST(X'090A0B0C0D20C2A0E19A80E28080E28081E28082E28083E28084E28085E28086E28087E28088E28089E2808AE280A8E280A9E280AFE2819FE38080EFBBBF' AS TEXT)) <> '')
                ELSE 0 END
            )
            ELSE 0 END
        ELSE 0 END
) AS flags
FROM messages;

CREATE VIEW timeline_message_reasoning_candidate AS
SELECT id, CASE WHEN role = 'assistant'
    AND thinking IS NOT NULL
    AND trim(thinking, CAST(X'090A0B0C0D20C285C2A0E19A80E28080E28081E28082E28083E28084E28085E28086E28087E28088E28089E2808AE280A8E280A9E280AFE2819FE38080' AS TEXT)) <> '[reasoning content unavailable in local history]'
    AND replace(trim(content, CAST(X'090A0B0C0D20C2A0E19A80E28080E28081E28082E28083E28084E28085E28086E28087E28088E28089E2808AE280A8E280A9E280AFE2819FE38080EFBBBF' AS TEXT)), char(13,10), char(10)) <> ''
    AND replace(trim(content, CAST(X'090A0B0C0D20C2A0E19A80E28080E28081E28082E28083E28084E28085E28086E28087E28088E28089E2808AE280A8E280A9E280AFE2819FE38080EFBBBF' AS TEXT)), char(13,10), char(10)) = replace(trim(trim(thinking, CAST(X'090A0B0C0D20C285C2A0E19A80E28080E28081E28082E28083E28084E28085E28086E28087E28088E28089E2808AE280A8E280A9E280AFE2819FE38080' AS TEXT)), CAST(X'090A0B0C0D20C2A0E19A80E28080E28081E28082E28083E28084E28085E28086E28087E28088E28089E2808AE280A8E280A9E280AFE2819FE38080EFBBBF' AS TEXT)), char(13,10), char(10))
    THEN 1 ELSE 0 END AS candidate
FROM messages;

CREATE VIEW fts_chunk_content AS
SELECT rowid, nexa_lexical_v1(content) AS content FROM chunks;

CREATE VIEW evidence_records AS
SELECT c.id AS chunk_id,c.document_id,d.source_id,d.index_revision AS revision,d.content_hash AS document_hash,c.content_hash AS block_hash,
       d.path AS document_path,d.title AS document_title,COALESCE(d.metadata,'{}') AS document_metadata,
       c.content,c.chunk_index,c.kind,COALESCE(c.metadata_json,'{}') AS metadata_json,
       'current' AS status,'' AS archived_at,s.root_path
FROM chunks c JOIN documents d ON d.id=c.document_id JOIN sources s ON s.id=d.source_id
UNION ALL
SELECT e.chunk_id,e.document_id,e.source_id,e.revision,e.document_hash,e.block_hash,e.document_path,e.document_title,e.document_metadata,
       e.content,e.chunk_index,e.kind,e.metadata_json,
       CASE WHEN d.id IS NULL THEN 'missing' ELSE 'historical' END,e.archived_at,s.root_path
FROM evidence_snapshots e JOIN sources s ON s.id=e.source_id LEFT JOIN documents d ON d.id=e.document_id;

CREATE VIEW pocket_fts_content AS SELECT id,nexa_lexical_v1(title) AS title,nexa_lexical_v1(content) AS content FROM pocket_evidence;

INSERT INTO "embedder_config" ("key", "value") VALUES ('api_base_url', 'https://api.openai.com/v1');

INSERT INTO "embedder_config" ("key", "value") VALUES ('api_key', '');

INSERT INTO "embedder_config" ("key", "value") VALUES ('api_model', 'text-embedding-3-small');

INSERT INTO "embedder_config" ("key", "value") VALUES ('model_path', '');

INSERT INTO "embedder_config" ("key", "value") VALUES ('provider', 'local');

INSERT INTO "embedder_config" ("key", "value") VALUES ('vector_dimensions', '384');

INSERT INTO "privacy_chat_state" ("id", "revision", "guard") VALUES (1, 'initial', 0);

INSERT INTO "privacy_config" ("key", "value", "updated_at") VALUES ('privacy_config', '{"excludePatterns":["**/.git/**","**/.env","**/.env.*","**/node_modules/**","**/*.key","**/*.pem","**/*.p12","**/secrets.*","**/credentials.*","**/.ssh/**"],"redactPatterns":[],"enabled":true}', datetime('now'));

INSERT INTO "settings_schema_state" ("singleton_id", "active_version", "migration_id", "activated_at", "updated_at") VALUES (1, 1, NULL, NULL, datetime('now'));

CREATE TRIGGER messages_fts_ad AFTER DELETE ON messages BEGIN
            DELETE FROM fts_messages WHERE message_id = old.id;
        END;

CREATE TRIGGER agent_procedural_memories_fts_ad
        AFTER DELETE ON agent_procedural_memories BEGIN
            DELETE FROM fts_agent_procedural_memories WHERE memory_id = old.id;
        END;

CREATE TRIGGER delete_agent_run_events_after_task_run
         AFTER DELETE ON agent_task_runs
         BEGIN
             DELETE FROM agent_run_events WHERE run_id = OLD.id;
         END;

CREATE TRIGGER validate_workflow_run_status_insert
         BEFORE INSERT ON workflow_automation_runs
         WHEN NEW.status NOT IN ('draft', 'queued', 'running', 'waiting_approval',
                                 'paused', 'resuming', 'completed', 'failed',
                                 'cancelled', 'timed_out', 'disabled', 'cancelling')
         BEGIN
             SELECT RAISE(ABORT, 'invalid workflow run status');
         END;

CREATE TRIGGER validate_workflow_run_status_update
         BEFORE UPDATE OF status ON workflow_automation_runs
         WHEN NEW.status NOT IN ('draft', 'queued', 'running', 'waiting_approval',
                                 'paused', 'resuming', 'completed', 'failed',
                                 'cancelled', 'timed_out', 'disabled', 'cancelling')
         BEGIN
             SELECT RAISE(ABORT, 'invalid workflow run status');
         END;

CREATE TRIGGER validate_workflow_occurrence_status_insert
         BEFORE INSERT ON workflow_automation_occurrences
         WHEN NEW.status NOT IN ('planned', 'claimed', 'retry_wait', 'waiting_approval',
                                 'queued', 'running', 'paused', 'resuming', 'completed',
                                 'skipped', 'failed', 'cancelled', 'timed_out', 'disabled',
                                 'cancelling')
         BEGIN
             SELECT RAISE(ABORT, 'invalid workflow occurrence status');
         END;

CREATE TRIGGER validate_workflow_occurrence_status_update
         BEFORE UPDATE OF status ON workflow_automation_occurrences
         WHEN NEW.status NOT IN ('planned', 'claimed', 'retry_wait', 'waiting_approval',
                                 'queued', 'running', 'paused', 'resuming', 'completed',
                                 'skipped', 'failed', 'cancelled', 'timed_out', 'disabled',
                                 'cancelling')
         BEGIN
             SELECT RAISE(ABORT, 'invalid workflow occurrence status');
         END;

CREATE TRIGGER agent_configs_clear_retired_output_cap_insert
         AFTER INSERT ON agent_configs WHEN NEW.max_tokens IS NOT NULL
         BEGIN UPDATE agent_configs SET max_tokens = NULL WHERE id = NEW.id; END;

CREATE TRIGGER agent_configs_clear_retired_output_cap_update
         AFTER UPDATE OF max_tokens ON agent_configs WHEN NEW.max_tokens IS NOT NULL
         BEGIN UPDATE agent_configs SET max_tokens = NULL WHERE id = NEW.id; END;

CREATE TRIGGER delete_turn_file_changes AFTER DELETE ON conversation_turns BEGIN
            DELETE FROM turn_file_changes WHERE conversation_id=OLD.conversation_id AND turn_id=OLD.id;
            DELETE FROM turn_file_change_events WHERE conversation_id=OLD.conversation_id AND turn_id=OLD.id;
         END;

CREATE TRIGGER admit_turn_file_changes BEFORE INSERT ON turn_file_changes
         WHEN NOT EXISTS (SELECT 1 FROM conversation_turns t WHERE t.id=NEW.turn_id AND t.conversation_id=NEW.conversation_id)
         BEGIN SELECT RAISE(IGNORE); END;

CREATE TRIGGER admit_turn_file_change_events BEFORE INSERT ON turn_file_change_events
         WHEN NOT EXISTS (SELECT 1 FROM conversation_turns t WHERE t.id=NEW.turn_id AND t.conversation_id=NEW.conversation_id)
         BEGIN SELECT RAISE(IGNORE);
         END;

CREATE TRIGGER invalidate_context_history_delete AFTER DELETE ON messages
BEGIN
    DELETE FROM context_history_windows WHERE conversation_id=OLD.conversation_id;
END;

CREATE TRIGGER invalidate_context_history_edit AFTER UPDATE OF content, role, tool_calls_json ON messages
WHEN OLD.content IS NOT NEW.content OR OLD.role IS NOT NEW.role OR OLD.tool_calls_json IS NOT NEW.tool_calls_json
BEGIN
    DELETE FROM context_history_windows WHERE conversation_id=OLD.conversation_id;
END;

CREATE TRIGGER messages_display_artifact_kind_insert AFTER INSERT ON messages
WHEN NEW.artifacts_json IS NOT NULL
BEGIN
    UPDATE messages SET display_artifact_kind = CASE
        WHEN NEW.artifacts_json IS NULL THEN NULL
        WHEN json_valid(NEW.artifacts_json) THEN COALESCE(json_extract(NEW.artifacts_json, '$.kind'), '')
        ELSE '__invalid_json__'
    END WHERE id = NEW.id;
END;

CREATE TRIGGER messages_display_artifact_kind_update AFTER UPDATE OF artifacts_json ON messages
WHEN NEW.artifacts_json IS NOT OLD.artifacts_json
BEGIN
    UPDATE messages SET display_artifact_kind = CASE
        WHEN NEW.artifacts_json IS NULL THEN NULL
        WHEN json_valid(NEW.artifacts_json) THEN COALESCE(json_extract(NEW.artifacts_json, '$.kind'), '')
        ELSE '__invalid_json__'
    END WHERE id = NEW.id;
END;

CREATE TRIGGER messages_display_reasoning_insert AFTER INSERT ON messages
WHEN NEW.role = 'assistant' AND NEW.thinking IS NOT NULL
BEGIN
    UPDATE messages SET display_reasoning_candidate =
        (SELECT candidate FROM timeline_message_reasoning_candidate WHERE id = NEW.id)
    WHERE id = NEW.id;
END;

CREATE TRIGGER messages_display_reasoning_update AFTER UPDATE OF role, content, thinking ON messages
WHEN NEW.role IS NOT OLD.role OR NEW.content IS NOT OLD.content OR NEW.thinking IS NOT OLD.thinking
BEGIN
    UPDATE messages SET display_reasoning_candidate =
        (SELECT candidate FROM timeline_message_reasoning_candidate WHERE id = NEW.id)
    WHERE id = NEW.id;
END;

CREATE TRIGGER messages_display_legacy_trace_insert AFTER INSERT ON messages
WHEN NEW.artifacts_json IS NOT NULL
BEGIN
    UPDATE messages SET display_legacy_trace_flags =
        (SELECT flags FROM timeline_message_trace_flags WHERE id = NEW.id)
    WHERE id = NEW.id;
END;

CREATE TRIGGER messages_display_legacy_trace_update AFTER UPDATE OF artifacts_json ON messages
WHEN NEW.artifacts_json IS NOT OLD.artifacts_json
BEGIN
    UPDATE messages SET display_legacy_trace_flags = CASE WHEN NEW.artifacts_json IS NULL THEN NULL
        ELSE (SELECT flags FROM timeline_message_trace_flags WHERE id = NEW.id) END
    WHERE id = NEW.id;
END;

CREATE TRIGGER mcp_oauth_secret_replaced BEFORE UPDATE OF credential_id ON mcp_oauth
WHEN OLD.credential_id IS NOT NULL AND OLD.credential_id IS NOT NEW.credential_id
BEGIN INSERT OR IGNORE INTO mcp_oauth_cleanup VALUES (OLD.credential_id); END;

CREATE TRIGGER mcp_oauth_secret_deleted BEFORE DELETE ON mcp_oauth
WHEN OLD.credential_id IS NOT NULL
BEGIN INSERT OR IGNORE INTO mcp_oauth_cleanup VALUES (OLD.credential_id); END;

CREATE TRIGGER mcp_oauth_configuration_changed AFTER UPDATE OF transport, command, args, url, env_json, headers_json, enabled ON mcp_servers
WHEN OLD.transport IS NOT NEW.transport OR OLD.command IS NOT NEW.command
  OR OLD.args IS NOT NEW.args OR OLD.url IS NOT NEW.url OR OLD.env_json IS NOT NEW.env_json
  OR OLD.headers_json IS NOT NEW.headers_json OR OLD.enabled IS NOT NEW.enabled
BEGIN
    UPDATE mcp_servers SET oauth_epoch = oauth_epoch + 1 WHERE id = NEW.id AND EXISTS(SELECT 1 FROM mcp_oauth WHERE connector_id = NEW.id);
    UPDATE mcp_oauth SET credential_id = NULL, expires_at = NULL, status = 'signed_out', detail = NULL, login_id = NULL WHERE connector_id = NEW.id;
END;

CREATE TRIGGER protect_worktree_project_move BEFORE UPDATE OF project_id ON conversations
WHEN NEW.project_id IS NOT OLD.project_id AND EXISTS (
    SELECT 1 FROM chat_worktrees WHERE conversation_id=OLD.id
)
BEGIN SELECT RAISE(ABORT, 'A chat with a managed worktree must keep its project'); END;

CREATE TRIGGER chunks_ai AFTER INSERT ON chunks BEGIN
    INSERT INTO fts_chunks(rowid, content) VALUES (new.rowid, nexa_lexical_v1(new.content));
END;

CREATE TRIGGER chunks_ad AFTER DELETE ON chunks BEGIN
    INSERT INTO fts_chunks(fts_chunks, rowid, content) VALUES ('delete', old.rowid, nexa_lexical_v1(old.content));
END;

CREATE TRIGGER chunks_au AFTER UPDATE OF content ON chunks BEGIN
    INSERT INTO fts_chunks(fts_chunks, rowid, content) VALUES ('delete', old.rowid, nexa_lexical_v1(old.content));
    INSERT INTO fts_chunks(rowid, content) VALUES (new.rowid, nexa_lexical_v1(new.content));
END;

CREATE TRIGGER assign_document_revision_insert AFTER INSERT ON documents BEGIN
    UPDATE documents SET index_revision=lower(hex(randomblob(16))) WHERE id=NEW.id;
END;

CREATE TRIGGER assign_document_revision_update AFTER UPDATE OF content_hash,mime_type ON documents
WHEN NEW.index_revision=OLD.index_revision BEGIN
    UPDATE documents SET index_revision=lower(hex(randomblob(16))) WHERE id=NEW.id;
END;

CREATE TRIGGER archive_deleted_chunk BEFORE DELETE ON chunks BEGIN
    INSERT OR IGNORE INTO evidence_snapshots
      (chunk_id,document_id,source_id,revision,document_hash,block_hash,document_path,document_title,document_metadata,content,chunk_index,kind,metadata_json)
    SELECT OLD.id,OLD.document_id,d.source_id,d.index_revision,d.content_hash,OLD.content_hash,d.path,d.title,COALESCE(d.metadata,'{}'),OLD.content,OLD.chunk_index,OLD.kind,COALESCE(OLD.metadata_json,'{}')
    FROM documents d JOIN sources s ON s.id=d.source_id WHERE d.id=OLD.document_id;
END;

CREATE TRIGGER archive_updated_chunk BEFORE UPDATE OF content,content_hash,metadata_json ON chunks
WHEN NEW.content != OLD.content OR NEW.content_hash != OLD.content_hash OR NEW.metadata_json != OLD.metadata_json BEGIN
    INSERT OR IGNORE INTO evidence_snapshots
      (chunk_id,document_id,source_id,revision,document_hash,block_hash,document_path,document_title,document_metadata,content,chunk_index,kind,metadata_json)
    SELECT OLD.id,OLD.document_id,d.source_id,d.index_revision,d.content_hash,OLD.content_hash,d.path,d.title,COALESCE(d.metadata,'{}'),OLD.content,OLD.chunk_index,OLD.kind,COALESCE(OLD.metadata_json,'{}')
    FROM documents d JOIN sources s ON s.id=d.source_id WHERE d.id=OLD.document_id;
END;

CREATE TRIGGER archive_document_revision BEFORE UPDATE OF content_hash,mime_type ON documents BEGIN
    INSERT OR IGNORE INTO evidence_snapshots
      (chunk_id,document_id,source_id,revision,document_hash,block_hash,document_path,document_title,document_metadata,content,chunk_index,kind,metadata_json)
    SELECT c.id,OLD.id,OLD.source_id,OLD.index_revision,OLD.content_hash,c.content_hash,OLD.path,OLD.title,COALESCE(OLD.metadata,'{}'),c.content,c.chunk_index,c.kind,COALESCE(c.metadata_json,'{}')
    FROM chunks c JOIN sources s ON s.id=OLD.source_id WHERE c.document_id=OLD.id;
END;

CREATE TRIGGER archive_deleted_document BEFORE DELETE ON documents BEGIN
    INSERT OR IGNORE INTO evidence_snapshots
      (chunk_id,document_id,source_id,revision,document_hash,block_hash,document_path,document_title,document_metadata,content,chunk_index,kind,metadata_json)
    SELECT c.id,OLD.id,OLD.source_id,OLD.index_revision,OLD.content_hash,c.content_hash,OLD.path,OLD.title,COALESCE(OLD.metadata,'{}'),c.content,c.chunk_index,c.kind,COALESCE(c.metadata_json,'{}')
    FROM chunks c JOIN sources s ON s.id=OLD.source_id WHERE c.document_id=OLD.id;
END;

CREATE TRIGGER invalidate_document_knowledge AFTER UPDATE OF index_revision ON documents
WHEN NEW.index_revision != OLD.index_revision BEGIN
    DELETE FROM document_entities WHERE document_id=NEW.id;
    DELETE FROM chunks WHERE document_id=NEW.id AND kind='summary';
    UPDATE knowledge_evidence SET stale=1 WHERE document_id=NEW.id AND document_revision!=NEW.index_revision;
    UPDATE knowledge_claims SET review_state='needs_review',provenance_json=json_set(provenance_json,'$.staleEvidence',1)
      WHERE id IN (SELECT claim_id FROM knowledge_evidence WHERE document_id=NEW.id AND stale=1);
    UPDATE knowledge_events SET review_state='needs_review',provenance_json=json_set(provenance_json,'$.staleEvidence',1)
      WHERE id IN (SELECT event_id FROM knowledge_evidence WHERE document_id=NEW.id AND stale=1);
END;

CREATE TRIGGER invalidate_deleted_document_knowledge BEFORE DELETE ON documents BEGIN
    UPDATE knowledge_evidence SET stale=1 WHERE document_id=OLD.id;
    UPDATE knowledge_claims SET review_state='needs_review',provenance_json=json_set(provenance_json,'$.staleEvidence',1)
      WHERE id IN (SELECT claim_id FROM knowledge_evidence WHERE document_id=OLD.id);
    UPDATE knowledge_events SET review_state='needs_review',provenance_json=json_set(provenance_json,'$.staleEvidence',1)
      WHERE id IN (SELECT event_id FROM knowledge_evidence WHERE document_id=OLD.id);
END;

CREATE TRIGGER invalidate_section_compilations AFTER UPDATE OF index_revision ON documents
WHEN NEW.index_revision != OLD.index_revision BEGIN
    DELETE FROM document_section_compilations WHERE document_id=NEW.id AND revision!=NEW.index_revision;
END;

CREATE TRIGGER project_entity_support_insert AFTER INSERT ON entity_link_support BEGIN

    INSERT INTO entity_links(id,source_entity_id,target_entity_id,relation_type,strength,evidence_doc_id,evidence_snippet,confidence)
    SELECT lower(hex(randomblob(16))),source_entity_id,target_entity_id,relation_type,strength,document_id,snippet,confidence
    FROM entity_link_support WHERE source_entity_id=NEW.source_entity_id AND target_entity_id=NEW.target_entity_id AND relation_type=NEW.relation_type
    ORDER BY strength DESC,document_id LIMIT 1
    ON CONFLICT(source_entity_id,target_entity_id,relation_type) DO UPDATE SET strength=excluded.strength,evidence_doc_id=excluded.evidence_doc_id,evidence_snippet=excluded.evidence_snippet,confidence=excluded.confidence
    WHERE entity_links.evidence_doc_id IS NOT NULL;
END;

CREATE TRIGGER project_entity_support_update AFTER UPDATE ON entity_link_support BEGIN

    INSERT INTO entity_links(id,source_entity_id,target_entity_id,relation_type,strength,evidence_doc_id,evidence_snippet,confidence)
    SELECT lower(hex(randomblob(16))),source_entity_id,target_entity_id,relation_type,strength,document_id,snippet,confidence
    FROM entity_link_support WHERE source_entity_id=NEW.source_entity_id AND target_entity_id=NEW.target_entity_id AND relation_type=NEW.relation_type
    ORDER BY strength DESC,document_id LIMIT 1
    ON CONFLICT(source_entity_id,target_entity_id,relation_type) DO UPDATE SET strength=excluded.strength,evidence_doc_id=excluded.evidence_doc_id,evidence_snippet=excluded.evidence_snippet,confidence=excluded.confidence
    WHERE entity_links.evidence_doc_id IS NOT NULL;
END;

CREATE TRIGGER project_entity_support_delete AFTER DELETE ON entity_link_support BEGIN
    DELETE FROM entity_links WHERE source_entity_id=OLD.source_entity_id AND target_entity_id=OLD.target_entity_id AND relation_type=OLD.relation_type AND evidence_doc_id IS NOT NULL;

    INSERT INTO entity_links(id,source_entity_id,target_entity_id,relation_type,strength,evidence_doc_id,evidence_snippet,confidence)
    SELECT lower(hex(randomblob(16))),source_entity_id,target_entity_id,relation_type,strength,document_id,snippet,confidence
    FROM entity_link_support WHERE source_entity_id=OLD.source_entity_id AND target_entity_id=OLD.target_entity_id AND relation_type=OLD.relation_type
    ORDER BY strength DESC,document_id LIMIT 1
    ON CONFLICT(source_entity_id,target_entity_id,relation_type) DO UPDATE SET strength=excluded.strength,evidence_doc_id=excluded.evidence_doc_id,evidence_snippet=excluded.evidence_snippet,confidence=excluded.confidence
    WHERE entity_links.evidence_doc_id IS NOT NULL;
END;

CREATE TRIGGER invalidate_entity_support AFTER UPDATE OF index_revision ON documents
WHEN NEW.index_revision!=OLD.index_revision BEGIN
    DELETE FROM entity_link_support WHERE document_id=NEW.id;
END;

CREATE TRIGGER remove_entity_support BEFORE DELETE ON documents BEGIN
    DELETE FROM entity_link_support WHERE document_id=OLD.id;
END;

CREATE TRIGGER count_entity_documents_insert AFTER INSERT ON document_entities BEGIN
    UPDATE entities SET mention_count=(SELECT COUNT(*) FROM document_entities WHERE entity_id=NEW.entity_id) WHERE id=NEW.entity_id;
END;

CREATE TRIGGER count_entity_documents_delete AFTER DELETE ON document_entities BEGIN
    UPDATE entities SET mention_count=(SELECT COUNT(*) FROM document_entities WHERE entity_id=OLD.entity_id) WHERE id=OLD.entity_id;
END;

CREATE TRIGGER bind_knowledge_evidence AFTER INSERT ON knowledge_evidence BEGIN
    UPDATE knowledge_evidence SET
      document_id=COALESCE((SELECT document_id FROM evidence_records WHERE chunk_id=NEW.source_ref ORDER BY (status='current') DESC,archived_at DESC LIMIT 1),(SELECT id FROM documents WHERE id=NEW.source_ref)),
      document_revision=COALESCE((SELECT revision FROM evidence_records WHERE chunk_id=NEW.source_ref ORDER BY (status='current') DESC,archived_at DESC LIMIT 1),(SELECT index_revision FROM documents WHERE id=NEW.source_ref)),
      locator_json=COALESCE((SELECT metadata_json FROM evidence_records WHERE chunk_id=NEW.source_ref ORDER BY (status='current') DESC,archived_at DESC LIMIT 1),'{}'),
      stale=COALESCE((SELECT status!='current' FROM evidence_records WHERE chunk_id=NEW.source_ref ORDER BY (status='current') DESC,archived_at DESC LIMIT 1),0)
    WHERE id=NEW.id AND NEW.document_id IS NULL;
    UPDATE knowledge_claims SET review_state='needs_review',provenance_json=json_set(provenance_json,'$.staleEvidence',1)
      WHERE id=NEW.claim_id AND EXISTS(SELECT 1 FROM knowledge_evidence WHERE id=NEW.id AND stale=1);
    UPDATE knowledge_events SET review_state='needs_review',provenance_json=json_set(provenance_json,'$.staleEvidence',1)
      WHERE id=NEW.event_id AND EXISTS(SELECT 1 FROM knowledge_evidence WHERE id=NEW.id AND stale=1);
END;

CREATE TRIGGER privacy_chat_run_revision AFTER INSERT ON agent_task_runs BEGIN
    UPDATE agent_task_runs SET privacy_revision=(SELECT revision FROM privacy_chat_state WHERE id=1) WHERE id=NEW.id;
END;

CREATE TRIGGER agent_procedural_memories_fts_ai AFTER INSERT ON agent_procedural_memories BEGIN
    DELETE FROM fts_agent_procedural_memories WHERE memory_id=NEW.id;
    INSERT INTO fts_agent_procedural_memories(title,content,tags,memory_id)
        SELECT title,content,tags_json,id FROM agent_procedural_memories WHERE id=NEW.id;
END;

CREATE TRIGGER agent_procedural_memories_fts_au AFTER UPDATE ON agent_procedural_memories BEGIN
    DELETE FROM fts_agent_procedural_memories WHERE memory_id=NEW.id;
    INSERT INTO fts_agent_procedural_memories(title,content,tags,memory_id)
        SELECT title,content,tags_json,id FROM agent_procedural_memories WHERE id=NEW.id;
END;

CREATE TRIGGER privacy_chat_message_text_INSERT AFTER INSERT ON messages
        WHEN (SELECT guard FROM privacy_chat_state WHERE id=1)=0
          AND (NEW.role!='user')
        BEGIN
          UPDATE privacy_chat_state SET guard=1 WHERE id=1;
          UPDATE messages SET content=CASE WHEN 0 THEN NEW.content ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'text',NEW.content,NULL) END,thinking=CASE WHEN 0 THEN NEW.thinking ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'text',NEW.thinking,NULL) END,tool_calls_json=CASE WHEN 0 THEN NEW.tool_calls_json ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'calls',NEW.tool_calls_json,NEW.artifacts_json) END WHERE rowid=NEW.rowid;
          UPDATE privacy_chat_state SET guard=0 WHERE id=1;
        END;

CREATE TRIGGER privacy_chat_message_text_UPDATE AFTER UPDATE OF content,thinking,tool_calls_json,role ON messages
        WHEN (SELECT guard FROM privacy_chat_state WHERE id=1)=0
          AND ((NEW.role!='user') AND ((OLD.content IS NOT NEW.content OR OLD.thinking IS NOT NEW.thinking OR OLD.tool_calls_json IS NOT NEW.tool_calls_json) OR NOT COALESCE((OLD.role!='user'),0)))
        BEGIN
          UPDATE privacy_chat_state SET guard=1 WHERE id=1;
          UPDATE messages SET content=CASE WHEN (OLD.content IS NEW.content) AND COALESCE((OLD.role!='user'),0) THEN NEW.content ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'text',NEW.content,NULL) END,thinking=CASE WHEN (OLD.thinking IS NEW.thinking) AND COALESCE((OLD.role!='user'),0) THEN NEW.thinking ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'text',NEW.thinking,NULL) END,tool_calls_json=CASE WHEN (OLD.tool_calls_json IS NEW.tool_calls_json) AND COALESCE((OLD.role!='user'),0) THEN NEW.tool_calls_json ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'calls',NEW.tool_calls_json,NEW.artifacts_json) END WHERE rowid=NEW.rowid;
          UPDATE privacy_chat_state SET guard=0 WHERE id=1;
        END;

CREATE TRIGGER privacy_chat_message_artifacts_INSERT AFTER INSERT ON messages
        WHEN (SELECT guard FROM privacy_chat_state WHERE id=1)=0
          AND (1)
        BEGIN
          UPDATE privacy_chat_state SET guard=1 WHERE id=1;
          UPDATE messages SET artifacts_json=CASE WHEN 0 THEN NEW.artifacts_json ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'json',NEW.artifacts_json,NULL) END WHERE rowid=NEW.rowid;
          UPDATE privacy_chat_state SET guard=0 WHERE id=1;
        END;

CREATE TRIGGER privacy_chat_message_artifacts_UPDATE AFTER UPDATE OF artifacts_json ON messages
        WHEN (SELECT guard FROM privacy_chat_state WHERE id=1)=0
          AND ((1) AND ((OLD.artifacts_json IS NOT NEW.artifacts_json) OR NOT COALESCE((1),0)))
        BEGIN
          UPDATE privacy_chat_state SET guard=1 WHERE id=1;
          UPDATE messages SET artifacts_json=CASE WHEN (OLD.artifacts_json IS NEW.artifacts_json) AND COALESCE((1),0) THEN NEW.artifacts_json ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'json',NEW.artifacts_json,NULL) END WHERE rowid=NEW.rowid;
          UPDATE privacy_chat_state SET guard=0 WHERE id=1;
        END;

CREATE TRIGGER privacy_chat_archive_text_INSERT AFTER INSERT ON archived_messages
        WHEN (SELECT guard FROM privacy_chat_state WHERE id=1)=0
          AND (NEW.role!='user')
        BEGIN
          UPDATE privacy_chat_state SET guard=1 WHERE id=1;
          UPDATE archived_messages SET content=CASE WHEN 0 THEN NEW.content ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'text',NEW.content,NULL) END,tool_calls_json=CASE WHEN 0 THEN NEW.tool_calls_json ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'calls',NEW.tool_calls_json,NEW.artifacts_json) END WHERE rowid=NEW.rowid;
          UPDATE privacy_chat_state SET guard=0 WHERE id=1;
        END;

CREATE TRIGGER privacy_chat_archive_text_UPDATE AFTER UPDATE OF content,tool_calls_json,role ON archived_messages
        WHEN (SELECT guard FROM privacy_chat_state WHERE id=1)=0
          AND ((NEW.role!='user') AND ((OLD.content IS NOT NEW.content OR OLD.tool_calls_json IS NOT NEW.tool_calls_json) OR NOT COALESCE((OLD.role!='user'),0)))
        BEGIN
          UPDATE privacy_chat_state SET guard=1 WHERE id=1;
          UPDATE archived_messages SET content=CASE WHEN (OLD.content IS NEW.content) AND COALESCE((OLD.role!='user'),0) THEN NEW.content ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'text',NEW.content,NULL) END,tool_calls_json=CASE WHEN (OLD.tool_calls_json IS NEW.tool_calls_json) AND COALESCE((OLD.role!='user'),0) THEN NEW.tool_calls_json ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'calls',NEW.tool_calls_json,NEW.artifacts_json) END WHERE rowid=NEW.rowid;
          UPDATE privacy_chat_state SET guard=0 WHERE id=1;
        END;

CREATE TRIGGER privacy_chat_archive_artifacts_INSERT AFTER INSERT ON archived_messages
        WHEN (SELECT guard FROM privacy_chat_state WHERE id=1)=0
          AND (1)
        BEGIN
          UPDATE privacy_chat_state SET guard=1 WHERE id=1;
          UPDATE archived_messages SET artifacts_json=CASE WHEN 0 THEN NEW.artifacts_json ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'json',NEW.artifacts_json,NULL) END WHERE rowid=NEW.rowid;
          UPDATE privacy_chat_state SET guard=0 WHERE id=1;
        END;

CREATE TRIGGER privacy_chat_archive_artifacts_UPDATE AFTER UPDATE OF artifacts_json ON archived_messages
        WHEN (SELECT guard FROM privacy_chat_state WHERE id=1)=0
          AND ((1) AND ((OLD.artifacts_json IS NOT NEW.artifacts_json) OR NOT COALESCE((1),0)))
        BEGIN
          UPDATE privacy_chat_state SET guard=1 WHERE id=1;
          UPDATE archived_messages SET artifacts_json=CASE WHEN (OLD.artifacts_json IS NEW.artifacts_json) AND COALESCE((1),0) THEN NEW.artifacts_json ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'json',NEW.artifacts_json,NULL) END WHERE rowid=NEW.rowid;
          UPDATE privacy_chat_state SET guard=0 WHERE id=1;
        END;

CREATE TRIGGER privacy_chat_run_event_INSERT AFTER INSERT ON agent_run_events
        WHEN (SELECT guard FROM privacy_chat_state WHERE id=1)=0
          AND (1)
        BEGIN
          UPDATE privacy_chat_state SET guard=1 WHERE id=1;
          UPDATE agent_run_events SET label=CASE WHEN 0 THEN NEW.label ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'text',NEW.label,NULL) END,payload_json=CASE WHEN 0 THEN NEW.payload_json ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'event_payload',NEW.payload_json,json_object('kind',NEW.kind,'stale',COALESCE((SELECT privacy_revision FROM agent_task_runs WHERE id=NEW.run_id),'initial')!=(SELECT revision FROM privacy_chat_state WHERE id=1))) END WHERE rowid=NEW.rowid;
          UPDATE privacy_chat_state SET guard=0 WHERE id=1;
        END;

CREATE TRIGGER privacy_chat_run_event_UPDATE AFTER UPDATE OF label,payload_json ON agent_run_events
        WHEN (SELECT guard FROM privacy_chat_state WHERE id=1)=0
          AND ((1) AND ((OLD.label IS NOT NEW.label OR OLD.payload_json IS NOT NEW.payload_json) OR NOT COALESCE((1),0)))
        BEGIN
          UPDATE privacy_chat_state SET guard=1 WHERE id=1;
          UPDATE agent_run_events SET label=CASE WHEN (OLD.label IS NEW.label) AND COALESCE((1),0) THEN NEW.label ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'text',NEW.label,NULL) END,payload_json=CASE WHEN (OLD.payload_json IS NEW.payload_json) AND COALESCE((1),0) THEN NEW.payload_json ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'event_payload',NEW.payload_json,json_object('kind',NEW.kind,'stale',COALESCE((SELECT privacy_revision FROM agent_task_runs WHERE id=NEW.run_id),'initial')!=(SELECT revision FROM privacy_chat_state WHERE id=1))) END WHERE rowid=NEW.rowid;
          UPDATE privacy_chat_state SET guard=0 WHERE id=1;
        END;

CREATE TRIGGER privacy_chat_task_event_INSERT AFTER INSERT ON agent_task_run_events
        WHEN (SELECT guard FROM privacy_chat_state WHERE id=1)=0
          AND (1)
        BEGIN
          UPDATE privacy_chat_state SET guard=1 WHERE id=1;
          UPDATE agent_task_run_events SET label=CASE WHEN 0 THEN NEW.label ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'text',NEW.label,NULL) END,payload_json=CASE WHEN 0 THEN NEW.payload_json ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'json',NEW.payload_json,NULL) END WHERE rowid=NEW.rowid;
          UPDATE privacy_chat_state SET guard=0 WHERE id=1;
        END;

CREATE TRIGGER privacy_chat_task_event_UPDATE AFTER UPDATE OF label,payload_json ON agent_task_run_events
        WHEN (SELECT guard FROM privacy_chat_state WHERE id=1)=0
          AND ((1) AND ((OLD.label IS NOT NEW.label OR OLD.payload_json IS NOT NEW.payload_json) OR NOT COALESCE((1),0)))
        BEGIN
          UPDATE privacy_chat_state SET guard=1 WHERE id=1;
          UPDATE agent_task_run_events SET label=CASE WHEN (OLD.label IS NEW.label) AND COALESCE((1),0) THEN NEW.label ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'text',NEW.label,NULL) END,payload_json=CASE WHEN (OLD.payload_json IS NEW.payload_json) AND COALESCE((1),0) THEN NEW.payload_json ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'json',NEW.payload_json,NULL) END WHERE rowid=NEW.rowid;
          UPDATE privacy_chat_state SET guard=0 WHERE id=1;
        END;

CREATE TRIGGER privacy_chat_trace_INSERT AFTER INSERT ON agent_traces
        WHEN (SELECT guard FROM privacy_chat_state WHERE id=1)=0
          AND (1)
        BEGIN
          UPDATE privacy_chat_state SET guard=1 WHERE id=1;
          UPDATE agent_traces SET trace_json=CASE WHEN 0 THEN NEW.trace_json ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'json',NEW.trace_json,NULL) END,error_message=CASE WHEN 0 THEN NEW.error_message ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'text',NEW.error_message,NULL) END WHERE rowid=NEW.rowid;
          UPDATE privacy_chat_state SET guard=0 WHERE id=1;
        END;

CREATE TRIGGER privacy_chat_trace_UPDATE AFTER UPDATE OF trace_json,error_message ON agent_traces
        WHEN (SELECT guard FROM privacy_chat_state WHERE id=1)=0
          AND ((1) AND ((OLD.trace_json IS NOT NEW.trace_json OR OLD.error_message IS NOT NEW.error_message) OR NOT COALESCE((1),0)))
        BEGIN
          UPDATE privacy_chat_state SET guard=1 WHERE id=1;
          UPDATE agent_traces SET trace_json=CASE WHEN (OLD.trace_json IS NEW.trace_json) AND COALESCE((1),0) THEN NEW.trace_json ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'json',NEW.trace_json,NULL) END,error_message=CASE WHEN (OLD.error_message IS NEW.error_message) AND COALESCE((1),0) THEN NEW.error_message ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'text',NEW.error_message,NULL) END WHERE rowid=NEW.rowid;
          UPDATE privacy_chat_state SET guard=0 WHERE id=1;
        END;

CREATE TRIGGER privacy_chat_resume_INSERT AFTER INSERT ON task_resume_checkpoints
        WHEN (SELECT guard FROM privacy_chat_state WHERE id=1)=0
          AND (1)
        BEGIN
          UPDATE privacy_chat_state SET guard=1 WHERE id=1;
          UPDATE task_resume_checkpoints SET state_json=CASE WHEN 0 THEN NEW.state_json ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'json',NEW.state_json,NULL) END,resume_prompt=CASE WHEN 0 THEN NEW.resume_prompt ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'text',NEW.resume_prompt,NULL) END WHERE rowid=NEW.rowid;
          UPDATE privacy_chat_state SET guard=0 WHERE id=1;
        END;

CREATE TRIGGER privacy_chat_resume_UPDATE AFTER UPDATE OF state_json,resume_prompt ON task_resume_checkpoints
        WHEN (SELECT guard FROM privacy_chat_state WHERE id=1)=0
          AND ((1) AND ((OLD.state_json IS NOT NEW.state_json OR OLD.resume_prompt IS NOT NEW.resume_prompt) OR NOT COALESCE((1),0)))
        BEGIN
          UPDATE privacy_chat_state SET guard=1 WHERE id=1;
          UPDATE task_resume_checkpoints SET state_json=CASE WHEN (OLD.state_json IS NEW.state_json) AND COALESCE((1),0) THEN NEW.state_json ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'json',NEW.state_json,NULL) END,resume_prompt=CASE WHEN (OLD.resume_prompt IS NEW.resume_prompt) AND COALESCE((1),0) THEN NEW.resume_prompt ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'text',NEW.resume_prompt,NULL) END WHERE rowid=NEW.rowid;
          UPDATE privacy_chat_state SET guard=0 WHERE id=1;
        END;

CREATE TRIGGER privacy_chat_compaction_INSERT AFTER INSERT ON context_compactions
        WHEN (SELECT guard FROM privacy_chat_state WHERE id=1)=0
          AND (1)
        BEGIN
          UPDATE privacy_chat_state SET guard=1 WHERE id=1;
          UPDATE context_compactions SET summary=CASE WHEN 0 THEN NEW.summary ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'text',NEW.summary,NULL) END WHERE rowid=NEW.rowid;
          UPDATE privacy_chat_state SET guard=0 WHERE id=1;
        END;

CREATE TRIGGER privacy_chat_compaction_UPDATE AFTER UPDATE OF summary ON context_compactions
        WHEN (SELECT guard FROM privacy_chat_state WHERE id=1)=0
          AND ((1) AND ((OLD.summary IS NOT NEW.summary) OR NOT COALESCE((1),0)))
        BEGIN
          UPDATE privacy_chat_state SET guard=1 WHERE id=1;
          UPDATE context_compactions SET summary=CASE WHEN (OLD.summary IS NEW.summary) AND COALESCE((1),0) THEN NEW.summary ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'text',NEW.summary,NULL) END WHERE rowid=NEW.rowid;
          UPDATE privacy_chat_state SET guard=0 WHERE id=1;
        END;

CREATE TRIGGER privacy_chat_context_notes_INSERT AFTER INSERT ON context_history_windows
        WHEN (SELECT guard FROM privacy_chat_state WHERE id=1)=0
          AND (1)
        BEGIN
          UPDATE privacy_chat_state SET guard=1 WHERE id=1;
          UPDATE context_history_windows SET notes=CASE WHEN 0 THEN NEW.notes ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'text',NEW.notes,NULL) END WHERE rowid=NEW.rowid;
          UPDATE privacy_chat_state SET guard=0 WHERE id=1;
        END;

CREATE TRIGGER privacy_chat_context_notes_UPDATE AFTER UPDATE OF notes ON context_history_windows
        WHEN (SELECT guard FROM privacy_chat_state WHERE id=1)=0
          AND ((1) AND ((OLD.notes IS NOT NEW.notes) OR NOT COALESCE((1),0)))
        BEGIN
          UPDATE privacy_chat_state SET guard=1 WHERE id=1;
          UPDATE context_history_windows SET notes=CASE WHEN (OLD.notes IS NEW.notes) AND COALESCE((1),0) THEN NEW.notes ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'text',NEW.notes,NULL) END WHERE rowid=NEW.rowid;
          UPDATE privacy_chat_state SET guard=0 WHERE id=1;
        END;

CREATE TRIGGER privacy_chat_context_item_INSERT AFTER INSERT ON context_history_items
        WHEN (SELECT guard FROM privacy_chat_state WHERE id=1)=0
          AND (NEW.role!='user')
        BEGIN
          UPDATE privacy_chat_state SET guard=1 WHERE id=1;
          UPDATE context_history_items SET content=CASE WHEN 0 THEN NEW.content ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'text',NEW.content,NULL) END WHERE rowid=NEW.rowid;
          UPDATE privacy_chat_state SET guard=0 WHERE id=1;
        END;

CREATE TRIGGER privacy_chat_context_item_UPDATE AFTER UPDATE OF content,role ON context_history_items
        WHEN (SELECT guard FROM privacy_chat_state WHERE id=1)=0
          AND ((NEW.role!='user') AND ((OLD.content IS NOT NEW.content) OR NOT COALESCE((OLD.role!='user'),0)))
        BEGIN
          UPDATE privacy_chat_state SET guard=1 WHERE id=1;
          UPDATE context_history_items SET content=CASE WHEN (OLD.content IS NEW.content) AND COALESCE((OLD.role!='user'),0) THEN NEW.content ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'text',NEW.content,NULL) END WHERE rowid=NEW.rowid;
          UPDATE privacy_chat_state SET guard=0 WHERE id=1;
        END;

CREATE TRIGGER privacy_chat_scratchpad_INSERT AFTER INSERT ON agent_scratchpad
        WHEN (SELECT guard FROM privacy_chat_state WHERE id=1)=0
          AND (1)
        BEGIN
          UPDATE privacy_chat_state SET guard=1 WHERE id=1;
          UPDATE agent_scratchpad SET content=CASE WHEN 0 THEN NEW.content ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'text',NEW.content,NULL) END WHERE rowid=NEW.rowid;
          UPDATE privacy_chat_state SET guard=0 WHERE id=1;
        END;

CREATE TRIGGER privacy_chat_scratchpad_UPDATE AFTER UPDATE OF content ON agent_scratchpad
        WHEN (SELECT guard FROM privacy_chat_state WHERE id=1)=0
          AND ((1) AND ((OLD.content IS NOT NEW.content) OR NOT COALESCE((1),0)))
        BEGIN
          UPDATE privacy_chat_state SET guard=1 WHERE id=1;
          UPDATE agent_scratchpad SET content=CASE WHEN (OLD.content IS NEW.content) AND COALESCE((1),0) THEN NEW.content ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'text',NEW.content,NULL) END WHERE rowid=NEW.rowid;
          UPDATE privacy_chat_state SET guard=0 WHERE id=1;
        END;

CREATE TRIGGER privacy_chat_task_artifact_INSERT AFTER INSERT ON agent_task_artifacts
        WHEN (SELECT guard FROM privacy_chat_state WHERE id=1)=0
          AND (NEW.source!='manual')
        BEGIN
          UPDATE privacy_chat_state SET guard=1 WHERE id=1;
          UPDATE agent_task_artifacts SET title=CASE WHEN 0 THEN NEW.title ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'text',NEW.title,NULL) END,summary=CASE WHEN 0 THEN NEW.summary ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'text',NEW.summary,NULL) END,content=CASE WHEN 0 THEN NEW.content ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'text',NEW.content,NULL) END,payload_json=CASE WHEN 0 THEN NEW.payload_json ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'json',NEW.payload_json,NULL) END WHERE rowid=NEW.rowid;
          UPDATE privacy_chat_state SET guard=0 WHERE id=1;
        END;

CREATE TRIGGER privacy_chat_task_artifact_UPDATE AFTER UPDATE OF title,summary,content,payload_json,source ON agent_task_artifacts
        WHEN (SELECT guard FROM privacy_chat_state WHERE id=1)=0
          AND ((NEW.source!='manual') AND ((OLD.title IS NOT NEW.title OR OLD.summary IS NOT NEW.summary OR OLD.content IS NOT NEW.content OR OLD.payload_json IS NOT NEW.payload_json) OR NOT COALESCE((OLD.source!='manual'),0)))
        BEGIN
          UPDATE privacy_chat_state SET guard=1 WHERE id=1;
          UPDATE agent_task_artifacts SET title=CASE WHEN (OLD.title IS NEW.title) AND COALESCE((OLD.source!='manual'),0) THEN NEW.title ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'text',NEW.title,NULL) END,summary=CASE WHEN (OLD.summary IS NEW.summary) AND COALESCE((OLD.source!='manual'),0) THEN NEW.summary ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'text',NEW.summary,NULL) END,content=CASE WHEN (OLD.content IS NEW.content) AND COALESCE((OLD.source!='manual'),0) THEN NEW.content ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'text',NEW.content,NULL) END,payload_json=CASE WHEN (OLD.payload_json IS NEW.payload_json) AND COALESCE((OLD.source!='manual'),0) THEN NEW.payload_json ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'json',NEW.payload_json,NULL) END WHERE rowid=NEW.rowid;
          UPDATE privacy_chat_state SET guard=0 WHERE id=1;
        END;

CREATE TRIGGER privacy_chat_artifact_version_INSERT AFTER INSERT ON agent_task_artifact_versions
        WHEN (SELECT guard FROM privacy_chat_state WHERE id=1)=0
          AND (COALESCE((SELECT source FROM agent_task_artifacts a WHERE a.id=NEW.artifact_id),'manual')!='manual')
        BEGIN
          UPDATE privacy_chat_state SET guard=1 WHERE id=1;
          UPDATE agent_task_artifact_versions SET title=CASE WHEN 0 THEN NEW.title ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'text',NEW.title,NULL) END,summary=CASE WHEN 0 THEN NEW.summary ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'text',NEW.summary,NULL) END,content=CASE WHEN 0 THEN NEW.content ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'text',NEW.content,NULL) END,payload_json=CASE WHEN 0 THEN NEW.payload_json ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'json',NEW.payload_json,NULL) END WHERE rowid=NEW.rowid;
          UPDATE privacy_chat_state SET guard=0 WHERE id=1;
        END;

CREATE TRIGGER privacy_chat_artifact_version_UPDATE AFTER UPDATE OF title,summary,content,payload_json,artifact_id ON agent_task_artifact_versions
        WHEN (SELECT guard FROM privacy_chat_state WHERE id=1)=0
          AND ((COALESCE((SELECT source FROM agent_task_artifacts a WHERE a.id=NEW.artifact_id),'manual')!='manual') AND ((OLD.title IS NOT NEW.title OR OLD.summary IS NOT NEW.summary OR OLD.content IS NOT NEW.content OR OLD.payload_json IS NOT NEW.payload_json) OR NOT COALESCE((COALESCE((SELECT source FROM agent_task_artifacts a WHERE a.id=OLD.artifact_id),'manual')!='manual'),0)))
        BEGIN
          UPDATE privacy_chat_state SET guard=1 WHERE id=1;
          UPDATE agent_task_artifact_versions SET title=CASE WHEN (OLD.title IS NEW.title) AND COALESCE((COALESCE((SELECT source FROM agent_task_artifacts a WHERE a.id=OLD.artifact_id),'manual')!='manual'),0) THEN NEW.title ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'text',NEW.title,NULL) END,summary=CASE WHEN (OLD.summary IS NEW.summary) AND COALESCE((COALESCE((SELECT source FROM agent_task_artifacts a WHERE a.id=OLD.artifact_id),'manual')!='manual'),0) THEN NEW.summary ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'text',NEW.summary,NULL) END,content=CASE WHEN (OLD.content IS NEW.content) AND COALESCE((COALESCE((SELECT source FROM agent_task_artifacts a WHERE a.id=OLD.artifact_id),'manual')!='manual'),0) THEN NEW.content ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'text',NEW.content,NULL) END,payload_json=CASE WHEN (OLD.payload_json IS NEW.payload_json) AND COALESCE((COALESCE((SELECT source FROM agent_task_artifacts a WHERE a.id=OLD.artifact_id),'manual')!='manual'),0) THEN NEW.payload_json ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'json',NEW.payload_json,NULL) END WHERE rowid=NEW.rowid;
          UPDATE privacy_chat_state SET guard=0 WHERE id=1;
        END;

CREATE TRIGGER privacy_chat_trajectory_INSERT AFTER INSERT ON agent_trajectories
        WHEN (SELECT guard FROM privacy_chat_state WHERE id=1)=0
          AND (1)
        BEGIN
          UPDATE privacy_chat_state SET guard=1 WHERE id=1;
          UPDATE agent_trajectories SET trajectory_json=CASE WHEN 0 THEN NEW.trajectory_json ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'json',NEW.trajectory_json,NULL) END WHERE rowid=NEW.rowid;
          UPDATE privacy_chat_state SET guard=0 WHERE id=1;
        END;

CREATE TRIGGER privacy_chat_trajectory_UPDATE AFTER UPDATE OF trajectory_json ON agent_trajectories
        WHEN (SELECT guard FROM privacy_chat_state WHERE id=1)=0
          AND ((1) AND ((OLD.trajectory_json IS NOT NEW.trajectory_json) OR NOT COALESCE((1),0)))
        BEGIN
          UPDATE privacy_chat_state SET guard=1 WHERE id=1;
          UPDATE agent_trajectories SET trajectory_json=CASE WHEN (OLD.trajectory_json IS NEW.trajectory_json) AND COALESCE((1),0) THEN NEW.trajectory_json ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'json',NEW.trajectory_json,NULL) END WHERE rowid=NEW.rowid;
          UPDATE privacy_chat_state SET guard=0 WHERE id=1;
        END;

CREATE TRIGGER privacy_chat_episode_INSERT AFTER INSERT ON conversation_episodes
        WHEN (SELECT guard FROM privacy_chat_state WHERE id=1)=0
          AND (1)
        BEGIN
          UPDATE privacy_chat_state SET guard=1 WHERE id=1;
          UPDATE conversation_episodes SET summary=CASE WHEN 0 THEN NEW.summary ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'text',NEW.summary,NULL) END,evidence_json=CASE WHEN 0 THEN NEW.evidence_json ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'json',NEW.evidence_json,NULL) END WHERE rowid=NEW.rowid;
          UPDATE privacy_chat_state SET guard=0 WHERE id=1;
        END;

CREATE TRIGGER privacy_chat_episode_UPDATE AFTER UPDATE OF summary,evidence_json ON conversation_episodes
        WHEN (SELECT guard FROM privacy_chat_state WHERE id=1)=0
          AND ((1) AND ((OLD.summary IS NOT NEW.summary OR OLD.evidence_json IS NOT NEW.evidence_json) OR NOT COALESCE((1),0)))
        BEGIN
          UPDATE privacy_chat_state SET guard=1 WHERE id=1;
          UPDATE conversation_episodes SET summary=CASE WHEN (OLD.summary IS NEW.summary) AND COALESCE((1),0) THEN NEW.summary ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'text',NEW.summary,NULL) END,evidence_json=CASE WHEN (OLD.evidence_json IS NEW.evidence_json) AND COALESCE((1),0) THEN NEW.evidence_json ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'json',NEW.evidence_json,NULL) END WHERE rowid=NEW.rowid;
          UPDATE privacy_chat_state SET guard=0 WHERE id=1;
        END;

CREATE TRIGGER privacy_chat_project_event_INSERT AFTER INSERT ON project_events
        WHEN (SELECT guard FROM privacy_chat_state WHERE id=1)=0
          AND (json_extract(NEW.provenance_json,'$.author')='assistant')
        BEGIN
          UPDATE privacy_chat_state SET guard=1 WHERE id=1;
          UPDATE project_events SET title=CASE WHEN 0 THEN NEW.title ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'text',NEW.title,NULL) END,summary=CASE WHEN 0 THEN NEW.summary ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'text',NEW.summary,NULL) END,provenance_json=CASE WHEN 0 THEN NEW.provenance_json ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'json',NEW.provenance_json,NULL) END WHERE rowid=NEW.rowid;
          UPDATE privacy_chat_state SET guard=0 WHERE id=1;
        END;

CREATE TRIGGER privacy_chat_project_event_UPDATE AFTER UPDATE OF title,summary,provenance_json,provenance_json ON project_events
        WHEN (SELECT guard FROM privacy_chat_state WHERE id=1)=0
          AND ((json_extract(NEW.provenance_json,'$.author')='assistant') AND ((OLD.title IS NOT NEW.title OR OLD.summary IS NOT NEW.summary OR OLD.provenance_json IS NOT NEW.provenance_json) OR NOT COALESCE((json_extract(OLD.provenance_json,'$.author')='assistant'),0)))
        BEGIN
          UPDATE privacy_chat_state SET guard=1 WHERE id=1;
          UPDATE project_events SET title=CASE WHEN (OLD.title IS NEW.title) AND COALESCE((json_extract(OLD.provenance_json,'$.author')='assistant'),0) THEN NEW.title ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'text',NEW.title,NULL) END,summary=CASE WHEN (OLD.summary IS NEW.summary) AND COALESCE((json_extract(OLD.provenance_json,'$.author')='assistant'),0) THEN NEW.summary ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'text',NEW.summary,NULL) END,provenance_json=CASE WHEN (OLD.provenance_json IS NEW.provenance_json) AND COALESCE((json_extract(OLD.provenance_json,'$.author')='assistant'),0) THEN NEW.provenance_json ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'json',NEW.provenance_json,NULL) END WHERE rowid=NEW.rowid;
          UPDATE privacy_chat_state SET guard=0 WHERE id=1;
        END;

CREATE TRIGGER privacy_chat_project_item_INSERT AFTER INSERT ON project_workspace_items
        WHEN (SELECT guard FROM privacy_chat_state WHERE id=1)=0
          AND (json_extract(NEW.provenance_json,'$.author')='assistant')
        BEGIN
          UPDATE privacy_chat_state SET guard=1 WHERE id=1;
          UPDATE project_workspace_items SET title=CASE WHEN 0 THEN NEW.title ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'unique_title',NEW.title,NEW.id) END,summary=CASE WHEN 0 THEN NEW.summary ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'text',NEW.summary,NULL) END,evidence_json=CASE WHEN 0 THEN NEW.evidence_json ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'json',NEW.evidence_json,NULL) END WHERE rowid=NEW.rowid;
          UPDATE privacy_chat_state SET guard=0 WHERE id=1;
        END;

CREATE TRIGGER privacy_chat_project_item_UPDATE AFTER UPDATE OF title,summary,evidence_json,provenance_json ON project_workspace_items
        WHEN (SELECT guard FROM privacy_chat_state WHERE id=1)=0
          AND ((json_extract(NEW.provenance_json,'$.author')='assistant') AND ((OLD.title IS NOT NEW.title OR OLD.summary IS NOT NEW.summary OR OLD.evidence_json IS NOT NEW.evidence_json) OR NOT COALESCE((json_extract(OLD.provenance_json,'$.author')='assistant'),0)))
        BEGIN
          UPDATE privacy_chat_state SET guard=1 WHERE id=1;
          UPDATE project_workspace_items SET title=CASE WHEN (OLD.title IS NEW.title) AND COALESCE((json_extract(OLD.provenance_json,'$.author')='assistant'),0) THEN NEW.title ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'unique_title',NEW.title,NEW.id) END,summary=CASE WHEN (OLD.summary IS NEW.summary) AND COALESCE((json_extract(OLD.provenance_json,'$.author')='assistant'),0) THEN NEW.summary ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'text',NEW.summary,NULL) END,evidence_json=CASE WHEN (OLD.evidence_json IS NEW.evidence_json) AND COALESCE((json_extract(OLD.provenance_json,'$.author')='assistant'),0) THEN NEW.evidence_json ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'json',NEW.evidence_json,NULL) END WHERE rowid=NEW.rowid;
          UPDATE privacy_chat_state SET guard=0 WHERE id=1;
        END;

CREATE TRIGGER privacy_chat_learned_success_INSERT AFTER INSERT ON learned_successes
        WHEN (SELECT guard FROM privacy_chat_state WHERE id=1)=0
          AND (1)
        BEGIN
          UPDATE privacy_chat_state SET guard=1 WHERE id=1;
          UPDATE learned_successes SET response_summary=CASE WHEN 0 THEN NEW.response_summary ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'text',NEW.response_summary,NULL) END WHERE rowid=NEW.rowid;
          UPDATE privacy_chat_state SET guard=0 WHERE id=1;
        END;

CREATE TRIGGER privacy_chat_learned_success_UPDATE AFTER UPDATE OF response_summary ON learned_successes
        WHEN (SELECT guard FROM privacy_chat_state WHERE id=1)=0
          AND ((1) AND ((OLD.response_summary IS NOT NEW.response_summary) OR NOT COALESCE((1),0)))
        BEGIN
          UPDATE privacy_chat_state SET guard=1 WHERE id=1;
          UPDATE learned_successes SET response_summary=CASE WHEN (OLD.response_summary IS NEW.response_summary) AND COALESCE((1),0) THEN NEW.response_summary ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'text',NEW.response_summary,NULL) END WHERE rowid=NEW.rowid;
          UPDATE privacy_chat_state SET guard=0 WHERE id=1;
        END;

CREATE TRIGGER privacy_chat_user_memory_INSERT AFTER INSERT ON user_memories
        WHEN (SELECT guard FROM privacy_chat_state WHERE id=1)=0
          AND (NEW.source!='manual')
        BEGIN
          UPDATE privacy_chat_state SET guard=1 WHERE id=1;
          UPDATE user_memories SET content=CASE WHEN 0 THEN NEW.content ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'text',NEW.content,NULL) END WHERE rowid=NEW.rowid;
          UPDATE privacy_chat_state SET guard=0 WHERE id=1;
        END;

CREATE TRIGGER privacy_chat_user_memory_UPDATE AFTER UPDATE OF content,source ON user_memories
        WHEN (SELECT guard FROM privacy_chat_state WHERE id=1)=0
          AND ((NEW.source!='manual') AND ((OLD.content IS NOT NEW.content) OR NOT COALESCE((OLD.source!='manual'),0)))
        BEGIN
          UPDATE privacy_chat_state SET guard=1 WHERE id=1;
          UPDATE user_memories SET content=CASE WHEN (OLD.content IS NEW.content) AND COALESCE((OLD.source!='manual'),0) THEN NEW.content ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'text',NEW.content,NULL) END WHERE rowid=NEW.rowid;
          UPDATE privacy_chat_state SET guard=0 WHERE id=1;
        END;

CREATE TRIGGER privacy_chat_project_memory_INSERT AFTER INSERT ON project_memories
        WHEN (SELECT guard FROM privacy_chat_state WHERE id=1)=0
          AND (NEW.source!='manual')
        BEGIN
          UPDATE privacy_chat_state SET guard=1 WHERE id=1;
          UPDATE project_memories SET title=CASE WHEN 0 THEN NEW.title ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'text',NEW.title,NULL) END,content=CASE WHEN 0 THEN NEW.content ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'text',NEW.content,NULL) END WHERE rowid=NEW.rowid;
          UPDATE privacy_chat_state SET guard=0 WHERE id=1;
        END;

CREATE TRIGGER privacy_chat_project_memory_UPDATE AFTER UPDATE OF title,content,source ON project_memories
        WHEN (SELECT guard FROM privacy_chat_state WHERE id=1)=0
          AND ((NEW.source!='manual') AND ((OLD.title IS NOT NEW.title OR OLD.content IS NOT NEW.content) OR NOT COALESCE((OLD.source!='manual'),0)))
        BEGIN
          UPDATE privacy_chat_state SET guard=1 WHERE id=1;
          UPDATE project_memories SET title=CASE WHEN (OLD.title IS NEW.title) AND COALESCE((OLD.source!='manual'),0) THEN NEW.title ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'text',NEW.title,NULL) END,content=CASE WHEN (OLD.content IS NEW.content) AND COALESCE((OLD.source!='manual'),0) THEN NEW.content ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'text',NEW.content,NULL) END WHERE rowid=NEW.rowid;
          UPDATE privacy_chat_state SET guard=0 WHERE id=1;
        END;

CREATE TRIGGER privacy_chat_procedural_memory_INSERT AFTER INSERT ON agent_procedural_memories
        WHEN (SELECT guard FROM privacy_chat_state WHERE id=1)=0
          AND (NEW.source!='manual')
        BEGIN
          UPDATE privacy_chat_state SET guard=1 WHERE id=1;
          UPDATE agent_procedural_memories SET title=CASE WHEN 0 THEN NEW.title ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'text',NEW.title,NULL) END,content=CASE WHEN 0 THEN NEW.content ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'text',NEW.content,NULL) END,tags_json=CASE WHEN 0 THEN NEW.tags_json ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'json',NEW.tags_json,NULL) END WHERE rowid=NEW.rowid;
          UPDATE privacy_chat_state SET guard=0 WHERE id=1;
        END;

CREATE TRIGGER privacy_chat_procedural_memory_UPDATE AFTER UPDATE OF title,content,tags_json,source ON agent_procedural_memories
        WHEN (SELECT guard FROM privacy_chat_state WHERE id=1)=0
          AND ((NEW.source!='manual') AND ((OLD.title IS NOT NEW.title OR OLD.content IS NOT NEW.content OR OLD.tags_json IS NOT NEW.tags_json) OR NOT COALESCE((OLD.source!='manual'),0)))
        BEGIN
          UPDATE privacy_chat_state SET guard=1 WHERE id=1;
          UPDATE agent_procedural_memories SET title=CASE WHEN (OLD.title IS NEW.title) AND COALESCE((OLD.source!='manual'),0) THEN NEW.title ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'text',NEW.title,NULL) END,content=CASE WHEN (OLD.content IS NEW.content) AND COALESCE((OLD.source!='manual'),0) THEN NEW.content ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'text',NEW.content,NULL) END,tags_json=CASE WHEN (OLD.tags_json IS NEW.tags_json) AND COALESCE((OLD.source!='manual'),0) THEN NEW.tags_json ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'json',NEW.tags_json,NULL) END WHERE rowid=NEW.rowid;
          UPDATE privacy_chat_state SET guard=0 WHERE id=1;
        END;

CREATE TRIGGER privacy_chat_activity_event_INSERT AFTER INSERT ON activity_events
        WHEN (SELECT guard FROM privacy_chat_state WHERE id=1)=0
          AND (1)
        BEGIN
          UPDATE privacy_chat_state SET guard=1 WHERE id=1;
          UPDATE activity_events SET event_json=CASE WHEN 0 THEN NEW.event_json ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'json',NEW.event_json,NULL) END WHERE rowid=NEW.rowid;
          UPDATE privacy_chat_state SET guard=0 WHERE id=1;
        END;

CREATE TRIGGER privacy_chat_activity_event_UPDATE AFTER UPDATE OF event_json ON activity_events
        WHEN (SELECT guard FROM privacy_chat_state WHERE id=1)=0
          AND ((1) AND ((OLD.event_json IS NOT NEW.event_json) OR NOT COALESCE((1),0)))
        BEGIN
          UPDATE privacy_chat_state SET guard=1 WHERE id=1;
          UPDATE activity_events SET event_json=CASE WHEN (OLD.event_json IS NEW.event_json) AND COALESCE((1),0) THEN NEW.event_json ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'json',NEW.event_json,NULL) END WHERE rowid=NEW.rowid;
          UPDATE privacy_chat_state SET guard=0 WHERE id=1;
        END;

CREATE TRIGGER privacy_chat_knowledge_excerpt_INSERT AFTER INSERT ON knowledge_evidence
        WHEN (SELECT guard FROM privacy_chat_state WHERE id=1)=0
          AND (NEW.document_id IS NOT NULL)
        BEGIN
          UPDATE privacy_chat_state SET guard=1 WHERE id=1;
          UPDATE knowledge_evidence SET excerpt=CASE WHEN 0 THEN NEW.excerpt ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'text',NEW.excerpt,NULL) END WHERE rowid=NEW.rowid;
          UPDATE privacy_chat_state SET guard=0 WHERE id=1;
        END;

CREATE TRIGGER privacy_chat_knowledge_excerpt_UPDATE AFTER UPDATE OF excerpt,document_id ON knowledge_evidence
        WHEN (SELECT guard FROM privacy_chat_state WHERE id=1)=0
          AND ((NEW.document_id IS NOT NULL) AND ((OLD.excerpt IS NOT NEW.excerpt) OR NOT COALESCE((OLD.document_id IS NOT NULL),0)))
        BEGIN
          UPDATE privacy_chat_state SET guard=1 WHERE id=1;
          UPDATE knowledge_evidence SET excerpt=CASE WHEN (OLD.excerpt IS NEW.excerpt) AND COALESCE((OLD.document_id IS NOT NULL),0) THEN NEW.excerpt ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'text',NEW.excerpt,NULL) END WHERE rowid=NEW.rowid;
          UPDATE privacy_chat_state SET guard=0 WHERE id=1;
        END;

CREATE TRIGGER delete_subagent_history_with_conversation AFTER DELETE ON conversations
BEGIN
    DELETE FROM activity_records WHERE conversation_id=OLD.id
      AND CASE WHEN json_valid(record_json) THEN json_extract(record_json,'$.ownerTool')='spawn_subagent' ELSE 0 END;
END;

CREATE TRIGGER conversation_turns_display_revision
AFTER UPDATE OF status, assistant_message_id, route_kind, trace_json ON conversation_turns
BEGIN
    UPDATE conversation_turns SET display_revision = OLD.display_revision + 1 WHERE id = NEW.id;
END;

CREATE TRIGGER messages_fts_ai AFTER INSERT ON messages BEGIN
    DELETE FROM fts_messages WHERE message_id=NEW.id;
    INSERT INTO fts_messages(content,conversation_id,message_id,role)
        SELECT nexa_chat_terms_v1(content),conversation_id,id,role FROM messages WHERE id=NEW.id
          AND role IN ('user','assistant') AND content!='';
END;

CREATE TRIGGER messages_fts_au AFTER UPDATE OF content ON messages BEGIN
    DELETE FROM fts_messages WHERE message_id=NEW.id;
    INSERT INTO fts_messages(content,conversation_id,message_id,role)
        SELECT nexa_chat_terms_v1(content),conversation_id,id,role FROM messages WHERE id=NEW.id
          AND role IN ('user','assistant') AND content!='';
END;

CREATE TRIGGER pocket_evidence_insert AFTER INSERT ON pocket_evidence BEGIN
    INSERT INTO pocket_evidence_fts(rowid,title,content) VALUES (new.id,nexa_lexical_v1(new.title),nexa_lexical_v1(new.content));
END;

CREATE TRIGGER pocket_evidence_delete AFTER DELETE ON pocket_evidence BEGIN
    INSERT INTO pocket_evidence_fts(pocket_evidence_fts,rowid,title,content) VALUES('delete',old.id,nexa_lexical_v1(old.title),nexa_lexical_v1(old.content));
END;

CREATE TRIGGER privacy_chat_turn_trace_INSERT AFTER INSERT ON conversation_turns
        WHEN (SELECT guard FROM privacy_chat_state WHERE id=1)=0
          AND (1)
        BEGIN
          UPDATE privacy_chat_state SET guard=1 WHERE id=1;
          UPDATE conversation_turns SET (trace_json,display_trace_flags)=(WITH snapshot AS MATERIALIZED (SELECT CASE WHEN 0 THEN NULL ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'turn_trace',nexa_snapshot_json_v1(NEW.trace_json),NULL) END AS json) SELECT CASE WHEN 0 THEN NEW.trace_json ELSE nexa_snapshot_pack_v1(snapshot.json) END, CASE WHEN 0 THEN NEW.display_trace_flags ELSE -- Classify the privacy-projected text before the snapshot is packed.
CASE WHEN snapshot.json IS NULL THEN NULL ELSE (
SELECT max(CASE WHEN json_extract(item.value, '$.kind') = 'thinking'
                       AND json_type(item.value, '$.text') = 'text'
                       AND trim(json_extract(item.value, '$.text'), CAST(X'090A0B0C0D20C2A0E19A80E28080E28081E28082E28083E28084E28085E28086E28087E28088E28089E2808AE280A8E280A9E280AFE2819FE38080EFBBBF' AS TEXT)) <> ''
                    THEN 1 ELSE 0 END)
         + 2 * max(CASE WHEN json_extract(item.value, '$.kind') = 'reply'
                           AND json_type(item.value, '$.text') = 'text'
                           AND trim(json_extract(item.value, '$.text'), CAST(X'090A0B0C0D20C2A0E19A80E28080E28081E28082E28083E28084E28085E28086E28087E28088E28089E2808AE280A8E280A9E280AFE2819FE38080EFBBBF' AS TEXT)) <> ''
                        THEN 1 ELSE 0 END)
    FROM json_each(CASE WHEN json_valid(snapshot.json) THEN
        CASE WHEN json_extract(snapshot.json, '$.kind') = 'turnTrace'
                   AND json_type(snapshot.json, '$.items') = 'array'
             THEN snapshot.json ELSE '{"items":[]}' END
        ELSE '{"items":[]}' END, '$.items') item
    WHERE CASE WHEN item.type = 'object' THEN
        CASE json_extract(item.value, '$.kind')
            WHEN 'thinking' THEN json_type(item.value, '$.text') = 'text'
            WHEN 'reply' THEN json_type(item.value, '$.text') = 'text'
            WHEN 'status' THEN json_type(item.value, '$.text') = 'text'
            WHEN 'tool' THEN CASE
                WHEN json_type(item.value, '$.toolCall') = 'object' THEN
                    json_type(item.value, '$.toolCall.callId') = 'text'
                    AND json_type(item.value, '$.toolCall.toolName') = 'text'
                WHEN json_type(item.value, '$.tool_call') = 'object' THEN
                    json_type(item.value, '$.tool_call.callId') = 'text'
                    AND json_type(item.value, '$.tool_call.toolName') = 'text'
                ELSE 0 END
            WHEN 'skillSelection' THEN EXISTS (
                SELECT 1 FROM json_each(CASE
                    WHEN json_type(item.value, '$.skills') = 'array'
                    THEN json_extract(item.value, '$.skills') ELSE '[]' END) skill
                WHERE CASE WHEN skill.type = 'object' THEN
                    (json_type(skill.value, '$.id') = 'text'
                     AND trim(json_extract(skill.value, '$.id'), CAST(X'090A0B0C0D20C2A0E19A80E28080E28081E28082E28083E28084E28085E28086E28087E28088E28089E2808AE280A8E280A9E280AFE2819FE38080EFBBBF' AS TEXT)) <> '')
                    OR (json_type(skill.value, '$.name') = 'text'
                        AND trim(json_extract(skill.value, '$.name'), CAST(X'090A0B0C0D20C2A0E19A80E28080E28081E28082E28083E28084E28085E28086E28087E28088E28089E2808AE280A8E280A9E280AFE2819FE38080EFBBBF' AS TEXT)) <> '')
                    OR (json_type(skill.value, '$.displayName') = 'text'
                        AND trim(json_extract(skill.value, '$.displayName'), CAST(X'090A0B0C0D20C2A0E19A80E28080E28081E28082E28083E28084E28085E28086E28087E28088E28089E2808AE280A8E280A9E280AFE2819FE38080EFBBBF' AS TEXT)) <> '')
                ELSE 0 END
            )
            ELSE 0 END
        ELSE 0 END
) END
 END FROM snapshot) WHERE rowid=NEW.rowid;
          UPDATE privacy_chat_state SET guard=0 WHERE id=1;
        END;

CREATE TRIGGER privacy_chat_turn_trace_UPDATE AFTER UPDATE OF trace_json ON conversation_turns
        WHEN (SELECT guard FROM privacy_chat_state WHERE id=1)=0
          AND ((1) AND ((OLD.trace_json IS NOT NEW.trace_json) OR NOT COALESCE((1),0)))
        BEGIN
          UPDATE privacy_chat_state SET guard=1 WHERE id=1;
          UPDATE conversation_turns SET (trace_json,display_trace_flags)=(WITH snapshot AS MATERIALIZED (SELECT CASE WHEN (CASE WHEN OLD.trace_json IS NEW.trace_json THEN 1 ELSE nexa_snapshot_same_v1(OLD.trace_json,NEW.trace_json) END) AND COALESCE((1),0) THEN NULL ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'turn_trace',nexa_snapshot_json_v1(NEW.trace_json),NULL) END AS json) SELECT CASE WHEN (CASE WHEN OLD.trace_json IS NEW.trace_json THEN 1 ELSE nexa_snapshot_same_v1(OLD.trace_json,NEW.trace_json) END) AND COALESCE((1),0) THEN OLD.trace_json ELSE nexa_snapshot_pack_v1(snapshot.json) END, CASE WHEN (CASE WHEN OLD.trace_json IS NEW.trace_json THEN 1 ELSE nexa_snapshot_same_v1(OLD.trace_json,NEW.trace_json) END) AND COALESCE((1),0) THEN OLD.display_trace_flags ELSE -- Classify the privacy-projected text before the snapshot is packed.
CASE WHEN snapshot.json IS NULL THEN NULL ELSE (
SELECT max(CASE WHEN json_extract(item.value, '$.kind') = 'thinking'
                       AND json_type(item.value, '$.text') = 'text'
                       AND trim(json_extract(item.value, '$.text'), CAST(X'090A0B0C0D20C2A0E19A80E28080E28081E28082E28083E28084E28085E28086E28087E28088E28089E2808AE280A8E280A9E280AFE2819FE38080EFBBBF' AS TEXT)) <> ''
                    THEN 1 ELSE 0 END)
         + 2 * max(CASE WHEN json_extract(item.value, '$.kind') = 'reply'
                           AND json_type(item.value, '$.text') = 'text'
                           AND trim(json_extract(item.value, '$.text'), CAST(X'090A0B0C0D20C2A0E19A80E28080E28081E28082E28083E28084E28085E28086E28087E28088E28089E2808AE280A8E280A9E280AFE2819FE38080EFBBBF' AS TEXT)) <> ''
                        THEN 1 ELSE 0 END)
    FROM json_each(CASE WHEN json_valid(snapshot.json) THEN
        CASE WHEN json_extract(snapshot.json, '$.kind') = 'turnTrace'
                   AND json_type(snapshot.json, '$.items') = 'array'
             THEN snapshot.json ELSE '{"items":[]}' END
        ELSE '{"items":[]}' END, '$.items') item
    WHERE CASE WHEN item.type = 'object' THEN
        CASE json_extract(item.value, '$.kind')
            WHEN 'thinking' THEN json_type(item.value, '$.text') = 'text'
            WHEN 'reply' THEN json_type(item.value, '$.text') = 'text'
            WHEN 'status' THEN json_type(item.value, '$.text') = 'text'
            WHEN 'tool' THEN CASE
                WHEN json_type(item.value, '$.toolCall') = 'object' THEN
                    json_type(item.value, '$.toolCall.callId') = 'text'
                    AND json_type(item.value, '$.toolCall.toolName') = 'text'
                WHEN json_type(item.value, '$.tool_call') = 'object' THEN
                    json_type(item.value, '$.tool_call.callId') = 'text'
                    AND json_type(item.value, '$.tool_call.toolName') = 'text'
                ELSE 0 END
            WHEN 'skillSelection' THEN EXISTS (
                SELECT 1 FROM json_each(CASE
                    WHEN json_type(item.value, '$.skills') = 'array'
                    THEN json_extract(item.value, '$.skills') ELSE '[]' END) skill
                WHERE CASE WHEN skill.type = 'object' THEN
                    (json_type(skill.value, '$.id') = 'text'
                     AND trim(json_extract(skill.value, '$.id'), CAST(X'090A0B0C0D20C2A0E19A80E28080E28081E28082E28083E28084E28085E28086E28087E28088E28089E2808AE280A8E280A9E280AFE2819FE38080EFBBBF' AS TEXT)) <> '')
                    OR (json_type(skill.value, '$.name') = 'text'
                        AND trim(json_extract(skill.value, '$.name'), CAST(X'090A0B0C0D20C2A0E19A80E28080E28081E28082E28083E28084E28085E28086E28087E28088E28089E2808AE280A8E280A9E280AFE2819FE38080EFBBBF' AS TEXT)) <> '')
                    OR (json_type(skill.value, '$.displayName') = 'text'
                        AND trim(json_extract(skill.value, '$.displayName'), CAST(X'090A0B0C0D20C2A0E19A80E28080E28081E28082E28083E28084E28085E28086E28087E28088E28089E2808AE280A8E280A9E280AFE2819FE38080EFBBBF' AS TEXT)) <> '')
                ELSE 0 END
            )
            ELSE 0 END
        ELSE 0 END
) END
 END FROM snapshot) WHERE rowid=NEW.rowid;
          UPDATE privacy_chat_state SET guard=0 WHERE id=1;
        END;

CREATE TRIGGER privacy_chat_run_INSERT AFTER INSERT ON agent_task_runs
        WHEN (SELECT guard FROM privacy_chat_state WHERE id=1)=0
          AND (1)
        BEGIN
          UPDATE privacy_chat_state SET guard=1 WHERE id=1;
          UPDATE agent_task_runs SET summary=CASE WHEN 0 THEN NEW.summary ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'text',NEW.summary,NULL) END,error_message=CASE WHEN 0 THEN NEW.error_message ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'text',NEW.error_message,NULL) END,plan_json=CASE WHEN 0 THEN NEW.plan_json ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'json',NEW.plan_json,NULL) END,(artifacts_json,artifacts_preview_json)=(WITH snapshot AS MATERIALIZED (SELECT CASE WHEN 0 THEN NULL ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'json',nexa_snapshot_json_v1(NEW.artifacts_json),NULL) END AS json) SELECT CASE WHEN 0 THEN NEW.artifacts_json ELSE nexa_snapshot_pack_v1(snapshot.json) END, CASE WHEN 0 THEN NEW.artifacts_preview_json ELSE nexa_task_artifacts_preview_v1(snapshot.json) END FROM snapshot) WHERE rowid=NEW.rowid;
          UPDATE privacy_chat_state SET guard=0 WHERE id=1;
        END;

CREATE TRIGGER privacy_chat_run_UPDATE AFTER UPDATE OF summary,error_message,plan_json,artifacts_json ON agent_task_runs
        WHEN (SELECT guard FROM privacy_chat_state WHERE id=1)=0
          AND ((1) AND ((OLD.summary IS NOT NEW.summary OR OLD.error_message IS NOT NEW.error_message OR OLD.plan_json IS NOT NEW.plan_json OR OLD.artifacts_json IS NOT NEW.artifacts_json) OR NOT COALESCE((1),0)))
        BEGIN
          UPDATE privacy_chat_state SET guard=1 WHERE id=1;
          UPDATE agent_task_runs SET summary=CASE WHEN (OLD.summary IS NEW.summary) AND COALESCE((1),0) THEN NEW.summary ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'text',NEW.summary,NULL) END,error_message=CASE WHEN (OLD.error_message IS NEW.error_message) AND COALESCE((1),0) THEN NEW.error_message ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'text',NEW.error_message,NULL) END,plan_json=CASE WHEN (OLD.plan_json IS NEW.plan_json) AND COALESCE((1),0) THEN NEW.plan_json ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'json',NEW.plan_json,NULL) END,(artifacts_json,artifacts_preview_json)=(WITH snapshot AS MATERIALIZED (SELECT CASE WHEN (CASE WHEN OLD.artifacts_json IS NEW.artifacts_json THEN 1 ELSE nexa_snapshot_same_v1(OLD.artifacts_json,NEW.artifacts_json) END) AND COALESCE((1),0) THEN NULL ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'json',nexa_snapshot_json_v1(NEW.artifacts_json),NULL) END AS json) SELECT CASE WHEN (CASE WHEN OLD.artifacts_json IS NEW.artifacts_json THEN 1 ELSE nexa_snapshot_same_v1(OLD.artifacts_json,NEW.artifacts_json) END) AND COALESCE((1),0) THEN OLD.artifacts_json ELSE nexa_snapshot_pack_v1(snapshot.json) END, CASE WHEN (CASE WHEN OLD.artifacts_json IS NEW.artifacts_json THEN 1 ELSE nexa_snapshot_same_v1(OLD.artifacts_json,NEW.artifacts_json) END) AND COALESCE((1),0) THEN OLD.artifacts_preview_json ELSE nexa_task_artifacts_preview_v1(snapshot.json) END FROM snapshot) WHERE rowid=NEW.rowid;
          UPDATE privacy_chat_state SET guard=0 WHERE id=1;
        END;

CREATE TRIGGER privacy_chat_subtask_INSERT AFTER INSERT ON agent_subtask_runs
        WHEN (SELECT guard FROM privacy_chat_state WHERE id=1)=0
          AND (1)
        BEGIN
          UPDATE privacy_chat_state SET guard=1 WHERE id=1;
          UPDATE agent_subtask_runs SET input_json=CASE WHEN 0 THEN NEW.input_json ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'json',NEW.input_json,NULL) END,(output_json,output_preview_json)=(WITH snapshot AS MATERIALIZED (SELECT CASE WHEN 0 THEN NULL ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'json',NEW.output_json,NULL) END AS json) SELECT CASE WHEN 0 THEN NEW.output_json ELSE snapshot.json END, CASE WHEN 0 THEN NEW.output_preview_json ELSE nexa_subtask_output_preview_v1(snapshot.json) END FROM snapshot),error_message=CASE WHEN 0 THEN NEW.error_message ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'text',NEW.error_message,NULL) END WHERE rowid=NEW.rowid;
          UPDATE privacy_chat_state SET guard=0 WHERE id=1;
        END;

CREATE TRIGGER privacy_chat_subtask_UPDATE AFTER UPDATE OF input_json,output_json,error_message ON agent_subtask_runs
        WHEN (SELECT guard FROM privacy_chat_state WHERE id=1)=0
          AND ((1) AND ((OLD.input_json IS NOT NEW.input_json OR OLD.output_json IS NOT NEW.output_json OR OLD.error_message IS NOT NEW.error_message) OR NOT COALESCE((1),0)))
        BEGIN
          UPDATE privacy_chat_state SET guard=1 WHERE id=1;
          UPDATE agent_subtask_runs SET input_json=CASE WHEN (OLD.input_json IS NEW.input_json) AND COALESCE((1),0) THEN NEW.input_json ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'json',NEW.input_json,NULL) END,(output_json,output_preview_json)=(WITH snapshot AS MATERIALIZED (SELECT CASE WHEN (OLD.output_json IS NEW.output_json) AND COALESCE((1),0) THEN NULL ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'json',NEW.output_json,NULL) END AS json) SELECT CASE WHEN (OLD.output_json IS NEW.output_json) AND COALESCE((1),0) THEN NEW.output_json ELSE snapshot.json END, CASE WHEN (OLD.output_json IS NEW.output_json) AND COALESCE((1),0) THEN NEW.output_preview_json ELSE nexa_subtask_output_preview_v1(snapshot.json) END FROM snapshot),error_message=CASE WHEN (OLD.error_message IS NEW.error_message) AND COALESCE((1),0) THEN NEW.error_message ELSE nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'text',NEW.error_message,NULL) END WHERE rowid=NEW.rowid;
          UPDATE privacy_chat_state SET guard=0 WHERE id=1;
        END;

CREATE TRIGGER privacy_chat_provider_ledger_INSERT AFTER INSERT ON provider_turn_envelopes
        WHEN (SELECT guard FROM privacy_chat_state WHERE id=1)=0
          AND (1)
        BEGIN
          UPDATE privacy_chat_state SET guard=1 WHERE id=1;
          UPDATE provider_turn_envelopes SET (visible_content,provider_items_json,replay_payload_json,tool_calls_json,capture_status,raw_response_digest,privacy_fingerprint)=(WITH envelope AS MATERIALIZED (SELECT nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'json',json_object('turnItemId',NEW.turn_item_id,'sampleId',NEW.sample_id,'visibleContent',NEW.visible_content,'captureStatus',NEW.capture_status,'requestId',NEW.request_id,'responseId',NEW.response_id,'rawResponseDigest',NEW.raw_response_digest,'privacyFingerprint',NEW.privacy_fingerprint,'route',json_object('providerEndpointId',NEW.provider_endpoint_id,'providerFamily',NEW.provider_family,'apiStyle',NEW.api_style,'modelId',NEW.model_id,'reasoningProfileId',NEW.reasoning_profile_id,'reasoningProfileVersion',NEW.reasoning_profile_version,'replayPolicy',NEW.replay_policy),'providerItems',json(NEW.provider_items_json),'replayPayload',json(NEW.replay_payload_json),'toolCalls',json(NEW.tool_calls_json)),NULL) AS json) SELECT json_extract(envelope.json,'$.visibleContent'),json_extract(envelope.json,'$.providerItems'),json_extract(envelope.json,'$.replayPayload'),json_extract(envelope.json,'$.toolCalls'),json_extract(envelope.json,'$.captureStatus'),json_extract(envelope.json,'$.rawResponseDigest'),json_extract(envelope.json,'$.privacyFingerprint') FROM envelope) WHERE rowid=NEW.rowid;
          UPDATE privacy_chat_state SET guard=0 WHERE id=1;
        END;

CREATE TRIGGER privacy_chat_provider_ledger_UPDATE AFTER UPDATE OF visible_content,provider_items_json,replay_payload_json,tool_calls_json,capture_status,raw_response_digest,privacy_fingerprint ON provider_turn_envelopes
        WHEN (SELECT guard FROM privacy_chat_state WHERE id=1)=0
          AND (1)
        BEGIN
          UPDATE privacy_chat_state SET guard=1 WHERE id=1;
          UPDATE provider_turn_envelopes SET (visible_content,provider_items_json,replay_payload_json,tool_calls_json,capture_status,raw_response_digest,privacy_fingerprint)=(WITH envelope AS MATERIALIZED (SELECT nexa_chat_privacy_v1((SELECT nexa_chat_privacy_policy_v1(p.value,s.revision) FROM privacy_config p CROSS JOIN privacy_chat_state s WHERE p.key='privacy_config' AND s.id=1),'json',json_object('turnItemId',NEW.turn_item_id,'sampleId',NEW.sample_id,'visibleContent',NEW.visible_content,'captureStatus',NEW.capture_status,'requestId',NEW.request_id,'responseId',NEW.response_id,'rawResponseDigest',NEW.raw_response_digest,'privacyFingerprint',NEW.privacy_fingerprint,'route',json_object('providerEndpointId',NEW.provider_endpoint_id,'providerFamily',NEW.provider_family,'apiStyle',NEW.api_style,'modelId',NEW.model_id,'reasoningProfileId',NEW.reasoning_profile_id,'reasoningProfileVersion',NEW.reasoning_profile_version,'replayPolicy',NEW.replay_policy),'providerItems',json(NEW.provider_items_json),'replayPayload',json(NEW.replay_payload_json),'toolCalls',json(NEW.tool_calls_json)),NULL) AS json) SELECT json_extract(envelope.json,'$.visibleContent'),json_extract(envelope.json,'$.providerItems'),json_extract(envelope.json,'$.replayPayload'),json_extract(envelope.json,'$.toolCalls'),json_extract(envelope.json,'$.captureStatus'),json_extract(envelope.json,'$.rawResponseDigest'),json_extract(envelope.json,'$.privacyFingerprint') FROM envelope) WHERE rowid=NEW.rowid;
          UPDATE privacy_chat_state SET guard=0 WHERE id=1;
        END;
