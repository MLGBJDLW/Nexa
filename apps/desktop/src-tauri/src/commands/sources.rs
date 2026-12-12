use super::*;

pub(super) struct TrackedKnowledgeJob {
    db: Arc<Database>,
    app: AppHandle,
    id: String,
    finished: bool,
}

impl TrackedKnowledgeJob {
    pub(super) fn start(
        db: Arc<Database>,
        app: AppHandle,
        kind: &str,
        source_id: Option<&str>,
    ) -> Result<Self, String> {
        let job = db
            .start_knowledge_job(kind, source_id)
            .map_err(|error| error.to_string())?;
        emit_app_event(&app, "knowledge:job", &job);
        Ok(Self {
            db,
            app,
            id: job.id,
            finished: false,
        })
    }

    pub(super) fn reporter(&self) -> Arc<dyn Fn(serde_json::Value) + Send + Sync> {
        let (db, app, id) = (self.db.clone(), self.app.clone(), self.id.clone());
        Arc::new(move |progress| {
            match db.update_knowledge_job(&id, &progress) {
                Ok(Some(job)) => emit_app_event(&app, "knowledge:job", &job),
                Ok(None) => (), // The source may have been removed.
                Err(error) => warn!("Could not persist knowledge progress: {error}"),
            }
        })
    }

    pub(super) fn finish<T>(&mut self, result: &Result<T, String>) -> Result<(), String> {
        let job=self.db.finish_knowledge_job(&self.id,result.as_ref().err().map(String::as_str))
            .map_err(|error|format!("Could not persist knowledge completion; retry recovery after storage is available: {error}"))?;
        if let Some(job) = job {
            emit_app_event(&self.app, "knowledge:job", &job);
        }
        self.finished = true;
        Ok(())
    }
}

impl Drop for TrackedKnowledgeJob {
    fn drop(&mut self) {
        if !self.finished {
            if let Err(error) = self.finish::<()>(&Err("runtime_interrupted".into())) {
                warn!("Knowledge completion still needs recovery: {error}");
            }
        }
    }
}

#[tauri::command]
pub async fn list_knowledge_jobs(
    state: tauri::State<'_, AppState>,
) -> Result<Vec<nexa_core::knowledge_jobs::KnowledgeJob>, String> {
    state
        .db_executor
        .read(|db| db.list_knowledge_jobs())
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn get_source_index_health(
    state: tauri::State<'_, AppState>,
) -> Result<Vec<nexa_core::index::SourceIndexHealth>, String> {
    state
        .db_executor
        .read(|db| db.source_index_health())
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

// ── Source Commands ──────────────────────────────────────────────────────

#[tauri::command]
pub fn add_source(
    state: tauri::State<'_, AppState>,
    kind: String,
    root_path: String,
    include_globs: Vec<String>,
    exclude_globs: Vec<String>,
) -> Result<Source, String> {
    // `kind` is accepted for API compatibility; the core crate currently
    // hardcodes "local_folder" for all sources.
    let _ = kind;
    let input = CreateSourceInput {
        root_path,
        include_globs,
        exclude_globs,
        watch_enabled: false,
    };
    state.db.add_source(input).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn list_sources(state: tauri::State<'_, AppState>) -> Result<Vec<Source>, String> {
    state
        .db_executor
        .read(move |db| db.list_sources())
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn get_source(
    state: tauri::State<'_, AppState>,
    source_id: String,
) -> Result<Source, String> {
    state
        .db_executor
        .read(move |db| db.get_source(&source_id))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn list_source_tree_cmd(
    state: tauri::State<'_, AppState>,
    source_id: String,
    relative_path: Option<String>,
    depth: Option<usize>,
    limit: Option<usize>,
) -> Result<SourceTree, String> {
    let db = state.db_executor.read_handle();
    tokio::task::spawn_blocking(move || {
        nexa_core::source_tree::list_source_tree(
            &db,
            &source_id,
            relative_path.as_deref(),
            depth,
            limit,
        )
        .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn update_source(
    state: tauri::State<'_, AppState>,
    watcher_state: tauri::State<'_, WatcherState>,
    source_id: String,
    root_path: Option<String>,
    include_globs: Option<Vec<String>>,
    exclude_globs: Option<Vec<String>>,
    watch_enabled: Option<bool>,
) -> Result<Source, String> {
    let previous = state.db.get_source(&source_id).map_err(|e| e.to_string())?;
    let input = UpdateSourceInput {
        root_path,
        include_globs,
        exclude_globs,
        watch_enabled,
    };
    let updated = state
        .db
        .update_source(&source_id, input)
        .map_err(|e| e.to_string())?;
    watcher_state.revision.fetch_add(1, Ordering::AcqRel);

    let root_changed = previous.root_path != updated.root_path;
    let watch_changed = previous.watch_enabled != updated.watch_enabled;
    if root_changed || watch_changed {
        let was_watched = {
            let mut watched = watcher_state.watched.lock().map_err(|e| e.to_string())?;
            watched.remove(&source_id).is_some()
        };
        if was_watched {
            let mut watcher = watcher_state.watcher.lock().map_err(|e| e.to_string())?;
            let _ = watcher.unwatch(std::path::Path::new(&previous.root_path));
        }
        if updated.watch_enabled {
            {
                let mut watcher = watcher_state.watcher.lock().map_err(|e| e.to_string())?;
                watcher
                    .watch(std::path::Path::new(&updated.root_path))
                    .map_err(|e| e.to_string())?;
            }
            let mut watched = watcher_state.watched.lock().map_err(|e| e.to_string())?;
            watched.insert(source_id.clone(), updated.root_path.clone());
        }
    }

    Ok(updated)
}

#[tauri::command]
pub fn delete_source(
    app_handle: AppHandle,
    state: tauri::State<'_, AppState>,
    watcher_state: tauri::State<'_, WatcherState>,
    source_id: String,
) -> Result<(), String> {
    let previous = state.db.get_source(&source_id).map_err(|e| e.to_string())?;
    state
        .db
        .delete_source(&source_id)
        .map_err(|e| e.to_string())?;
    emit_app_event(&app_handle, "knowledge:source-removed", &source_id);
    watcher_state.revision.fetch_add(1, Ordering::AcqRel);

    let was_watched = {
        let mut watched = watcher_state.watched.lock().map_err(|e| e.to_string())?;
        watched.remove(&source_id).is_some()
    };
    if was_watched {
        let mut watcher = watcher_state.watcher.lock().map_err(|e| e.to_string())?;
        let _ = watcher.unwatch(std::path::Path::new(&previous.root_path));
    }
    Ok(())
}

// ── Ingest Commands ─────────────────────────────────────────────────────

#[tauri::command]
pub async fn scan_source(
    state: tauri::State<'_, AppState>,
    app_handle: AppHandle,
    source_id: String,
) -> Result<IngestResult, String> {
    let db = state.db.clone();
    let scan_lock = state.scan_lock.clone();
    let sid = source_id.clone();
    let progress_handle = app_handle.clone();
    let mut job =
        TrackedKnowledgeJob::start(db.clone(), app_handle.clone(), "scan", Some(&source_id))?;
    let report = job.reporter();
    let result = tokio::task::spawn_blocking(move || {
        let _lock = scan_lock.lock().unwrap_or_else(|error| error.into_inner());
        let result = ingest::scan_source_with_progress(&db, &sid, |progress| {
            emit_app_event(&progress_handle, "source:scan-progress", &progress);
            report(serde_json::json!(progress));
        })
        .map_err(|e| e.to_string());
        job.finish(&result)?;
        result
    })
    .await
    .map_err(|e| e.to_string())??;

    emit_file_changed_after_scan(&app_handle, &result);

    Ok(result)
}

#[tauri::command]
pub async fn scan_all_sources(
    state: tauri::State<'_, AppState>,
    app_handle: AppHandle,
) -> Result<Vec<IngestResult>, String> {
    let db = state.db.clone();
    let scan_lock = state.scan_lock.clone();
    let progress_handle = app_handle.clone();
    let mut job = TrackedKnowledgeJob::start(db.clone(), app_handle.clone(), "scan-all", None)?;
    let report = job.reporter();
    let results = tokio::task::spawn_blocking(move || {
        let result = (|| {
            let _lock = scan_lock.lock().unwrap_or_else(|error| error.into_inner());
            let sources = db.list_sources().map_err(|e| e.to_string())?;
            let source_count = sources.len();
            let mut results = Vec::with_capacity(source_count);
            for (i, source) in sources.iter().enumerate() {
                let ah = progress_handle.clone();
                let sid = source.id.clone();
                let report = report.clone();
                let result = ingest::scan_source_with_progress(&db, &source.id, move |progress| {
                    let batch = BatchProgress {
                        operation: "scan-all".into(),
                        source_index: i + 1,
                        source_count,
                        source_id: sid.clone(),
                        phase: progress.phase.clone(),
                        current: progress.current,
                        total: progress.total,
                        current_file: progress.current_file.clone(),
                        embedding: progress.embedding.clone(),
                    };
                    report(serde_json::json!(batch));
                    emit_app_event(&ah, "batch:scan-progress", &batch);
                })
                .map_err(|e| e.to_string())?;
                results.push(result);
            }
            Ok::<_, String>(results)
        })();
        job.finish(&result)?;
        result
    })
    .await
    .map_err(|e| e.to_string())??;

    for result in &results {
        emit_file_changed_after_scan(&app_handle, result);
    }

    Ok(results)
}

fn emit_file_changed_after_scan(app_handle: &AppHandle, result: &IngestResult) {
    if result.files_added == 0 && result.files_updated == 0 && result.files_purged == 0 {
        return;
    }

    emit_app_event(
        app_handle,
        "file-changed",
        &serde_json::json!({
            "sourceId": result.source_id,
            "filesAdded": result.files_added,
            "filesUpdated": result.files_updated,
            "filesRemoved": result.files_purged,
        }),
    );
}

// ── Search Commands ─────────────────────────────────────────────────────

#[tauri::command]
pub async fn search(
    state: tauri::State<'_, AppState>,
    query_text: String,
    filters: Option<SearchFilters>,
    limit: Option<u32>,
    offset: Option<u32>,
) -> Result<SearchResult, String> {
    let query = SearchQuery {
        text: query_text,
        filters: filters.unwrap_or_default(),
        limit: limit.unwrap_or(0),
        offset: offset.unwrap_or(0),
    };
    let db = state.db_executor.read_handle();
    let (result, text) = tokio::task::spawn_blocking(move || {
        search::search(&db, &query).map(|result| (result, query.text))
    })
    .await
    .map_err(|error| error.to_string())?
    .map_err(|error| error.to_string())?;
    let matches = result.total_matches as i32;
    let elapsed = result.search_time_ms as i64;
    let _ = state
        .db_executor
        .write(move |db| db.log_query(&text, matches, elapsed))
        .await;

    Ok(result)
}

#[tauri::command]
pub async fn get_evidence_card(
    state: tauri::State<'_, AppState>,
    chunk_id: String,
) -> Result<EvidenceCard, String> {
    state
        .db_executor
        .read(move |db| search::get_evidence_card(db, &chunk_id))
        .await
        .map(|execution| execution.value)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn resolve_evidence_ref(
    state: tauri::State<'_, AppState>,
    reference: nexa_core::evidence::EvidenceRef,
) -> Result<EvidenceCard, String> {
    state
        .db_executor
        .read(move |db| search::resolve_evidence_ref(db, &reference))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn get_evidence_context(
    state: tauri::State<'_, AppState>,
    reference: nexa_core::evidence::EvidenceRef,
) -> Result<nexa_core::evidence::EvidenceContext, String> {
    state
        .db_executor
        .read(move |db| nexa_core::evidence::context(db, &reference, 2))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn get_document_outline(
    state: tauri::State<'_, AppState>,
    reference: nexa_core::evidence::EvidenceRef,
    after_index: Option<i64>,
) -> Result<nexa_core::evidence::DocumentOutline, String> {
    state
        .db_executor
        .read(move |db| nexa_core::evidence::outline(db, &reference, after_index))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn get_evidence_cards(
    state: tauri::State<'_, AppState>,
    chunk_ids: Vec<String>,
) -> Result<Vec<EvidenceCard>, String> {
    state
        .db_executor
        .read(move |db| search::get_evidence_cards(db, &chunk_ids))
        .await
        .map(|execution| execution.value)
        .map_err(|e| e.to_string())
}

// ── Index Commands ──────────────────────────────────────────────────────

#[tauri::command]
pub async fn get_index_stats(state: tauri::State<'_, AppState>) -> Result<IndexStats, String> {
    state
        .db_executor
        .read(move |db| db.get_index_stats())
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn get_database_storage_stats_cmd(
    state: tauri::State<'_, AppState>,
) -> Result<nexa_core::db::DatabaseStorageStats, String> {
    state
        .db_executor
        .read(|db| db.storage_stats())
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub fn set_storage_report_access_cmd(state: tauri::State<'_, AppState>, allowed: bool) {
    state.db.set_storage_report_access(allowed);
}

#[tauri::command]
pub async fn optimize_local_storage_cmd(
    state: tauri::State<'_, AppState>,
    live: tauri::State<'_, LiveState>,
) -> Result<nexa_core::storage_optimization::StorageOptimization, String> {
    let db = state.db.clone();
    let work = state.background_work.clone();
    let manager = live.manager.clone();
    tokio::task::spawn_blocking(move || {
        db.optimize_local_storage(move || work.foreground_idle() && manager.is_idle())
            .map_err(|err| err.to_string())
    })
    .await
    .map_err(|err| err.to_string())?
}

#[tauri::command]
pub async fn get_storage_usage_cmd(
    state: tauri::State<'_, AppState>,
) -> Result<nexa_core::storage_usage::StorageUsage, String> {
    let (database_path, model_paths) = state
        .db_executor
        .read(|db| {
            let config = db.load_app_config()?;
            Ok((
                db.db_path().map(Path::to_path_buf),
                nexa_core::local_storage::ManagedModelPaths::new(
                    Some(&config.local_model_root),
                    &nexa_core::embed::LocalEmbeddingModel::default(),
                )?,
            ))
        })
        .await
        .map_err(|error| error.to_string())?
        .value;
    let extension_root = state.user_extensions.root().to_path_buf();
    let db = state.db.clone();
    tokio::task::spawn_blocking(move || {
        // dbstat can walk a large database. Run it on its own query-only
        // connection instead of holding up the shared model/chat read lane.
        let mut usage = db.storage_usage().map_err(|error| error.to_string())?;
        let mut roots = vec![
            (extension_root, "extensions"),
            (PathBuf::from(model_paths.root), "models"),
            (PathBuf::from(model_paths.embedding), "models"),
            (PathBuf::from(model_paths.ocr), "models"),
            (PathBuf::from(model_paths.whisper), "models"),
        ];
        if let Some(root) = database_path.as_ref().and_then(|path| path.parent()) {
            roots.push((root.to_path_buf(), "files"));
            for folder in ["cache", "logs", "browser-profiles", "runtime"] {
                roots.push((
                    root.join(folder),
                    match folder {
                        "cache" => "cache",
                        "logs" => "logs",
                        _ => "runtime",
                    },
                ));
            }
            roots.push((root.join("models"), "models"));
        }
        nexa_core::storage_usage::add_files(&mut usage, &roots, database_path.as_deref());
        Ok(db.remember_storage_report(usage))
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn rebuild_index(
    state: tauri::State<'_, AppState>,
    app_handle: AppHandle,
) -> Result<(), String> {
    let db = state.db.clone();
    tokio::task::spawn_blocking(move || {
        emit_app_event(
            &app_handle,
            "batch:fts-progress",
            &FtsProgress {
                operation: "rebuild-fts".to_string(),
                phase: "running".to_string(),
            },
        );
        let result = db.rebuild_fts_index().map_err(|e| e.to_string());
        emit_app_event(
            &app_handle,
            "batch:fts-progress",
            &FtsProgress {
                operation: "rebuild-fts".to_string(),
                phase: "complete".to_string(),
            },
        );
        result
    })
    .await
    .map_err(|e| e.to_string())?
}

// ── Playbook Commands ───────────────────────────────────────────────────

#[tauri::command]
pub async fn create_playbook(
    state: tauri::State<'_, AppState>,
    title: String,
    description: String,
    query_text: String,
) -> Result<Playbook, String> {
    state
        .db_executor
        .write(move |db| db.create_playbook(&title, &description, &query_text))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn list_playbooks(state: tauri::State<'_, AppState>) -> Result<Vec<Playbook>, String> {
    state
        .db_executor
        .read(move |db| db.list_playbooks())
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn get_playbook(
    state: tauri::State<'_, AppState>,
    playbook_id: String,
) -> Result<Playbook, String> {
    state
        .db_executor
        .read(move |db| db.get_playbook(&playbook_id))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn update_playbook(
    state: tauri::State<'_, AppState>,
    playbook_id: String,
    title: String,
    description: String,
) -> Result<Playbook, String> {
    state
        .db_executor
        .write(move |db| db.update_playbook(&playbook_id, &title, &description))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn delete_playbook(
    state: tauri::State<'_, AppState>,
    playbook_id: String,
) -> Result<(), String> {
    state
        .db_executor
        .write(move |db| db.delete_playbook(&playbook_id))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

// ── Citation Commands ───────────────────────────────────────────────────

#[tauri::command]
pub async fn add_citation(
    state: tauri::State<'_, AppState>,
    playbook_id: String,
    chunk_id: String,
    note: String,
    sort_order: u32,
) -> Result<PlaybookCitation, String> {
    state
        .db_executor
        .write(move |db| db.add_citation(&playbook_id, &chunk_id, &note, sort_order))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn list_citations(
    state: tauri::State<'_, AppState>,
    playbook_id: String,
) -> Result<Vec<PlaybookCitation>, String> {
    state
        .db_executor
        .read(move |db| db.list_citations(&playbook_id))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn remove_citation(
    state: tauri::State<'_, AppState>,
    citation_id: String,
) -> Result<(), String> {
    state
        .db_executor
        .write(move |db| db.remove_citation(&citation_id))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

// ── Query Log Commands ──────────────────────────────────────────────────

#[tauri::command]
pub async fn get_recent_queries(
    state: tauri::State<'_, AppState>,
    limit: Option<u32>,
) -> Result<Vec<QueryLog>, String> {
    state
        .db_executor
        .read(move |db| db.get_recent_queries(limit.unwrap_or(20)))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn clear_recent_queries(state: tauri::State<'_, AppState>) -> Result<(), String> {
    state
        .db_executor
        .write(move |db| db.clear_query_logs())
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

// ── Hybrid Search Commands ──────────────────────────────────────────────

#[tauri::command]
pub async fn hybrid_search(
    state: tauri::State<'_, AppState>,
    query_text: String,
    filters: Option<SearchFilters>,
    limit: Option<u32>,
    offset: Option<u32>,
) -> Result<SearchResult, String> {
    let query = SearchQuery {
        text: query_text,
        filters: filters.unwrap_or_default(),
        limit: limit.unwrap_or(0),
        offset: offset.unwrap_or(0),
    };
    let db = state.db_executor.read_handle();
    tokio::task::spawn_blocking(move || search::hybrid_search(&db, &query))
        .await
        .map_err(|error| error.to_string())?
        .map_err(|error| error.to_string())
}

// ── Embedding Commands ──────────────────────────────────────────────────

#[tauri::command]
pub async fn embed_source(
    state: tauri::State<'_, AppState>,
    app_handle: AppHandle,
    source_id: String,
) -> Result<EmbedResult, String> {
    let db = state.db.clone();
    let sid = source_id.clone();
    let scan_lock = state.scan_lock.clone();
    let mut job =
        TrackedKnowledgeJob::start(db.clone(), app_handle.clone(), "embed", Some(&source_id))?;
    let report = job.reporter();
    let progress: Arc<dyn Fn(ingest::ScanProgress) + Send + Sync> = Arc::new(move |progress| {
        report(serde_json::json!(progress));
        emit_app_event(&app_handle, "source:scan-progress", &progress);
    });
    let control = state
        .background_work
        .cooperative_embedding_control(Some(progress));
    tokio::task::spawn_blocking(move || {
        let _scan_guard = scan_lock.lock().unwrap_or_else(|error| error.into_inner());
        let result = nexa_core::embedding_job::run_source(
            &db,
            &sid,
            nexa_core::embedding_job::EmbeddingJobLimits::default(),
            &control,
        )
        .map_err(|error| error.to_string());
        job.finish(&result)?;
        result
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn rebuild_embeddings(
    state: tauri::State<'_, AppState>,
    app_handle: AppHandle,
) -> Result<EmbedResult, String> {
    let db = state.db.clone();
    let scan_lock = state.scan_lock.clone();
    let mut job =
        TrackedKnowledgeJob::start(db.clone(), app_handle.clone(), "rebuild-embeddings", None)?;
    let report = job.reporter();
    let progress: Arc<dyn Fn(ingest::ScanProgress) + Send + Sync> = Arc::new(move |progress| {
        report(serde_json::json!(progress));
        emit_app_event(&app_handle, "batch:rebuild-progress", &progress);
    });
    let control = state
        .background_work
        .cooperative_embedding_control(Some(progress));
    tokio::task::spawn_blocking(move || {
        let _scan_guard = scan_lock.lock().unwrap_or_else(|error| error.into_inner());
        let result = nexa_core::embedding_job::rebuild_all(
            &db,
            nexa_core::embedding_job::EmbeddingJobLimits::default(),
            &control,
        )
        .map_err(|error| error.to_string());
        job.finish(&result)?;
        result
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())
}

// ── Feedback Commands ───────────────────────────────────────────────────

#[tauri::command]
pub async fn add_feedback(
    state: tauri::State<'_, AppState>,
    chunk_id: String,
    query_text: String,
    action: String,
) -> Result<Feedback, String> {
    let feedback_action = match action.as_str() {
        "upvote" => FeedbackAction::Upvote,
        "downvote" => FeedbackAction::Downvote,
        "pin" => FeedbackAction::Pin,
        other => return Err(format!("Invalid feedback action: {other}")),
    };
    state
        .db_executor
        .write(move |db| db.add_feedback(&chunk_id, &query_text, feedback_action))
        .await
        .map(|execution| execution.value)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_feedback_for_query(
    state: tauri::State<'_, AppState>,
    query_text: String,
) -> Result<Vec<Feedback>, String> {
    state
        .db_executor
        .read(move |db| db.get_feedback_for_query(&query_text))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn delete_feedback(
    state: tauri::State<'_, AppState>,
    feedback_id: String,
) -> Result<(), String> {
    state
        .db_executor
        .write(move |db| db.delete_feedback(&feedback_id))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

// ── Message-Level Feedback (learning loop) ─────────────────────────────

/// Persist thumbs up/down on a specific assistant message, and on upvote
/// capture a distilled (user_query → response) "learned success" whose
/// embedding is computed in the background.
///
/// `rating` semantics: `+1` = upvote, `-1` = downvote, `0` = clear.
#[tauri::command]
pub async fn set_message_feedback_cmd(
    state: tauri::State<'_, AppState>,
    message_id: String,
    conversation_id: String,
    rating: i32,
    note: Option<String>,
) -> Result<nexa_core::learning::MessageFeedback, String> {
    // Both the write and its optional learning reads can wait for storage
    // maintenance. Keep that wait off the Tauri event loop.
    let db = state.db.clone();
    tokio::task::spawn_blocking(move || {
        let fb = db
            .set_message_feedback(&message_id, &conversation_id, rating, note.as_deref())
            .map_err(|e| e.to_string())?;
        if rating > 0 {
            if let Err(err) = spawn_learned_success_capture(db, message_id) {
                warn!("Failed to capture learned success: {err}");
            }
        }
        Ok(fb)
    })
    .await
    .map_err(|err| err.to_string())?
}

/// Create the learned-success row synchronously, then fire-and-forget a
/// background task that (a) optionally LLM-distills the response via the
/// configured summarization provider/model and (b) populates the embedding.
fn spawn_learned_success_capture(
    db: Arc<Database>,
    assistant_message_id: String,
) -> Result<(), String> {
    // Resolve the (user_query, response) pair on the caller thread so we
    // can fail fast if the message disappeared.
    let assistant = db
        .get_message_role_and_content(&assistant_message_id)
        .map_err(|e| e.to_string())?;
    let Some((role, response_content)) = assistant else {
        return Ok(());
    };
    if role != "assistant" {
        return Ok(());
    }

    let Some((_, user_content)) = db
        .find_preceding_user_message(&assistant_message_id)
        .map_err(|e| e.to_string())?
    else {
        // Orphan assistant message — nothing to learn from.
        return Ok(());
    };

    if user_content.trim().is_empty() || response_content.trim().is_empty() {
        return Ok(());
    }

    // Try to build a dedicated summarization provider from the default
    // agent config. Falls back to char-truncation distillation if the
    // config is missing or the provider can't be constructed.
    let (summ_provider, summ_model, summ_provider_type): (
        Option<Box<dyn nexa_core::llm::LlmProvider>>,
        Option<String>,
        Option<ProviderType>,
    ) = match db.get_default_agent_config() {
        Ok(Some(db_config)) => {
            if let Some(ref summ_provider_name) = db_config.summarization_provider {
                let provider_type =
                    provider_type_for_parts(summ_provider_name, db_config.base_url.as_deref());
                let summ_config = ProviderConfig {
                    provider_type,
                    api_key: Some(db_config.api_key.clone()),
                    base_url: db_config.base_url.clone(),
                    org_id: None,
                    timeout_secs: None,
                    streaming: db_config.provider_streaming,
                };
                match create_provider(summ_config) {
                    Ok(p) => {
                        let model = db_config
                            .summarization_model
                            .clone()
                            .unwrap_or_else(|| db_config.model.clone());
                        (Some(p), Some(model), Some(provider_type))
                    }
                    Err(e) => {
                        warn!(
                            "learned_success: summarization provider unavailable ({e}); using char truncation"
                        );
                        (None, None, None)
                    }
                }
            } else {
                (None, None, None)
            }
        }
        Ok(None) => (None, None, None),
        Err(e) => {
            warn!("learned_success: failed to load agent config ({e}); using char truncation");
            (None, None, None)
        }
    };

    let assistant_message_id_bg = assistant_message_id.clone();
    let user_content_for_embed = nexa_core::learning::distill_text(
        &user_content,
        nexa_core::learning::LEARNED_TEXT_MAX_CHARS,
    );
    let db_bg = db.clone();

    // Fire-and-forget: LLM distillation + insert + embedding computation.
    tokio::spawn(async move {
        let row_id = match nexa_core::learning::insert_learned_success_with_llm(
            &db_bg,
            &user_content,
            &response_content,
            &assistant_message_id_bg,
            summ_provider.as_deref(),
            summ_model.as_deref(),
            summ_provider_type,
        )
        .await
        {
            Ok(id) => id,
            Err(e) => {
                warn!("learned_success insert failed: {e}");
                return;
            }
        };

        match db_bg.runtime_embedder_config() {
            Ok(cfg) => match nexa_core::embed::create_embedder(&cfg) {
                Ok(embedder) => {
                    if embedder.dimensions() == 0 {
                        return;
                    }
                    match embedder.embed(&user_content_for_embed) {
                        Ok(vec) if !vec.iter().all(|&v| v == 0.0) => {
                            if let Err(e) = db_bg.update_learned_success_embedding(&row_id, &vec) {
                                warn!("learned_success embedding update failed: {e}");
                            }
                        }
                        Ok(_) => {}
                        Err(e) => warn!("learned_success embedding compute failed: {e}"),
                    }
                }
                Err(e) => warn!("learned_success embedder create failed: {e}"),
            },
            Err(e) => warn!("learned_success embedder config load failed: {e}"),
        }
    });

    Ok(())
}

#[tauri::command]
pub async fn get_message_feedback_cmd(
    state: tauri::State<'_, AppState>,
    message_id: String,
) -> Result<Option<nexa_core::learning::MessageFeedback>, String> {
    state
        .db_executor
        .read(move |db| db.get_message_feedback(&message_id))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

// ── Privacy Commands ────────────────────────────────────────────────────

#[tauri::command]
pub async fn get_privacy_config(
    state: tauri::State<'_, AppState>,
) -> Result<PrivacyConfig, String> {
    state
        .db_executor
        .read(move |db| db.load_privacy_config())
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn save_privacy_config(
    state: tauri::State<'_, AppState>,
    app_handle: AppHandle,
    config: PrivacyConfig,
) -> Result<(), String> {
    let (changed, revision) = state
        .db_executor
        .write(move |db| {
            let before = db.privacy_revision()?;
            db.save_privacy_config(&config)?;
            let revision = db.privacy_revision()?;
            Ok((before != revision, revision))
        })
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())?;
    // Idle ACP sessions retain provider-owned hidden history. A completed old
    // connection must not survive a policy update or an A -> B -> A transition.
    if changed {
        crate::agent_runtime::acp::shutdown();
        emit_app_event(
            &app_handle,
            "privacy:revoked",
            &serde_json::json!({"revision":revision}),
        );
    }
    Ok(())
}

// ── Index Commands (extra) ──────────────────────────────────────────────

#[tauri::command]
pub async fn optimize_fts_index(
    state: tauri::State<'_, AppState>,
    app_handle: AppHandle,
) -> Result<(), String> {
    let db = state.db.clone();
    tokio::task::spawn_blocking(move || {
        emit_app_event(
            &app_handle,
            "batch:fts-progress",
            &FtsProgress {
                operation: "optimize-fts".to_string(),
                phase: "running".to_string(),
            },
        );
        let result = db.optimize_fts_index().map_err(|e| e.to_string());
        emit_app_event(
            &app_handle,
            "batch:fts-progress",
            &FtsProgress {
                operation: "optimize-fts".to_string(),
                phase: "complete".to_string(),
            },
        );
        result
    })
    .await
    .map_err(|e| e.to_string())?
}

// ── Citation Commands (extra) ───────────────────────────────────────────

#[tauri::command]
pub async fn update_citation_note(
    state: tauri::State<'_, AppState>,
    citation_id: String,
    note: String,
) -> Result<(), String> {
    state
        .db_executor
        .write(move |db| db.update_citation_note(&citation_id, &note))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn reorder_citations(
    state: tauri::State<'_, AppState>,
    playbook_id: String,
    citation_ids: Vec<String>,
) -> Result<(), String> {
    state
        .db_executor
        .write(move |db| db.reorder_citations(&playbook_id, &citation_ids))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

// ── Embedder Config Commands ───────────────────────────────────────────

#[tauri::command]
pub async fn get_embedder_config_cmd(
    state: tauri::State<'_, AppState>,
) -> Result<EmbedderConfig, String> {
    state
        .db_executor
        .read(move |db| db.get_embedder_config())
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn get_vector_store_config_cmd(
    state: tauri::State<'_, AppState>,
) -> Result<nexa_core::vector_store::VectorStoreConfig, String> {
    state
        .db_executor
        .read(|db| db.vector_store_config())
        .await
        .map(|r| r.value)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn save_vector_store_config_cmd(
    state: tauri::State<'_, AppState>,
    config: nexa_core::vector_store::VectorStoreConfig,
) -> Result<(), String> {
    state
        .db_executor
        .write(move |db| db.save_vector_store_config(&config))
        .await
        .map(|r| r.value)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_vector_store_status_cmd(
    state: tauri::State<'_, AppState>,
) -> Result<nexa_core::vector_store::VectorSyncStatus, String> {
    state
        .db_executor
        .read(|db| db.vector_sync_status())
        .await
        .map(|r| r.value)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn test_vector_store_connection_cmd(
    state: tauri::State<'_, AppState>,
    config: nexa_core::vector_store::VectorStoreConfig,
) -> Result<(), String> {
    let db = state.db.clone();
    tokio::task::spawn_blocking(move || nexa_core::vector_store::test_connection(&db, &config))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn sync_vector_store_cmd(
    state: tauri::State<'_, AppState>,
) -> Result<nexa_core::vector_store::VectorSyncReport, String> {
    nexa_core::vector_store::resume_sync();
    let db = state.db.clone();
    tokio::task::spawn_blocking(move || nexa_core::vector_store::sync_vectors(&db, 4096))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn cancel_vector_store_sync_cmd() {
    nexa_core::vector_store::cancel_sync();
}

#[tauri::command]
pub async fn get_embedding_index_status_cmd(
    state: tauri::State<'_, AppState>,
    config: EmbedderConfig,
) -> Result<nexa_core::embed::EmbeddingIndexStatus, String> {
    state
        .db_executor
        .read(move |db| db.embedding_index_status(&config))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn save_embedder_config_cmd(
    state: tauri::State<'_, AppState>,
    config: EmbedderConfig,
) -> Result<(), String> {
    state
        .db_executor
        .write(move |db| db.save_embedder_config(&config))
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn test_api_connection_cmd(
    state: tauri::State<'_, AppState>,
    connection_id: Option<String>,
    api_key: String,
    base_url: String,
    model: String,
    dimensions: u32,
) -> Result<bool, String> {
    let mut config = EmbedderConfig {
        provider: "api".into(),
        connection_id,
        api_key,
        api_base_url: base_url,
        ..Default::default()
    };
    let db = state.db.clone();
    tokio::task::spawn_blocking(move || {
        db.resolve_embedder_credential(&mut config)?;
        nexa_core::embed::test_api_connection(
            &config.api_key,
            &config.api_base_url,
            &model,
            dimensions,
        )
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn check_local_model_cmd(
    local_model: Option<String>,
    model_path: Option<String>,
) -> Result<bool, String> {
    tokio::task::spawn_blocking(move || {
        let model = local_model
            .map(|s| LocalEmbeddingModel::from_config_str(&s))
            .unwrap_or_default();
        nexa_core::embed::check_local_model_exists_for(model_path.as_deref(), &model)
    })
    .await
    .map_err(|e| format!("spawn_blocking: {e}"))
}

#[tauri::command]
pub async fn download_local_model_cmd(
    app_handle: AppHandle,
    state: tauri::State<'_, AppState>,
    local_model: Option<String>,
    model_path: Option<String>,
    cancel_flag: tauri::State<'_, DownloadCancelFlag>,
) -> Result<(), String> {
    let cancel = cancel_flag.0.clone();
    let app_cfg = state.db.load_app_config().map_err(|e| e.to_string())?;
    let hf_mirror_base = app_cfg.hf_mirror_base_url.clone();
    cancel.store(false, Ordering::Relaxed);
    tokio::task::spawn_blocking(move || {
        let model = local_model
            .map(|s| LocalEmbeddingModel::from_config_str(&s))
            .unwrap_or_default();
        nexa_core::embed::download_local_model_for_with_progress(
            model_path.as_deref(),
            &model,
            &hf_mirror_base,
            |progress| {
                emit_app_event(&app_handle, "model:download-progress", &progress);
            },
            &cancel,
        )
        .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| format!("spawn_blocking: {e}"))?
}

#[tauri::command]
pub fn cancel_model_download_cmd(
    cancel_flag: tauri::State<'_, DownloadCancelFlag>,
) -> Result<(), String> {
    cancel_flag.0.store(true, Ordering::Relaxed);
    Ok(())
}

#[tauri::command]
pub async fn delete_local_model_cmd(
    local_model: Option<String>,
    model_path: Option<String>,
) -> Result<(), String> {
    tokio::task::spawn_blocking(move || {
        let model = local_model
            .map(|s| LocalEmbeddingModel::from_config_str(&s))
            .unwrap_or_default();
        nexa_core::embed::delete_local_model_for(model_path.as_deref(), &model)
            .map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn get_knowledge_services_config(
    state: tauri::State<'_, AppState>,
) -> Result<nexa_core::knowledge_services::KnowledgeServicesConfig, String> {
    state
        .db_executor
        .read(|db| db.knowledge_services_config())
        .await
        .map(|result| result.value)
        .map_err(|error| error.to_string())
}
#[tauri::command]
pub async fn save_knowledge_services_config(
    state: tauri::State<'_, AppState>,
    config: nexa_core::knowledge_services::KnowledgeServicesConfig,
) -> Result<(), String> {
    state
        .db_executor
        .write(move |db| db.save_knowledge_services_config(&config))
        .await
        .map(|result| result.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn list_extraction_batches(
    state: tauri::State<'_, AppState>,
    source_id: String,
) -> Result<Vec<nexa_core::extraction_batches::Batch>, String> {
    state
        .db_executor
        .read(move |db| nexa_core::extraction_batches::list(db, &source_id))
        .await
        .map(|r| r.value)
        .map_err(|e| e.to_string())
}
#[tauri::command]
pub async fn save_extraction_batch(
    state: tauri::State<'_, AppState>,
    batch: nexa_core::extraction_batches::Batch,
) -> Result<nexa_core::extraction_batches::Batch, String> {
    state
        .db_executor
        .write(move |db| nexa_core::extraction_batches::save(db, batch))
        .await
        .map(|r| r.value)
        .map_err(|e| e.to_string())
}
#[tauri::command]
pub async fn read_extraction_document(
    state: tauri::State<'_, AppState>,
    source_id: String,
    id: String,
) -> Result<nexa_core::extraction_batches::Document, String> {
    state
        .db_executor
        .read(move |db| nexa_core::extraction_batches::document(db, &source_id, &id))
        .await
        .map(|r| r.value)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn list_research_sets(
    state: tauri::State<'_, AppState>,
) -> Result<Vec<nexa_core::research_workspace::ResearchSetSummary>, String> {
    state
        .db_executor
        .read(move |db| nexa_core::research_workspace::list(db))
        .await
        .map(|result| result.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn get_research_set(
    state: tauri::State<'_, AppState>,
    id: String,
) -> Result<nexa_core::research_workspace::ResearchSet, String> {
    state
        .db_executor
        .read(move |db| nexa_core::research_workspace::get(db, &id))
        .await
        .map(|result| result.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn create_research_set(
    state: tauri::State<'_, AppState>,
    input: nexa_core::research_workspace::CreateResearchSet,
) -> Result<nexa_core::research_workspace::ResearchSet, String> {
    state
        .db_executor
        .write(move |db| nexa_core::research_workspace::create(db, input))
        .await
        .map(|result| result.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn refresh_research_set(
    state: tauri::State<'_, AppState>,
    app_handle: AppHandle,
    id: String,
) -> Result<nexa_core::research_workspace::ResearchSet, String> {
    let mut job = TrackedKnowledgeJob::start(state.db.clone(), app_handle, "research", None)?;
    let reporter = job.reporter();
    let db = state.db.clone();
    let result = tokio::task::spawn_blocking(move || {
        nexa_core::research_workspace::refresh(&db, &id, |current, total| {
            reporter(serde_json::json!({"setId":id,"current":current,"total":total}))
        })
    })
    .await
    .map_err(|error| error.to_string())
    .and_then(|value| value.map_err(|error| error.to_string()));
    job.finish(&result)?;
    result
}
#[tauri::command]
pub async fn review_research_cell(
    state: tauri::State<'_, AppState>,
    input: nexa_core::research_workspace::ReviewResearchCell,
) -> Result<nexa_core::research_workspace::ResearchSet, String> {
    state
        .db_executor
        .write(move |db| nexa_core::research_workspace::review(db, input))
        .await
        .map(|result| result.value)
        .map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn delete_research_set(
    state: tauri::State<'_, AppState>,
    id: String,
) -> Result<(), String> {
    state
        .db_executor
        .write(move |db| nexa_core::research_workspace::delete(db, &id))
        .await
        .map(|result| result.value)
        .map_err(|error| error.to_string())
}
