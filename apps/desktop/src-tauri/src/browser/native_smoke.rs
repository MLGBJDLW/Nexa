//! Opt-in WebView2 tests create a dedicated window, profile and database.
//! The foreground pointer test requires exclusive access to the system cursor.
use super::*;

async fn public_browser_fixture_call(
    registry: &nexa_core::tools::ToolRegistry,
    db: &nexa_core::db::Database,
    activity: &nexa_core::activity::ActivityRuntime,
    conversation: &str,
    call_id: &str,
    arguments: serde_json::Value,
) -> Result<
    (
        super::super::state::BrowserObservationPayload,
        Option<serde_json::Value>,
    ),
    String,
> {
    use base64::Engine as _;
    let arguments = arguments.to_string();
    let result = registry
        .execute(
            "computer_use",
            nexa_core::tools::ToolExecutionContext::new(call_id, &arguments, db, &[])
                .with_conversation_id(Some(conversation))
                .with_activity_runtime(activity),
        )
        .await
        .map_err(|error| error.to_string())?;
    if result.is_error {
        return Err(result.content);
    }
    let output = result.output_channels();
    let data = output
        .data
        .ok_or("Public control returned no observation data")?;
    let mut interaction = data.get("interaction").cloned();
    if let Some(report) = interaction.as_mut() {
        report["pointerDelivery"] = data["pointerDelivery"].clone();
    }
    let mut observation: super::super::state::BrowserObservationPayload =
        serde_json::from_value(data).map_err(|error| error.to_string())?;
    let encoded = output
        .attachments
        .iter()
        .find_map(|attachment| {
            attachment
                .data
                .get("base64")
                .and_then(serde_json::Value::as_str)
        })
        .ok_or("Public observation returned no image attachment")?;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .map_err(|error| error.to_string())?;
    if bytes.is_empty() {
        return Err("Public observation image attachment was empty".into());
    }
    observation
        .screenshot
        .as_mut()
        .ok_or("Public observation returned no screenshot metadata")?
        .image_bytes = bytes;
    Ok((observation, interaction))
}

async fn tab_process(
    handle: &tauri::AppHandle,
    tab: &str,
) -> Result<std::os::windows::io::OwnedHandle, String> {
    let label = format!("browser-{}", tab.trim_start_matches("tab_"));
    let view = handle.get_webview(&label).ok_or("Missing native view")?;
    let (sender, receiver) = tokio::sync::oneshot::channel();
    handle
        .run_on_main_thread(move || {
            let _ = sender.send(profile_process(&view));
        })
        .map_err(|error| error.to_string())?;
    receiver
        .await
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "Missing browser process".to_string())
}

#[test]
#[ignore = "requires WebView2 on Windows"]
fn native_browser_close_releases_the_profile_process_while_nexa_stays_open() {
    use super::super::{
        policy::NavigationActor, state::BrowserState, windows_profile::wait_for_exit,
    };
    use std::os::windows::fs::OpenOptionsExt;
    use windows::Win32::{
        Foundation::{CloseHandle, WAIT_OBJECT_0},
        System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE},
    };
    let root = tempfile::tempdir().unwrap();
    let profile = root.path().join("profiles");
    let html = root.path().join("fixture.html");
    std::fs::write(&html, "<title>Isolated preview</title>").unwrap();
    let (sender, receiver) = std::sync::mpsc::channel();
    let mut context = tauri::generate_context!();
    context.config_mut().app.windows.clear();
    context.config_mut().identifier = "com.nexa.browser-close-fixture".into();
    let app = tauri::Builder::default()
        .any_thread()
        .setup(move |app| {
            tauri::window::WindowBuilder::new(app, "main")
                .visible(false)
                .build()?;
            let handle = app.handle().clone();
            let state = BrowserState::new(handle.clone(), profile.clone());
            tauri::async_runtime::spawn(async move {
                let result = tokio::time::timeout(std::time::Duration::from_secs(90), async {
                    let bounds = BrowserBounds { x: 0.0, y: 0.0, width: 320.0, height: 240.0 };
                    let saved = state.create_session(
                        Some("saved".into()), Some("signed-in".into()), Some("about:blank"),
                        false, NavigationActor::User, Some(bounds),
                    ).await?;
                    let ordinary = saved.active_tab_id.as_deref().ok_or("Missing saved tab")?;
                    let process = tab_process(&handle, ordinary).await?;
                    let marker = profile.join(&saved.profile_id).join("keep.txt");
                    std::fs::write(&marker, "preserve me").map_err(|e| e.to_string())?;
                    state.set_bounds(&saved.id, bounds, false, 1).await?;
                    for close_tab_first in [true, false, true, false] {
                        let session = state
                            .create_session(
                                Some("fixture".into()),
                                None,
                                Some("about:blank"),
                                false,
                                NavigationActor::User,
                                None,
                            )
                            .await?;
                        let tab = session.active_tab_id.as_deref().ok_or("Expected one tab")?;
                        let label = format!("browser-{}", tab.trim_start_matches("tab_"));
                        let (pid_tx, pid_rx) = tokio::sync::oneshot::channel();
                        handle
                            .get_webview(&label)
                            .ok_or("Missing native view")?
                            .with_webview(move |view| {
                                let mut pid = 0;
                                let result = unsafe {
                                    view.controller()
                                        .CoreWebView2()
                                        .and_then(|core| core.BrowserProcessId(&mut pid))
                                };
                                let _ = pid_tx
                                    .send(result.map(|_| pid).map_err(|error| error.to_string()));
                            })
                            .map_err(|error| error.to_string())?;
                        let pid = pid_rx.await.map_err(|error| error.to_string())??;
                        eprintln!(
                            "Opening fixture profile PID {pid}, close_tab_first={close_tab_first}"
                        );
                        let waiter =
                            tauri::async_runtime::spawn_blocking(move || -> Result<(), String> {
                                let process =
                                    unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) }
                                        .map_err(|error| error.to_string())?;
                                let result = unsafe { WaitForSingleObject(process, 10000) };
                                let _ = unsafe { CloseHandle(process) };
                                if result != WAIT_OBJECT_0 {
                                    return Err(format!(
                                        "Browser process {pid} outlived its closed profile"
                                    ));
                                }
                                Ok(())
                            });
                        tokio::time::sleep(std::time::Duration::from_millis(350)).await;
                        let start = std::time::Instant::now();
                        if close_tab_first {
                            if state.close_user_tab(&session.id, tab).await?.is_some() {
                                return Err("The final tab retained its session".into());
                            }
                        } else {
                            state.close_session(&session.id).await?;
                        }
                        waiter.await.map_err(|error| error.to_string())??;
                        eprintln!("WebView2 PID {pid} exited after {:?}", start.elapsed());
                        if handle.get_webview(&label).is_some()
                            || state.active_session("fixture")?.is_some()
                            || profile.join(&session.profile_id).exists()
                        {
                            return Err(
                                "Closed view, profile or session remained registered".into()
                            );
                        }
                    }
                    if state.session_info(&saved.id)?.workspace_visible || wait_for_exit(&process, 0).is_ok() {
                        return Err("Closing another session disturbed the collapsed tab".into());
                    }
                    state.set_bounds(&saved.id, bounds, true, 2).await?;
                    let preview = state.prepare_html_preview(
                        html.to_string_lossy().into_owned(), "saved".into(), vec![],
                    ).await?;
                    let tab = state.open_tab(&saved.id, &preview.url, NavigationActor::User, None).await?;
                    let preview_process = tab_process(&handle, &tab.id).await?;
                    let dir = state.tab_profile_directory_for_test(&saved.id, &tab.id)?;
                    if dir == profile.join(&saved.profile_id) {
                        return Err("HTML preview used the named profile".into());
                    }
                    // Hold only the fixture's own file to exercise a real cleanup
                    // failure without stalling the UI or interfering with WebView2.
                    let lock = std::fs::OpenOptions::new().create_new(true).write(true)
                        .share_mode(0).open(dir.join("fixture-lock")).map_err(|e| e.to_string())?;
                    let error = state.close_user_tab(&saved.id, &tab.id).await
                        .err().ok_or("Locked preview cleanup was reported as successful")?;
                    if !error.contains("temporary HTML preview")
                        || state.session_info(&saved.id)?.active_tab_id.as_deref() != Some(ordinary)
                        || wait_for_exit(&process, 0).is_ok()
                    {
                        return Err(format!("Closing an isolated preview affected the saved tab: {error}"));
                    }
                    wait_for_exit(&preview_process, 0)?;
                    // A cancelled popup releases its opening permit without
                    // ever registering a tab. The final X must still retire us.
                    let opening = state.opening_slots(&saved.id)?.ok_or("Missing saved session")?
                        .try_acquire_owned().map_err(|e| e.to_string())?;
                    let mut closing = Box::pin(state.close_user_tab(&saved.id, ordinary));
                    if futures::poll!(closing.as_mut()).is_ready() {
                        return Err("Last-tab close ignored a concurrent opening".into());
                    }
                    drop(opening);
                    if closing.await.is_ok() || !state.session_info(&saved.id)?.cleanup_pending {
                        return Err("Failed profile cleanup did not remain available for retry".into());
                    }
                    drop(lock);
                    state.close_session(&saved.id).await?;
                    wait_for_exit(&process, 0)?;
                    if dir.exists() || !marker.is_file() || state.active_session("saved")?.is_some() {
                        return Err("Retry left temporary data or removed persistent profile data".into());
                    }
                    eprintln!("Collapsed sibling survived; isolated HTML cleanup retried without deleting sign-in data.");
                    Ok::<_, String>(())
                })
                .await
                .unwrap_or_else(|_| Err("Browser close timed out".into()));
                let _ = sender.send(result);
                handle.exit(0);
            });
            Ok(())
        })
        .build(context)
        .unwrap();
    app.run_return(|_, _| {});
    receiver
        .recv_timeout(std::time::Duration::from_secs(2))
        .unwrap()
        .unwrap();
}

#[test]
#[ignore = "requires an interactive Windows desktop and installed WebView2"]
fn native_html_preview_keeps_agent_observation_and_input_continuous() {
    run_html_pointer_fixture(false);
}

#[test]
#[ignore = "requires an interactive Windows desktop and owns the system cursor in its fixture"]
fn foreground_webview_delivers_the_actual_system_pointer_once() {
    run_html_pointer_fixture(true);
}

fn run_html_pointer_fixture(foreground: bool) {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("index.html");
    std::fs::write(&path, r#"<!doctype html><title>Preview continuity</title>
      <button onclick="window.fixtureClicks=(window.fixtureClicks||0)+1;const cursor=document.querySelector('[data-nexa-agent-cursor]'),path=cursor?.querySelector('path'),tip=path?.getPointAtLength(0).matrixTransform(path.getScreenCTM());window.fixtureClick={x:event.clientX,y:event.clientY,tipX:tip?.x,tipY:tip?.y,trusted:event.isTrusted,ctrl:event.ctrlKey,shift:event.shiftKey,cursorVisible:!!cursor&&getComputedStyle(cursor).visibility==='visible'};document.querySelector('output').textContent='clicked once'">Continue</button><output>ready</output>
      <input type=checkbox checked aria-label=Ready><select aria-label=Choice><option value=a selected>A</option><option value=b>B</option></select>
      <button onclick="window.defaultWebviewClicks=(window.defaultWebviewClicks||0)+1;const cursor=document.querySelector('[data-nexa-agent-cursor]');window.defaultWebviewFeedback=!!cursor&amp;&amp;getComputedStyle(cursor).visibility==='visible'&amp;&amp;event.isTrusted">WebView action</button>
      <input id=editor aria-label=Editor value="select this text" style="position:absolute;left:20px;top:70px">
      <canvas width=300 height=120 style="position:absolute;left:20px;top:150px"></canvas>
      <div id=scrollbox style="position:absolute;left:350px;top:150px;width:200px;height:140px;overflow:auto"><div style="height:1500px">Nested content</div></div>
      <script>
        window.dragMoves=0;window.dragSamples=[];
        const canvas=document.querySelector('canvas');
        for(const type of ['pointerdown','pointermove','pointerup'])canvas.addEventListener(type,e=>{
          if(!e.isTrusted || (type==='pointermove' && e.buttons!==1))return;
          if(type==='pointermove')window.dragMoves++;
          const arrow=document.querySelector('[data-nexa-agent-cursor] path');
          if(arrow){const tip=arrow.getPointAtLength(0).matrixTransform(arrow.getScreenCTM());window.dragSamples.push({type,x:e.clientX,y:e.clientY,tipX:tip.x,tipY:tip.y});}
        });
      </script>"#).unwrap();
    let profile = root.path().join("profiles");
    let db = nexa_core::db::Database::new(root.path().join("fixture.sqlite")).unwrap();
    let conversation = db
        .create_conversation(&nexa_core::conversation::CreateConversationInput {
            provider: "fixture".into(),
            model: "fixture".into(),
            system_prompt: None,
            collection_context: None,
            project_id: None,
            persona_id: None,
        })
        .unwrap()
        .id;
    let activity = nexa_core::activity::ActivityRuntime::with_database(db.clone()).unwrap();
    let (sender, receiver) = std::sync::mpsc::channel();
    let mut context = tauri::generate_context!();
    context.config_mut().app.windows.clear();
    context.config_mut().identifier = "com.nexa.browser-continuity-fixture".into();
    let app = tauri::Builder::default().any_thread().setup(move |app| {
        tauri::window::WindowBuilder::new(app, "main")
            .title("Nexa HTML continuity fixture").visible(true).focused(foreground)
            .inner_size(640.0, 480.0).build()?;
        if !foreground {
            tauri::window::WindowBuilder::new(app,"fixture-foreground")
                .title("Nexa background-test focus window").visible(false).focused(false)
                .inner_size(180.0,80.0).build()?;
        }
        let handle = app.handle().clone();
        let state = super::super::state::BrowserState::new(handle.clone(), profile.clone());
        tauri::async_runtime::spawn(async move {
            use super::super::{policy::NavigationActor, state::{BrowserActRequest, BrowserActCommitTracker, BrowserInputDelivery, BrowserViewportPoint}};
            use nexa_core::browser_runtime::{BrowserBounds, BrowserControlOwner};
            let mut registry = nexa_core::tools::ToolRegistry::new();
            registry.register(Box::new(super::super::agent_tool::NativeBrowserSessionTool::new(state.clone())));
            let result = tokio::time::timeout(std::time::Duration::from_secs(90), async {
                let prepared = state.prepare_html_preview(path.to_string_lossy().into(), conversation.clone(), vec![]).await?;
                let session = state.create_session(Some(conversation.clone()), None, Some(&prepared.url), true, NavigationActor::Agent,
                    Some(BrowserBounds { x: 0.0, y: 0.0, width: 640.0, height: 480.0 })).await.map_err(|error| format!("Create HTML session: {error}"))?;
                let tab_id = session.active_tab_id.as_deref().ok_or("Missing preview tab")?;
                // Creating the child WebView can change the active window after
                // the initial show. Establish the fixture's intended focus before
                // collecting the observation that authorizes the first click.
                let focus_label = if foreground { "main" } else { "fixture-foreground" };
                let anchor = handle.get_window(focus_label).ok_or("Missing test focus window")?;
                anchor.show().and_then(|_| anchor.set_focus()).map_err(|error| error.to_string())?;
                let expected = anchor.hwnd().map_err(|error| error.to_string())?.0 as isize;
                let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
                while unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() }.0 as isize != expected {
                    if std::time::Instant::now() >= deadline { return Err(format!("The {focus_label} fixture window did not acquire foreground ownership.")); }
                    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                }
                if state.target_is_absent(&session.id, tab_id, Some("other-conversation")).is_ok() {
                    return Err("A foreign conversation could inspect target presence".into());
                }
                state.acquire_agent_control(&session.id, "preview-observe")?;
                let first = state.observe(&session.id, tab_id, "preview-observe").await.map_err(|error| format!("First observation: {error}"))?;
                if first.url == "about:blank" || first.screenshot.as_ref().is_none_or(|shot| shot.image_bytes.is_empty()) {
                    return Err("HTML preview did not return current native pixels".into());
                }
                // A new observation call owns acquisition. Manually acquiring
                // here would conceal the successive-call lease regression.
                let (second, _) = public_browser_fixture_call(&registry, &db, &activity, &conversation, "preview-observe-next",
                    serde_json::json!({"action":"observe","target":{"kind":"browser","session_id":session.id,"tab_id":tab_id}})).await
                    .map_err(|error| format!("Successive call observation: {error}"))?;
                if second.observation_id == first.observation_id || second.tab_id != first.tab_id {
                    return Err("Successive observation lost fresh token or exact tab identity".into());
                }
                if let Ok(directory) = std::env::var("NEXA_NATIVE_EVIDENCE_DIR") {
                    let directory = std::path::PathBuf::from(directory);
                    std::fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
                    std::fs::write(directory.join("browser-successive-observe.png"), &second.screenshot.as_ref().ok_or("Missing successive screenshot")?.image_bytes).map_err(|error| error.to_string())?;
                }
                // Fault injection: keep the page-load flag set after a real DOM
                // is ready, matching an unfinished background-resource request.
                state.update_page_load(&session.id, tab_id, &Url::parse(&first.url).map_err(|error| error.to_string())?, true);
                let (before, _) = tokio::time::timeout(std::time::Duration::from_secs(5), public_browser_fixture_call(&registry, &db, &activity, &conversation, "preview-click-observe",
                    serde_json::json!({"action":"observe","target":{"kind":"browser","session_id":session.id,"tab_id":tab_id}}))).await
                    .map_err(|_| "An interactive document waited for the load-finished event")??;
                let target = before.elements.iter().find(|element| element.name == "Continue").ok_or("Missing button in native observation")?;
                if !foreground {
                    let paused = public_browser_fixture_call(&registry, &db, &activity, &conversation, "preview-paused-click",
                        serde_json::json!({"action":"click","target":{"kind":"browser","session_id":session.id,"tab_id":tab_id},"observation_id":before.observation_id,"target_ref":target.element_ref})).await;
                    if !matches!(paused, Err(ref message) if message.contains("paused")) {
                        return Err("Unfocused default input did not pause".into());
                    }
                }
                let mut click = serde_json::json!({"action":"click","delivery":if foreground {"foreground"} else {"background"},"target":{"kind":"browser","session_id":session.id,"tab_id":tab_id},"observation_id":before.observation_id});
                if foreground {
                    click["target_ref"] = serde_json::json!(target.element_ref);
                } else {
                    click["x"] = serde_json::json!(target.bounds.x + target.bounds.width / 2.);
                    click["y"] = serde_json::json!(target.bounds.y + target.bounds.height / 2.);
                }
                let (after, interaction) = public_browser_fixture_call(&registry, &db, &activity, &conversation, "preview-click", click).await
                    .map_err(|error| format!("Public native click: {error}"))?;
                if !after.text.contains("clicked once") || after.screenshot.is_none() {
                    return Err("The original HTML tab did not retain observable native input".into());
                }
                if state.eval_action(&session.id,tab_id,"window.fixtureClick.cursorVisible").await?.as_bool() != Some(!foreground) {
                    return Err("The tab cursor did not match the WebView or system delivery mode at click time".into());
                }
                let expected_route = if foreground { "system_pointer" } else { "webview_input" };
                if interaction.as_ref().and_then(|i| i["pointerDelivery"].as_str()) != Some(expected_route) {
                    return Err(format!("Expected {expected_route} in the isolated WebView: {interaction:?}"));
                }
                let click = state.eval_action(&session.id,tab_id,"({clicks:window.fixtureClicks,point:window.fixtureClick,cursors:document.querySelectorAll('[data-nexa-agent-cursor]').length})").await?;
                if click["clicks"]!=1 || click["point"]["trusted"]!=true || click["cursors"]!=usize::from(!foreground) {
                    return Err(format!("The fixture did not receive exactly one trusted click: {click}"));
                }
                let point = (click["point"]["x"].as_f64().ok_or("missing clientX")?,click["point"]["y"].as_f64().ok_or("missing clientY")?);
                let center=(target.bounds.x+target.bounds.width/2., target.bounds.y+target.bounds.height/2.);
                if (point.0-center.0).abs()>1. || (point.1-center.1).abs()>1. {
                    return Err(format!("Received click at {point:?}, expected button center {center:?}"));
                }
                if !foreground {
                    let tip = (click["point"]["tipX"].as_f64().ok_or("missing cursor tip X")?, click["point"]["tipY"].as_f64().ok_or("missing cursor tip Y")?);
                    if (tip.0-center.0).abs()>0.1 || (tip.1-center.1).abs()>0.1 {
                        return Err(format!("Cursor tip {tip:?} missed the button center {center:?}"));
                    }
                    eprintln!("WebView2 button center {center:?}, painted tip {tip:?}, trusted click {point:?}.");
                } else {
                    state.verify_fixture_cursor(&session.id,tab_id,&after.viewport,center).await?;
                    let next = after.elements.iter().find(|el| el.name == "WebView action").ok_or("Missing default WebView target")?;
                    let fast = registry.clone().with_computer_use_mode(nexa_core::app_settings::ComputerUseMode::Fast);
                    let (guided, guide) = public_browser_fixture_call(&fast, &db, &activity, &conversation, "guide-webview-target",
                        serde_json::json!({"action":"highlight","target":{"kind":"browser","session_id":session.id,"tab_id":tab_id},
                          "observation_id":after.observation_id,"coordinate_space":"normalized_0_1000","guide_label":"Nächster Schritt · 下一步",
                          "point":[(next.bounds.x+next.bounds.width/2.)*1000./after.viewport["width"].as_f64().ok_or("No viewport width")?,
                                   (next.bounds.y+next.bounds.height/2.)*1000./after.viewport["height"].as_f64().ok_or("No viewport height")?]})).await?;
                    if guide.is_none_or(|r| r["pointerDelivery"] != "overlay" || r["delivery"] != "notCommitted" || r["condition"] != "matched")
                        || state.eval_action(&session.id,tab_id,"!window.defaultWebviewClicks").await? != true {
                        return Err("The visual guide did not return a no-input receipt".into());
                    }
                    state.verify_fixture_cursor(&session.id,tab_id,&after.viewport,center).await?;
                    let next = guided.elements.iter().find(|el| el.name == "WebView action").ok_or("Guide lost its target")?;
                    let (_, receipt) = public_browser_fixture_call(&fast, &db, &activity, &conversation, "default-webview-click",
                        serde_json::json!({"action":"click","target":{"kind":"browser","session_id":session.id,"tab_id":tab_id},"observation_id":guided.observation_id,"x":next.bounds.x+next.bounds.width/2.,"y":next.bounds.y+next.bounds.height/2.})).await?;
                    if receipt.is_none_or(|r| r["pointerDelivery"] != "webview_input")
                        || state.eval_action(&session.id,tab_id,"window.defaultWebviewClicks===1 && window.defaultWebviewFeedback").await? != true {
                        return Err("Default WebView coordinate input did not display its tab cursor and deliver exactly one trusted click".into());
                    }
                    state.verify_fixture_cursor(&session.id,tab_id,&after.viewport,center).await?;
                }
                use nexa_core::observed_interaction::{InputDelivery, RequestedCondition};
                if interaction.is_none_or(|receipt| receipt["delivery"] != "inputSent") { return Err("A real trusted click lost its public dispatch receipt".into()); }
                for (action, name, value, checked) in [("set_checked", "Ready", None, Some(true)), ("select", "Choice", Some("a"), None)] {
                    let call_id = format!("noop-{action}");
                    state.acquire_agent_control(&session.id, &call_id)?;
                    let observed = state.observe(&session.id, tab_id, &call_id).await?;
                    let target = observed.elements.iter().find(|element| element.name == name).ok_or("Missing no-op form target")?;
                    let noop = state.act(BrowserActRequest {
                        allow_short_feedback: false,
                        highlight_style: None,
                        guide_label: None,
                        mode: Default::default(),
                        coordinate_space: Default::default(),
                        turn_id: Some("fixture"),
                    delivery: if foreground { BrowserInputDelivery::Foreground } else { BrowserInputDelivery::Background },
                        call_id: &call_id, session_id: &session.id, tab_id, observation_id: &observed.observation_id,
                        action, target_ref: Some(&target.element_ref), end_ref: None, point: None, end_point: None, text: None,
                        value, values: None, checked, upload: None, key: None, button: None,
                        modifiers: &[], scroll_x: 0, scroll_y: 0, commit_tracker: BrowserActCommitTracker::default(),
                    }).await?;
                    if noop.interaction.delivery != InputDelivery::NotCommitted || noop.interaction.condition != RequestedCondition::Matched {
                        return Err(format!("Already satisfied {action} fabricated input delivery: {:?}", noop.interaction));
                    }
                }
                eprintln!("Native HTML continuity: real click delivered; already satisfied checkbox/select returned matched without input.");
                for action in ["drag", "scroll", "press"] {
                    let call_id = format!("native-{action}");
                    state.acquire_agent_control(&session.id, &call_id)?;
                    let observed = state.observe(&session.id, tab_id, &call_id).await?;
                    let editor = observed.elements.iter().find(|element| element.name == "Editor").ok_or("Missing editor")?;
                    let modifiers = if action == "press" { vec!["Control".to_string()] } else { vec![] };
                    let outcome = state.act(BrowserActRequest {
                        allow_short_feedback: true,
                        highlight_style: None,
                        guide_label: None,
                        mode: nexa_core::app_settings::ComputerUseMode::Fast,
                        coordinate_space: Default::default(),
                        turn_id: Some("fixture"),
                    delivery: if foreground { BrowserInputDelivery::Foreground } else { BrowserInputDelivery::Background },
                        call_id: &call_id, session_id: &session.id, tab_id, observation_id: &observed.observation_id,
                        action, target_ref: (action == "press").then_some(editor.element_ref.as_str()), end_ref: None,
                        point: match action { "drag" => Some(BrowserViewportPoint { x: 40.0, y: 170.0 }), "scroll" => Some(BrowserViewportPoint { x: 400.0, y: 200.0 }), _ => None },
                        end_point: (action == "drag").then_some(BrowserViewportPoint { x: 240.0, y: 240.0 }),
                        text: None, value: None, values: None, checked: None, upload: None,
                        key: (action == "press").then_some("A"), button: None, modifiers: &modifiers,
                        scroll_x: 0, scroll_y: if action == "scroll" { 240 } else { 0 }, commit_tracker: BrowserActCommitTracker::default(),
                    }).await.map_err(|error| format!("Native {action}: {error}"))?;
                    if outcome.interaction.delivery != InputDelivery::InputSent { return Err(format!("Native {action} did not send input")); }
                    if foreground {
                        let expected_route = match action {
                            "drag" => Some("system_pointer"),
                            "scroll" => Some("system_pointer"),
                            _ => None,
                        };
                        if outcome.pointer_delivery != expected_route {
                            return Err(format!("Unexpected {action} pointer route: {:?}", outcome.pointer_delivery));
                        }
                    }
                    let evidence = state.eval_action(&session.id, tab_id,
                        "({ moves: window.dragMoves, scroll: document.querySelector('#scrollbox').scrollTop, selected: document.querySelector('#editor').selectionEnd - document.querySelector('#editor').selectionStart })").await?;
                    if (action == "drag" && evidence["moves"].as_u64().unwrap_or(0) < 2)
                        || (action == "scroll" && evidence["scroll"].as_f64().unwrap_or(0.0) <= 0.0)
                        || (action == "press" && evidence["selected"].as_u64() != Some(16)) {
                        return Err(format!("Native {action} failed its actual page effect: {evidence}"));
                    }
                }
                if !foreground {
                    let samples = state.eval_action(&session.id, tab_id, "window.dragSamples").await?;
                    let samples = samples.as_array().ok_or("Missing native WebView drag samples")?;
                    if samples.first().is_none_or(|event| event["type"] != "pointerdown")
                        || samples.last().is_none_or(|event| event["type"] != "pointerup")
                        || !samples.iter().any(|event| event["type"] == "pointermove") {
                        return Err(format!("Incomplete native WebView drag samples: {samples:?}"));
                    }
                    for event in samples {
                        let distance = (event["x"].as_f64().unwrap() - event["tipX"].as_f64().unwrap())
                            .hypot(event["y"].as_f64().unwrap() - event["tipY"].as_f64().unwrap());
                        if distance > 1.0 { return Err(format!("Native WebView drag cursor missed by {distance} CSS px: {event}")); }
                    }
                    eprintln!("Native drag hotspot matched {} trusted events, from {} to {}.", samples.len(), samples[0], samples[samples.len()-1]);
                    let view = handle.get_webview(&format!("browser-{}", tab_id.trim_start_matches("tab_"))).ok_or("Missing preview WebView")?;
                    super::call_devtools_protocol_method(&view, "Emulation.setPageScaleFactor", serde_json::json!({"pageScaleFactor": 2}), std::time::Duration::from_secs(5), None).await?;
                    let geometry = state.eval_action(&session.id, tab_id, r#"(() => {
                      const button=document.createElement('button');button.id='pinch-target';button.textContent='Panned target';
                      button.style.cssText='position:absolute;left:145px;top:280px;width:110px;height:24px';document.body.append(button);
                      button.onclick=e=>window.pannedClick={x:e.clientX,y:e.clientY,trusted:e.isTrusted};
                      button.scrollIntoView({block:'nearest',behavior:'instant'});
                      const r=button.getBoundingClientRect();return {x:r.x+r.width/2,y:r.y+r.height/2,offset:visualViewport.offsetTop};
                    })()"#).await?;
                    if geometry["offset"].as_f64().unwrap_or_default() < 2.0 { return Err(format!("Pinch fixture did not pan the visual viewport: {geometry}")); }
                    let observed = state.observe(&session.id, tab_id, "pinch-observe").await?;
                    let target = observed.elements.iter().find(|el| el.name == "Panned target").ok_or("Missing panned target")?;
                    public_browser_fixture_call(&registry,&db,&activity,&conversation,"pinch-click",serde_json::json!({
                        "action":"click","delivery":"background","target":{"kind":"browser","session_id":session.id,"tab_id":tab_id},
                        "observation_id":observed.observation_id,"target_ref":target.element_ref
                    })).await?;
                    let hit=state.eval_action(&session.id,tab_id,"window.pannedClick").await?;
                    if hit["trusted"] != true || ["x","y"].iter().any(|axis| (hit[*axis].as_f64().unwrap_or_default()-geometry[*axis].as_f64().unwrap_or_default()).abs()>1.0) {
                        return Err(format!("Panned native click missed its target: {geometry}, {hit}"));
                    }
                    eprintln!("WebView2 pinch-pan geometry {geometry}, trusted click {hit}.");
                    super::call_devtools_protocol_method(&view, "Emulation.setPageScaleFactor", serde_json::json!({"pageScaleFactor": 1}), std::time::Duration::from_secs(5), None).await?;
                    state.eval_action(&session.id,tab_id,"(() => {document.getElementById('pinch-target').remove();scrollTo(0,0);return true;})()").await?;
                }
                if foreground {
                    if state.eval_action(&session.id,tab_id,"window.dragMoves").await?.as_u64().unwrap_or(0)==0 {
                        return Err("The foreground gesture did not drag the canvas.".into());
                    }
                    state.acquire_agent_control(&session.id, "modified-click")?;
                    let observed = state.observe(&session.id, tab_id, "modified-click").await?;
                    let button = observed.elements.iter().find(|element| element.name == "Continue").ok_or("Missing chord button")?;
                    let (clicked, receipt) = public_browser_fixture_call(&registry, &db, &activity, &conversation, "modified-click",
                        serde_json::json!({"delivery":"foreground","action":"click","target":{"kind":"browser","session_id":session.id,"tab_id":tab_id},"observation_id":observed.observation_id,"target_ref":button.element_ref,"modifiers":["Control","Shift"]})).await?;
                    let flags = state.eval_action(&session.id,tab_id,"window.fixtureClick").await?;
                    if flags["ctrl"] != true || flags["shift"] != true || flags["cursorVisible"] != false || receipt.as_ref().is_none_or(|r| r["pointerDelivery"] != "system_pointer") {
                        return Err(format!("Physical click modifiers or cursor ownership did not match: {flags}"));
                    }
                    let (zoomed, receipt) = public_browser_fixture_call(&registry, &db, &activity, &conversation, "modified-wheel",
                        serde_json::json!({"delivery":"foreground","action":"scroll","target":{"kind":"browser","session_id":session.id,"tab_id":tab_id},"observation_id":clicked.observation_id,"point":{"x":400,"y":200},"modifiers":["Control"],"scroll_y":-100})).await?;
                    if clicked.viewport["deviceScaleFactor"] == zoomed.viewport["deviceScaleFactor"] || receipt.as_ref().is_none_or(|r| r["pointerDelivery"] != "system_pointer") {
                        return Err("Control-wheel did not zoom the foreground tab.".into());
                    }
                    let target = zoomed.elements.iter().find(|element| element.name=="Continue").ok_or("Missing zoomed button")?;
                    let center = (target.bounds.x+target.bounds.width/2., target.bounds.y+target.bounds.height/2.);
                    let prior = state.eval_action(&session.id,tab_id,"window.fixtureClicks").await?.as_u64().ok_or("Missing click counter")?;
                    let (after_zoom, receipt) = public_browser_fixture_call(&registry, &db, &activity, &conversation, "zoomed-click",
                        serde_json::json!({"delivery":"foreground","action":"click","target":{"kind":"browser","session_id":session.id,"tab_id":tab_id},"observation_id":zoomed.observation_id,"target_ref":target.element_ref})).await?;
                    let hit = state.eval_action(&session.id,tab_id,"({count:window.fixtureClicks,...window.fixtureClick})").await?;
                    let point = (hit["x"].as_f64().ok_or("Missing zoomed click X")?, hit["y"].as_f64().ok_or("Missing zoomed click Y")?);
                    if hit["count"].as_u64()!=Some(prior+1) || hit["trusted"]!=true || (point.0-center.0).abs()>1. || (point.1-center.1).abs()>1.
                        || receipt.is_none_or(|r| r["pointerDelivery"]!="system_pointer") {
                        return Err(format!("Zoomed system click at {point:?} did not reach the intended button once at {center:?}: {hit}"));
                    }
                    state.verify_fixture_cursor(&session.id,tab_id,&after_zoom.viewport,center).await?;
                    eprintln!("WebView2 device scale {} after zoom, button center {center:?}, trusted system click {point:?}.", after_zoom.viewport["deviceScaleFactor"]);
                    return Ok(());
                }
                eprintln!("Native browser controls: screenshot-coordinate canvas drag, nested wheel and Control+A all produced verified page effects.");
                state.eval_action(&session.id, tab_id, "(() => { const spinner = document.createElement('div'); spinner.id='fixture-spinner'; spinner.style.cssText='position:absolute;left:570px;top:30px;width:24px;height:24px;background:red'; document.body.append(spinner); spinner.animate([{transform:'rotate(0deg)'},{transform:'rotate(360deg)'}],{duration:200,iterations:Infinity}); return true; })()").await?;
                state.acquire_agent_control(&session.id, "animated-observation")?;
                let animated = state.observe(&session.id, tab_id, "animated-observation").await?;
                if !animated.elements.iter().any(|element| element.name == "Editor") { return Err("Decorative animation prevented stable control observation".into()); }
                state.eval_action(&session.id, tab_id, "(() => { document.querySelector('#fixture-spinner').remove(); return true; })()").await?;
                state.eval_action(&session.id, tab_id, "(() => { const other = document.createElement('canvas'); other.style.cssText = 'position:absolute;left:20px;top:300px;width:300px;height:120px'; document.body.append(other); return true; })()").await?;
                state.acquire_agent_control(&session.id, "coordinate-race")?;
                let stale = state.observe(&session.id, tab_id, "coordinate-race").await?;
                state.eval_action(&session.id, tab_id, "(() => { const canvases = document.querySelectorAll('canvas'); canvases[0].style.top = '300px'; canvases[1].style.top = '150px'; return true; })()").await?;
                let _fresh = state.observe(&session.id, tab_id, "coordinate-race").await?;
                let stale_action = state.act(BrowserActRequest {
                    allow_short_feedback: true,
                    highlight_style: None,
                    guide_label: None,
                    mode: nexa_core::app_settings::ComputerUseMode::Fast,
                    coordinate_space: Default::default(),
                    turn_id: Some("fixture"),
                    delivery: if foreground { BrowserInputDelivery::Foreground } else { BrowserInputDelivery::Background },
                    call_id: "coordinate-race", session_id: &session.id, tab_id, observation_id: &stale.observation_id,
                    action: "click", target_ref: None, end_ref: None, point: Some(BrowserViewportPoint { x: 40.0, y: 170.0 }), end_point: None,
                    text: None, value: None, values: None, checked: None, upload: None, key: None, button: None,
                    modifiers: &[], scroll_x: 0, scroll_y: 0, commit_tracker: BrowserActCommitTracker::default(),
                }).await;
                let stale_error = stale_action.err();
                if !stale_error.as_ref().is_some_and(|error| error.contains("stale observation")) {
                    return Err(format!("Old screenshot coordinates were not revoked: {stale_error:?}"));
                }
                eprintln!("Native coordinate binding: a later observation cannot authorize a stale canvas position.");
                let first_storage = state.tab_profile_directory_for_test(&session.id, tab_id)?;
                let ordinary_storage = profile.join(&session.profile_id);
                if first_storage == ordinary_storage { return Err("A local preview occupied the ordinary sign-in profile".into()); }
                // Same-origin reopening must identify the newly created tab.
                let next = state.open_tab(&session.id, &prepared.url, NavigationActor::Agent, None).await.map_err(|error| format!("Open second tab: {error}"))?;
                if next.id == tab_id { return Err("Reopening reused the wrong tab identity".into()); }
                let second_storage = state.tab_profile_directory_for_test(&session.id, &next.id)?;
                if first_storage == second_storage || second_storage == ordinary_storage { return Err("Preview storage did not remain independent from the ordinary profile".into()); }
                state.acquire_agent_control(&session.id, "preview-second")?;
                let observed = state.observe(&session.id, &next.id, "preview-second").await.map_err(|error| format!("Second tab: {error}"))?;
                if observed.tab_id != next.id || !observed.text.contains("ready") { return Err("Observed the old same-origin tab".into()); }
                let before_reload = state.eval_action(&session.id, &next.id, "window.fixtureDocumentId = crypto.randomUUID()").await?;
                nexa_core::agent_pointer::configure([10, 20, 30], true);
                state.refresh_pointer_appearance();
                let reload = {
                    let state = state.clone();
                    let session_id = session.id.clone();
                    let tab_id = next.id.clone();
                    tauri::async_runtime::spawn_blocking(move || state.reload(&session_id, &tab_id))
                };
                let mut revision = state.session_info(&session.id)?.visibility_revision;
                for width in [638.0, 639.0, 640.0] {
                    revision += 1;
                    state.set_bounds(&session.id, BrowserBounds { x: 0.0, y: 0.0, width, height: 480.0 }, true, revision).await?;
                }
                reload.await.map_err(|error| error.to_string())??;
                if state.session_info(&session.id)?.visibility_revision != revision {
                    return Err("Concurrent reload replaced the newest workspace bounds revision".into());
                }
                for _ in 0..80 {
                    let loaded = state.eval_action(&session.id, &next.id, "({ id: window.fixtureDocumentId ||= crypto.randomUUID(), ready: document.readyState })").await?;
                    if loaded["id"] != before_reload && loaded["ready"] == "complete" { break; }
                    tokio::time::sleep(std::time::Duration::from_millis(25)).await;
                }
                let cursor = state.eval_action(&session.id, &next.id, "(() => { const bridge=window.__NEXA_BROWSER_RUNTIME__; const observation=bridge.observe(); const target=observation.elements.find(e=>e.name==='Continue'); const preview=bridge.previewAction({...observation,action:'move',presentationId:'theme-after-reload',targetRef:target.ref,expected:target,button:'left',modifiers:[]}); return {duration:preview.durationMs,hasSecondCursor:!!document.querySelector('[data-nexa-agent-cursor]')}; })()").await?;
                if cursor["duration"] != 0 || cursor["hasSecondCursor"] != false { return Err(format!("Pointer appearance reverted after navigation: {cursor}")); }
                eprintln!("Native pointer theme: current Computer Use color and reduced motion survive tab reload.");
                let ordinary = state.open_tab(&session.id, "about:blank", NavigationActor::User, None).await?;
                if state.tab_profile_directory_for_test(&session.id, &ordinary.id)? != ordinary_storage {
                    return Err("Ordinary browsing was silently moved into a separate sign-in profile".into());
                }
                let blocked = state.open_tab(&session.id, "about:blank", NavigationActor::User, None).await;
                if blocked.is_ok() || !blocked.err().unwrap_or_default().contains("sign-in state is preserved") {
                    return Err("Conflicting ordinary profile did not fail explicitly".into());
                }
                state.acquire_control(&session.id, BrowserControlOwner::User)?;
                let takeover = public_browser_fixture_call(&registry, &db, &activity, &conversation, "after-takeover",
                    serde_json::json!({"action":"observe","target":{"kind":"browser","session_id":session.id,"tab_id":next.id}})).await.err().ok_or("Public control bypassed actual user takeover")?;
                if !takeover.contains("browser_user_control") { return Err(format!("Public observation failed for a different reason than user takeover: {takeover}")); }
                eprintln!("Native HTML continuity: exact second tab observed; real user takeover remains authoritative.");
                state.close_session(&session.id).await?;
                if !state.target_is_absent(&session.id, tab_id, Some(&conversation))? {
                    return Err("Closed fixture session was not host-confirmed absent".into());
                }
                let presence_arguments = serde_json::json!({"action":"list_tabs","target":{"kind":"browser","session_id":session.id,"tab_id":tab_id}}).to_string();
                let presence = registry.execute("computer_use", nexa_core::tools::ToolExecutionContext::new("closed-target-presence", &presence_arguments, &db, &[])
                    .with_conversation_id(Some(&conversation)).with_activity_runtime(&activity)).await.map_err(|error| error.to_string())?;
                let presence_output = presence.output_channels();
                let presence_data = presence_output.data.or(presence_output.artifacts).ok_or("Public presence receipt had no typed data")?;
                if presence.is_error || presence_data["kind"] != "browserTargetPresence" || presence_data["present"] != false || presence_data["goalVerified"] != false {
                    return Err("Public exact absence failed or incorrectly claimed the goal was verified".into());
                }
                if let Ok(directory) = std::env::var("NEXA_NATIVE_EVIDENCE_DIR") {
                    std::fs::write(std::path::PathBuf::from(directory).join("browser-continuity-result.json"), serde_json::to_vec_pretty(&serde_json::json!({"modelEntryPoint":"computer_use","successiveCallObservation":true,"exactSecondTab":true,"userTakeoverBlockedAgent":true,"nativeTrustedClickEffect":true,"exactAbsentTargetReceipt":true,"businessGoalVerified":false})).map_err(|error| error.to_string())?).map_err(|error| error.to_string())?;
                }
                Ok::<_, String>(())
            }).await.unwrap_or_else(|_| Err("Native preview continuity fixture exceeded 90 seconds".into()));
            let _ = sender.send(result);
            handle.exit(0);
        });
        Ok(())
    }).build(context).unwrap();
    app.run_return(|_, _| {});
    receiver
        .recv_timeout(std::time::Duration::from_secs(2))
        .unwrap()
        .unwrap();
}

#[test]
#[ignore = "requires an interactive Windows desktop and installed WebView2"]
fn native_dialog_and_download_complete_the_original_trusted_gesture() {
    let root = tempfile::tempdir().unwrap();
    let profile = root.path().join("profile");
    let destination = root.path().join("export.txt");
    let (sender, receiver) = std::sync::mpsc::channel();
    let mut context = tauri::generate_context!();
    context.config_mut().app.windows.clear();
    context.config_mut().identifier = "com.nexa.browser-fixture".into();
    let app = tauri::Builder::default().any_thread().setup(move |app| {
        let window = tauri::window::WindowBuilder::new(app, "main")
            .title("Nexa Browser regression fixture").visible(true).focused(false)
            .inner_size(640.0, 480.0).build()?;
        let webview = window.add_child(
            WebviewBuilder::new("fixture", WebviewUrl::External(Url::parse("about:blank")?))
                .data_directory(profile)
                .initialization_script(super::super::scripts::browser_init_script("fixture-pick"))
                .initialization_script(super::super::scripts::browser_takeover_script("fixture-input"))
                .on_navigation(|url| url.scheme() != "nexa-user-input")
                ,
            tauri::LogicalPosition::new(0.0, 0.0), tauri::LogicalSize::new(640.0, 480.0),
        )?;
        let handle = app.handle().clone();
        tauri::async_runtime::spawn(async move {
            let result = tokio::time::timeout(std::time::Duration::from_secs(30), async {
                let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.map_err(|error| error.to_string())?;
                let fixture_url = format!("http://{}/", listener.local_addr().map_err(|error| error.to_string())?);
                let server = tauri::async_runtime::spawn(async move {
                    let router = axum::Router::new().route("/", axum::routing::get(|| async { axum::response::Html("<!doctype html><html><body></body></html>") }));
                    let _ = axum::serve(listener, router).await;
                });
                webview.navigate(Url::parse(&fixture_url).map_err(|error| error.to_string())?).map_err(|error| error.to_string())?;
                for _ in 0..100 {
                    if eval_json(&webview, "({url: location.href, ready: document.readyState, runtime: Boolean(window.__NEXA_BROWSER_RUNTIME__)})").await?.get("runtime").and_then(serde_json::Value::as_bool) == Some(true) { break; }
                    tokio::time::sleep(std::time::Duration::from_millis(25)).await;
                }
                server.abort();
                native_form_competence(&webview).await?;
                native_shadow_component_competence(&webview).await?;
                let restricted = Arc::new(AtomicBool::new(true));
                let dialogs = Arc::new(super::super::dialogs::DialogPolicy::default());
                let _dialog_registration = super::super::dialogs::install(&webview, dialogs.clone(), restricted.clone(), |_| {}).await?;
                let downloads = Arc::new(super::super::downloads::DownloadGate::default());
                let blocked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
                let blocked_event = blocked.clone();
                super::super::downloads::install(&webview, downloads.clone(), restricted, move |_| { blocked_event.fetch_add(1, std::sync::atomic::Ordering::AcqRel); }).await?;
                eval_json(&webview, "(() => { const a = document.createElement('a'); a.href = URL.createObjectURL(new Blob(['blocked fixture'])); a.download = 'blocked.txt'; a.click(); return true; })()").await?;
                for _ in 0..80 { if blocked.load(std::sync::atomic::Ordering::Acquire) > 0 { break; } tokio::time::sleep(std::time::Duration::from_millis(25)).await; }
                if blocked.load(std::sync::atomic::Ordering::Acquire) != 1 || downloads.blocked_count() != 1 { return Err("Unarmed native download did not emit a blocked notification".into()); }

                eval_json(&webview, r#"(() => {
                    document.body.innerHTML = '<button id="export">Export</button>';
                    window.events = [];
                    const button = document.getElementById('export');
                    button.onmousedown = () => { window.events.push('down'); window.accepted = confirm('Export this report?'); };
                    button.onmouseup = () => window.events.push('up');
                    button.onclick = () => {
                        window.events.push('click');
                        if (!window.accepted || prompt('Export name', '') !== 'report') return;
                        const link = document.createElement('a');
                        link.href = URL.createObjectURL(new Blob(['native download proof'], { type: 'text/plain' }));
                        link.download = 'export.txt'; link.click();
                    };
                    return true;
                })()"#).await?;
                let binding = eval_json(&webview, r#"(() => {
                    const bridge = window.__NEXA_BROWSER_RUNTIME__;
                    const element = document.getElementById('export');
                    const target = bridge.observe().elements.find(item => bridge.resolveTargetRef(item.ref) === element);
                    return { targetRef: target.ref, targetContext: bridge.targetContextFingerprint(element), x: target.bounds.x + target.bounds.width / 2, y: target.bounds.y + target.bounds.height / 2 };
                })()"#).await?;
                let responses: Vec<super::super::dialogs::DialogResponse> = serde_json::from_value(serde_json::json!([
                    { "kind": "confirm", "message": "Export this report?", "accept": true },
                    { "kind": "prompt", "message": "Export name", "accept": true, "promptText": "report" }
                ])).map_err(|error| error.to_string())?;
                let dialog_action = dialogs.arm(&fixture_url, &responses)?;
                let download = downloads.arm(&destination)?;
                let x = binding["x"].as_f64().ok_or("Missing x")?;
                let y = binding["y"].as_f64().ok_or("Missing y")?;
                let guard = BrowserTrustedInputGuard { pointer_focus: None, webview: webview.clone(), token: Arc::from("fixture-input") };
                let armed = guard.arm(TrustedInputEventBudget::pointer_click(1, 0)?, TrustedInputMatch::Pointer { x, y, button: "left".into() }, binding["targetRef"].as_str().ok_or("Missing target")?, binding["targetContext"].as_str().ok_or("Missing context")?).await?;
                dispatch_trusted_pointer_click(&armed, x, y, "left", &[], 1).await?;
                armed.disarm().await?;
                let events = eval_json(&webview, "window.events").await?;
                if events != serde_json::json!(["down", "up", "click"]) { return Err(format!("Input was replayed or release was lost: {events}")); }
                let results = dialog_action.results();
                if results.len() != 2 || results.iter().any(|dialog| !dialog.accepted || !dialog.matched) { return Err(format!("Dialog responses did not match: {results:?}")); }
                let result = download.finish().await;
                if result.state != "completed" { return Err(format!("Download did not complete: {result:?}")); }
                let content = std::fs::read_to_string(&destination).map_err(|error| error.to_string())?;
                if content != "native download proof" || result.bytes != content.len() as u64 || result.content_hash.is_none() { return Err("Native download content verification failed".into()); }
                let binding = eval_json(&webview, r#"(() => {
                    const input = document.createElement('input'); input.type = 'file'; input.id = 'upload'; input.hidden = true;
                    document.body.appendChild(input);
                    const bridge = window.__NEXA_BROWSER_RUNTIME__;
                    const target = bridge.observe().elements.find(item => bridge.resolveTargetRef(item.ref) === input);
                    return { targetRef: target.ref, targetContext: bridge.targetContextFingerprint(input) };
                })()"#).await?;
                let upload = super::super::file_upload::PreparedUpload {
                    paths: vec![destination.canonicalize().map_err(|error| error.to_string())?.to_string_lossy().into()],
                    files: vec![nexa_core::browser_runtime::BrowserFileMetadata { name: "export.txt".into(), size: content.len() as u64 }],
                };
                let target_ref = binding["targetRef"].as_str().ok_or("Missing upload target")?;
                let target_context = binding["targetContext"].as_str().ok_or("Missing upload context")?;
                let armed = guard.arm(TrustedInputEventBudget::new(0, 0, 1)?, TrustedInputMatch::Files { files: upload.files.clone() }, target_ref, target_context).await?;
                set_trusted_files(&armed, target_ref, target_context, &upload).await?;
                armed.disarm().await?;
                let (upload_content, _) = call_devtools_protocol_method(&webview, "Runtime.evaluate", serde_json::json!({"expression":"document.getElementById('upload').files[0].text()", "awaitPromise":true, "returnByValue":true}), std::time::Duration::from_secs(5), None).await?;
                let upload_content: serde_json::Value = serde_json::from_str(&upload_content).map_err(|error| error.to_string())?;
                if upload_content["result"]["value"].as_str() != Some(content.as_str()) { return Err("Native upload file content did not match".into()); }
                // A later unsolicited dialog is dismissed immediately. It cannot
                // consume an old answer or leave page evaluation suspended.
                drop(dialog_action);
                if eval_json(&webview, "confirm('Export this report?')").await? != serde_json::json!(false) { return Err("A consumed dialog response was reused".into()); }
                let burst_policy = dialogs.arm(&fixture_url, &[])?;
                let burst = tokio::time::timeout(std::time::Duration::from_millis(500), eval_json(&webview, "(() => { for (let i = 0; i < 100; i++) confirm('burst'); return true; })()")).await;
                if burst.is_ok() || !dialogs.is_paused() || !burst_policy.results().iter().any(|dialog| dialog.dialog_limit_exceeded) { return Err("Dialog flood did not pause at its bound".into()); }
                let (ui_sender, ui_receiver) = tokio::sync::oneshot::channel();
                webview.app_handle().run_on_main_thread(move || { let _ = ui_sender.send(()); }).map_err(|error| error.to_string())?;
                tokio::time::timeout(std::time::Duration::from_secs(1), ui_receiver).await.map_err(|_| "Host UI froze during dialog flood")?.map_err(|_| "Host UI callback dropped")?;
                webview.close().map_err(|error| error.to_string())?;
                Ok::<_, String>(())
            }).await.unwrap_or_else(|_| Err("Native browser fixture exceeded 30 seconds".into()));
            let _ = sender.send(result);
            handle.exit(0);
        });
        Ok(())
    }).build(context).unwrap();
    app.run_return(|_, _| {});
    receiver
        .recv_timeout(std::time::Duration::from_secs(2))
        .unwrap()
        .unwrap();
}

async fn native_shadow_component_competence(webview: &Webview) -> Result<(), String> {
    eval_json(webview, r#"(() => {
        document.body.innerHTML = '<section id="component"></section><output id="receipt"></output>';
        const root = document.getElementById('component').attachShadow({mode:'open'});
        root.innerHTML = '<section id="nested"></section>';
        const nested = root.querySelector('section').attachShadow({mode:'open'});
        nested.innerHTML = '<input aria-label="Component editor" value="Before"><button>Save component</button>';
        nested.querySelector('button').onclick = () => document.getElementById('receipt').textContent = 'Saved ' + nested.querySelector('input').value;
        return true;
    })()"#).await?;
    let guard = BrowserTrustedInputGuard {
        pointer_focus: None,
        webview: webview.clone(),
        token: Arc::from("fixture-input"),
    };
    for (name, action) in [("Component editor", "type"), ("Save component", "click")] {
        let before = fixture_observe(webview, Some(name)).await?;
        let target = &before["elements"][0];
        if target["name"] != name {
            return Err("Native observation missed a nested web component control".into());
        }
        let input = serde_json::json!({"action":action,"targetRef":target["ref"],"expected":target,"userEpoch":before["userEpoch"],"interactionFingerprint":before["interactionFingerprint"]});
        let method = if action == "type" {
            "prepareTrustedText"
        } else {
            "prepareNativePointer"
        };
        let prepared = eval_json(
            webview,
            &format!("window.__NEXA_BROWSER_RUNTIME__.{method}({input})"),
        )
        .await?;
        let (budget, expected) = if action == "type" {
            if prepared["focused"] != true {
                return Err("Native web component editor could not receive focus".into());
            }
            (
                TrustedInputEventBudget::text_insert(),
                TrustedInputMatch::Text {
                    data: "Reviewed component".into(),
                },
            )
        } else {
            let bounds = &prepared["bounds"];
            let x = bounds["x"].as_f64().ok_or("Missing component x")?
                + bounds["width"].as_f64().ok_or("Missing component width")? / 2.0;
            let y = bounds["y"].as_f64().ok_or("Missing component y")?
                + bounds["height"]
                    .as_f64()
                    .ok_or("Missing component height")?
                    / 2.0;
            (
                TrustedInputEventBudget::pointer_click(1, 0)?,
                TrustedInputMatch::Pointer {
                    x,
                    y,
                    button: "left".into(),
                },
            )
        };
        let armed = guard
            .arm(
                budget,
                expected.clone(),
                prepared["targetRef"]
                    .as_str()
                    .ok_or("Missing component target")?,
                prepared["targetContext"]
                    .as_str()
                    .ok_or("Missing component context")?,
            )
            .await?;
        match expected {
            TrustedInputMatch::Text { data } => insert_trusted_text(&armed, &data).await?,
            TrustedInputMatch::Pointer { x, y, button } => {
                dispatch_trusted_pointer_click(&armed, x, y, &button, &[], 1).await?
            }
            _ => unreachable!(),
        }
        armed.disarm().await?;
        let after = fixture_observe(webview, Some(name)).await?;
        if before["userEpoch"] != after["userEpoch"] {
            return Err(
                "Trusted native component input incorrectly triggered user takeover".into(),
            );
        }
        if action == "type" && after["elements"][0]["value"] != "Reviewed component" {
            return Err("Native component text did not reach the editor".into());
        }
    }
    if eval_json(webview, "document.getElementById('receipt').textContent").await?
        != "Saved Reviewed component"
    {
        return Err("Native web component click did not produce its visible receipt".into());
    }
    Ok(())
}

/// Observe through the production JS, native screenshot finalizer and ToolResult
/// serializer. A second capture checks the same options before refs are used.
async fn fixture_observe(
    webview: &Webview,
    query: Option<&str>,
) -> Result<serde_json::Value, String> {
    use nexa_core::browser_runtime::{BrowserControlOwner, BrowserObservation, BrowserScreenshot};
    let options = serde_json::json!({"query": query, "offset": 0});
    let expression = format!("window.__NEXA_BROWSER_RUNTIME__.observe({options})");
    let snapshot = eval_json(webview, &expression).await?;
    let plan = BrowserCapturePlan::new(
        BrowserBounds {
            x: 0.0,
            y: 0.0,
            width: 640.0,
            height: 480.0,
        },
        1.0,
    )?;
    let capture = capture_webview_image(
        webview,
        plan,
        BrowserSurfaceGate::default().acquire().await?,
    )
    .await?;
    let confirmed = eval_json(webview, &expression).await?;
    if confirmed["interactionFingerprint"] != snapshot["interactionFingerprint"]
        || confirmed["userEpoch"] != snapshot["userEpoch"]
    {
        return Err("Native fixture changed during its screenshot capture".into());
    }
    let elements =
        serde_json::from_value(confirmed["elements"].clone()).map_err(|error| error.to_string())?;
    let observation = BrowserObservation {
        observation_id: "fixture-observation".into(),
        captured_at_ms: chrono::Utc::now().timestamp_millis(),
        session_id: "fixture-session".into(),
        tab_id: "fixture-tab".into(),
        url: confirmed["url"]
            .as_str()
            .ok_or("Missing fixture URL")?
            .into(),
        title: confirmed["title"].as_str().unwrap_or_default().into(),
        ready_state: confirmed["readyState"].as_str().map(str::to_string),
        text: confirmed["text"].as_str().unwrap_or_default().into(),
        text_match: None,
        viewport: confirmed["viewport"].clone(),
        content_hash: confirmed["domFingerprint"]
            .as_str()
            .ok_or("Missing fixture fingerprint")?
            .into(),
        elements,
        observation_coverage: Some(
            serde_json::from_value(confirmed["observationCoverage"].clone())
                .map_err(|error| error.to_string())?,
        ),
        frame_limitations: Some(
            serde_json::from_value(confirmed["frameLimitations"].clone())
                .map_err(|error| error.to_string())?,
        ),
        accessibility_tree: Default::default(),
        control_owner: BrowserControlOwner::Agent {
            call_id: "fixture".into(),
        },
        screenshot: Some(BrowserScreenshot {
            mime_type: capture.mime_type,
            content_hash: blake3::hash(&capture.image_bytes).to_hex().to_string(),
            width: capture.width,
            height: capture.height,
            byte_length: capture.image_bytes.len(),
            image_bytes: capture.image_bytes,
        }),
    };
    let result = super::super::agent_tool::observation_result("fixture", observation)
        .map_err(|error| error.to_string())?;
    let output = result.output_channels();
    if output.attachments.len() != 1
        || !output.llm_content.contains("fixture-observation")
        || output.llm_content.contains("private-native-password")
    {
        return Err("Native observation lost model evidence or exposed a password".into());
    }
    let typed_elements = output
        .data
        .as_ref()
        .and_then(|data| data.get("elements"))
        .ok_or("Missing typed model elements")?;
    for element in confirmed["elements"]
        .as_array()
        .ok_or("Missing fixture elements")?
    {
        if let Some(value) = element["value"].as_str() {
            let typed = typed_elements
                .as_array()
                .and_then(|elements| {
                    elements
                        .iter()
                        .find(|candidate| candidate["ref"] == element["ref"])
                })
                .ok_or("Model ref lost in serialization")?;
            if typed["value"].as_str() != Some(value) {
                return Err("Model form value lost in serialization".into());
            }
        }
    }
    Ok(confirmed)
}

async fn native_form_competence(webview: &Webview) -> Result<(), String> {
    eval_json(webview, r#"(() => {
        document.body.innerHTML = '<span id="name-label">Project name</span><input id="name" aria-labelledby="name-label" value="Before"><label>Approved<input id="approved" type="checkbox"></label><input type="password" value="private-native-password"><button id="save">Save project</button><p id="receipt"></p><section id="queue"></section>';
        document.getElementById('save').onclick = () => document.getElementById('receipt').textContent = document.getElementById('approved').checked ? 'Saved ' + document.getElementById('name').value : 'Approval missing';
        document.getElementById('queue').innerHTML = Array.from({length:340}, (_, i) => '<button>Earlier record '+i+'</button>').join('') + '<button>Export reviewed report</button>';
        return true;
    })()"#).await?;
    let before = fixture_observe(webview, Some("Project name")).await?;
    let target = before["elements"]
        .as_array()
        .and_then(|elements| elements.first())
        .ok_or("Native query did not find the labelled form field")?;
    if target["name"] != "Project name" || target["value"] != "Before" {
        return Err("Native form name/value evidence was incomplete".into());
    }
    let input = serde_json::json!({"action":"type", "userEpoch":before["userEpoch"], "interactionFingerprint":before["interactionFingerprint"], "targetRef":target["ref"], "expected":target, "text":"Reviewed"});
    let prepared = eval_json(
        webview,
        &format!("window.__NEXA_BROWSER_RUNTIME__.prepareTrustedText({input})"),
    )
    .await?;
    let guard = BrowserTrustedInputGuard {
        pointer_focus: None,
        webview: webview.clone(),
        token: Arc::from("fixture-input"),
    };
    let armed = guard
        .arm(
            TrustedInputEventBudget::new(0, 0, 1)?,
            TrustedInputMatch::Text {
                data: "Reviewed".into(),
            },
            prepared["targetRef"]
                .as_str()
                .ok_or("Missing text target")?,
            prepared["targetContext"]
                .as_str()
                .ok_or("Missing text context")?,
        )
        .await?;
    insert_trusted_text(&armed, "Reviewed").await?;
    armed.disarm().await?;
    let after = fixture_observe(webview, Some("Project name")).await?;
    if after["elements"][0]["value"] != "Reviewed" {
        return Err("Trusted native text was not visible to the agent".into());
    }
    for (name, check_state) in [("Approved", true), ("Save project", false)] {
        let before = fixture_observe(webview, Some(name)).await?;
        let target = before["elements"]
            .as_array()
            .and_then(|elements| elements.iter().find(|element| element["name"] == name))
            .ok_or("Missing native click target")?;
        let input = serde_json::json!({"action": if check_state {"set_checked"} else {"click"}, "checked":true, "userEpoch":before["userEpoch"], "interactionFingerprint":before["interactionFingerprint"], "targetRef":target["ref"], "expected":target});
        let prepared = eval_json(
            webview,
            &format!("window.__NEXA_BROWSER_RUNTIME__.prepareNativePointer({input})"),
        )
        .await?;
        let bounds = &prepared["bounds"];
        let x = bounds["x"].as_f64().ok_or("Missing native x")?
            + bounds["width"].as_f64().ok_or("Missing native width")? / 2.0;
        let y = bounds["y"].as_f64().ok_or("Missing native y")?
            + bounds["height"].as_f64().ok_or("Missing native height")? / 2.0;
        let armed = guard
            .arm(
                TrustedInputEventBudget::pointer_click(1, if check_state { 1 } else { 0 })?,
                TrustedInputMatch::Pointer {
                    x,
                    y,
                    button: "left".into(),
                },
                prepared["targetRef"]
                    .as_str()
                    .ok_or("Missing click target")?,
                prepared["targetContext"]
                    .as_str()
                    .ok_or("Missing click context")?,
            )
            .await?;
        dispatch_trusted_pointer_click(&armed, x, y, "left", &[], 1).await?;
        armed.disarm().await?;
        let after = fixture_observe(webview, Some(name)).await?;
        if check_state && after["elements"][0]["checked"] != true {
            return Err("Native checkbox state was not observed".into());
        }
        if !check_state
            && !after["text"]
                .as_str()
                .unwrap_or_default()
                .contains("Saved Reviewed")
        {
            return Err("Native form commit lacked a visible receipt".into());
        }
    }
    let recovered = fixture_observe(webview, Some("Export reviewed report")).await?;
    if recovered["elements"].as_array().map(Vec::len) != Some(1)
        || recovered["observationCoverage"]["totalMatches"] != 1
    {
        return Err(
            "Native filtered observation could not recover a control past the default element page"
                .into(),
        );
    }
    let approved = fixture_observe(webview, Some("Approved")).await?;
    let target = &approved["elements"][0];
    let input = serde_json::json!({"action":"set_checked","checked":true,"targetRef":target["ref"],"expected":target,"userEpoch":approved["userEpoch"],"interactionFingerprint":approved["interactionFingerprint"]});
    let prepared = eval_json(
        webview,
        &format!("window.__NEXA_BROWSER_RUNTIME__.prepareNativePointer({input})"),
    )
    .await?;
    let after_noop = fixture_observe(webview, Some("Approved")).await?;
    if prepared["stateMatched"] != true
        || prepared["verificationBaseline"]["observationOptions"]["query"] != "Approved"
        || after_noop["domFingerprint"] != prepared["verificationBaseline"]["domFingerprint"]
    {
        return Err("Filtered native no-op changed its verification set".into());
    }
    eval_json(webview, "(() => { const label = document.createElement('label'); label.innerHTML = 'Queue mode<select><option value=\"pending\">Pending</option><option value=\"done\">Done</option></select>'; document.body.appendChild(label); return true; })()").await?;
    let before = fixture_observe(webview, Some("Queue mode")).await?;
    let target = &before["elements"][0];
    let input = serde_json::json!({"action":"select","value":"done","targetRef":target["ref"],"expected":target,"userEpoch":before["userEpoch"],"interactionFingerprint":before["interactionFingerprint"]});
    eval_json(
        webview,
        &format!("window.__NEXA_BROWSER_RUNTIME__.act({input})"),
    )
    .await?;
    let after = fixture_observe(webview, Some("Queue mode")).await?;
    if after["elements"][0]["selectedValues"] != serde_json::json!(["done"]) {
        return Err("Late-page select lost its queried post-action evidence".into());
    }
    Ok(())
}
