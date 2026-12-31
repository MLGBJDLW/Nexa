#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod agent_run_outbox;
mod agent_runtime;
mod agent_stream;
mod agent_stream_bridge;
mod agent_task_events;
mod app_events;
mod background_work_governor;
mod browser;
mod chat_ui_preview;
mod command_dispatch;
mod commands;
mod companion_window;
mod computer_use_shortcut;
mod control_standby;
use nexa_agent_runtime::delegation_scheduler;
mod desktop_agent_session;
mod desktop_control_status;
mod image_generation_tool;
mod phone_control;
mod preview_tool;
mod remote;
mod remote_screen;
mod remote_workspace;
mod subagent_lifecycle;
mod subagent_tool;
mod terminal_agent_tool;
mod tool_preview_journal;

use std::io::{self, Write};
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use background_work_governor::BackgroundWorkGovernor;
use commands::{
    AgentState, AppState, ApprovalState, DownloadCancelFlag, DreamingSchedulerState,
    McpManagerState, RealtimeTranscriptionState, TaskOrchestratorSchedulerState,
};
use nexa_core::app_settings::WindowCloseBehavior;
use nexa_core::db::Database;
use serde::Deserialize;
use tauri::{
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    Emitter, Manager,
};
use tauri_plugin_window_state::StateFlags;

/// Never move an SQLite file independently of its recovery journals or
/// filename-bound device key. Existing installations keep their database in
/// place. Only a genuinely new installation starts at the canonical path.
fn desktop_database_path(data_dir: &Path) -> io::Result<std::path::PathBuf> {
    let current = data_dir.join("nexa.db");
    let mut candidates = vec![current.clone(), data_dir.join("ask-myself.db")];
    if let Some(parent) = data_dir.parent() {
        let legacy = parent.join("com.askmyself.desktop");
        if legacy != data_dir {
            candidates.extend([legacy.join("ask-myself.db"), legacy.join("nexa.db")]);
        }
    }
    for path in candidates {
        let exists = path.try_exists()?;
        if exists && path.metadata()?.len() > 0 {
            return Ok(path);
        }
        // A pending key alone can be left by an interrupted first launch.
        // open_private verifies it before completing initialization.
        for suffix in [
            ".key",
            ".key.deferred",
            ".key.pending",
            "-wal",
            "-shm",
            "-journal",
        ] {
            if suffix == ".key.pending" && path == current && cfg!(windows) {
                continue;
            }
            let mut sidecar = path.as_os_str().to_owned();
            sidecar.push(suffix);
            if Path::new(&sidecar).try_exists()? {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("The database {} is missing or empty. Restore it together with its original key and journal files.", path.display()),
                ));
            }
        }
    }
    Ok(current)
}

/// Model caches are independent of the database. Only migrate them after a
/// successful open so a failed upgrade leaves the original layout available.
fn migrate_legacy_models(data_dir: &Path) {
    let destination = data_dir.join("nexa");
    let mut candidates = vec![data_dir.join("ask-myself")];
    if let Some(parent) = data_dir.parent() {
        let legacy = parent.join("com.askmyself.desktop");
        if legacy != data_dir {
            candidates.extend([legacy.join("ask-myself"), legacy.join("nexa")]);
        }
    }
    for source in candidates {
        if destination.exists() {
            break;
        }
        if source.is_dir() {
            if let Err(error) = std::fs::rename(&source, &destination) {
                log::warn!(
                    "[migrate] Could not move the models directory {}: {error}",
                    source.display()
                );
            }
            break;
        }
    }
}

fn load_or_create_routing_session_secret(data_dir: &Path) -> io::Result<String> {
    let secret_path = data_dir.join("routing-session-secret");
    loop {
        match std::fs::read_to_string(&secret_path) {
            Ok(raw) => {
                let secret = raw.trim();
                if secret.is_empty() {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "routing session secret is empty",
                    ));
                }
                #[cfg(windows)]
                {
                    if let Some(encoded) = secret.strip_prefix("dpapi:v1:") {
                        return nexa_remote::windows_secret::decode(encoded)
                            .map_err(io::Error::other);
                    }
                    let encrypted =
                        nexa_remote::windows_secret::encode(secret).map_err(io::Error::other)?;
                    let mut temp = tempfile::NamedTempFile::new_in(data_dir)?;
                    temp.write_all(encrypted.as_bytes())?;
                    temp.as_file().sync_all()?;
                    temp.persist(&secret_path)?;
                }
                return Ok(secret.to_owned());
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(err) => return Err(err),
        }
        let secret = uuid::Uuid::new_v4().to_string();
        #[cfg(windows)]
        let encoded = nexa_remote::windows_secret::encode(&secret).map_err(io::Error::other)?;
        #[cfg(not(windows))]
        let encoded = &secret;
        let mut temp = tempfile::NamedTempFile::new_in(data_dir)?;
        temp.write_all(encoded.as_bytes())?;
        temp.as_file().sync_all()?;
        match temp.persist_noclobber(&secret_path) {
            Ok(_) => return Ok(secret),
            Err(err) if err.error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err.error),
        }
    }
}

fn persisted_window_state_flags() -> StateFlags {
    // Native decorations and startup visibility are controlled by tauri.conf.json.
    // A saved hidden window must still open visibly on the next launch.
    StateFlags::all() & !(StateFlags::DECORATIONS | StateFlags::VISIBLE)
}

const TRAY_SHOW_ID: &str = "tray_show";
const TRAY_COMPUTER_USE_ID: &str = "tray_computer_use";
const TRAY_SHOW_COMPANION_ID: &str = "tray_show_companion";
const TRAY_HIDE_COMPANION_ID: &str = "tray_hide_companion";
const TRAY_LOCK_COMPANION_ID: &str = "tray_lock_companion";
const TRAY_UNLOCK_COMPANION_ID: &str = "tray_unlock_companion";
const TRAY_RESET_COMPANION_ID: &str = "tray_reset_companion";
const TRAY_COMPANION_SETTINGS_ID: &str = "tray_companion_settings";
const TRAY_QUIT_ID: &str = "tray_quit";
const TRAY_ID: &str = "nexa-main";

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TrayMenuLabels {
    show_nexa: String,
    computer_use: Option<String>,
    show_companion: String,
    hide_companion: String,
    lock_companion: String,
    unlock_companion: String,
    reset_companion: String,
    companion_settings: String,
    quit_nexa: String,
}

fn supported_tray_locale(locale: &str) -> &'static str {
    match locale {
        "zh-CN" => "zh-CN",
        "zh-TW" => "zh-TW",
        "ja" => "ja",
        "ko" => "ko",
        "fr" => "fr",
        "de" => "de",
        "es" => "es",
        "pt" => "pt",
        "ru" => "ru",
        _ => "en",
    }
}

fn tray_labels(locale: &str) -> TrayMenuLabels {
    let translations = match supported_tray_locale(locale) {
        "zh-CN" => include_str!("../../src/i18n/locales/zh-CN/tray.json"),
        "zh-TW" => include_str!("../../src/i18n/locales/zh-TW/tray.json"),
        "ja" => include_str!("../../src/i18n/locales/ja/tray.json"),
        "ko" => include_str!("../../src/i18n/locales/ko/tray.json"),
        "fr" => include_str!("../../src/i18n/locales/fr/tray.json"),
        "de" => include_str!("../../src/i18n/locales/de/tray.json"),
        "es" => include_str!("../../src/i18n/locales/es/tray.json"),
        "pt" => include_str!("../../src/i18n/locales/pt/tray.json"),
        "ru" => include_str!("../../src/i18n/locales/ru/tray.json"),
        _ => include_str!("../../src/i18n/locales/en/tray.json"),
    };
    serde_json::from_str(translations).expect("bundled tray translations must be valid")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MainWindowCloseAction {
    MinimizeToTray,
    ExitApplication,
}

fn main_window_close_action(behavior: WindowCloseBehavior) -> MainWindowCloseAction {
    match behavior {
        WindowCloseBehavior::Exit => MainWindowCloseAction::ExitApplication,
        WindowCloseBehavior::MinimizeToTray => MainWindowCloseAction::MinimizeToTray,
    }
}

fn request_application_exit(app: &tauri::AppHandle) {
    static EXIT_STARTED: AtomicBool = AtomicBool::new(false);
    if EXIT_STARTED.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        if let Some(scheduler) = app.try_state::<TaskOrchestratorSchedulerState>() {
            commands::shutdown_task_orchestrator_scheduler(&scheduler);
        }
        if let (Some(state), Some(agents), Some(approvals)) = (
            app.try_state::<AppState>(),
            app.try_state::<AgentState>(),
            app.try_state::<ApprovalState>(),
        ) {
            let mut stops = tokio::task::JoinSet::new();
            let flush = async {
                for turn in agents.sessions.drain_for_shutdown().await {
                    if turn.event_outbox.is_closed_for_submission() {
                        continue;
                    }
                    let db = state.db.clone();
                    let pending = approvals.pending.clone();
                    stops.spawn(async move {
                        desktop_agent_session::fence_and_checkpoint_desktop_agent_turn(
                            turn, &db, &pending,
                        )
                        .await
                    });
                }
                while let Some(result) = stops.join_next().await {
                    if !matches!(result, Ok(Ok(()))) {
                        log::warn!("Could not preserve an exit checkpoint: {result:?}");
                    }
                }
            };
            if tokio::time::timeout(std::time::Duration::from_secs(10), flush)
                .await
                .is_err()
            {
                log::warn!("Exit checkpoint deadline reached; remaining runs will be reconciled at startup");
            }
        }
        agent_runtime::acp::shutdown();
        if let Some(terminals) = app.try_state::<commands::TerminalState>() {
            let terminals = terminals.inner().clone();
            if let Err(error) =
                tauri::async_runtime::spawn_blocking(move || terminals.shutdown()).await
            {
                log::warn!("Terminal shutdown worker stopped: {error}");
            }
        }
        // Give child webviews their message pump until native shutdown and
        // temporary-profile cleanup complete. Exit retains a fallback path.
        if let Some(browser) = app.try_state::<browser::BrowserState>() {
            browser.close_all_sessions().await;
        }
        control_standby::handoff(&app);
        app.exit(0);
    });
}

fn show_main_window(app: &tauri::AppHandle) {
    if let Some(window) = app.get_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
        let _ = app.emit("companion://main-visibility", true);
    }
}

fn build_tray_menu(
    app: &tauri::AppHandle,
    labels: &TrayMenuLabels,
) -> tauri::Result<Menu<tauri::Wry>> {
    let show_item = MenuItem::with_id(app, TRAY_SHOW_ID, &labels.show_nexa, true, None::<&str>)?;
    let computer_use_item = MenuItem::with_id(
        app,
        TRAY_COMPUTER_USE_ID,
        labels.computer_use.as_deref().unwrap_or("Computer Use"),
        app.state::<AppState>()
            .db
            .load_computer_use_mode()
            .is_ok_and(|mode| mode.is_fast()),
        None::<&str>,
    )?;
    let show_companion_item = MenuItem::with_id(
        app,
        TRAY_SHOW_COMPANION_ID,
        &labels.show_companion,
        true,
        None::<&str>,
    )?;
    let hide_companion_item = MenuItem::with_id(
        app,
        TRAY_HIDE_COMPANION_ID,
        &labels.hide_companion,
        true,
        None::<&str>,
    )?;
    let unlock_companion_item = MenuItem::with_id(
        app,
        TRAY_UNLOCK_COMPANION_ID,
        &labels.unlock_companion,
        true,
        None::<&str>,
    )?;
    let lock_companion_item = MenuItem::with_id(
        app,
        TRAY_LOCK_COMPANION_ID,
        &labels.lock_companion,
        true,
        None::<&str>,
    )?;
    let reset_companion_item = MenuItem::with_id(
        app,
        TRAY_RESET_COMPANION_ID,
        &labels.reset_companion,
        true,
        None::<&str>,
    )?;
    let companion_settings_item = MenuItem::with_id(
        app,
        TRAY_COMPANION_SETTINGS_ID,
        &labels.companion_settings,
        true,
        None::<&str>,
    )?;
    let quit_item = MenuItem::with_id(app, TRAY_QUIT_ID, &labels.quit_nexa, true, None::<&str>)?;
    Menu::with_items(
        app,
        &[
            &show_item,
            &computer_use_item,
            &show_companion_item,
            &hide_companion_item,
            &lock_companion_item,
            &unlock_companion_item,
            &reset_companion_item,
            &companion_settings_item,
            &quit_item,
        ],
    )
}

fn install_tray(app: &tauri::AppHandle, locale: &str) -> tauri::Result<()> {
    let menu = build_tray_menu(app, &tray_labels(locale))?;
    let icon = app.default_window_icon().cloned();

    let mut tray = TrayIconBuilder::with_id(TRAY_ID)
        .tooltip("Nexa")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| {
            let app = app.clone();
            let id = event.id().as_ref().to_string();
            tauri::async_runtime::spawn_blocking(move || {
                let app = &app;
                match id.as_str() {
                    TRAY_SHOW_ID => show_main_window(app),
                    TRAY_COMPUTER_USE_ID => computer_use_shortcut::toggle(app),
                    TRAY_SHOW_COMPANION_ID => {
                        if let Err(error) = companion_window::show_companion(app) {
                            log::warn!("Failed to show Desktop Pet from tray: {error}");
                        }
                    }
                    TRAY_HIDE_COMPANION_ID => {
                        if let Err(error) = companion_window::hide_companion(app) {
                            log::warn!("Failed to hide Desktop Pet from tray: {error}");
                        }
                    }
                    TRAY_LOCK_COMPANION_ID => {
                        if let Err(error) = companion_window::lock_companion(app) {
                            log::warn!("Failed to lock Desktop Pet from tray: {error}");
                        }
                    }
                    TRAY_UNLOCK_COMPANION_ID => {
                        if let Err(error) = companion_window::unlock_companion(app) {
                            log::warn!("Failed to unlock Desktop Pet from tray: {error}");
                        }
                    }
                    TRAY_RESET_COMPANION_ID => {
                        if let Err(error) = companion_window::reset_companion_position(app) {
                            log::warn!("Failed to reset Desktop Pet position from tray: {error}");
                        }
                    }
                    TRAY_COMPANION_SETTINGS_ID => {
                        show_main_window(app);
                        let _ = app.emit("companion://open-settings", ());
                    }
                    TRAY_QUIT_ID => request_application_exit(app),
                    _ => {}
                }
            });
        })
        .on_tray_icon_event(|tray, event| {
            if matches!(
                event,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                }
            ) {
                show_main_window(tray.app_handle());
            }
        });
    if let Some(icon) = icon {
        tray = tray.icon(icon);
    }
    tray.build(app)?;
    Ok(())
}

#[tauri::command]
fn update_tray_menu_cmd(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    locale: String,
) -> Result<(), String> {
    let locale = supported_tray_locale(locale.trim());
    state
        .db
        .save_ui_locale(locale)
        .map_err(|error| error.to_string())?;
    let tray = app
        .tray_by_id(TRAY_ID)
        .ok_or_else(|| "Nexa tray is unavailable".to_string())?;
    let menu = build_tray_menu(&app, &tray_labels(locale)).map_err(|error| error.to_string())?;
    tray.set_menu(Some(menu)).map_err(|error| error.to_string())
}

// Stored completion also covers a renderer reload or a backend that finishes
// before the first WebView request. Dropping the sender reports worker panics.
struct DesktopStartup(tokio::sync::watch::Receiver<Option<Result<(), String>>>);

#[tauri::command]
async fn wait_for_desktop_startup(startup: tauri::State<'_, DesktopStartup>) -> Result<(), String> {
    let mut ready = startup.0.clone();
    let result = ready
        .wait_for(Option::is_some)
        .await
        .map_err(|_| "Desktop initialization stopped unexpectedly".to_string())?;
    result
        .as_ref()
        .expect("waited for startup completion")
        .clone()
}

fn initialize_desktop(app: &tauri::AppHandle) -> Result<(), Box<dyn std::error::Error>> {
    let data_dir = app
        .path()
        .app_data_dir()
        .expect("failed to resolve app data directory");
    std::fs::create_dir_all(&data_dir).expect("failed to create app data directory");

    match load_or_create_routing_session_secret(&data_dir) {
        Ok(secret) => {
            if !nexa_core::llm::prompt_cache::configure_routing_session_secret(secret.as_bytes()) {
                log::warn!("Routing session secret was already configured");
            }
        }
        Err(error) => log::warn!(
            "Failed to load routing session secret; using a process-local fallback: {error}"
        ),
    }

    let db_path = desktop_database_path(&data_dir)?;
    let db = Database::open_private(&db_path)?;
    migrate_legacy_models(&data_dir);

    let user_extensions = nexa_core::user_extensions::UserExtensionLayout::discover(&data_dir)
        .expect("failed to resolve Nexa user extension home");
    match user_extensions.bootstrap() {
        Ok(report) => log::info!(
            "Prepared Nexa user extension home at {} (copied={}, preserved={}, skipped_links={})",
            user_extensions.root().display(),
            report.copied_files,
            report.preserved_user_files,
            report.skipped_links,
        ),
        Err(error) => log::warn!("Failed to prepare Nexa user extension home: {error}"),
    }
    nexa_core::skills::configure_user_skills_directory(&user_extensions.skills_dir())
        .expect("failed to configure Nexa user skill directory");
    nexa_core::user_extensions::configure_user_theme_directory(&user_extensions.themes_dir())
        .expect("failed to configure Nexa user theme directory");

    // Materialize bundled skill assets to disk so run_shell can exec them
    // and <SKILL_DIR> placeholders in prompts resolve correctly.
    match nexa_core::skills::materialize_skills_to_disk(&data_dir) {
        Ok(path) => log::info!("Materialized skills to {}", path.display()),
        Err(e) => log::warn!(
            "Failed to materialize skills: {e}. Python-backed document editing via shell scripts will be unavailable."
        ),
    }
    if let Some(bin_dir) = nexa_core::office_runtime::configure_app_managed_python_env(&data_dir) {
        log::info!(
            "Configured app-managed Office Python environment at {}",
            bin_dir.display()
        );
    }
    match app.path().resource_dir() {
        Ok(resources) => match nexa_core::shell_environment::bundled_tools::configure(&resources) {
            Ok(Some(bin)) => log::info!("Configured bundled shell utilities at {}", bin.display()),
            Ok(None) => {
                log::debug!("Bundled shell utilities are not staged in this source checkout")
            }
            Err(error) => log::warn!("Bundled shell utilities are unavailable: {error}"),
        },
        Err(error) => log::warn!("Cannot locate bundled shell utilities: {error}"),
    }
    match app.path().resource_dir() {
        Ok(resource_dir) => match nexa_core::office_runtime::configure_bundled_openxml_validator(
            &data_dir,
            &resource_dir,
        ) {
            Ok(Some(path)) => log::info!(
                "Configured bundled Open XML SDK validator at {}",
                path.display()
            ),
            Ok(None) => log::info!("Bundled Open XML SDK validator is not present"),
            Err(error) => log::warn!("Failed to configure Open XML SDK validator: {error}"),
        },
        Err(error) => log::warn!("Failed to resolve app resource directory: {error}"),
    }
    match app.path().resource_dir() {
        Ok(resource_dir) => match nexa_core::office_runtime::configure_bundled_office_addin(
            &data_dir,
            &resource_dir,
        ) {
            Ok(Some(path)) => log::info!(
                "Configured bundled Office.js add-in manifest at {}",
                path.display()
            ),
            Ok(None) => log::info!("Bundled Office.js add-in is not present"),
            Err(error) => log::warn!("Failed to configure Office.js add-in: {error}"),
        },
        Err(error) => log::warn!("Failed to resolve Office.js resource directory: {error}"),
    }
    match app.path().resource_dir() {
        Ok(resource_dir) => match nexa_core::office_runtime::configure_bundled_pptxgenjs_runtime(
            &data_dir,
            &resource_dir,
        ) {
            Ok(Some((node, modules))) => log::info!(
                "Configured bundled PptxGenJS runtime: node={}, modules={}",
                node.display(),
                modules.display()
            ),
            Ok(None) => log::info!("Bundled PptxGenJS runtime is not present"),
            Err(error) => log::warn!("Failed to configure PptxGenJS runtime: {error}"),
        },
        Err(error) => log::warn!("Failed to resolve PptxGenJS resource directory: {error}"),
    }
    match nexa_core::office_live_bridge::ensure_office_live_bridge() {
        Ok(bridge) => log::info!(
            "Office.js live bridge listening on {}",
            bridge.status(false).endpoint
        ),
        Err(error) => log::warn!("Failed to start Office.js live bridge: {error}"),
    }

    if let Err(error) = nexa_core::external_agent::registry::initialize(
        &data_dir.join("runtime").join("external-agents"),
    ) {
        log::warn!(
            "ACP directory cache could not be loaded; bundled agents remain available: {error}"
        );
    }
    if let Err(error) = db.recover_knowledge_jobs() {
        log::warn!("Could not recover interrupted indexing jobs: {error}");
    }
    if let Err(error) = db.recover_project_hook_runs() {
        log::warn!("Could not recover interrupted project hooks: {error}");
    }
    if let Err(error) = nexa_core::mcp::oauth::McpAuthService::recover_logins(&db) {
        log::warn!("Could not recover interrupted MCP sign-ins: {error}");
    }
    let oauth = nexa_core::mcp::oauth::McpAuthService::shared(&db);
    tauri::async_runtime::spawn(async move {
        if let Err(error) = oauth.cleanup().await {
            log::warn!("MCP credential cleanup is pending: {error}");
        }
    });
    let mcp_config_path = user_extensions.mcp_config_path();
    let canonical_mcp_ready = match nexa_core::mcp::config_file::reload_user_mcp_config(
        &db,
        &mcp_config_path,
    ) {
        Ok(report) => {
            log::info!(
                "Loaded {} MCP connector(s) from {}",
                report.imported,
                mcp_config_path.display()
            );
            true
        }
        Err(error) => {
            log::warn!(
                "Failed to reload MCP connector config at {}; retaining the last valid projection: {error}",
                mcp_config_path.display()
            );
            false
        }
    };
    let canonical_skills = match nexa_core::skills::sync_registered_user_skills_from_directory(
        &db,
        &user_extensions.skills_dir(),
    ) {
        Ok(report) => {
            if report.updated > 0 || report.unregistered > 0 || !report.rejected.is_empty() {
                log::info!(
                    "Synchronized ~/.nexa skills: updated={}, unchanged={}, unregistered={}, rejected={}",
                    report.updated,
                    report.unchanged,
                    report.unregistered,
                    report.rejected.len(),
                );
            }
            match db.list_skills().and_then(|skills| {
                nexa_core::skills::materialize_user_skills_to_directory_except(
                    &user_extensions.skills_dir(),
                    &skills,
                    &report.preserved_skill_ids,
                )?;
                Ok(skills)
            }) {
                Ok(skills) => {
                    log::info!(
                        "Materialized user skills to {}",
                        user_extensions.skills_dir().display()
                    );
                    Some(skills)
                }
                Err(e) => {
                    log::warn!("Failed to materialize user skills: {e}");
                    None
                }
            }
        }
        Err(error) => {
            log::warn!("Failed to synchronize ~/.nexa skills: {error}");
            None
        }
    };
    if canonical_mcp_ready {
        if let Some(skills) = canonical_skills.as_deref() {
            match user_extensions.finalize_legacy_projection_cleanup(skills) {
                Ok(report) => {
                    if report.armed_for_next_start {
                        log::info!(
                            "Verified canonical ~/.nexa reads; legacy projection cleanup is armed for the next start"
                        );
                    } else {
                        log::info!(
                            "Retired verified legacy extension projections (files={}, directories={}, preserved_modified={}, skipped_links={})",
                            report.deleted_files,
                            report.deleted_directories,
                            report.preserved_modified,
                            report.skipped_links,
                        );
                    }
                    for warning in report.warnings {
                        log::warn!("Legacy extension projection preserved: {warning}");
                    }
                }
                Err(error) => {
                    log::warn!("Could not finalize legacy extension projection cleanup: {error}")
                }
            }
        }
    }
    let db = Arc::new(db);
    tauri::async_runtime::spawn(nexa_core::vector_store::start_background_sync(
        (*db).clone(),
    ));
    let db_executor = nexa_core::db_executor::DatabaseExecutor::new((*db).clone(), 64)
        .expect("failed to initialize bounded database executor");
    let run_event_outboxes = nexa_core::run_event_outbox::AgentRunEventOutboxes::new(
        db_executor.clone(),
        Arc::new(agent_run_outbox::DesktopAgentRunEventDelivery::new(
            app.clone(),
        )),
    );
    let agent_run_recovery = tauri::async_runtime::block_on(
        run_event_outboxes.recover_after_restart_with_checkpoints(),
    )?;
    if agent_run_recovery.restored_suspensions > 0
        || agent_run_recovery.repaired_terminals > 0
        || agent_run_recovery.cancelled_runs > 0
    {
        log::info!(
            "Recovered Agent Runs after restart: {} suspension(s) restored, {} terminal projection(s) repaired, {} interrupted run(s) cancelled",
            agent_run_recovery.restored_suspensions,
            agent_run_recovery.repaired_terminals,
            agent_run_recovery.cancelled_runs,
        );
    }
    let staging_db = db.clone();
    tauri::async_runtime::spawn_blocking(move || {
        if let Err(error) = nexa_core::workspace::worker::recover_staging(&staging_db) {
            log::warn!("Worker staging recovery: {error}");
        }
    });
    match nexa_core::agent::cleanup_orphaned_workspace_isolations(db.as_ref()) {
        Ok(report)
            if report.removed_worktrees > 0
                || report.removed_sources > 0
                || report.retained_unverifiable_entries > 0 =>
        {
            log::info!(
                "Recovered scheduled isolation after restart: {} worktree(s) and {} temporary source(s) removed; {} unverifiable entry(s) retained",
                report.removed_worktrees,
                report.removed_sources,
                report.retained_unverifiable_entries,
            );
        }
        Ok(_) => {}
        Err(error) => {
            log::warn!("Failed to reconcile orphaned scheduled isolation workspaces: {error}")
        }
    }
    let activity_runtime = nexa_core::activity::ActivityRuntime::with_database((*db).clone())
        .expect("failed to initialize durable activity runtime");
    let context_compaction = nexa_core::context_maintenance::ContextCompactionService::new(
        db_executor.clone(),
        activity_runtime,
    );
    let media_generation = nexa_core::media_generation::MediaGenerationRuntime::with_asset_store(
        db_executor.clone(),
        nexa_core::media_generation::MediaGenerationAssetStore::new(
            data_dir.join("generation-assets"),
        ),
    );
    let recovered_media_jobs =
        tauri::async_runtime::block_on(media_generation.recover_after_restart())?;
    if recovered_media_jobs > 0 {
        log::info!(
            "Marked {recovered_media_jobs} ambiguous media submission(s) provider_unknown after restart"
        );
    }
    let media_recovery_plan =
        tauri::async_runtime::block_on(media_generation.build_recovery_plan())?;
    if !media_recovery_plan.is_empty() {
        log::info!(
            "Prepared {} durable media recovery action(s) before exposing renderer state",
            media_recovery_plan.len()
        );
    }
    #[cfg(feature = "video")]
    let voice_audio_spool = Arc::new(
        nexa_core::voice_audio_spool::VoiceAudioSpool::new(data_dir.join("voice-spool"))
            .expect("failed to initialize managed voice audio spool"),
    );

    let (background_work, background_work_receiver) = BackgroundWorkGovernor::new();
    app.manage(remote::RemoteState::default());
    app.manage(remote_screen::RemoteScreenState::default());
    app.manage(AppState {
        db: db.clone(),
        codex_account_runtime: commands::CodexAccountRuntime::default(),
        copilot_account_runtime: commands::CopilotAccountRuntime::default(),
        user_extensions: user_extensions.clone(),
        db_executor,
        run_event_outboxes,
        subagent_lifecycle: subagent_lifecycle::SubagentLifecycleRuntime::default(),
        context_compaction,
        media_generation,
        #[cfg(feature = "video")]
        whisper_busy: Arc::new(AtomicBool::new(false)),
        #[cfg(feature = "video")]
        voice_audio_spool,
        #[cfg(feature = "video")]
        voice_spool_append_permits: Arc::new(tokio::sync::Semaphore::new(4)),
        scan_lock: Arc::new(std::sync::Mutex::new(())),
        background_work,
    });
    app.manage(AgentState {
        sessions: nexa_core::runtime::AgentSessionManager::new(),
    });
    app.manage(McpManagerState {
        manager: Arc::new(nexa_core::mcp::McpManager::new()),
    });
    app.manage(ApprovalState::default());
    app.manage(RealtimeTranscriptionState::default());
    app.manage(commands::remote_voice::RemoteVoiceState::default());
    app.manage(commands::LiveState::default());
    app.manage(commands::KnowledgeExports::default());
    app.manage(preview_tool::PreviewBridgeState::default());
    app.manage(commands::TerminalState::default());
    app.manage(browser::BrowserState::new(
        app.clone(),
        data_dir.join("browser-profiles"),
    ));
    app.manage(DownloadCancelFlag(Arc::new(AtomicBool::new(false))));
    let app_config = db.load_app_config().unwrap_or_default();
    companion_window::create_companion_window(app, &app_config.companion);
    desktop_control_status::initialize(app);
    install_tray(app, &app_config.ui_locale)?;
    // Tokenizer tables are local and shared by normal chat and Fast. Warm
    // them independently of UI readiness, without opening a provider session.
    tauri::async_runtime::spawn_blocking(nexa_core::conversation::memory::warm_chat_tokenizers);

    // Initialise the file watcher for auto-indexing.
    let handle = app.clone();
    commands::init_watcher(handle, background_work_receiver);
    commands::init_task_orchestrator_scheduler(app.clone());
    commands::init_dreaming_scheduler(app.clone());

    Ok(())
}

fn main() {
    if control_standby::helper_requested() {
        return;
    }
    #[cfg(windows)]
    if std::env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == desktop_control_status::cursor::ARG)
    {
        desktop_control_status::cursor::worker();
        return;
    }
    if std::env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == "--nexa-mcp-stdio")
    {
        if agent_runtime::acp::host_tools::stdio_proxy().is_err() {
            std::process::exit(1);
        }
        return;
    }
    control_standby::starting();
    let (ready, receiver) = tokio::sync::watch::channel(None);
    let app = tauri::Builder::default()
        .manage(DesktopStartup(receiver))
        .manage(computer_use_shortcut::ComputerUseShortcut::default())
        .invoke_system(command_dispatch::main_frame_invoke_script())
        .manage(chat_ui_preview::ChatUiPreviewState::default())
        .on_window_event(chat_ui_preview::on_window_event)
        .on_page_load(desktop_control_status::on_page_load)
        .register_uri_scheme_protocol("nexa-ui", |context, request| {
            chat_ui_preview::respond(context.app_handle(), request)
        })
        .plugin(tauri_plugin_shell::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .plugin(
            tauri_plugin_window_state::Builder::default()
                .with_state_flags(persisted_window_state_flags())
                .with_denylist(&["desktop-control-status","fast-pointer-reply","fast-drawing"])
                .build(),
        )
        .setup(move |app| {
            let handle = app.handle().clone();
            tauri::async_runtime::spawn_blocking(move || {
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    initialize_desktop(&handle)
                }))
                .map_err(|_| "Desktop initialization stopped unexpectedly".to_string())
                .and_then(|result| result.map_err(|error| error.to_string()));
                if let Err(error) = &result {
                    log::error!("Desktop initialization failed: {error}");
                }
                ready.send_replace(Some(result));
            });
            Ok(())
        })
        .invoke_handler(nexa_desktop_command::handler![
            async wait_for_desktop_startup(startup),
            chat_ui_preview::create_chat_ui_preview_cmd,
            chat_ui_preview::release_chat_ui_preview_cmd,
            // Sources
            commands::add_source,
            async commands::list_sources(state),
            async commands::get_source(state, source_id),
            async commands::list_source_tree_cmd(state, source_id, relative_path, depth, limit, offset),
            commands::update_source,
            commands::delete_source,
            // Ingest
            async commands::scan_source(state, app_handle, source_id),
            async commands::list_knowledge_jobs(state),
            async commands::get_source_index_health(state),
            async commands::get_knowledge_services_config(state),
            async commands::save_knowledge_services_config(state, config),
            async commands::resolve_collection_passage(state, document_id, path, quote, anchor),
            async commands::project_has_git_workspace(state, project_id),
            async commands::save_evidence_report(app, state, request),
            async commands::get_collection_review(state, id),
            async commands::set_claim_comparison(state, id, input),
            async commands::add_collection_claim(state, id, input),
            async commands::remove_collection_claim(state, id, claim_id),
            async commands::set_observation_origin(state, id, input),
            async commands::check_collection_report(state, id, report_id),
            async commands::list_evidence_collections(state),
            async commands::get_evidence_collection(state, id),
            async commands::create_evidence_collection(state, title),
            async commands::save_collection_evidence(state, id, reference),
            async commands::review_collection_evidence(state, id, reference, assessment),
            async commands::delete_evidence_collection(state, id),
            async commands::list_research_sets(state),
            async commands::list_extraction_batches(state, source_id),
            async commands::save_extraction_batch(state, batch),
            async commands::read_extraction_document(state, source_id, id),
            async commands::get_research_set(state, id),
            async commands::create_research_set(state, input),
            async commands::refresh_research_set(state, app_handle, id),
            async commands::review_research_cell(state, input),
            async commands::delete_research_set(state, id),
            async commands::scan_all_sources(state, app_handle),
            // Search
            async commands::search(state, query_text, filters, limit, offset),
            async commands::get_evidence_card(state, chunk_id),
            async commands::resolve_evidence_ref(state, reference),
            async commands::get_evidence_context(state, reference),
            async commands::get_document_outline(state, reference, after_index),
            async commands::get_evidence_cards(state, chunk_ids),
            // Index
            async commands::get_index_stats(state),
            async commands::get_database_storage_stats_cmd(state),
            async commands::get_storage_usage_cmd(state),
            async commands::optimize_local_storage_cmd(state, live),
            commands::set_storage_report_access_cmd,
            commands::schedule_database_protection_cmd,
            async commands::get_conversation_storage_page_cmd(state, scope, cursor),
            async commands::archive_conversations_batch_cmd(state, ids),
            async commands::rebuild_index(state, app_handle),
            // Playbooks
            async commands::create_playbook(state, title, description, query_text),
            async remote_workspace::workspace_send_pack(app, state, device_id, kind, id),
            async remote_workspace::workspace_pins(state, legacy, id, pinned),
            async remote_workspace::workspace_asset_inbox(app, state, id, accept),
            async commands::list_playbooks(state),
            async commands::get_playbook(state, playbook_id),
            async commands::update_playbook(state, playbook_id, title, description),
            async commands::delete_playbook(state, playbook_id),
            // Citations
            async commands::add_citation(state, playbook_id, chunk_id, note, sort_order),
            async commands::list_citations(state, playbook_id),
            async commands::remove_citation(state, citation_id),
            // Query log
            async commands::get_recent_queries(state, limit),
            async commands::clear_recent_queries(state),
            // Hybrid search
            async commands::hybrid_search(state, query_text, filters, limit, offset),
            // Answer cache
            // Embeddings
            async commands::embed_source(state, app_handle, source_id),
            async commands::rebuild_embeddings(state, app_handle),
            // Feedback
            commands::add_feedback,
            async commands::get_feedback_for_query(state, query_text),
            async commands::delete_feedback(state, feedback_id),
            commands::set_message_feedback_cmd,
            async commands::get_message_feedback_cmd(state, message_id),
            // Privacy
            async commands::get_privacy_config(state),
            async commands::save_privacy_config(state, app_handle, config),
            // Index (extra)
            async commands::optimize_fts_index(state, app_handle),
            // Citations (extra)
            async commands::update_citation_note(state, citation_id, note),
            async commands::reorder_citations(state, playbook_id, citation_ids),
            // Embedder config
            async commands::get_embedder_config_cmd(state),
            async commands::get_embedding_index_status_cmd(state, config),
            async commands::get_vector_store_config_cmd(state),
            async commands::save_vector_store_config_cmd(state, config),
            async commands::get_vector_store_status_cmd(state),
            async commands::test_vector_store_connection_cmd(state, config),
            async commands::sync_vector_store_cmd(state),
            commands::cancel_vector_store_sync_cmd,
            async commands::save_embedder_config_cmd(state, config),
            async commands::test_api_connection_cmd(state, connection_id, api_key, base_url, model, dimensions),
            async commands::check_local_model_cmd(local_model, model_path),
            async commands::download_local_model_cmd(app_handle, state, local_model, model_path, cancel_flag),
            commands::cancel_model_download_cmd,
            async commands::delete_local_model_cmd(local_model, model_path),
            // File
            async commands::open_file_in_default_app(path),
            async commands::show_in_file_explorer(path),
            async commands::preview_pdf_page_cmd(state, path, conversation_id, expected_hash, page),
            async commands::preview_file_cmd(state, app_handle, path, conversation_id, verify_content_hash, start_line, focus_slide, sheet_window),
            remote::remote_status_cmd,
            async remote::start_remote_cmd(app, state, options),
            async remote::stop_remote_cmd(app, state),
            async remote::revoke_remote_device_cmd(app, state, device_id),
            remote::remote_pairing_cmd,
            async remote::remote_service_accounts_cmd(app, device_id, action, ids),
            async commands::prepare_html_preview_cmd(browser, path, conversation_id, resource_paths),
            commands::release_html_preview_cmd,
            preview_tool::pending_preview_requests_cmd,
            async preview_tool::open_agent_html_preview_cmd(state, browser, request_id),
            async preview_tool::present_agent_html_preview_cmd(state, browser, request_id),
            preview_tool::acknowledge_preview_request_cmd,
            async commands::save_text_file_cmd(state, input),
            async commands::field_workbook_cmd(app, state, path, request),
            async commands::save_handoff_lesson_cmd(app, content),
            async commands::read_generated_image_data_url_cmd(path, media_type),
            async commands::read_inline_image_data_url_cmd(state, path, conversation_id),
            async commands::save_generated_image_cmd(input),
            // Watcher
            commands::start_watching,
            commands::stop_watching,
            commands::get_watcher_status,
            // Personas
            commands::list_personas_cmd,
            async commands::save_persona_cmd(state, input),
            async commands::delete_persona_cmd(state, id),
            async commands::toggle_persona_cmd(state, id, enabled),
            // Projects
            async commands::create_workspace_folder_cmd(path),
            async commands::create_project_cmd(state, input),
            async commands::list_projects_cmd(state),
            async commands::get_project_cmd(state, id),
            async commands::update_project_cmd(state, id, input),
            async commands::delete_project_cmd(state, id),
            async commands::list_project_memories_cmd(state, project_id),
            async commands::list_rule_samples_cmd(state, project_id),
            async commands::list_practice_connections_cmd(state),
            async commands::compare_project_rule_cmd(state, project_id, message_id, connection_id, rule),
            async commands::rehearse_evidence_cmd(state, connection_id, reference, comparison, language),
            async commands::review_rehearsal_answer_cmd(state, connection_id, reference, comparison, question, answer, language),
            commands::get_project_workspace_cmd,
            async commands::get_project_rules_cmd(state, project_id, conversation_id, path),
            async commands::get_project_hooks_cmd(state, project_id),
            async commands::save_project_hook_cmd(state, project_id, hook),
            async commands::delete_project_hook_cmd(state, project_id, id),
            async commands::get_project_narrative_cmd(state, project_id, query),
            async commands::get_companion_projection_cmd(state, run_id),
            async commands::scan_companion_packs_cmd(app, state),
            async commands::import_companion_pack_cmd(app, manifest_path),
            async commands::read_companion_asset_cmd(app, state, pet_id, content_hash),
            async commands::delete_managed_companion_pack_cmd(app, pet_id, content_hash),
            async commands::get_global_companion_projection_cmd(state),
            async commands::companion_command_cmd(app, state, input),
            commands::update_companion_settings_cmd,
            companion_window::get_companion_settings_cmd,
            companion_window::companion_renderer_ready_cmd,
            companion_window::show_companion_cmd,
            companion_window::hide_companion_cmd,
            companion_window::toggle_companion_cmd,
            companion_window::set_companion_interaction_cmd,
            companion_window::persist_companion_position_cmd,
            companion_window::reset_companion_position_cmd,
            companion_window::get_companion_window_diagnostics_cmd,
            async commands::create_project_knowledge_claim_cmd(state, project_id, input),
            commands::review_project_knowledge_claim_cmd,
            async commands::create_project_memory_cmd(state, project_id, input),
            async commands::update_project_memory_cmd(state, id, input),
            async commands::delete_project_memory_cmd(state, id),
            async commands::conversation_memory_impact_cmd(state, conversation_id),
            commands::move_conversation_to_project_cmd,
            async commands::remove_conversation_from_project_cmd(state, conversation_id),
            // Conversations
            commands::create_conversation_cmd,
            async commands::list_conversations_cmd(state),
            async commands::list_archived_conversations_cmd(state),
            async commands::get_conversation_cmd(state, id),
            async commands::conversation_goal_cmd(state, conversation_id, action, goal_id),
            async commands::get_conversation_turns_cmd(state, conversation_id),
            async commands::get_conversation_timeline_page_cmd(state, conversation_id, before, after, anchor_message_id, limit),
            async commands::get_conversation_timeline_details_cmd(state, conversation_id, anchor_message_id),
            async commands::list_interaction_requests_cmd(state, conversation_id, include_terminal),
            async commands::get_interaction_request_cmd(state, interaction_id),
            async commands::mark_interaction_presented_cmd(state, interaction_id),
            async commands::mark_interaction_partially_answered_cmd(state, interaction_id),
            async commands::append_interaction_supplement_cmd(state, interaction_id, content),
            async commands::submit_interaction_response_cmd(state, input),
            async commands::get_interaction_response_cmd(state, interaction_id),
            async commands::acknowledge_interaction_cmd(state, interaction_id),
            async commands::cancel_interaction_cmd(state, interaction_id),
            async commands::supersede_interaction_cmd(state, interaction_id),
            async commands::fail_interaction_cmd(state, interaction_id),
            async commands::get_agent_task_runs_cmd(state, conversation_id),
            async commands::list_recent_agent_task_runs_cmd(state, limit),
            async commands::list_agent_task_run_summaries_cmd(state, limit, cursor, status, project_id),
            async commands::get_agent_task_run_summary_cmd(state, run_id),
            async commands::get_agent_task_run_plan_cmd(state, run_id),
            async commands::get_agent_task_run_events_cmd(state, run_id),
            async commands::get_agent_task_history_cmd(state, run_id, include_developer),
            async commands::get_agent_run_events_cmd(state, run_id, after_event_seq),
            async commands::get_agent_run_event_page_cmd(state, run_id, after_event_seq, durable_high_water),
            async commands::get_run_usage_snapshot_cmd(state, run_id),
            async commands::conversation_git_status_cmd(state, terminal, conversation_id),
            async commands::list_worker_candidates_cmd(state, conversation_id, project_id),
            async commands::export_worker_candidate_backup_cmd(app, state, conversation_id, id),
            async commands::read_worker_candidate_diff_cmd(state, conversation_id, id),
            async commands::decide_worker_candidate_cmd(state, conversation_id, id, accept),
            async commands::get_chat_worktree_cmd(state, conversation_id),
            async commands::list_project_worktree_bindings_cmd(state, project_id),
            async commands::code_review_cmd(state, conversation_id, request),
            async commands::change_chat_worktree_cmd(state, conversation_id, action, start_ref),
            async commands::conversation_git_diff_cmd(state, terminal, conversation_id, source_id, path, staged),
            async commands::get_conversation_usage_snapshot_cmd(state, conversation_id),
            async commands::get_ai_usage_analytics_cmd(state, filter),
            async commands::delete_ai_usage_records_cmd(state, filter),
            commands::export_ai_usage_cmd,
            async commands::get_agent_subtask_runs_cmd(state, run_id),
            async commands::read_subagent_workspace_cmd(state, conversation_id, id, after_seq, wait_ms),
            async commands::control_subagent_workspace_cmd(state, conversation_id, agent_id, action, input),
            async commands::get_agent_execution_graph_cmd(state, run_id),
            async commands::get_agent_task_artifacts_cmd(state, run_id),
            async commands::list_agent_task_artifact_summaries_cmd(state, run_id),
            async commands::get_agent_task_artifact_detail_cmd(state, run_id, artifact_id),
            async commands::list_persisted_agent_task_artifacts_cmd(state, run_id),
            async commands::create_agent_task_artifact_cmd(state, run_id, input),
            async commands::update_agent_task_artifact_cmd(state, artifact_id, input),
            async commands::list_agent_task_artifact_versions_cmd(state, artifact_id),
            async commands::pause_agent_task_run_cmd(state, agent_state, approval_state, run_id),
            commands::list_task_resume_checkpoints_cmd,
            commands::get_task_resume_prompt_cmd,
            commands::get_investigation_graph_cmd,
            async commands::list_tool_access_map_cmd(state, mcp_state, worker_only),
            commands::list_capability_packages_cmd,
            async commands::get_package_host_snapshot_cmd(state, project_id),
            async commands::approve_knowledge_export(window, state, exports, source_ids),
            commands::list_knowledge_exports,
            commands::revoke_knowledge_export,
            async commands::set_package_host_package_enabled_cmd(state, package_id, enabled, project_id),
            async commands::set_package_host_package_health_cmd(state, package_id, health_state, project_id),
            commands::list_project_tools_cmd,
            async commands::update_conversation_collection_context_cmd(state, id, collection_context),
            commands::update_conversation_persona_cmd,
            commands::update_conversation_model_cmd,
            async commands::delete_conversation_cmd(state, id),
            async commands::archive_conversation_cmd(state, agent_state, id),
            async commands::unarchive_conversation_cmd(state, id),
            async commands::delete_conversations_batch_cmd(state, ids, scope),
            async commands::delete_all_conversations_cmd(state),
            async commands::rename_conversation_cmd(state, id, title),
            async commands::generate_title_cmd(state, conversation_id),
            async commands::update_conversation_system_prompt_cmd(state, id, system_prompt),
            // Conversation maintenance
            async commands::get_conversation_stats_cmd(state),
            async commands::cleanup_empty_conversations_cmd(state, days_old),
            async commands::compact_conversation_cmd(state, agent_state, conversation_id),
            async commands::start_context_compaction_cmd(state, agent_state, request),
            async commands::refine_chat_draft_cmd(state, connection_id, model_selection, draft),
            async commands::observe_context_compaction_cmd(state, operation_id, after_seq),
            async commands::cancel_context_compaction_cmd(state, operation_id),
            // Durable media generation jobs
            async commands::create_media_generation_job_cmd(state, request),
            commands::list_video_generation_capabilities_cmd,
            async commands::get_video_generation_settings_cmd(state),
            async commands::save_video_generation_settings_cmd(state, input),
            async commands::get_media_generation_job_cmd(state, job_id),
            async commands::list_recoverable_media_generation_jobs_cmd(state),
            async commands::list_media_generation_provider_events_cmd(state, job_id, after_sequence, limit),
            async commands::request_media_generation_cancellation_cmd(state, request),
            async commands::request_media_generation_remote_deletion_cmd(state, request),
            async commands::delete_media_generation_asset_occurrence_cmd(state, request),
            async commands::delete_media_generation_asset_cmd(state, request),
            async commands::search_conversations_cmd(state, query, limit),
            async commands::search_chat_history_cmd(state, query, archived, before),
            // Conversation checkpoints
            async commands::list_checkpoints_cmd(state, conversation_id),
            async commands::restore_checkpoint_cmd(state, checkpoint_id),
            async commands::branch_checkpoint_cmd(state, checkpoint_id),
            async commands::delete_checkpoint_cmd(state, checkpoint_id),
            async commands::list_file_checkpoints_cmd(state, conversation_id),
            async commands::get_conversation_file_changes_cmd(state, conversation_id, turn_ids),
            async commands::get_turn_file_diff_cmd(state, conversation_id, turn_id, absolute_path),
            async commands::preview_tool_step_cmd(state, step),
            async commands::rewind_tool_step_cmd(state, step, revision, branch_id, restore_files),
            async commands::restore_file_checkpoint_cmd(state, checkpoint_id),
            async commands::delete_file_checkpoint_cmd(state, checkpoint_id),
            // Conversation sources
            async commands::set_conversation_sources_cmd(state, conversation_id, source_ids),
            async commands::get_conversation_sources_cmd(state, conversation_id),
            // User memories
            async commands::list_user_memories_cmd(state),
            async commands::create_user_memory_cmd(state, content, pinned),
            async commands::update_user_memory_cmd(state, id, content),
            async commands::delete_user_memory_cmd(state, id),
            async commands::list_agent_procedural_memories_cmd(state, limit, query),
            async commands::delete_agent_procedural_memory_cmd(state, id),
            // Agent scratchpad
            async commands::get_agent_scratchpad_cmd(state, conversation_id),
            // Agent configs
            async commands::list_agent_configs_cmd(state),
            async commands::save_agent_config_cmd(state, app, config),
            async commands::delete_agent_config_cmd(state, app, id),
            async commands::set_default_agent_config_cmd(state, app, id),
            commands::get_settings_schema_state_v2_cmd,
            async commands::list_settings_profiles_v2_cmd(state),
            async commands::save_settings_profile_v2_cmd(state, profile, expected_revision),
            async commands::save_capability_binding_v2_cmd(state, scope, capability_id, binding, expected_profile_revision),
            async commands::delete_vision_observation_cache_cmd(state, attachment_hash, profile_hash),
            async commands::clear_vision_observation_cache_cmd(state),
            async commands::migrate_settings_schema_v2_cmd(state),
            async commands::rollback_settings_schema_v2_cmd(state),
            async commands::get_capability_registry_projection_cmd(state, scope),
            async commands::set_capability_registry_read_mode_cmd(state, capability_id, scope, mode, expected_revision),
            async commands::test_agent_connection_cmd(config),
            async commands::refresh_provider_model_catalog_cmd(config),
            async commands::import_github_copilot_api_token_cmd(),
            async commands::get_model_context_policy_cmd(state, agent_config_id, model),
            async commands::discover_openrouter_image_models_cmd(),
            async commands::save_model_context_policy_cmd(state, agent_config_id, model, policy),
            commands::list_provider_presets_cmd,
            async commands::get_codex_account_snapshot_cmd(state),
            async commands::start_codex_account_login_cmd(state, kind),
            async commands::cancel_codex_account_login_cmd(state, login_id),
            async commands::logout_codex_account_cmd(state),
            async commands::get_copilot_account_snapshot_cmd(state),
            async commands::list_subscription_models_cmd(state, provider, agent_config_id, model),
            async commands::start_copilot_account_login_cmd(state),
            async commands::cancel_copilot_account_login_cmd(state),
            commands::list_workflow_templates_cmd,
            async commands::list_workflow_packages_cmd(state, project_id),
            commands::save_workflow_automation_cmd,
            commands::preview_workflow_authoring_cmd,
            commands::preview_saved_workflow_run_cmd,
            commands::list_workflow_run_history_cmd,
            commands::material_batch_status_cmd,
            commands::get_workflow_run_snapshot_cmd,
            commands::list_workflow_automations_cmd,
            commands::delete_workflow_automation_cmd,
            commands::set_workflow_automation_enabled_cmd,
            commands::list_due_workflow_automations_cmd,
            commands::list_due_task_orchestrator_queue_cmd,
            commands::preview_workflow_automation_prompt_cmd,
            commands::preview_workflow_automation_schedule_cmd,
            commands::prepare_workflow_automation_delivery_cmd,
            commands::prepare_due_workflow_automation_delivery_cmd,
            commands::queue_workflow_automation_delivery_cmd,
            commands::queue_due_workflow_automation_delivery_cmd,
            async commands::start_workflow_automation_run_cmd(state, agent_state, mcp_state, approval_state, app_handle, id, conversation_id, summary, options),
            commands::start_due_workflow_automation_run_cmd,
            commands::list_workflow_automation_approvals_cmd,
            async commands::approve_workflow_automation_run_cmd(state, agent_state, mcp_state, approval_state, app_handle, run_id, conversation_id),
            commands::deny_workflow_automation_run_cmd,
            commands::record_workflow_automation_run_cmd,
            commands::list_workflow_automation_scheduler_events_cmd,
            commands::list_workflow_automation_scheduler_events_for_task_run_cmd,
            commands::export_workflow_automation_trajectory_cmd,
            // Agent chat
            async commands::agent_chat_cmd(state, agent_state, mcp_state, approval_state, terminal_state, browser_state, app_handle, request),
            async commands::record_agent_frontend_paint_cmd(state, agent_state, app_handle, conversation_id, run_id, turn_id, elapsed_ms, answer),
            async commands::agent_steer_cmd(agent_state, conversation_id, message),
            async commands::agent_lower_reasoning_and_retry_cmd(agent_state, conversation_id),
            async commands::agent_stop_cmd(state, agent_state, approval_state, app_handle, conversation_id, target),
            // Terminal
            commands::terminal_start_session_cmd,
            commands::terminal_appearance_cmd,
            async commands::discover_shell_environments_cmd(),
            commands::terminal_write_session_cmd,
            commands::terminal_resize_session_cmd,
            commands::terminal_close_session_cmd,
            commands::terminal_select_session_cmd,
            commands::terminal_snapshot_session_cmd,
            commands::terminal_list_sessions_cmd,
            // Browser Workspace
            async browser::browser_create_session_cmd(state, input),
            browser::browser_list_sessions_cmd,
            browser::browser_active_session_cmd,
            async browser::browser_open_tab_cmd(state, session_id, url, bounds),
            async browser::browser_open_popup_cmd(state, session_id, source_tab_id, url, bounds),
            async browser::browser_navigate_cmd(state, session_id, tab_id, url),
            browser::browser_activate_tab_cmd,
            async browser::browser_set_bounds_cmd(state, session_id, bounds, visible, visibility_revision),
            browser::browser_go_back_cmd,
            browser::browser_go_forward_cmd,
            browser::browser_reload_cmd,
            browser::browser_stop_cmd,
            async browser::browser_begin_element_pick_cmd(state, session_id, tab_id),
            async browser::browser_begin_region_pick_cmd(state, session_id, tab_id),
            async browser::browser_take_pick_cmd(state, session_id, tab_id),
            async browser::browser_selected_text_cmd(state, session_id, tab_id),
            browser::browser_acquire_control_cmd,
            async browser::browser_close_tab_cmd(state, session_id, tab_id),
            async browser::browser_close_session_cmd(state, session_id),
            // Model info
            commands::get_model_context_window_resolution,
            // Image attachment
            commands::prepare_image_attachment,
            // App Config
            async commands::get_app_config_cmd(state, resolve_speech),
            async commands::save_computer_use_mode_cmd(state, mode),
            commands::save_app_config_cmd,
            async commands::link_provider_capabilities_cmd(state, connection_id, patch),
            async commands::get_appearance_registry_cmd(state),
            async commands::hydrate_appearance_registry_cmd(state, plugins, active_theme_id),
            commands::apply_appearance_plugin_cmd,
            commands::activate_appearance_cmd,
            commands::rollback_appearance_cmd,
            commands::remove_appearance_cmd,
            update_tray_menu_cmd,
            computer_use_shortcut::set_computer_use_shortcut_cmd,
            control_standby::control_standby_cmd,
            control_standby::take_control_launch_cmd,
            async commands::synthesize_speech_preview_cmd(app_handle, state, text, config),
            async commands::refresh_tts_voice_catalog_cmd(config),
            commands::clear_speech_cache_cmd,
            async commands::generate_theme_resource_plugin_cmd(state, description),
            async commands::generate_theme_background_cmd(app_handle, state, prompt),
            async commands::import_theme_background_cmd(app_handle, source_path),
            async commands::list_font_assets_cmd(app_handle),
            async commands::import_font_assets_cmd(app_handle, source_path),
            async commands::remove_font_asset_cmd(app_handle, asset_id),
            commands::resolve_theme_background_cmd,
            commands::garbage_collect_theme_assets_cmd,
            async commands::get_web_search_status_cmd(state, web_search),
            async commands::check_office_runtime_cmd(app_handle),
            async commands::prepare_office_runtime_cmd(app_handle, _state),
            async commands::check_update_from_source_cmd(webview, source, timeout, custom_mirror),
            // Setup Wizard
            async commands::get_wizard_state_cmd(state),
            async commands::set_wizard_completed_cmd(state),
            async commands::reset_wizard_cmd(state),
            // OCR
            async commands::get_ocr_config_cmd(state),
            async commands::save_ocr_config_cmd(state, config),
            async commands::check_ocr_models_cmd(config),
            async commands::download_ocr_models_cmd(app_handle, state, config),
            commands::delete_ocr_models_cmd,
            commands::get_managed_model_paths_cmd,
            async commands::consolidate_model_storage_cmd(state, root),
            // Video
            #[cfg(feature = "video")]
            async commands::get_video_config_cmd(state),
            #[cfg(feature = "video")]
            async commands::save_video_config_cmd(state, config),
            #[cfg(feature = "video")]
            async commands::get_media_runtime_status_cmd(state),
            #[cfg(feature = "video")]
            async commands::check_whisper_model_cmd(config),
            #[cfg(feature = "video")]
            async commands::download_whisper_model_cmd(app_handle, state, config),
            #[cfg(feature = "video")]
            commands::delete_whisper_model_cmd,
            #[cfg(feature = "video")]
            async commands::start_voice_audio_spool_cmd(sample_rate, state),
            #[cfg(feature = "video")]
            async commands::append_voice_audio_spool_cmd(request, state),
            #[cfg(feature = "video")]
            async commands::finish_voice_audio_spool_cmd(session_id, state),
            #[cfg(feature = "video")]
            async commands::list_voice_audio_spools_cmd(state),
            #[cfg(feature = "video")]
            async commands::transcribe_voice_audio_spool_cmd(session_id, state),
            #[cfg(feature = "video")]
            async commands::cancel_voice_audio_spool_cmd(session_id, state),
            async commands::start_realtime_transcription_cmd(app_handle, app_state, realtime_state, live_capture),
            async commands::live_connections_cmd(app),
            async commands::meeting_asr_choices_cmd(app),
            async commands::save_live_voice_account_cmd(app, protocol, base_url, key),
            async commands::remove_live_voice_account_cmd(app, id),
            async commands::test_live_handshake_cmd(app, selection),
            async commands::live_duplex_preference_cmd(app, legacy),
            async commands::save_live_duplex_preference_cmd(app, selection),
            async commands::model_choices::model_choices_cmd(app, connection_id, model),
            async commands::model_choices::worker_route_catalog_cmd(app),
            async commands::model_choices::worker_isolation_check_cmd(app, connection_id, binding),
            async commands::external_agents::acp_wsl_targets_cmd(),
            async commands::external_agents::get_external_agent_launch_cmd(state, agent_config_id),
            commands::external_agents::get_external_agent_registry_cmd,
            async commands::external_agents::check_external_agent_updates_cmd(force),
            async commands::external_agents::update_external_agent_cmd(state, provider, fingerprint, request_id),
            async commands::external_agents::get_external_agent_usage_cmd(state, agent_config_id, model, conversation_id, project_id),
            async commands::external_agents::save_external_agent_profile_cmd(state, config, launch),
            async commands::external_agents::probe_external_agent_cmd(state, provider, launch, model),
            async commands::external_agents::inspect_external_agent_cmd(state, provider, launch, model, request_id),
            async commands::external_agents::authenticate_external_agent_cmd(app_handle, state, terminals, provider, launch, model, method_id, request_id),
            commands::external_agents::cancel_external_agent_setup_cmd,
            async commands::start_live_cmd(app, request),
            async commands::list_desktop_monitors_cmd(),
            async commands::capture_desktop_monitor_cmd(monitor_id),
            async commands::list_desktop_windows_cmd(),
            async commands::capture_desktop_window_cmd(window_id),
            async remote_screen::remote_screen_share_cmd(app, device_id, source, session_id, control, webview, picker_events),
            remote_screen::remote_screen_picker_reply_cmd,
            remote_screen::remote_screen_status_cmd,
            async remote_screen::remote_phone_screen_cmd(app, session_id, arguments),
            remote_screen::remote_phone_screen_open_cmd,
            remote_screen::remote_phone_screen_stop_cmd,
            desktop_control_status::desktop_control_status_cmd,
            desktop_control_status::panel::open_computer_use_panel_cmd,
            desktop_control_status::panel::computer_use_bar_enabled_cmd,
            desktop_control_status::panel::computer_use_action_pace_cmd,
            desktop_control_status::panel::computer_use_click_review_cmd,
            desktop_control_status::panel::create_fast_workspace_cmd,
            desktop_control_status::panel::fast_control_workflow_cmd,
            desktop_control_status::panel::fast_bar_checkpoint_cmd,
            desktop_control_status::panel::annotation_panel_cmd,
            desktop_control_status::drawing::fast_drawing_cmd,
            desktop_control_status::drawing::fast_drawing_surface_cmd,
            desktop_control_status::panel::fast_local_answer_cmd,
            desktop_control_status::panel::sync_computer_use_panel_cmd,
            async desktop_control_status::panel::computer_use_playback_active_cmd(webview),
            desktop_control_status::panel::read_computer_use_panel_cmd,
            desktop_control_status::panel::fit_computer_use_panel_cmd,
            desktop_control_status::panel::computer_use_panel_action_cmd,
            desktop_control_status::panel::dismiss_computer_use_guides_cmd,
            desktop_control_status::set_desktop_control_appearance_cmd,
            async desktop_control_status::stop_desktop_control_cmd(app, webview, approvals, conversation_id, run_id),
            commands::live_snapshot_cmd,
            commands::live_frame_cmd,
            async commands::live_text_cmd(app, session_id, text),
            async commands::live_audio_cmd(app, request),
            desktop_control_status::reply::fast_pointer_reply_cmd,
            desktop_control_status::reply::fast_pointer_subscribe_cmd,
            async desktop_control_status::reply::fast_pointer_place_cmd(app, webview, revision, width, height, dismiss),
            async commands::start_fast_voice_cmd(app, webview, request, updates),
            commands::dismiss_fast_voice_offer_cmd,
            async commands::fast_voice_text_cmd(app, webview, session_id, text),
            async commands::fast_voice_audio_cmd(app, webview, request),
            async commands::stop_fast_voice_cmd(app, webview, session_id),
            commands::truncate_live_playback_cmd,
            commands::live_resolve_delegation_cmd,
            async commands::stop_live_cmd(app, session_id),
            async commands::edit_live_meeting_cmd(app, session_id, meeting),
            async commands::summarize_live_cmd(app, session_id, connection_id, model_selection),
            async commands::list_live_records_cmd(state, before),
            async commands::load_live_record_cmd(state, session_id),
            async commands::delete_live_record_cmd(state, session_id),
            async commands::append_realtime_transcription_audio_cmd(request, state),
            async commands::finish_realtime_transcription_cmd(session_id, state),
            async commands::cancel_realtime_transcription_cmd(session_id, state),
            #[cfg(feature = "video")]
            async commands::check_ffmpeg_cmd(config),
            #[cfg(feature = "video")]
            async commands::download_ffmpeg_cmd(app_handle, state),
            #[cfg(feature = "video")]
            async commands::analyze_video_cmd(app_handle, state, path),
            #[cfg(feature = "video")]
            async commands::get_video_transcript_cmd(state, file_path),
            #[cfg(feature = "video")]
            async commands::get_video_metadata_cmd(state, file_path),
            // Skills
            commands::list_skills_cmd,
            async commands::compare_skill_runs_cmd(state, id),
            commands::get_user_extension_layout_cmd,
            commands::reload_user_skill_files_cmd,
            commands::save_skill_cmd,
            commands::delete_skill_cmd,
            commands::toggle_skill_cmd,
            commands::list_builtin_skills_cmd,
            commands::import_skill_from_md_cmd,
            commands::parse_skill_markdown_cmd,
            commands::inspect_skill_install_source_cmd,
            commands::install_skills_from_source_cmd,
            async commands::inspect_skill_install_sources_cmd(sources),
            async commands::install_skills_from_sources_cmd(state, sources, selection, replace_existing, accept_blocked_warnings),
            commands::export_skill_to_md_cmd,
            commands::scan_skill_content_cmd,
            commands::list_skill_change_proposals_cmd,
            commands::apply_skill_change_proposal_cmd,
            commands::reject_skill_change_proposal_cmd,
            commands::discover_skills_in_directory_cmd,
            commands::import_skills_from_directory_cmd,
            // MCP
            commands::list_mcp_servers_cmd,
            commands::prepare_mcp_config_file_cmd,
            async commands::reload_mcp_config_file_cmd(state, mcp_state),
            async commands::save_mcp_server_cmd(state, mcp_state, input),
            async commands::delete_mcp_server_cmd(state, mcp_state, id),
            async commands::toggle_mcp_server_cmd(state, mcp_state, id, enabled),
            async commands::test_mcp_server_cmd(state, mcp_state, id),
            commands::test_mcp_server_direct_cmd,
            async commands::list_mcp_tools_cmd(state, mcp_state, server_id),
            async commands::get_mcp_content_catalog_cmd(state, mcp_state, server_id),
            async commands::read_mcp_content_cmd(state, mcp_state, server_id, authority_epoch, request),
            commands::get_mcp_oauth_status_cmd,
            async commands::configure_mcp_oauth_cmd(state, mcp_state, id, config),
            async commands::begin_mcp_oauth_cmd(app, state, mcp_state, id),
            async commands::disconnect_mcp_oauth_cmd(state, mcp_state, id, revoke_remote),
            // Trace analytics
            async commands::export_agent_task_trajectory_cmd(state, run_id, redaction_profile),
            async commands::save_agent_trajectory_cmd(state, trajectory),
            async commands::load_agent_trajectory_cmd(state, trajectory_id),
            async commands::list_agent_trajectories_cmd(state, limit),
            async commands::run_trajectory_eval_pack_cmd(state, pack),
            async commands::compare_trajectory_replay_cmd(state, request),
            async commands::replay_trajectory_session_cmd(state, trajectory_id, runtime_mode),
            async commands::run_stored_trajectory_smoke_eval_cmd(state, limit),
            async commands::run_developer_eval_smoke_workflow_cmd(state, trajectory_limit),
            async commands::run_developer_eval_nightly_workflow_cmd(state),
            commands::run_agent_quality_eval_cmd,
            commands::get_learning_governance_snapshot_cmd,
            async commands::capture_browser_evidence_cmd(state, url, max_length, mode),
            // Knowledge compilation
            async commands::compile_document_cmd(state, app_handle, doc_id),
            async commands::compile_pending_documents_cmd(state, app_handle, limit),
            async commands::get_compile_stats_cmd(state),
            async commands::get_knowledge_map_cmd(state, limit),
            async commands::get_knowledge_graph_cmd(state, limit, source_id, path_prefix, entity_types, relation_types, min_strength, explore),
            commands::run_knowledge_health_check_cmd,
            async commands::compile_after_scan_cmd(state, app_handle, limit),
            commands::start_dream_cmd,
            async commands::list_dream_runs_cmd(state, limit),
            async commands::list_dream_run_events_cmd(state, run_id),
            async commands::list_dream_artifacts_cmd(state, status, kind, limit),
            async commands::apply_dream_artifact_cmd(state, artifact_id),
            async commands::update_dream_artifact_cmd(state, artifact_id, input),
            async commands::reject_dream_artifact_cmd(state, artifact_id),
            async commands::undo_dream_artifact_cmd(state, artifact_id),
            // Scan errors
            async commands::get_scan_errors_cmd(state, source_id),
            async commands::clear_scan_errors_cmd(state, source_id),
            async commands::clear_scan_error_cmd(state, source_id, path),
            // Knowledge loop
            commands::get_knowledge_gaps_cmd,
            commands::suggest_explorations_cmd,
            // Tool approval
            async commands::approve_tool_call_cmd(approval_state, request_id, decision),
            async commands::list_pending_tool_approvals_cmd(state, approval_state),
            commands::list_tool_permission_policies_cmd,
            commands::delete_tool_permission_policy_cmd,
            commands::clear_tool_permission_policies_cmd,
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application");

    app.run(|app_handle, event| match event {
        tauri::RunEvent::WindowEvent {
            label,
            event: tauri::WindowEvent::Focused(true),
            ..
        } if label == "main" => {
            if let Some(scheduler) = app_handle.try_state::<TaskOrchestratorSchedulerState>() {
                scheduler.wake.notify_one();
            }
        }
        tauri::RunEvent::WindowEvent {
            label,
            event: tauri::WindowEvent::CloseRequested { api, .. },
            ..
        } if label == "main" => {
            api.prevent_close();
            let app_handle = app_handle.clone();
            tauri::async_runtime::spawn_blocking(move || {
                let app_handle = &app_handle;
                let config = app_handle
                    .try_state::<AppState>()
                    .and_then(|state| state.db.load_app_config().ok());
                let close_action = main_window_close_action(
                    config.as_ref().map_or(WindowCloseBehavior::Exit, |config| {
                        config.window_close_behavior
                    }),
                );
                match close_action {
                    MainWindowCloseAction::MinimizeToTray => {
                        if let Some(window) = app_handle.get_window("main") {
                            let _ = window.hide();
                        }
                        let _ = app_handle.emit("companion://main-visibility", false);
                        if config
                            .as_ref()
                            .is_some_and(|config| !config.companion.continue_when_main_hidden)
                        {
                            if let Err(error) = companion_window::hide_companion(app_handle) {
                                log::warn!(
                                    "Failed to hide Desktop Pet with the main window: {error}"
                                );
                            }
                        }
                    }
                    MainWindowCloseAction::ExitApplication => {
                        // Closing only the main webview leaves the independent
                        // Companion window and tray alive. Direct-exit mode owns
                        // the process lifecycle, so terminate the whole Tauri app.
                        request_application_exit(app_handle);
                    }
                }
            });
        }
        tauri::RunEvent::WindowEvent { label, event, .. } => {
            desktop_control_status::on_window_event(app_handle, &label, &event)
        }
        tauri::RunEvent::Exit => {
            if let Some(state) = app_handle.try_state::<commands::AppState>() {
                state.background_work.shutdown();
            }
            if let Some(terminals) = app_handle.try_state::<commands::TerminalState>() {
                terminals.shutdown();
            }
            for error in nexa_core::shell_environment::wsl_process::shutdown_all_blocking() {
                log::warn!("WSL shutdown cleanup: {error}");
            }
            if let Some(remote) = app_handle.try_state::<remote::RemoteState>() {
                remote.shutdown();
            }
            if let Some(browser_state) = app_handle.try_state::<browser::BrowserState>() {
                tauri::async_runtime::block_on(browser_state.close_all_sessions());
            }
            if let Some(scheduler_state) = app_handle.try_state::<TaskOrchestratorSchedulerState>()
            {
                commands::shutdown_task_orchestrator_scheduler(&scheduler_state);
            }
            if let Some(scheduler_state) = app_handle.try_state::<DreamingSchedulerState>() {
                commands::shutdown_dreaming_scheduler(&scheduler_state);
            }
            // Shutdown MCP manager: kill all managed processes
            if let Some(mcp_state) = app_handle.try_state::<McpManagerState>() {
                tauri::async_runtime::block_on(async {
                    mcp_state.manager.shutdown().await;
                });
            }
        }
        _ => {}
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_database_reopens_the_actual_wal_or_keyed_store_without_splitting_it() {
        for keyed in [false, true] {
            let home = tempfile::tempdir().unwrap();
            let data = home.path().join("com.nexa.desktop");
            let prior = if keyed {
                home.path().join("com.askmyself.desktop")
            } else {
                data.clone()
            };
            std::fs::create_dir_all(&data).unwrap();
            std::fs::create_dir_all(&prior).unwrap();
            let path = prior.join("ask-myself.db");
            let writer = if keyed {
                Database::open_private(&path)
            } else {
                Database::new(&path)
            }
            .unwrap();
            let chat = writer
                .create_conversation(&nexa_core::conversation::CreateConversationInput {
                    provider: "local".into(),
                    model: "test".into(),
                    system_prompt: None,
                    collection_context: None,
                    project_id: None,
                    persona_id: None,
                })
                .unwrap();
            if keyed {
                drop(writer);
                #[cfg(windows)]
                assert!(prior.join("ask-myself.db.key").is_file());
            } else {
                assert!(prior.join("ask-myself.db-wal").is_file());
            }
            let selected = desktop_database_path(&data).unwrap();
            assert_eq!(selected, path);
            let db = Database::open_private(&selected).unwrap();
            assert_eq!(db.get_conversation(&chat.id).unwrap().id, chat.id);
            assert_eq!(desktop_database_path(&data).unwrap(), path);
            assert!(!data.join("nexa.db").exists());
            assert!(!data.join("nexa.db.key").exists());
        }
    }

    #[test]
    fn legacy_database_preserves_current_precedence_and_refuses_orphan_sidecars() {
        let home = tempfile::tempdir().unwrap();
        let data = home.path().join("com.nexa.desktop");
        let legacy = home.path().join("com.askmyself.desktop");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::create_dir_all(&legacy).unwrap();
        let canonical = data.join("nexa.db");
        assert_eq!(desktop_database_path(&data).unwrap(), canonical);
        for suffix in [
            ".key",
            ".key.deferred",
            ".key.pending",
            "-wal",
            "-shm",
            "-journal",
        ] {
            let sidecar = legacy.join(format!("nexa.db{suffix}"));
            std::fs::write(&sidecar, b"existing").unwrap();
            assert!(desktop_database_path(&data).is_err());
            assert!(!canonical.exists());
            std::fs::remove_file(sidecar).unwrap();
        }
        let prior = legacy.join("nexa.db");
        std::fs::write(&prior, b"legacy").unwrap();
        std::fs::write(&canonical, []).unwrap();
        assert_eq!(desktop_database_path(&data).unwrap(), prior);
        std::fs::write(&canonical, b"current").unwrap();
        assert_eq!(desktop_database_path(&data).unwrap(), canonical);
        assert_eq!(std::fs::read(prior).unwrap(), b"legacy");
    }

    #[test]
    fn persisted_window_state_never_restores_native_decorations_or_visibility() {
        let flags = persisted_window_state_flags();

        assert!(!flags.contains(StateFlags::DECORATIONS));
        assert!(!flags.contains(StateFlags::VISIBLE));
        assert!(flags.contains(
            StateFlags::SIZE
                | StateFlags::POSITION
                | StateFlags::MAXIMIZED
                | StateFlags::FULLSCREEN
        ));
    }

    #[test]
    fn direct_close_exits_the_application_instead_of_only_the_main_window() {
        assert_eq!(
            main_window_close_action(WindowCloseBehavior::Exit),
            MainWindowCloseAction::ExitApplication
        );
        assert_eq!(
            main_window_close_action(WindowCloseBehavior::MinimizeToTray),
            MainWindowCloseAction::MinimizeToTray
        );
    }
}
