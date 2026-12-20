use super::*;

// ── Watcher Commands ────────────────────────────────────────────────────

/// Reconcile the live watcher from the latest committed source, including
/// changes made by tools. Call on a blocking worker: recursive registration
/// can take time. Hold the registration lock before reading the DB so a slow
/// startup pass cannot install an older watch after a foreground removal.
pub(crate) fn sync_source_watch(app: &AppHandle, source_id: &str) -> Result<(), String> {
    let ws = app
        .try_state::<WatcherState>()
        .ok_or("File watcher is unavailable")?;
    let state = app
        .try_state::<AppState>()
        .ok_or("Application state is unavailable")?;
    let mut watcher = ws.watcher.lock().map_err(|e| e.to_string())?;
    let desired = match state.db.get_source(source_id) {
        Ok(source) if source.watch_enabled => Some(source.root_path),
        Ok(_) | Err(CoreError::NotFound(_)) => None,
        Err(error) => return Err(error.to_string()),
    };
    let previous = {
        let mut watched = ws.watched.lock().map_err(|e| e.to_string())?;
        if watched.get(source_id) == desired.as_ref() {
            return Ok(());
        }
        watched.remove(source_id)
    };
    if let Some(previous) = previous {
        let _ = watcher.unwatch(Path::new(&previous));
    }
    if let Some(root) = desired {
        watcher.watch(Path::new(&root)).map_err(|e| e.to_string())?;
        ws.watched
            .lock()
            .map_err(|e| e.to_string())?
            .insert(source_id.to_owned(), root);
    }
    Ok(())
}

async fn set_source_watching(
    app: AppHandle,
    source_id: String,
    enabled: bool,
) -> Result<(), String> {
    tokio::task::spawn_blocking(move || {
        app.state::<AppState>()
            .db
            .update_source(
                &source_id,
                UpdateSourceInput {
                    root_path: None,
                    include_globs: None,
                    exclude_globs: None,
                    watch_enabled: Some(enabled),
                },
            )
            .map_err(|e| e.to_string())?;
        sync_source_watch(&app, &source_id)
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn start_watching(app: AppHandle, source_id: String) -> Result<(), String> {
    set_source_watching(app, source_id, true).await
}

#[tauri::command]
pub async fn stop_watching(app: AppHandle, source_id: String) -> Result<(), String> {
    set_source_watching(app, source_id, false).await
}

#[tauri::command]
pub fn get_watcher_status(
    watcher_state: tauri::State<'_, WatcherState>,
) -> Result<Vec<WatchedSourceInfo>, String> {
    let watched = watcher_state.watched.lock().map_err(|e| e.to_string())?;
    Ok(watched
        .iter()
        .map(|(id, path)| WatchedSourceInfo {
            source_id: id.clone(),
            root_path: path.clone(),
        })
        .collect())
}
