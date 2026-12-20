use std::sync::Mutex;

use nexa_core::app_settings::{
    CompanionAnchor, CompanionDisplayMode, CompanionInteractionMode, CompanionLogicalPosition,
    CompanionSettings,
};
use serde::Serialize;
use tauri::{
    AppHandle, Emitter, LogicalSize, Manager, PhysicalPosition, PhysicalRect, PhysicalSize,
    WebviewUrl, WebviewWindow, WebviewWindowBuilder,
};

use crate::commands::AppState;

pub const COMPANION_WINDOW_LABEL: &str = "companion";
// This viewport is the single size authority. The renderer fills it and never
// applies the user scale a second time.
const COMPANION_WIDTH: f64 = 144.0;
const COMPANION_HEIGHT: f64 = 168.0;
const WORK_AREA_MARGIN: i32 = 12;

#[derive(Debug, Default)]
pub struct CompanionWindowState {
    inner: Mutex<CompanionWindowRuntime>,
}

#[derive(Debug, Default)]
struct CompanionWindowRuntime {
    creating: bool,
    generation: u64,
    renderer_ready: bool,
    settings: CompanionSettings,
    pending_show: bool,
    last_error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CompanionWindowDiagnostics {
    pub platform: &'static str,
    pub window_available: bool,
    pub renderer_ready: bool,
    pub visible: bool,
    pub click_through: bool,
    pub last_error: Option<String>,
    pub limitations: Vec<&'static str>,
}

fn record_error(app: &AppHandle, error: impl Into<String>) {
    let error = error.into();
    log::warn!("[companion-window] {error}");
    if let Some(state) = app.try_state::<CompanionWindowState>() {
        if let Ok(mut runtime) = state.inner.lock() {
            runtime.last_error = Some(error);
        }
    }
}

fn work_area_bounds(
    area: &PhysicalRect<i32, u32>,
    window_size: PhysicalSize<u32>,
) -> (i32, i32, i32, i32) {
    let min_x = area.position.x.saturating_add(WORK_AREA_MARGIN);
    let min_y = area.position.y.saturating_add(WORK_AREA_MARGIN);
    let max_x = area
        .position
        .x
        .saturating_add(area.size.width.saturating_sub(window_size.width) as i32)
        .saturating_sub(WORK_AREA_MARGIN)
        .max(min_x);
    let max_y = area
        .position
        .y
        .saturating_add(area.size.height.saturating_sub(window_size.height) as i32)
        .saturating_sub(WORK_AREA_MARGIN)
        .max(min_y);
    (min_x, min_y, max_x, max_y)
}

fn clamp_position_to_work_area(
    area: &PhysicalRect<i32, u32>,
    window_size: PhysicalSize<u32>,
    position: PhysicalPosition<i32>,
) -> PhysicalPosition<i32> {
    let (min_x, min_y, max_x, max_y) = work_area_bounds(area, window_size);
    PhysicalPosition::new(
        position.x.clamp(min_x, max_x),
        position.y.clamp(min_y, max_y),
    )
}

fn monitor_identity(monitor: &tauri::Monitor) -> String {
    format!(
        "{}@{}:{}:{}x{}",
        monitor.name().map(String::as_str).unwrap_or("unnamed"),
        monitor.position().x,
        monitor.position().y,
        monitor.size().width,
        monitor.size().height
    )
}

fn target_monitor(window: &WebviewWindow, settings: &CompanionSettings) -> Option<tauri::Monitor> {
    let monitors = window.available_monitors().ok()?;
    settings
        .monitor_id
        .as_deref()
        .and_then(|id| {
            monitors
                .iter()
                .find(|monitor| monitor_identity(monitor) == id)
                .cloned()
        })
        .or_else(|| window.current_monitor().ok().flatten())
        .or_else(|| window.primary_monitor().ok().flatten())
        .or_else(|| monitors.into_iter().next())
}

fn available_area(
    monitor: &tauri::Monitor,
    settings: &CompanionSettings,
) -> PhysicalRect<i32, u32> {
    if settings.avoid_taskbar {
        *monitor.work_area()
    } else {
        PhysicalRect {
            position: *monitor.position(),
            size: *monitor.size(),
        }
    }
}

fn clamped_position(
    monitor: &tauri::Monitor,
    window_size: PhysicalSize<u32>,
    settings: &CompanionSettings,
) -> PhysicalPosition<i32> {
    let area = available_area(monitor, settings);
    let (min_x, _, max_x, max_y) = work_area_bounds(&area, window_size);
    let scale_factor = monitor.scale_factor();
    let (x, y) = match settings.position {
        Some(position) => (
            monitor
                .position()
                .x
                .saturating_add((position.x * scale_factor).round() as i32),
            monitor
                .position()
                .y
                .saturating_add((position.y * scale_factor).round() as i32),
        ),
        None => match settings.anchor {
            CompanionAnchor::BottomLeft => (min_x, max_y),
            CompanionAnchor::BottomRight | CompanionAnchor::Free => (max_x, max_y),
        },
    };
    clamp_position_to_work_area(&area, window_size, PhysicalPosition::new(x, y))
}

fn place_inside_work_area(
    window: &WebviewWindow,
    settings: &CompanionSettings,
) -> Result<(), String> {
    let monitor = target_monitor(window, settings)
        .ok_or_else(|| "No monitor is available for the Companion window".to_string())?;
    let window_size = window
        .outer_size()
        .unwrap_or_else(|_| PhysicalSize::new(COMPANION_WIDTH as u32, COMPANION_HEIGHT as u32));
    let target = clamped_position(&monitor, window_size, settings);
    if window.outer_position().ok() == Some(target) {
        return Ok(());
    }
    window
        .set_position(target)
        .map_err(|error| format!("Failed to position Companion window: {error}"))
}

fn should_reapply_configured_anchor(anchor: CompanionAnchor, has_persisted_position: bool) -> bool {
    !has_persisted_position && !matches!(anchor, CompanionAnchor::Free)
}

fn keep_current_position_inside_work_area(
    window: &WebviewWindow,
    settings: &CompanionSettings,
) -> Result<(), String> {
    if (!settings.auto_walk || settings.lock_position || settings.reduced_motion)
        && should_reapply_configured_anchor(settings.anchor, settings.position.is_some())
    {
        return place_inside_work_area(window, settings);
    }
    let monitor = if settings.allow_monitor_move {
        window
            .current_monitor()
            .ok()
            .flatten()
            .or_else(|| target_monitor(window, settings))
    } else {
        target_monitor(window, settings)
    }
    .ok_or_else(|| "No monitor is available for the Companion window".to_string())?;
    let window_size = window.outer_size().map_err(|error| error.to_string())?;
    let current = window
        .outer_position()
        .map_err(|error| format!("Failed to read Companion window position: {error}"))?;
    let clamped =
        clamp_position_to_work_area(&available_area(&monitor, settings), window_size, current);
    if clamped == current {
        return Ok(());
    }
    window
        .set_position(clamped)
        .map_err(|error| format!("Failed to keep Companion window inside the work area: {error}"))
}

fn apply_window_attributes(
    window: &WebviewWindow,
    settings: &CompanionSettings,
    previous: Option<&CompanionSettings>,
) -> Result<(), String> {
    if let Err(error) = window.set_always_on_top(settings.always_on_top) {
        log::warn!("[companion-window] topmost state is unsupported: {error}");
    }
    if let Err(error) = window.set_visible_on_all_workspaces(settings.visible_on_all_workspaces) {
        log::warn!("[companion-window] all-workspaces visibility is unsupported: {error}");
    }
    if let Err(error) = window.set_ignore_cursor_events(
        settings.interaction_mode == CompanionInteractionMode::ClickThrough,
    ) {
        log::warn!("[companion-window] click-through is unsupported: {error}");
    }
    if previous.is_none_or(|prev| prev.scale != settings.scale) {
        window
            .set_size(LogicalSize::new(
                COMPANION_WIDTH * f64::from(settings.scale),
                COMPANION_HEIGHT * f64::from(settings.scale),
            ))
            .map_err(|error| format!("Failed to scale Companion window: {error}"))?;
    }
    if previous.is_none_or(|prev| {
        prev.position != settings.position
            || prev.anchor != settings.anchor
            || prev.monitor_id != settings.monitor_id
            || prev.scale != settings.scale
            || prev.avoid_taskbar != settings.avoid_taskbar
    }) {
        place_inside_work_area(window, settings)?;
    }
    Ok(())
}

fn should_show_after_change(previous: &CompanionSettings, settings: &CompanionSettings) -> bool {
    settings.enabled
        && settings.display_mode == CompanionDisplayMode::Always
        && (!previous.enabled || previous.display_mode != settings.display_mode)
}

pub fn apply_companion_settings(app: &AppHandle, settings: &CompanionSettings, show: bool) {
    let (previous, show_now) = {
        let Some(state) = app.try_state::<CompanionWindowState>() else {
            return;
        };
        let Ok(mut runtime) = state.inner.lock() else {
            return;
        };
        if runtime.settings == *settings {
            return;
        }
        let previous = std::mem::replace(&mut runtime.settings, settings.clone());
        let request = show && should_show_after_change(&previous, settings);
        if !settings.enabled || previous.display_mode != settings.display_mode {
            runtime.pending_show = false;
        }
        if !settings.enabled {
            runtime.renderer_ready = false;
        }
        if request && !runtime.renderer_ready {
            runtime.pending_show = true;
        }
        (previous, request && runtime.renderer_ready)
    };
    let _ = app.emit("companion://settings-changed", settings);
    let Some(window) = app.get_webview_window(COMPANION_WINDOW_LABEL) else {
        request_renderer(app);
        return;
    };
    if let Err(error) = apply_window_attributes(&window, settings, Some(&previous)) {
        record_error(app, error);
    }
    if !settings.enabled
        || (previous.display_mode != settings.display_mode
            && settings.display_mode == CompanionDisplayMode::Manual)
    {
        if let Err(error) = hide_companion(app) {
            record_error(app, error);
        }
        if !settings.enabled {
            if let Err(error) = window.destroy() {
                record_error(app, error.to_string());
            }
        }
    } else if show_now {
        if let Err(error) = show_companion(app) {
            record_error(app, error);
        }
    }
}

pub fn create_companion_window(app: &AppHandle, settings: &CompanionSettings) {
    app.manage(CompanionWindowState {
        inner: Mutex::new(CompanionWindowRuntime {
            settings: settings.clone(),
            pending_show: settings.enabled
                && settings.auto_show_on_start
                && settings.display_mode == CompanionDisplayMode::Always,
            ..Default::default()
        }),
    });
    request_renderer(app);
}

impl CompanionWindowRuntime {
    fn needs_renderer(&self) -> bool {
        self.settings.enabled
            && (self.pending_show
                || self.settings.display_mode == CompanionDisplayMode::DuringTasks)
    }
}

fn request_renderer(app: &AppHandle) {
    let Some(state) = app.try_state::<CompanionWindowState>() else {
        return;
    };
    {
        let Ok(mut runtime) = state.inner.lock() else {
            return;
        };
        if runtime.creating || !runtime.needs_renderer() {
            return;
        }
        runtime.creating = true;
    }
    // Building WebView2 in a synchronous command or a tray callback can
    // deadlock the message pump. Never hold the settings lock while building.
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        if app.get_webview_window(COMPANION_WINDOW_LABEL).is_none() {
            if let Ok(settings) = load_settings(&app) {
                if settings.enabled {
                    build_renderer(&app, &settings);
                }
            }
        }
        let state = app.state::<CompanionWindowState>();
        if let Ok(mut runtime) = state.inner.lock() {
            runtime.creating = false;
        };
    });
}

fn build_renderer(app: &AppHandle, settings: &CompanionSettings) {
    let builder = WebviewWindowBuilder::new(
        app,
        COMPANION_WINDOW_LABEL,
        WebviewUrl::App("companion".into()),
    )
    .title("Nexa Companion")
    .inner_size(
        COMPANION_WIDTH * f64::from(settings.scale),
        COMPANION_HEIGHT * f64::from(settings.scale),
    )
    .resizable(false)
    .decorations(false)
    .shadow(false)
    .transparent(true)
    .always_on_top(settings.always_on_top)
    .visible_on_all_workspaces(settings.visible_on_all_workspaces)
    .skip_taskbar(true)
    .focused(false)
    .focusable(false)
    .visible(false);

    match builder.build() {
        Ok(window) => {
            let (settings, generation) = {
                let state = app.state::<CompanionWindowState>();
                let Ok(mut runtime) = state.inner.lock() else {
                    return;
                };
                runtime.generation += 1;
                runtime.last_error = None;
                (runtime.settings.clone(), runtime.generation)
            };
            if !settings.enabled {
                let _ = window.destroy();
                return;
            }
            if let Err(error) = apply_window_attributes(&window, &settings, None) {
                record_error(app, error);
            }
            let app_handle = app.clone();
            tauri::async_runtime::spawn(async move {
                let mut interval = tokio::time::interval(std::time::Duration::from_secs(3));
                loop {
                    interval.tick().await;
                    let settings = {
                        let state = app_handle.state::<CompanionWindowState>();
                        let Ok(runtime) = state.inner.lock() else {
                            break;
                        };
                        if generation != runtime.generation || !runtime.settings.enabled {
                            break;
                        }
                        runtime.settings.clone()
                    };
                    let Some(window) = app_handle.get_webview_window(COMPANION_WINDOW_LABEL) else {
                        break;
                    };
                    if settings.enabled && window.is_visible().unwrap_or(false) {
                        // Declarative anchors follow work-area changes. Free or
                        // persisted placement uses the live native position so
                        // automatic roaming is not reset every three seconds.
                        if let Err(error) =
                            keep_current_position_inside_work_area(&window, &settings)
                        {
                            record_error(&app_handle, error);
                        }
                    }
                }
            });
        }
        Err(error) => record_error(
            app,
            format!("Companion window creation is unsupported or failed: {error}"),
        ),
    }
}

fn load_settings(app: &AppHandle) -> Result<CompanionSettings, String> {
    let state = app
        .try_state::<CompanionWindowState>()
        .ok_or("Companion runtime is unavailable")?;
    let runtime = state
        .inner
        .lock()
        .map_err(|_| "Companion runtime lock is poisoned")?;
    Ok(runtime.settings.clone())
}

#[tauri::command]
pub fn get_companion_settings_cmd(app: AppHandle) -> Result<CompanionSettings, String> {
    load_settings(&app)
}

pub(crate) fn update_settings(
    app: &AppHandle,
    update: impl FnOnce(&mut CompanionSettings),
) -> Result<CompanionSettings, String> {
    let settings = app
        .try_state::<AppState>()
        .ok_or("Application state is unavailable")?
        .db
        .update_companion_settings(|settings| {
            update(settings);
            Ok(())
        })
        .map_err(|error| error.to_string())?;
    apply_companion_settings(app, &settings, true);
    Ok(settings)
}

pub fn show_companion(app: &AppHandle) -> Result<(), String> {
    let window = app.get_webview_window(COMPANION_WINDOW_LABEL);
    {
        let state = app
            .try_state::<CompanionWindowState>()
            .ok_or("Companion runtime is unavailable")?;
        let mut runtime = state
            .inner
            .lock()
            .map_err(|_| "Companion runtime lock is poisoned")?;
        if !runtime.settings.enabled {
            return Err("Desktop Companion is disabled in Appearance settings".to_string());
        }
        if window.is_none() || !runtime.renderer_ready {
            runtime.renderer_ready = false;
            runtime.pending_show = true;
            drop(runtime);
            if window.is_none() {
                request_renderer(app);
            }
            return Ok(());
        }
    }
    let window = window.ok_or("Companion window is unavailable")?;
    if window.is_visible().unwrap_or(false) {
        return Ok(());
    }
    window.show().map_err(|error| error.to_string())?;
    if let Some(state) = app.try_state::<CompanionWindowState>() {
        if let Ok(mut runtime) = state.inner.lock() {
            runtime.pending_show = false;
        }
    }
    let _ = app.emit("companion://visibility", true);
    Ok(())
}

pub fn hide_companion(app: &AppHandle) -> Result<(), String> {
    if let Some(state) = app.try_state::<CompanionWindowState>() {
        if let Ok(mut runtime) = state.inner.lock() {
            runtime.pending_show = false;
        }
    }
    if let Some(window) = app.get_webview_window(COMPANION_WINDOW_LABEL) {
        window.hide().map_err(|error| error.to_string())?;
    }
    let _ = app.emit("companion://visibility", false);
    Ok(())
}

pub fn unlock_companion(app: &AppHandle) -> Result<(), String> {
    set_companion_interaction_cmd(app.clone(), CompanionInteractionMode::Smart)
}

pub fn lock_companion(app: &AppHandle) -> Result<(), String> {
    set_companion_interaction_cmd(app.clone(), CompanionInteractionMode::Locked)
}

pub fn reset_companion_position(app: &AppHandle) -> Result<(), String> {
    let settings = update_settings(app, |settings| {
        settings.position = None;
        settings.monitor_id = None;
        if settings.anchor == CompanionAnchor::Free {
            settings.anchor = CompanionAnchor::BottomRight;
        }
    })?;
    if let Some(window) = app.get_webview_window(COMPANION_WINDOW_LABEL) {
        place_inside_work_area(&window, &settings)?;
    }
    Ok(())
}

#[tauri::command]
pub fn companion_renderer_ready_cmd(app: AppHandle) -> Result<(), String> {
    let show = {
        let state = app
            .try_state::<CompanionWindowState>()
            .ok_or("Companion runtime is unavailable")?;
        let mut runtime = state
            .inner
            .lock()
            .map_err(|_| "Companion runtime lock is poisoned")?;
        if !runtime.settings.enabled {
            return Ok(());
        }
        runtime.renderer_ready = true;
        runtime.pending_show
    };
    if show {
        show_companion(&app)?;
    }
    Ok(())
}

#[tauri::command]
pub fn show_companion_cmd(app: AppHandle) -> Result<(), String> {
    show_companion(&app)
}

#[tauri::command]
pub fn hide_companion_cmd(app: AppHandle) -> Result<(), String> {
    hide_companion(&app)
}

#[tauri::command]
pub fn toggle_companion_cmd(app: AppHandle) -> Result<(), String> {
    let pending = app
        .state::<CompanionWindowState>()
        .inner
        .lock()
        .is_ok_and(|runtime| runtime.pending_show);
    if pending
        || app
            .get_webview_window(COMPANION_WINDOW_LABEL)
            .is_some_and(|window| window.is_visible().unwrap_or(false))
    {
        hide_companion(&app)
    } else {
        show_companion(&app)
    }
}

#[tauri::command]
pub fn set_companion_interaction_cmd(
    app: AppHandle,
    mode: CompanionInteractionMode,
) -> Result<(), String> {
    update_settings(&app, |settings| {
        settings.interaction_mode = mode;
        settings.lock_position = mode == CompanionInteractionMode::Locked;
    })?;
    Ok(())
}

fn snap_to_edge(value: i32, min: i32, max: i32, distance: i32) -> i32 {
    if value <= min.saturating_add(distance) {
        min
    } else if value >= max.saturating_sub(distance) {
        max
    } else {
        value
    }
}

#[tauri::command]
pub fn persist_companion_position_cmd(app: AppHandle) -> Result<(), String> {
    let window = app
        .get_webview_window(COMPANION_WINDOW_LABEL)
        .ok_or_else(|| "Companion window is unavailable".to_string())?;
    let settings = load_settings(&app)?;
    if settings.lock_position || settings.interaction_mode == CompanionInteractionMode::Locked {
        return Ok(());
    }
    let monitor = if settings.allow_monitor_move {
        window
            .current_monitor()
            .ok()
            .flatten()
            .or_else(|| target_monitor(&window, &settings))
    } else {
        target_monitor(&window, &settings)
    }
    .ok_or("No monitor is available")?;
    let position = window.outer_position().map_err(|error| error.to_string())?;
    let scale_factor = monitor.scale_factor();
    let size = window.outer_size().map_err(|error| error.to_string())?;
    let area = available_area(&monitor, &settings);
    let (min_x, min_y, max_x, max_y) = work_area_bounds(&area, size);
    let distance = if settings.edge_snap {
        (scale_factor * 12.0).round() as i32
    } else {
        0
    };
    let clamped = PhysicalPosition::new(
        snap_to_edge(position.x, min_x, max_x, distance),
        snap_to_edge(position.y, min_y, max_y, distance),
    );
    if position != clamped {
        window
            .set_position(clamped)
            .map_err(|error| error.to_string())?;
    }
    update_settings(&app, |settings| {
        settings.monitor_id = Some(monitor_identity(&monitor));
        settings.anchor = CompanionAnchor::Free;
        settings.position = Some(CompanionLogicalPosition {
            x: f64::from(clamped.x.saturating_sub(monitor.position().x)) / scale_factor,
            y: f64::from(clamped.y.saturating_sub(monitor.position().y)) / scale_factor,
            scale_factor,
        });
    })?;
    Ok(())
}

#[tauri::command]
pub fn reset_companion_position_cmd(app: AppHandle) -> Result<(), String> {
    reset_companion_position(&app)
}

#[tauri::command]
pub fn get_companion_window_diagnostics_cmd(app: AppHandle) -> CompanionWindowDiagnostics {
    let runtime = app
        .try_state::<CompanionWindowState>()
        .and_then(|state| {
            state
                .inner
                .lock()
                .ok()
                .map(|runtime| (runtime.renderer_ready, runtime.last_error.clone()))
        })
        .unwrap_or((false, Some("Companion runtime is unavailable".to_string())));
    let window = app.get_webview_window(COMPANION_WINDOW_LABEL);
    let config = load_settings(&app).ok();
    CompanionWindowDiagnostics {
        platform: std::env::consts::OS,
        window_available: window.is_some(),
        renderer_ready: runtime.0,
        visible: window
            .as_ref()
            .and_then(|window| window.is_visible().ok())
            .unwrap_or(false),
        click_through: config.is_some_and(|config| {
            config.interaction_mode == CompanionInteractionMode::ClickThrough
        }),
        last_error: runtime.1,
        limitations: platform_limitations(),
    }
}

fn platform_limitations() -> Vec<&'static str> {
    #[cfg(target_os = "linux")]
    {
        vec!["Transparency, click-through, and always-on-top depend on the active compositor"]
    }
    #[cfg(target_os = "macos")]
    {
        vec!["Skip-taskbar behavior is provided by accessory-window semantics on macOS"]
    }
    #[cfg(target_os = "windows")]
    {
        Vec::new()
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        vec!["Desktop Companion is not validated on this platform"]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tauri::{PhysicalPosition, PhysicalRect, PhysicalSize};

    #[test]
    fn only_pending_show_or_task_tracking_needs_a_companion_renderer() {
        let mut runtime = CompanionWindowRuntime::default();
        assert!(!runtime.needs_renderer());
        runtime.settings.enabled = true;
        assert!(!runtime.needs_renderer());
        runtime.settings.display_mode = CompanionDisplayMode::Manual;
        assert!(!runtime.needs_renderer());
        runtime.pending_show = true;
        assert!(runtime.needs_renderer());
        runtime.pending_show = false;
        runtime.settings.display_mode = CompanionDisplayMode::DuringTasks;
        assert!(runtime.needs_renderer());
        runtime.settings.enabled = false;
        assert!(!runtime.needs_renderer());
    }

    #[test]
    fn appearance_edits_preserve_manual_visibility() {
        let mut settings = CompanionSettings {
            enabled: true,
            ..Default::default()
        };
        assert!(should_show_after_change(
            &CompanionSettings::default(),
            &settings
        ));
        let previous = settings.clone();
        settings.scale = 1.5;
        assert!(!should_show_after_change(&previous, &settings));
        settings.display_mode = CompanionDisplayMode::DuringTasks;
        assert!(!should_show_after_change(
            &CompanionSettings::default(),
            &settings
        ));
        assert_eq!(snap_to_edge(-1880, -1890, -150, 12), -1890);
        assert_eq!(snap_to_edge(-1880, -1890, -150, 0), -1880);
    }

    #[test]
    fn work_area_clamp_keeps_window_inside_negative_origin_monitor() {
        let work_area = PhysicalRect {
            position: PhysicalPosition::new(-1920, 0),
            size: PhysicalSize::new(1920, 1040),
        };
        let bounds = work_area_bounds(&work_area, PhysicalSize::new(144, 168));
        assert_eq!(bounds, (-1908, 12, -156, 860));
        assert_eq!(
            clamp_position_to_work_area(
                &work_area,
                PhysicalSize::new(144, 168),
                PhysicalPosition::new(-4000, 1200),
            ),
            PhysicalPosition::new(-1908, 860)
        );
        assert_eq!(
            clamp_position_to_work_area(
                &work_area,
                PhysicalSize::new(144, 168),
                PhysicalPosition::new(-1000, 400),
            ),
            PhysicalPosition::new(-1000, 400),
            "an in-bounds live roaming position must not be reset to persisted settings",
        );
        assert!(should_reapply_configured_anchor(
            CompanionAnchor::BottomLeft,
            false
        ));
        assert!(should_reapply_configured_anchor(
            CompanionAnchor::BottomRight,
            false
        ));
        assert!(!should_reapply_configured_anchor(
            CompanionAnchor::Free,
            false
        ));
        assert!(!should_reapply_configured_anchor(
            CompanionAnchor::BottomLeft,
            true
        ));
    }
}
