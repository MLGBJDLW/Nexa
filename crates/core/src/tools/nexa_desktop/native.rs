//! Host-proposed launch for one explicit, named app. No executable, URL,
//! argument, token or app name is ever accepted from the model.
use super::{
    computer_use_tool, destination, invalid, stopped, CoreError, Desktop, Destination, Duration,
    Instant, ToolExecutionContext, Value, EXPECTED_APP,
};
use crate::tools::{computer_input::physical_epoch, desktop_app_catalog as catalog};

pub(crate) const ACTION: &str = "activate_installed";

pub(crate) struct Launch {
    label: String,
    frame: u64,
    token: String,
}

tokio::task_local! {
    pub(crate) static PROPOSAL: Option<Launch>;
}

pub(crate) async fn prepare(words: &str, frame: u64, scope: &str) -> Option<Launch> {
    if crate::nexa_mode::restrict_gestures(words) || crate::nexa_mode::hybrid::screen_only(words) {
        return None;
    }
    let label = catalog::literal_open(words).or_else(|| catalog::open_for_inspection(words))?;
    // Catalog discovery is read-only. On a cold or unavailable shell,
    // stay on the visual path without waiting for an unbounded COM call.
    let (label, app) = tokio::time::timeout(
        Duration::from_millis(650),
        tokio::task::spawn_blocking(move || {
            let Destination::Registered(app) = destination(&label).ok()? else {
                return None;
            };
            // A matching shortcut title alone cannot select an unrelated binary.
            if !catalog::matches_running_app(&label, &app.executable_name)
                || !app.launch_args().is_empty()
                || app
                    .executable
                    .to_string_lossy()
                    .to_ascii_lowercase()
                    .starts_with(r"\\?\unc\")
            {
                return None;
            }
            Some((label, app))
        }),
    )
    .await
    .ok()?
    .ok()??;
    let token = catalog::token_for(Some(scope), app).ok()?;
    Some(Launch {
        label,
        frame,
        token,
    })
}

pub(super) fn pending() -> bool {
    PROPOSAL.try_with(Option::is_some).unwrap_or(false)
}

pub(crate) enum LiveRoute {
    Inspect,
    Installed(Launch),
    // Ordinary switch_app is still responsible for binding an existing
    // candidate and for returning a no-input visual fallback on a miss.
    ExistingOrVisual,
}

#[derive(Debug, PartialEq, Eq)]
enum AppState {
    Visible,
    Absent,
    Other,
}

fn classify_live(inventory: &Value) -> AppState {
    match inventory["requestedAppState"].as_str() {
        Some("foreground") if inventory["requestedAppVisible"] == true => AppState::Visible,
        Some("absent")
            if inventory["canSwitchExisting"] != true
                && inventory["requestedAppVisible"] != true =>
        {
            AppState::Absent
        }
        _ => AppState::Other,
    }
}

pub(crate) async fn live_route(
    tools: &super::ToolRegistry,
    scope: &str,
    words: &str,
    frame: u64,
) -> LiveRoute {
    use LiveRoute::*;
    let Some(label) = catalog::literal_open(words).or_else(|| catalog::open_for_inspection(words))
    else {
        return ExistingOrVisual;
    };
    let Some(camera) = tools
        .get(super::BACKEND)
        .and_then(|tool| tool.desktop_camera(scope))
    else {
        return ExistingOrVisual;
    };
    if camera.published_deadline(frame).is_none() || camera.start_surface(frame).is_some() {
        return ExistingOrVisual;
    }
    let front = camera.inventory_foreground(frame);
    let Some(inventory) =
        computer_use_tool::running::inventory(&camera, frame, Some(label), front).await
    else {
        return ExistingOrVisual;
    };
    match classify_live(&inventory) {
        AppState::Visible => Inspect,
        AppState::Absent if camera.can_launch(frame) => prepare(words, frame, scope)
            .await
            .filter(|_| camera.can_launch(frame))
            .map(Installed)
            .unwrap_or(ExistingOrVisual),
        _ => ExistingOrVisual,
    }
}

fn binding(args: &Value) -> Result<(String, String), CoreError> {
    let label = EXPECTED_APP.try_with(Clone::clone).ok().flatten();
    PROPOSAL.try_with(|p| {
        let p = p.as_ref()?;
        (label.as_deref() == Some(&p.label) &&
            args == &serde_json::json!({"action": ACTION, "frame":p.frame}))
            .then(|| (p.label.clone(), p.token.clone()))
    }).ok().flatten().ok_or_else(|| invalid("An installed application requires a fresh host proposal. Observe without replaying."))
}

pub(super) fn preview(args: &Value, scope: Option<&str>) -> Result<String, CoreError> {
    let (label, token) = binding(args)?;
    let app = catalog::resolve_application(scope, &token)?;
    Ok(format!("Open {label} once using the registered {} without arguments and verify its foreground window?", app.executable_name))
}

pub(super) async fn activate(
    camera: &Desktop,
    ctx: &ToolExecutionContext<'_>,
    args: &Value,
    attempted: &mut bool,
) -> Result<(), CoreError> {
    let stale = || invalid(super::control_session::STALE_VIEW);
    let (label, token) = binding(args)?;
    let frame = args["frame"].as_u64().ok_or_else(stale)?;
    if !computer_use_tool::running::still_absent(label).await || stopped(ctx) {
        return Err(stale());
    }
    let _writer = crate::browser_runtime::desktop_input_arbiter()
        .try_lock()
        .map_err(|_| stale())?;
    let _device = crate::browser_runtime::try_acquire_cross_process_input().map_err(|_| stale())?;
    let app = catalog::claim_application(ctx.conversation_id, &token)?;
    let (switch, epoch, before) = camera.begin_launch(frame).ok_or_else(stale)?;
    if stopped(ctx) || physical_epoch() != epoch {
        return Err(stale());
    }
    *attempted = true;
    crate::tools::desktop_automation_tool::start_registered(&app, ctx.source_scope).await?;
    // Process creation alone is not a receipt. Launcher stubs may hand off
    // to an existing process. Require the exact installed or package identity.
    let target = Destination::Registered(app);
    let deadline = Instant::now() + Duration::from_millis(2400);
    let mut samples = super::ForegroundSamples::default();
    let start = Instant::now();
    while Instant::now() < deadline && !stopped(ctx) && physical_epoch() == epoch {
        if let Some(handle) = samples.stable(super::foreground_bounds(), start.elapsed()) {
            if let Some(receiver) = target
                .visible_receiver()
                .filter(|r| *r != before && r.0 == handle as u64)
            {
                return switch
                    .commit(receiver, epoch)
                    .then_some(())
                    .ok_or_else(stale);
            }
        }
        tokio::time::sleep(Duration::from_millis(40)).await;
    }
    Err(invalid("Application start unconfirmed. Do not replay."))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::Arc;

    #[test]
    fn native_launch_live_inventory_requires_explicit_absence() {
        assert_eq!(
            classify_live(&json!({"requestedAppState":"absent"})),
            AppState::Absent
        );
        assert_eq!(
            classify_live(&json!({"requestedAppState":"foreground","requestedAppVisible":true})),
            AppState::Visible
        );
        for data in [
            json!({}),
            json!({"requestedAppState":"unknown"}),
            json!({"requestedAppState":"absent","canSwitchExisting":true}),
            json!({"requestedAppState":"foreground","requestedAppVisible":false}),
            json!({"requestedAppState":"running","canSwitchExisting":true}),
            json!({"requestedAppState":"minimized"}),
        ] {
            assert_eq!(classify_live(&data), AppState::Other);
        }
    }

    #[tokio::test]
    #[ignore = "Read-only Windows application registration and scoped token check. No launch."]
    async fn native_launch_uses_only_a_verified_literal_installation() {
        catalog::AppIndex::cached().unwrap();
        for text in [
            "切换到记事本",
            "打开记事本并输入内容",
            "打开 cmd.exe",
            "open C:/tool.exe",
        ] {
            assert!(prepare(text, 11, "fixture").await.is_none());
        }
        let proposal = prepare("打开记事本看一下", 11, "fixture").await.unwrap();
        assert!(catalog::claim_application(Some("elsewhere"), &proposal.token).is_err());
        let app = catalog::claim_application(Some("fixture"), &proposal.token).unwrap();
        assert!(app.executable_name.eq_ignore_ascii_case("notepad.exe"));
        assert!(app.launch_args().is_empty());
        assert!(catalog::claim_application(Some("fixture"), &proposal.token).is_err());
    }

    #[tokio::test]
    async fn native_launch_live_registry_only_admits_a_bound_host_operation() {
        let tools = crate::tools::default_tool_registry();
        let session = tools.with_voice_desktop(Arc::default(), "打开微信看一下");
        let visual = tools.with_voice_desktop(Arc::default(), "只用鼠标打开微信");
        let disabled = tools
            .without_names(&["desktop_automation"])
            .with_voice_desktop(Arc::default(), "打开微信");
        let offers = |registry: &super::super::ToolRegistry| {
            registry.definition("computer_use").unwrap().parameters["properties"]["action"]["enum"]
                .as_array()
                .unwrap()
                .iter()
                .any(|op| op == ACTION)
        };
        assert!(!offers(&session));
        let launch = Launch {
            label: "微信".into(),
            frame: 7,
            token: "fixture".into(),
        };
        PROPOSAL
            .scope(Some(launch), async {
                assert!(offers(&session));
                assert!(!offers(&visual));
                assert!(!offers(&disabled));
                let args = json!({"action":ACTION,"frame":7});
                assert!(session
                    .argument_error_for_scheduling("computer_use", "host", &args.to_string())
                    .is_none());
            })
            .await;
        assert!(!offers(&session));
    }

    #[tokio::test]
    async fn native_launch_requires_a_host_marker_and_cannot_be_retargeted() {
        let args = json!({"action":ACTION,"frame":7});
        assert!(binding(&args).is_err());
        let launch = Launch {
            label: "chrome".into(),
            frame: 7,
            token: "fixture".into(),
        };
        PROPOSAL
            .scope(Some(launch), async {
                assert!(binding(&args).is_err());
                EXPECTED_APP
                    .scope(Some("chrome".into()), async {
                        assert!(binding(&args).is_ok());
                        assert!(binding(&json!({"action":ACTION,"frame":8})).is_err());
                        for key in ["app", "path", "url", "command", "args", "more", "token"] {
                            let mut extra = args.clone();
                            extra[key] = json!("fake");
                            assert!(binding(&extra).is_err());
                            assert!(!crate::live_analysis::fast_control::valid_proposal(&extra));
                        }
                    })
                    .await;
            })
            .await;
        assert!(binding(&args).is_err());
    }
}
