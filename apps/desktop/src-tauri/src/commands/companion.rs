use super::*;

use std::fs;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use nexa_core::app_settings::{CompanionActiveRunPolicy, CompanionSettings};
use nexa_core::companion::{
    discover_codex_home, load_companion_pack, scan_companion_packs, CompanionPackCatalog,
    CompanionProjection, CompanionState, NormalizedCompanionPack,
};
use tauri::Emitter;

fn managed_companion_root(app: &AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_data_dir()
        .map(|root| root.join("pets"))
        .map_err(|error| format!("Failed to resolve managed Companion directory: {error}"))
}

fn configured_codex_home(state: &AppState) -> Result<Option<PathBuf>, String> {
    let config = state
        .db
        .load_companion_settings()
        .map_err(|error| error.to_string())?;
    Ok(discover_codex_home(config.codex_import_path.as_deref()))
}

// Pack validation may hash multiple sheets on a slow disk or a network
// mount. Never do this on the webview thread or an async executor worker.
async fn pack_io<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn scan_companion_packs_cmd(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
) -> Result<CompanionPackCatalog, String> {
    let managed_root = managed_companion_root(&app)?;
    let codex_home = configured_codex_home(&state)?;
    pack_io(move || Ok(scan_companion_packs(&managed_root, codex_home.as_deref()))).await
}

fn canonical_manifest_parent(manifest_path: &Path) -> Result<PathBuf, String> {
    manifest_path
        .parent()
        .ok_or_else(|| "Companion manifest has no package directory".to_string())?
        .canonicalize()
        .map_err(|error| format!("Companion package directory is unavailable: {error}"))
}

fn copy_validated_pack(
    manifest_path: &Path,
    pack: &NormalizedCompanionPack,
    managed_root: &Path,
) -> Result<PathBuf, String> {
    fs::create_dir_all(managed_root)
        .map_err(|error| format!("Failed to create managed Companion directory: {error}"))?;
    let destination = managed_root.join(&pack.id);
    if destination.exists() {
        let existing_manifest = ["companion.json", "pet.json"]
            .into_iter()
            .map(|name| destination.join(name))
            .find(|path| path.is_file());
        if let Some(existing_manifest) = existing_manifest {
            if load_companion_pack(&existing_manifest, true)
                .is_ok_and(|existing| existing.content_hash == pack.content_hash)
            {
                return Ok(existing_manifest);
            }
        }
        return Err(format!(
            "A managed Companion Pack named '{}' already exists",
            pack.id
        ));
    }

    let source_root = canonical_manifest_parent(manifest_path)?;
    let source_asset = PathBuf::from(&pack.spritesheet_path)
        .canonicalize()
        .map_err(|error| format!("Companion spritesheet is unavailable: {error}"))?;
    let relative_asset = source_asset.strip_prefix(&source_root).map_err(|_| {
        "Validated Companion spritesheet is outside its package directory".to_string()
    })?;
    let staging = managed_root.join(format!(".{}-{}.tmp", pack.id, Uuid::new_v4()));
    fs::create_dir(&staging)
        .map_err(|error| format!("Failed to create Companion staging directory: {error}"))?;

    let manifest_name =
        if manifest_path.file_name().and_then(|value| value.to_str()) == Some("companion.json") {
            "companion.json"
        } else {
            "pet.json"
        };
    let staged_manifest = staging.join(manifest_name);
    let staged_asset = staging.join(relative_asset);
    let result = (|| -> Result<(), String> {
        if let Some(parent) = staged_asset.parent() {
            fs::create_dir_all(parent)
                .map_err(|error| format!("Failed to create Companion asset directory: {error}"))?;
        }
        fs::copy(manifest_path, &staged_manifest)
            .map_err(|error| format!("Failed to copy Companion manifest: {error}"))?;
        fs::copy(&source_asset, &staged_asset)
            .map_err(|error| format!("Failed to copy Companion spritesheet: {error}"))?;
        // The staging directory is intentionally randomized; bind the
        // manifest id to its final managed directory after the atomic rename.
        let staged = load_companion_pack(&staged_manifest, false)
            .map_err(|error| format!("Staged Companion validation failed: {error}"))?;
        if staged.content_hash != pack.content_hash {
            return Err("Companion Pack changed during import".to_string());
        }
        fs::rename(&staging, &destination)
            .map_err(|error| format!("Failed to atomically install Companion Pack: {error}"))?;
        Ok(())
    })();
    if result.is_err() && staging.starts_with(managed_root) {
        let _ = fs::remove_dir_all(&staging);
    }
    result?;
    Ok(destination.join(manifest_name))
}

#[tauri::command]
pub async fn import_companion_pack_cmd(
    app: AppHandle,
    manifest_path: String,
) -> Result<NormalizedCompanionPack, String> {
    pack_io(move || {
        let manifest_path = PathBuf::from(manifest_path);
        let pack = load_companion_pack(&manifest_path, false).map_err(|error| error.to_string())?;
        let managed_root = managed_companion_root(&app)?;
        let installed_manifest = copy_validated_pack(&manifest_path, &pack, &managed_root)?;
        let installed =
            load_companion_pack(&installed_manifest, true).map_err(|error| error.to_string())?;
        let _ = app.emit("companion://catalog-changed", ());
        Ok(installed)
    })
    .await
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompanionAssetData {
    pub data_url: String,
    pub content_hash: String,
}

#[tauri::command]
pub async fn read_companion_asset_cmd(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    pet_id: String,
    content_hash: String,
) -> Result<CompanionAssetData, String> {
    let managed_root = managed_companion_root(&app)?;
    let codex_home = configured_codex_home(&state)?;
    pack_io(move || {
        let (pack, bytes) = nexa_core::companion::read_companion_asset(
            &managed_root,
            codex_home.as_deref(),
            &pet_id,
            &content_hash,
        )
        .map_err(|error| error.to_string())?;
        let mime = match Path::new(&pack.spritesheet_path)
            .extension()
            .and_then(|value| value.to_str())
            .map(str::to_ascii_lowercase)
            .as_deref()
        {
            Some("png") => "image/png",
            Some("webp") => "image/webp",
            _ => return Err("Companion spritesheet has an unsupported type".to_string()),
        };
        Ok(CompanionAssetData {
            data_url: format!(
                "data:{mime};base64,{}",
                base64::engine::general_purpose::STANDARD.encode(bytes)
            ),
            content_hash: pack.content_hash,
        })
    })
    .await
}

#[tauri::command]
pub async fn delete_managed_companion_pack_cmd(
    app: AppHandle,
    pet_id: String,
    content_hash: String,
) -> Result<(), String> {
    pack_io(move || {
        let managed_root = managed_companion_root(&app)?;
        let (pack, _) =
            nexa_core::companion::read_companion_asset(&managed_root, None, &pet_id, &content_hash)
                .map_err(|error| error.to_string())?;
        let canonical_root = managed_root
            .canonicalize()
            .map_err(|error| format!("Managed Companion directory is unavailable: {error}"))?;
        let target = managed_root
            .join(&pack.id)
            .canonicalize()
            .map_err(|error| format!("Managed Companion Pack is unavailable: {error}"))?;
        if target.parent() != Some(canonical_root.as_path())
            || target.file_name() != Some(std::ffi::OsStr::new(&pack.id))
        {
            return Err("Refusing to delete outside the managed Companion directory".to_string());
        }
        let manifest = ["companion.json", "pet.json"]
            .into_iter()
            .map(|name| target.join(name))
            .find(|path| path.is_file())
            .ok_or_else(|| "Managed Companion Pack manifest is unavailable".to_string())?;
        let current = load_companion_pack(&manifest, true).map_err(|error| {
            format!("Managed Companion Pack failed identity validation: {error}")
        })?;
        if current.id != pack.id || current.content_hash != pack.content_hash {
            return Err(
                "Managed Companion Pack identity changed; refresh before deleting".to_string(),
            );
        }
        fs::remove_dir_all(target)
            .map_err(|error| format!("Failed to delete managed Companion Pack: {error}"))?;
        let _ = app.emit("companion://catalog-changed", ());
        Ok(())
    })
    .await
}

#[tauri::command]
pub fn update_companion_settings_cmd(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    patch: serde_json::Map<String, serde_json::Value>,
) -> Result<CompanionSettings, String> {
    let settings = state
        .db
        .update_companion_settings(|settings| {
            let mut current = serde_json::to_value(&*settings)?;
            let values = current
                .as_object_mut()
                .ok_or_else(|| CoreError::Internal("Invalid companion settings".into()))?;
            if let Some(key) = patch.keys().find(|key| !values.contains_key(*key)) {
                return Err(CoreError::InvalidInput(format!(
                    "Unknown companion setting: {key}"
                )));
            }
            let set_mode = patch.contains_key("interactionMode");
            let set_lock = patch.contains_key("lockPosition");
            values.extend(patch);
            *settings = serde_json::from_value(current)?;
            use nexa_core::app_settings::CompanionInteractionMode;
            if set_mode && !set_lock {
                settings.lock_position =
                    settings.interaction_mode == CompanionInteractionMode::Locked;
            } else if set_lock
                && !set_mode
                && settings.interaction_mode != CompanionInteractionMode::ClickThrough
            {
                settings.interaction_mode = if settings.lock_position {
                    CompanionInteractionMode::Locked
                } else {
                    CompanionInteractionMode::Smart
                };
            }
            Ok(())
        })
        .map_err(|error| error.to_string())?;
    crate::companion_window::apply_companion_settings(&app, &settings, settings.enabled);
    Ok(settings)
}

fn companion_state_priority(state: CompanionState) -> u8 {
    match state {
        CompanionState::WaitingForApproval => 8,
        CompanionState::WaitingForUser => 7,
        CompanionState::Failed => 6,
        CompanionState::Thinking
        | CompanionState::Searching
        | CompanionState::Browsing
        | CompanionState::ReadingFiles
        | CompanionState::RunningTool
        | CompanionState::Coding => 5,
        CompanionState::Reviewing => 4,
        CompanionState::Succeeded | CompanionState::Cancelled => 3,
        CompanionState::Idle => 2,
        CompanionState::Sleeping => 1,
    }
}

fn should_display_run(
    run: &nexa_core::companion::CompanionRunCandidate,
    settings: &CompanionSettings,
) -> bool {
    if !run.projection.terminal {
        return true;
    }
    let Some(finished_at) = run.finished_at.as_deref() else {
        return false;
    };
    let Ok(finished_at) = DateTime::parse_from_rfc3339(finished_at) else {
        return false;
    };
    let hold_ms = if run.projection.state == CompanionState::Failed {
        settings.failure_hold_ms
    } else {
        settings.success_hold_ms
    };
    let age = Utc::now().signed_duration_since(finished_at.with_timezone(&Utc));
    age.num_milliseconds() >= 0 && age.num_milliseconds() <= i64::from(hold_ms)
}

#[tauri::command]
pub async fn get_global_companion_projection_cmd(
    state: tauri::State<'_, AppState>,
) -> Result<Option<CompanionProjection>, String> {
    state
        .db_executor
        .read(|db| {
            let settings = db.load_companion_settings()?;
            let mut projection = global_companion_projection(db, &settings)?;
            if let Some(item) = &mut projection {
                // Event labels and terminal error details can contain private
                // paths or prompts. Keep them out of the floating renderer.
                if settings.privacy_mode || !settings.bubble_task_titles || item.terminal {
                    item.label.clear();
                }
            }
            Ok(projection)
        })
        .await
        .map(|execution| execution.value)
        .map_err(|error| error.to_string())
}

fn global_companion_projection(
    db: &Database,
    settings: &CompanionSettings,
) -> Result<Option<CompanionProjection>, CoreError> {
    if settings.active_run_policy == CompanionActiveRunPolicy::PinnedRun {
        let Some(id) = settings.pinned_run_id.as_deref() else {
            return Ok(None);
        };
        let Some(run) = db.companion_run_candidate(id)? else {
            return Ok(None);
        };
        if !should_display_run(&run, settings) {
            return Ok(None);
        }
        return Ok(Some(run.projection));
    }
    let project = if settings.active_run_policy == CompanionActiveRunPolicy::PinnedProject {
        let Some(id) = settings.pinned_project_id.as_deref() else {
            return Ok(None);
        };
        Some(id)
    } else {
        None
    };
    let runs = db.companion_run_candidates_for_project(project)?;
    // Rows are newest first. Keep that ordering for ties within a project
    // and across projects, with approval requests ahead of routine progress.
    Ok(runs
        .into_iter()
        .filter(|item| should_display_run(item, settings))
        .min_by_key(|item| std::cmp::Reverse(companion_state_priority(item.projection.state)))
        .map(|item| item.projection))
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompanionCommandResult {
    pub message: String,
    pub open_settings: bool,
}

#[tauri::command]
pub async fn companion_command_cmd(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    input: String,
) -> Result<CompanionCommandResult, String> {
    let mut parts = input.split_whitespace();
    let action = parts.next().unwrap_or("status").to_ascii_lowercase();
    let mut open_settings = false;
    let message = match action.as_str() {
        "show" => {
            crate::companion_window::show_companion(&app)?;
            "Desktop Pet shown".to_string()
        }
        "hide" | "sleep" => {
            crate::companion_window::hide_companion(&app)?;
            "Desktop Pet hidden".to_string()
        }
        "toggle" => {
            crate::companion_window::toggle_companion_cmd(app.clone())?;
            "Desktop Pet visibility toggled".to_string()
        }
        "reset" => {
            crate::companion_window::reset_companion_position(&app)?;
            "Desktop Pet position reset".to_string()
        }
        "unlock" => {
            crate::companion_window::unlock_companion(&app)?;
            "Desktop Pet unlocked".to_string()
        }
        "lock" => {
            crate::companion_window::lock_companion(&app)?;
            "Desktop Pet locked".to_string()
        }
        "enable" | "disable" => {
            let enabled = action == "enable";
            crate::companion_window::update_settings(&app, |settings| settings.enabled = enabled)?;
            format!("Desktop Pet {action}d")
        }
        "select" => {
            let pet_id = parts.next().ok_or_else(|| "Usage: /pet select <pet-id>".to_string())?;
            let name = match pet_id {
                "builtin:miso" => "Miso".to_string(),
                "builtin:pico" => "Pico".to_string(),
                _ => {
                    let managed_root = managed_companion_root(&app)?;
                    let codex_home = configured_codex_home(&state)?;
                    pack_io(move || Ok(scan_companion_packs(&managed_root, codex_home.as_deref()))).await?.packs.into_iter()
                        .find(|pack| pack.id == pet_id)
                        .ok_or_else(|| format!("Desktop Pet '{pet_id}' was not found"))?.display_name
                }
            };
            crate::companion_window::update_settings(&app, |settings| settings.selected_pet_id = Some(pet_id.to_string()))?;
            format!("Selected Desktop Pet '{name}'")
        }
        "task" => {
            let run_id = parts.next().ok_or_else(|| "Usage: /pet task <run-id>".to_string())?;
            let run = state.db.companion_run_candidate(run_id).map_err(|error| error.to_string())?
                .ok_or_else(|| "Desktop Pet task was removed".to_string())?;
            crate::show_main_window(&app);
            app.emit_to("main", "companion://open-task", run.conversation_id).map_err(|error| error.to_string())?;
            "Opened Desktop Pet task".to_string()
        }
        "settings" => {
            open_settings = true;
            crate::show_main_window(&app);
            let _ = app.emit("companion://open-settings", ());
            "Opened Desktop Pet settings".to_string()
        }
        "status" | "" => {
            let config = state.db.load_companion_settings().map_err(|error| error.to_string())?;
            format!(
                "Desktop Pet is {} ({:?})",
                if config.enabled { "enabled" } else { "disabled" },
                config.interaction_mode
            )
        }
        _ => {
            return Err(
                "Unknown pet command. Use show, hide, sleep, toggle, enable, disable, lock, unlock, reset, settings, status, task <run-id>, or select <id>"
                    .to_string(),
            )
        }
    };
    Ok(CompanionCommandResult {
        message,
        open_settings,
    })
}
