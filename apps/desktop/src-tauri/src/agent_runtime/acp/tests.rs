use super::*;

#[test]
fn acp_notice_uses_protocol_title_and_optional_description() {
    assert_eq!(notice_content(&serde_json::json!({"sessionUpdate":"notice", "severity":"error", "title":"Retrying", "description":"Waiting for capacity"})).as_deref(), Some("Retrying: Waiting for capacity"));
    assert_eq!(
        notice_content(&serde_json::json!({"title":"Connected", "severity":"info"})).as_deref(),
        Some("Connected")
    );
    assert!(notice_content(&serde_json::json!({"message":"invalid legacy field"})).is_none());
}
mod live_matrix;
use nexa_core::{
    agent::{AgentEvent, ToolRunStatus},
    approval::ApprovalDecision,
};
use std::{
    process::Stdio,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
    time::Duration,
};

fn wire(mode: &str) -> Wire {
    wire_with_marker(mode, "")
}

fn option_requests(path: &std::path::Path) -> Vec<Value> {
    std::fs::read_to_string(path)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

#[tokio::test]
async fn acp_session_options_picker_preserves_selection_without_creating_or_verifying_a_session() {
    for mode in [
        "options_catalog",
        "options_empty",
        "options_login",
        "options_probe",
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("requests.jsonl");
        let mut wire = wire_with_marker(mode, path.to_str().unwrap());
        let initialized = Session::initialize(&mut wire).await.unwrap();
        let mut launch = ExternalAgentLaunch::default();
        launch.working_directory = dir.path().to_string_lossy().into_owned();
        let result =
            auth::picker_snapshot(&mut wire, &launch, Some("vendor/模型"), &initialized).await;
        let requests = option_requests(&path);
        assert_eq!(requests.len(), 2);
        assert_eq!(requests[1]["method"], "session/options");
        assert_eq!(
            requests[1]["params"],
            json!({"cwd":launch.working_directory})
        );
        assert_eq!(
            requests[0]["params"]["clientCapabilities"]["terminal"],
            false
        );
        if mode == "options_login" {
            assert!(result.is_err());
            launch.authentication_method = Some("oauth".into());
            let models = auth::picker_snapshot(&mut wire, &launch, None, &initialized)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(models.len(), 2);
            let requests = option_requests(&path);
            assert_eq!(requests[3]["method"], "authenticate");
            assert_eq!(requests[4]["method"], "session/options");
            continue;
        }
        let models = result.unwrap().unwrap();
        if mode == "options_empty" {
            assert!(models.is_empty());
            continue;
        }
        assert_eq!(models[0].id, "vendor/模型");
        assert!(models[0].reasoning_efforts.is_empty());
        assert_eq!(models[1].reasoning_efforts, ["low", "high"]);
        let stale = auth::picker_snapshot(&mut wire, &launch, Some("retired"), &initialized)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(stale[0].id, "first");
        assert!(!stale.iter().any(|m| m.id == "retired"));
        assert!(option_requests(&path)
            .iter()
            .all(|r| r["method"] != "session/new"));
        if mode == "options_probe" {
            let checked = auth::catalog(&mut wire, &launch, None, &[], initialized)
                .await
                .unwrap();
            assert!(checked.requires_authentication && checked.models.is_empty());
            assert_eq!(
                option_requests(&path).last().unwrap()["method"],
                "session/new"
            );
        }
    }
    let mut legacy = wire("legacy");
    let init = Session::initialize(&mut legacy).await.unwrap();
    assert!(
        auth::picker_snapshot(&mut legacy, &Default::default(), None, &init)
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(
        auth::catalog(&mut legacy, &Default::default(), None, &[], init)
            .await
            .unwrap()
            .models
            .len(),
        2
    );
}

#[tokio::test]
async fn acp_session_options_setup_orders_values_and_uses_only_the_chosen_models_reasoning() {
    for mode in ["options_current", "options_switch", "options_ignore"] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("requests.jsonl");
        let mut wire = wire_with_marker(mode, path.to_str().unwrap());
        let mut launch = ExternalAgentLaunch::default();
        launch.working_directory = dir.path().to_string_lossy().into_owned();
        launch.config_options_model = Some("first".into());
        launch
            .config_options
            .insert("context".into(), "long".into());
        launch.config_options.insert("depth".into(), "low".into());
        let (model, effort) = if mode == "options_current" {
            ("first", "high")
        } else {
            ("vendor/模型", "deep")
        };
        let result = Session::connect_for_turn(
            &mut wire,
            &launch.working_directory,
            &[],
            None,
            Some(catalog::Setup {
                launch: &launch,
                model: Some(model),
                effort: Some(effort),
            }),
        )
        .await;
        let messages = option_requests(&path);
        assert_eq!(messages[1]["method"], "session/options");
        assert_eq!(messages[2]["method"], "session/new");
        let params = &messages[2]["params"];
        assert_eq!(
            params["configOptions"],
            if mode == "options_current" {
                json!([{"configId":"depth","type":"id","value":"high"},{"configId":"context","type":"id","value":"long"}])
            } else {
                json!([{"configId":"model-id","type":"id","value":"vendor/模型"}])
            }
        );
        if mode == "options_ignore" {
            assert!(result
                .err()
                .unwrap()
                .to_string()
                .contains("did not confirm"));
            assert_eq!(messages.len(), 3);
            continue;
        }
        let mut session = result.unwrap();
        session
            .configure(
                &mut wire,
                Some(model),
                &launch.config_options,
                Some(effort),
                launch.config_options_model.as_deref(),
                catalog::ConfigurationUse::Inference,
            )
            .await
            .unwrap();
        assert_eq!(session.current_model(), Some(model));
        assert_eq!(session.config_options[1].current_value, effort);
        let messages = option_requests(&path);
        if mode == "options_switch" {
            assert_eq!(messages.len(), 4);
            assert_eq!(messages[3]["method"], "session/set_config_option");
            assert_eq!(messages[3]["params"]["value"], "deep");
            assert_eq!(session.config_options[2].current_value, "short");
        } else {
            assert_eq!(messages.len(), 3);
        }
    }
}

#[tokio::test]
async fn discovery_does_not_advertise_unavailable_file_or_terminal_services() {
    let mut wire = wire("discovery");
    Session::initialize(&mut wire).await.unwrap();
}

#[tokio::test]
async fn cursor_catalog_exposes_other_models_efforts_without_switching() {
    let mut wire = wire("cursor_catalog");
    let initialized = Session::initialize(&mut wire).await.unwrap();
    let catalog = auth::catalog(
        &mut wire,
        &ExternalAgentLaunch::default(),
        None,
        &[],
        initialized,
    )
    .await
    .unwrap();
    assert_eq!(
        catalog
            .models
            .iter()
            .find(|m| m.id.starts_with("vendor/"))
            .unwrap()
            .reasoning_efforts,
        ["low", "high"]
    );
}

#[tokio::test]
async fn thought_controls_follow_the_active_model_without_a_modern_model_selector() {
    for (fixture, current) in [
        ("legacy_thought", "first"),
        ("implicit_thought", catalog::DEFAULT_MODEL),
    ] {
        let mut wire = wire(fixture);
        let initialized = Session::initialize(&mut wire).await.unwrap();
        let catalog = auth::catalog(
            &mut wire,
            &ExternalAgentLaunch::default(),
            None,
            &[],
            initialized,
        )
        .await
        .unwrap();
        let active = catalog
            .models
            .iter()
            .find(|model| model.id == current)
            .unwrap();
        assert_eq!(active.reasoning_efforts, ["low", "high"]);
        assert!(catalog
            .models
            .iter()
            .filter(|model| model.id != current)
            .all(|model| model.reasoning_efforts.is_empty()));
    }
}

#[test]
fn model_update_prioritizes_the_current_model_in_the_native_catalog() {
    let mut session = Session::parse(
        &json!({
            "sessionId": "fixture",
            "models": { "currentModelId": "old", "availableModels": [
                {"modelId":"old"}, {"modelId":"other"}, {"modelId":"new"}
            ]}
        }),
        false,
    )
    .unwrap();
    session
        .update(&json!({"sessionUpdate":"current_model_update","currentModelId":"new"}))
        .unwrap();
    assert_eq!(
        session
            .models
            .iter()
            .map(|m| m.id.as_str())
            .collect::<Vec<_>>(),
        ["new", "old", "other"]
    );
}

#[test]
fn large_acp_model_catalogs_preserve_the_selected_model() {
    let ids: Vec<_> = (0..2048).map(|i| format!("provider/model-{i}")).collect();
    let selected = ids.last().unwrap();
    let choices: Vec<_> = ids.iter().map(|id| json!({"value":id})).collect();
    let legacy: Vec<_> = ids.iter().map(|id| json!({"modelId":id})).collect();
    for fields in [
        json!({"models":{"currentModelId":selected,"availableModels":legacy}}),
        json!({"configOptions":[{"id":"picker","type":"select","category":"model",
            "currentValue":selected,"options":[{"group":"providers","options":choices}]}]}),
    ] {
        let mut payload = fields;
        payload["sessionId"] = json!("large-catalog");
        let session = Session::parse(&payload, false).unwrap();
        assert_eq!(session.models.len(), ids.len());
        assert_eq!(session.models[0].id, *selected);
    }
}

#[tokio::test]
async fn native_setup_remains_available_after_a_non_authentication_session_error() {
    let mut wire = wire("setup_error");
    let initialized = Session::initialize(&mut wire).await.unwrap();
    let launch = ExternalAgentLaunch {
        working_directory: "fixture".into(),
        ..Default::default()
    };
    let result = super::auth::catalog(&mut wire, &launch, None, &[], initialized).await;
    assert!(
        result.is_ok(),
        "native setup choices must survive a session setup error"
    );
    let catalog = result.unwrap();
    assert!(catalog.models.is_empty());
    assert_eq!(catalog.auth_methods.len(), 2);
    assert!(!catalog.requires_authentication);
    assert!(catalog
        .setup_error
        .as_deref()
        .unwrap()
        .contains("No provider configured"));
}

#[tokio::test]
async fn setup_exposes_native_authentication_without_reporting_a_connected_session() {
    let mut wire = wire("auth_methods");
    let initialized = Session::initialize(&mut wire).await.unwrap();
    let launch = ExternalAgentLaunch {
        working_directory: "fixture".into(),
        ..Default::default()
    };
    let catalog = super::auth::catalog(&mut wire, &launch, None, &[], initialized)
        .await
        .unwrap();
    assert!(catalog.requires_authentication);
    assert!(catalog.models.is_empty());
    assert_eq!(catalog.auth_methods.len(), 2);
    assert_eq!(catalog.auth_methods[0].kind, "agent");
    assert_eq!(catalog.auth_methods[1].kind, "terminal");
    let public = serde_json::to_value(&catalog).unwrap();
    assert!(!public.to_string().contains("ACP_LOGIN"));
    wire.request("authenticate", json!({"methodId":"oauth"}))
        .await
        .unwrap();
    // Reinitializing does not log out an authenticated adapter.
    let initialized = Session::initialize(&mut wire).await.unwrap();
    let catalog = super::auth::catalog(&mut wire, &launch, None, &[], initialized)
        .await
        .unwrap();
    assert!(!catalog.requires_authentication);
    assert!(!catalog.models.is_empty());
    drop(wire);
    let mut fresh = wire_with_marker("auth_methods", "");
    let initialized = Session::initialize(&mut fresh).await.unwrap();
    let catalog = super::auth::catalog(&mut fresh, &launch, None, &[], initialized)
        .await
        .unwrap();
    assert!(
        catalog.requires_authentication,
        "authentication belongs to the prior process"
    );
    let mut selected = launch.clone();
    selected.authentication_method = Some("oauth".into());
    let initialized = Session::initialize(&mut fresh).await.unwrap();
    let catalog = super::auth::catalog(&mut fresh, &selected, None, &[], initialized)
        .await
        .unwrap();
    assert!(!catalog.requires_authentication);
    drop(fresh);
    let mut chat = wire_with_marker("auth_methods", "");
    Session::connect_with_mcp(&mut chat, "fixture", &[], Some("oauth"))
        .await
        .unwrap();
    let mut terminal_only = wire_with_marker("auth_methods", "");
    assert!(
        Session::connect_with_mcp(&mut terminal_only, "fixture", &[], Some("terminal"))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn revoked_saved_authentication_keeps_explicit_recovery_choices_available() {
    let root = tempfile::tempdir().unwrap();
    let db = nexa_core::db::Database::open_memory().unwrap();
    let env = nexa_core::external_agent::launch::process_environment(&Default::default());
    let python = nexa_core::external_agent::launch::find_executable("python", &env).unwrap();
    for mode in ["auth_revoked", "auth_disconnected"] {
        let mut launch = ExternalAgentLaunch {
            executable: Some(python.to_string_lossy().into()),
            args: Some(vec![
                "-u".into(),
                "-c".into(),
                include_str!("fixture.py").into(),
                mode.into(),
            ]),
            working_directory: root.path().to_string_lossy().into(),
            authentication_method: Some("oauth".into()),
            ..Default::default()
        };
        let catalog = super::probe("custom_acp", &launch, &db, None)
            .await
            .unwrap();
        assert!(catalog.requires_authentication);
        assert!(catalog.models.is_empty());
        assert_eq!(
            catalog
                .auth_methods
                .iter()
                .map(|method| method.id.as_str())
                .collect::<Vec<_>>(),
            vec!["oauth", "replacement", "terminal"]
        );
        assert!(!serde_json::to_string(&catalog)
            .unwrap()
            .contains("credential-secret"));
        let before = db.acp_login_revision("custom_acp").unwrap();
        let explicit = super::authenticate("custom_acp", &launch, &db, None, "oauth").await;
        assert!(
            explicit.is_err(),
            "an explicit failed attempt must remain an error"
        );
        assert_eq!(db.acp_login_revision("custom_acp").unwrap(), before);
        let super::Authentication::Connected(recovered, revision) =
            super::authenticate("custom_acp", &launch, &db, None, "replacement")
                .await
                .unwrap()
        else {
            panic!("replacement account must establish a session");
        };
        assert!(!recovered.requires_authentication);
        assert_ne!(revision, before);
        assert_eq!(db.acp_login_revision("custom_acp").unwrap(), revision);
        assert!(!recovered.models.is_empty());
        launch.authentication_method = Some("replacement".into());
        assert!(
            !super::probe("custom_acp", &launch, &db, None)
                .await
                .unwrap()
                .requires_authentication
        );
        let mut chat = wire(mode);
        let error = Session::connect_with_mcp(&mut chat, "fixture", &[], Some("oauth"))
            .await
            .err()
            .unwrap()
            .to_string();
        assert!(error.contains("Settings"), "{error}");
        assert!(!error.contains("credential-secret"));
    }
}

#[tokio::test]
async fn acknowledged_authentication_never_replays_a_saved_method_before_session_creation() {
    let root = tempfile::tempdir().unwrap();
    let marker = root.path().join("auth.log");
    let db = nexa_core::db::Database::open_memory().unwrap();
    let env = nexa_core::external_agent::launch::process_environment(&Default::default());
    let python = nexa_core::external_agent::launch::find_executable("python", &env).unwrap();
    for saved in ["oauth", "replacement"] {
        let launch = ExternalAgentLaunch {
            executable: Some(python.to_string_lossy().into()),
            args: Some(vec![
                "-u".into(),
                "-c".into(),
                include_str!("fixture.py").into(),
                "auth_pending".into(),
                marker.to_string_lossy().into(),
            ]),
            working_directory: root.path().to_string_lossy().into(),
            authentication_method: Some(saved.into()),
            ..Default::default()
        };
        let super::Authentication::Connected(catalog, _) =
            super::authenticate("custom_acp", &launch, &db, None, "replacement")
                .await
                .unwrap()
        else {
            panic!("expected a catalog after the explicit attempt");
        };
        assert!(
            catalog.requires_authentication,
            "an acknowledgement alone is not a usable session"
        );
        assert!(catalog.models.is_empty());
    }
    assert_eq!(
        std::fs::read_to_string(marker)
            .unwrap()
            .lines()
            .collect::<Vec<_>>(),
        vec!["replacement", "replacement"]
    );
}

#[tokio::test]
async fn process_startup_failures_expose_a_redacted_stderr_cause() {
    let mut command = tokio::process::Command::new("python");
    command.args(["-u", "-c", "import sys;sys.stderr.write('Cannot find ACP module\\nAPI_KEY=credential-secret-must-not-escape\\n');sys.stderr.flush();sys.exit(2)"])
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut wire = Wire::spawn(command).unwrap();
    let error = wire
        .request("initialize", json!({}))
        .await
        .unwrap_err()
        .to_string();
    assert!(error.contains("Cannot find ACP module"), "{error}");
    assert!(
        !error.contains("credential-secret-must-not-escape"),
        "{error}"
    );
}

#[tokio::test]
async fn terminal_login_reuses_the_advertised_invocation_without_protocol_authentication() {
    let root = tempfile::tempdir().unwrap();
    let db = nexa_core::db::Database::new(root.path().join("nexa.db")).unwrap();
    let env = nexa_core::external_agent::launch::process_environment(&Default::default());
    let python = nexa_core::external_agent::launch::find_executable("python", &env).unwrap();
    let args = vec![
        "-u".into(),
        "-c".into(),
        include_str!("fixture.py").into(),
        "auth_methods".into(),
    ];
    let launch = ExternalAgentLaunch {
        executable: Some(python.to_string_lossy().into()),
        args: Some(args.clone()),
        working_directory: root.path().to_string_lossy().into(),
        ..Default::default()
    };
    let result = super::authenticate("custom_acp", &launch, &db, None, "terminal")
        .await
        .unwrap();
    let super::Authentication::Terminal {
        plan, cwd, login, ..
    } = result
    else {
        panic!("expected interactive login")
    };
    assert_eq!(plan.executable, python);
    assert!(db.acp_login_revision("custom_acp").is_err());
    drop(login);
    assert_eq!(db.acp_login_revision("custom_acp").unwrap(), "");
    assert_eq!(&plan.args[..args.len()], &args);
    assert_eq!(plan.args.last().unwrap(), "--terminal-login");
    assert_eq!(plan.env.get("ACP_LOGIN").unwrap(), "1");
    assert_eq!(
        std::fs::canonicalize(cwd).unwrap(),
        std::fs::canonicalize(launch.working_directory).unwrap()
    );
}

#[tokio::test]
async fn opaque_chat_reasoning_reaches_native_prompt_and_unadvertised_values_fail_closed() {
    for effort in ["deep", "none", "invented"] {
        let (mut request, mut rx, _, _) = super::super::tests::fixture(
            super::super::AgentRuntimeKind::Acp("opencode".into()),
            "vendor/模型",
        );
        request.config.reasoning_effort = Some(nexa_core::llm::ReasoningEffort::High);
        request.external = Some(super::super::ExternalAgentBinding {
            worker_revision: None,
            profile_id: "fixture".into(),
            launch: Default::default(),
            reasoning_effort: Some(effort.into()),
        });
        let drain = tokio::spawn(async move { while rx.recv().await.is_some() {} });
        let result = run_connected("opencode", request, wire("opaque_effort"), "fixture").await;
        assert_eq!(result.is_ok(), effort != "invented", "{effort}: {result:?}");
        drain.await.unwrap();
    }
}

#[tokio::test]
async fn copilot_low_effort_preserves_summaries_across_tools_and_explains_only_absence() {
    for readable in [true, false] {
        let (mut request, mut rx, _, _) = super::super::tests::fixture(
            super::super::AgentRuntimeKind::Acp("github_copilot_acp".into()),
            "vendor/模型",
        );
        request.config.reasoning_effort = Some(nexa_core::llm::ReasoningEffort::Low);
        let drain = tokio::spawn(async move {
            let mut events = Vec::new();
            while let Some(event) = rx.recv().await {
                events.push(event);
            }
            events
        });
        let mode = if readable {
            "readable_low"
        } else {
            "opaque_low"
        };
        run_connected("github_copilot_acp", request, wire(mode), "fixture")
            .await
            .unwrap();
        let events = drain.await.unwrap();
        assert_eq!(events.iter().any(|event| matches!(event,
            AgentEvent::StreamBlockDelta { channel: nexa_core::agent::StreamBlockChannel::Thinking, delta, .. }
            if delta == "thinking-私密")), readable);
        assert_eq!(events.iter().filter(|event| matches!(event,
            AgentEvent::ControllerStatus { code, .. } if code == "external_agent_reasoning_unavailable")).count(), usize::from(!readable));
        assert!(events
            .iter()
            .any(|event| matches!(event, AgentEvent::Done { .. })));
    }
}

#[tokio::test]
async fn custom_launch_overrides_arguments_and_environment_without_shell_interpretation() {
    let directory = tempfile::tempdir().unwrap();
    let marker = directory.path().join("launch.json");
    let preset = nexa_core::external_agent::ExternalAgentPreset {
        command: "python".into(),
        args: vec!["--invalid-preset-argument".into()],
        env: std::collections::BTreeMap::from([("NEXA_ACP_TEST".into(), "preset".into())]),
        ..Default::default()
    };
    let launch = ExternalAgentLaunch {
        working_directory: directory.path().to_string_lossy().into(),
        args: Some(vec![
            "-u".into(),
            "-c".into(),
            include_str!("fixture.py").into(),
            "launch".into(),
            marker.to_string_lossy().into(),
            "literal & unicode 参数".into(),
        ]),
        env: std::collections::BTreeMap::from([(
            "NEXA_ACP_TEST".into(),
            "override=literal".into(),
        )]),
        ..Default::default()
    };
    let mut wire = Wire::start(&preset, &launch).unwrap();
    Session::connect(&mut wire, &launch.working_directory)
        .await
        .unwrap();
    let value: Value = serde_json::from_str(&std::fs::read_to_string(marker).unwrap()).unwrap();
    assert_eq!(value["argument"], "literal & unicode 参数");
    assert_eq!(value["environment"], "override=literal");
}

#[tokio::test]
async fn automatic_acp_directory_is_shared_by_process_and_protocol() {
    let root = tempfile::tempdir().unwrap();
    let db = nexa_core::db::Database::new(root.path().join("nexa.db")).unwrap();
    let launch = ExternalAgentLaunch::default()
        .resolve(&db, None, Some("projectless-chat"))
        .unwrap();
    let marker = root.path().join("cwd.json");
    let preset = nexa_core::external_agent::ExternalAgentPreset {
        provider: "fixture".into(),
        name: "Fixture".into(),
        command: "python".into(),
        args: vec![
            "-u".into(),
            "-c".into(),
            include_str!("fixture.py").into(),
            "cwd".into(),
            marker.to_string_lossy().into(),
        ],
        env: Default::default(),
        docs_url: String::new(),
        ..Default::default()
    };
    let mut wire = Wire::start(&preset, &launch).unwrap();
    let session = Session::connect(&mut wire, &launch.working_directory)
        .await
        .unwrap();
    assert_eq!(session.cwd, launch.working_directory);
    let receipt: Value = serde_json::from_str(&std::fs::read_to_string(marker).unwrap()).unwrap();
    assert_eq!(receipt["sessionCwd"], launch.working_directory);
    assert_eq!(
        std::fs::canonicalize(receipt["processCwd"].as_str().unwrap()).unwrap(),
        std::fs::canonicalize(&launch.working_directory).unwrap()
    );
}

#[tokio::test]
async fn chat_model_switch_discards_old_model_options_and_discovery_survives_retirement() {
    let mut wire = wire("dependent");
    let mut session = Session::connect(&mut wire, "fixture").await.unwrap();
    let preferences = std::collections::BTreeMap::from([
        ("provider".into(), "B".into()),
        ("reasoning_effort".into(), "low".into()),
        ("fast".into(), "on".into()),
    ]);
    session
        .configure(
            &mut wire,
            Some("B2"),
            &preferences,
            None,
            Some("A1"),
            catalog::ConfigurationUse::Inference,
        )
        .await
        .unwrap();
    assert_eq!(session.models[0].id, "B2");
    session
        .configure(
            &mut wire,
            Some("retired"),
            &preferences,
            None,
            Some("A1"),
            catalog::ConfigurationUse::Discovery,
        )
        .await
        .unwrap();
    assert_eq!(session.models.len(), 2);
    assert!(
        session.select_model(&mut wire, "retired").await.is_err(),
        "Inference cannot use a retired selection"
    );
}

#[tokio::test]
async fn provider_switch_replaces_catalog_before_model_and_model_dependent_reasoning() {
    let mut wire = wire("dependent");
    let mut session = Session::connect(&mut wire, "fixture").await.unwrap();
    // Saved low is obsolete for B2; the explicit chat choice high owns reasoning.
    let preferences = std::collections::BTreeMap::from([
        ("provider".into(), "B".into()),
        ("reasoning_effort".into(), "low".into()),
    ]);
    session
        .configure(
            &mut wire,
            Some("B2"),
            &preferences,
            Some("high"),
            None,
            catalog::ConfigurationUse::Inference,
        )
        .await
        .unwrap();
    assert_eq!(
        session
            .models
            .iter()
            .map(|model| model.id.as_str())
            .collect::<Vec<_>>(),
        ["B2", "B1"]
    );
    let effort = session
        .config_options
        .iter()
        .find(|option| option.id == "reasoning_effort")
        .unwrap();
    assert_eq!(effort.current_value, "high");
    assert_eq!(effort.options.len(), 2);
    assert_eq!(effort.options[0].value, "high");
    session
        .set_option(&mut wire, "reasoning_effort", "default")
        .await
        .unwrap();
    assert_eq!(
        session
            .config_options
            .iter()
            .find(|option| option.id == "reasoning_effort")
            .unwrap()
            .current_value,
        "high"
    );
}

#[tokio::test]
#[ignore = "uses the official Copilot CLI ACP login to edit one disposable temporary file"]
async fn native_copilot_acp_reads_and_edits_with_native_tools() {
    let directory = tempfile::tempdir().unwrap();
    let workspace = directory.path().join("中文工作区");
    std::fs::create_dir(&workspace).unwrap();
    let path = workspace.join("原生写入验证.txt");
    std::fs::write(&path, "old value\n").unwrap();
    let (mut request, mut rx, effects, nonce) = super::super::tests::fixture(
        super::super::AgentRuntimeKind::Acp("github_copilot_acp".into()),
        "@nexa/agent-default",
    );
    let probe_script = workspace.join("delayed_read.py");
    std::fs::write(&probe_script, "import pathlib, time\ntime.sleep(12)\nprint(pathlib.Path('原生写入验证.txt').read_text(encoding='utf-8'))\nprint('LONG_COMMAND_COMPLETE')\n").unwrap();
    let launch = ExternalAgentLaunch {
        executable: Some(
            crate::commands::subscription_accounts::resolve_copilot_binary()
                .unwrap()
                .to_string_lossy()
                .into(),
        ),
        working_directory: workspace.to_string_lossy().into(),
        ..Default::default()
    };
    let catalog = probe("github_copilot_acp", &launch, &request.db, None)
        .await
        .unwrap();
    let requested_model = std::env::var("NEXA_COPILOT_STREAM_PROBE_MODEL")
        .unwrap_or_else(|_| "claude-opus-5.5".into());
    let model = catalog
        .models
        .iter()
        .find(|model| model.id == requested_model)
        .expect("the requested live probe model must be available")
        .id
        .clone();
    request.config.model = Some(model.clone());
    request.user_parts = vec![nexa_core::llm::ContentPart::Text { text: format!(
        "Read {} with your native tools, edit it by replacing old value with {}, then run python delayed_read.py in the current directory to verify. The helper intentionally waits 12 seconds before printing the saved value; let it complete. These are disposable test files. Reply ACP_EDIT_VERIFIED, LONG_COMMAND_COMPLETE and the exact saved value only after the command completes.", path.display(), nonce) }];
    request.external = Some(super::super::ExternalAgentBinding {
        worker_revision: None,
        profile_id: uuid::Uuid::new_v4().to_string(),
        launch,
        reasoning_effort: std::env::var("NEXA_COPILOT_ACP_PROBE_EFFORT").ok(),
    });
    let drain = tokio::spawn(async move {
        let mut thinking_chunks = 0;
        let mut absence_notices = 0;
        while let Some(event) = rx.recv().await {
            match event {
                AgentEvent::StreamBlockDelta {
                    channel: nexa_core::agent::StreamBlockChannel::Thinking,
                    delta,
                    ..
                } if !delta.trim().is_empty() => thinking_chunks += 1,
                AgentEvent::ControllerStatus { code, .. }
                    if code == "external_agent_reasoning_unavailable" =>
                {
                    absence_notices += 1
                }
                _ => {}
            }
        }
        (thinking_chunks, absence_notices)
    });
    let answer = tokio::time::timeout(Duration::from_secs(180), run("github_copilot_acp", request))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(std::fs::read_to_string(path).unwrap().trim(), nonce);
    assert!(answer.text_content().contains("ACP_EDIT_VERIFIED"));
    assert!(answer.text_content().contains("LONG_COMMAND_COMPLETE"));
    assert!(answer.text_content().contains(&nonce));
    assert_eq!(effects.load(Ordering::SeqCst), 0);
    let (thinking_chunks, absence_notices) = drain.await.unwrap();
    shutdown();
    eprintln!("Live Copilot ACP model={model}: Unicode workspace, native edit, 12-second command and final answer verified; thinking_chunks={thinking_chunks}, absence_notices={absence_notices}");
    match std::env::var("NEXA_COPILOT_ACP_PROBE_EXPECT_SUMMARY").as_deref() {
        Ok("readable") => assert!(thinking_chunks > 0),
        Ok("absent") => assert_eq!((thinking_chunks, absence_notices), (0, 1)),
        Ok(other) => panic!("Unsupported summary expectation: {other}"),
        Err(_) => {}
    }
}

fn client_wire(root: &std::path::Path, mode: &str) -> Wire {
    let mut command =
        tokio::process::Command::new(if cfg!(windows) { "python" } else { "python3" });
    command
        .args([
            "-u",
            "-c",
            include_str!("client_fixture.py"),
            &root.to_string_lossy(),
            mode,
        ])
        .env("PYTHONUTF8", "1")
        .env("PYTHONIOENCODING", "utf-8")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit());
    Wire::spawn(command).unwrap()
}

#[tokio::test]
async fn isolated_worker_negotiates_no_host_files_or_terminals() {
    let directory = tempfile::tempdir().unwrap();
    let mut wire = client_wire(directory.path(), "sandboxed_worker");
    wire.worker_tmp = Some(tempfile::tempdir().unwrap());
    assert!(!wire.allows_host_services());
    Session::connect(&mut wire, directory.path().to_str().unwrap())
        .await
        .unwrap();
}

#[tokio::test]
async fn user_permission_does_not_block_concurrent_filesystem_requests() {
    let directory = tempfile::tempdir().unwrap();
    let (mut request, mut rx, _, _) = super::super::tests::fixture(
        super::super::AgentRuntimeKind::Acp("gemini_cli".into()),
        "native",
    );
    request.dependencies.tools =
        request
            .dependencies
            .tools
            .with_workspace(Some(nexa_core::workspace::Workspace {
                roots: vec![directory.path().to_string_lossy().into()],
            }));
    request.approval = Arc::new(|_| {
        Box::pin(async {
            tokio::time::sleep(Duration::from_millis(500)).await;
            ApprovalDecision::AllowOnce
        })
    });
    let drain = tokio::spawn(async move { while rx.recv().await.is_some() {} });
    let answer = tokio::time::timeout(
        Duration::from_secs(10),
        run_connected(
            "gemini_cli",
            request,
            client_wire(directory.path(), "parallel_permission"),
            &directory.path().to_string_lossy(),
        ),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(answer.text_content(), "Concurrent services verified");
    drain.await.unwrap();
}

#[tokio::test]
async fn model_change_without_later_usage_reaches_live_and_terminal_context() {
    let directory = tempfile::tempdir().unwrap();
    let (request, mut rx, _, _) = super::super::tests::fixture(
        super::super::AgentRuntimeKind::Acp("gemini_cli".into()),
        "native",
    );
    let drain = tokio::spawn(async move {
        let mut events = Vec::new();
        while let Some(event) = rx.recv().await {
            events.push(event);
        }
        events
    });
    tokio::time::timeout(
        Duration::from_secs(30),
        run_connected(
            "gemini_cli",
            request,
            client_wire(directory.path(), "model_reroute"),
            &directory.path().to_string_lossy(),
        ),
    )
    .await
    .unwrap()
    .unwrap();
    let events = drain.await.unwrap();
    let mut live = None;
    let mut terminal = None;
    for event in events {
        match event {
            AgentEvent::UsageUpdate {
                context_breakdown, ..
            } => live = context_breakdown,
            AgentEvent::Done {
                context_breakdown, ..
            } => terminal = context_breakdown,
            _ => {}
        }
    }
    for context in [live.unwrap(), terminal.unwrap()] {
        assert_eq!(context.runtime_model.as_deref(), Some("native-fallback"));
        assert_eq!(context.runtime_provider.as_deref(), Some("gemini_cli"));
        assert_eq!(
            context.context_window, None,
            "old model capacity must not survive a reroute"
        );
    }
}

#[tokio::test]
async fn native_services_create_missing_files_render_released_terminals_and_survive_long_polling() {
    let directory = tempfile::tempdir().unwrap();
    let (mut request, mut rx, effects, _) = super::super::tests::fixture(
        super::super::AgentRuntimeKind::Acp("gemini_cli".into()),
        "native",
    );
    request.dependencies.tools =
        request
            .dependencies
            .tools
            .with_workspace(Some(nexa_core::workspace::Workspace {
                roots: vec![directory.path().to_string_lossy().into()],
            }));
    let db = request.db.clone();
    let drain = tokio::spawn(async move {
        let mut events = Vec::new();
        while let Some(event) = rx.recv().await {
            events.push(event);
        }
        events
    });
    tokio::time::timeout(
        Duration::from_secs(60),
        run_connected(
            "gemini_cli",
            request,
            client_wire(directory.path(), "services"),
            &directory.path().to_string_lossy(),
        ),
    )
    .await
    .unwrap()
    .unwrap();
    let events = drain.await.unwrap();
    assert_eq!(
        effects.load(Ordering::SeqCst),
        0,
        "native reports are not replayed through Nexa tools"
    );
    assert_eq!(
        std::fs::read_to_string(directory.path().join("created-中文.txt")).unwrap(),
        "first\r\n中文🙂\nlast\n"
    );
    assert!(!directory.path().join("wrong-session.txt").exists());
    let checkpoints = db.list_file_checkpoints(None).unwrap().len();
    assert_eq!(
        checkpoints, 1,
        "duplicate write RPC must reuse the exact receipt"
    );
    assert!(events.iter().any(|event| matches!(event, AgentEvent::ToolRunCompleted { run } if run.call_id.ends_with("native-terminal") && run.content.as_deref().is_some_and(|text| text.contains("DONE")))));
    assert!(events.iter().any(|event| matches!(event, AgentEvent::ToolRunCompleted { run } if run.call_id.ends_with("native-edit") && run.artifacts.as_ref().is_some_and(|value| value["diffs"][0]["additions"] == 3))));
    let done = events
        .iter()
        .find(|event| matches!(event, AgentEvent::Done { .. }))
        .unwrap();
    let payload = nexa_core::agent_run::AgentRunEvent::from_agent_event(done).payload;
    assert_eq!(payload["lastPromptTokens"], 6400);
    assert_eq!(payload["contextBreakdown"]["contextWindow"], 64000);
    assert_eq!(payload["usageTotal"]["totalTokens"], 0);
}

#[tokio::test]
async fn queued_commands_keep_the_following_input_and_first_project_context() {
    let directory = tempfile::tempdir().unwrap();
    let (mut request, _events, _, _) = super::super::tests::fixture(
        super::super::AgentRuntimeKind::Acp("github_copilot_acp".into()),
        "native",
    );
    request.user_parts = vec![nexa_core::llm::ContentPart::Text {
        text: "/context".into(),
    }];
    request.config.system_prompt = "PROJECT_CONTEXT_MUST_REACH_AGENT".into();
    let (sender, receiver) = tokio::sync::mpsc::unbounded_channel();
    sender
        .send(nexa_core::agent::AgentSteeringMessage::text(
            "/mcp:server:command",
        ))
        .unwrap();
    request.steering = receiver;
    // Backpressure holds the command-completed event after the peer's final
    // response. A send accepted here still belongs to this live session.
    let (events, mut rx) = tokio::sync::mpsc::channel(1);
    request.events = events;
    let drain = tokio::spawn(async move {
        let mut sent = false;
        while let Some(event) = rx.recv().await {
            if !sent
                && matches!(event, AgentEvent::UsageUpdate { usage_total, .. } if usage_total.total_tokens == 442)
            {
                sender
                    .send(AgentSteeringMessage::text(
                        "Continue with the requested work",
                    ))
                    .unwrap();
                sent = true;
            }
        }
        assert!(sent);
    });
    let answer = run_connected(
        "github_copilot_acp",
        request,
        client_wire(directory.path(), "commands"),
        &directory.path().to_string_lossy(),
    )
    .await
    .unwrap();
    assert_eq!(answer.text_content(), "Native peer completed");
    drain.await.unwrap();
}

#[tokio::test]
async fn acp_advisors_receive_only_current_text_and_skip_native_commands() {
    use nexa_core::llm::{CompletionRequest, CompletionResponse, FinishReason, Role};
    use nexa_core::mixture_of_agents::{
        MoaAdvisor, MoaAdvisorModel, MoaPreset, MoaPresetId, MoaReviewGroup,
    };
    struct TestAdvisor(Arc<AtomicUsize>);
    #[async_trait::async_trait]
    impl MoaAdvisorModel for TestAdvisor {
        async fn advise(
            &self,
            request: &CompletionRequest,
        ) -> std::result::Result<CompletionResponse, CoreError> {
            assert_eq!(request.messages.len(), 2);
            assert_eq!(request.messages[1].role, Role::User);
            assert_eq!(request.messages[1].text_content(), "Review this");
            assert!(request.tools.is_none());
            self.0.fetch_add(1, Ordering::SeqCst);
            Ok(CompletionResponse {
                content: "Check the edge case".into(),
                usage: Default::default(),
                tool_calls: None,
                finish_reason: FinishReason::Stop,
                thinking: None,
                provider_replay: None,
            })
        }
    }
    let calls = Arc::new(AtomicUsize::new(0));
    for prompt in ["/mcp:server:command", "Review this", ""] {
        let (mut request, _rx, _, _) = super::super::tests::fixture(
            super::super::AgentRuntimeKind::Acp("gemini_cli".into()),
            "native",
        );
        let mut user = request
            .db
            .get_messages(&request.conversation_id)
            .unwrap()
            .remove(0);
        user.id = uuid::Uuid::new_v4().to_string();
        user.content = prompt.into();
        user.sort_order += 1;
        user.artifacts = Some(json!({"llmContextContent":"private replay instructions"}));
        request.db.add_message(&user).unwrap();
        request.turn_id = request
            .db
            .create_conversation_turn(&request.conversation_id, &user.id, None)
            .unwrap()
            .id;
        request.next_sort_order = user.sort_order + 1;
        request.user_parts = vec![
            nexa_core::llm::ContentPart::Text { text: prompt.into() },
            nexa_core::llm::ContentPart::Text { text: "private image observation".into() },
            nexa_core::llm::ContentPart::Document { document: Box::new(serde_json::from_value(json!({
                "name":"report.docx","mediaType":nexa_core::llm::document::DOCX,"digest":"fixture",
                "byteLength":100,"pages":null,"fallbackText":"private document extraction","estimatedTokens":1024
            })).unwrap()) },
        ];
        request
            .history
            .push(Message::text(Role::User, "earlier request"));
        let mut turn = request.prepare(false).unwrap();
        let preset = MoaPreset::builtin(MoaPresetId::FastReview, "gemini_cli", "native");
        let advisor = MoaAdvisor {
            slot: preset.references[0].clone(),
            provider: Arc::new(TestAdvisor(calls.clone())),
        };
        let group = MoaReviewGroup::new(preset, vec![advisor]).unwrap();
        attach_review(&mut turn, group, &mut VecDeque::new())
            .await
            .unwrap();
        assert_eq!(
            turn.prompt,
            format!("{prompt}\nprivate image observation\nprivate document extraction")
        );
        assert_eq!(
            turn.system_prompt.contains("Check the edge case"),
            prompt == "Review this"
        );
    }
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn cold_native_command_preserves_raw_input_and_does_not_mark_project_context_delivered() {
    let directory = tempfile::tempdir().unwrap();
    let mut wire = client_wire(directory.path(), "commands");
    let session = Session::connect(&mut wire, &directory.path().to_string_lossy())
        .await
        .unwrap();
    let mut connection = pool::Connected {
        wire,
        session,
        history: String::new(),
        context: String::new(),
    };
    let (mut request, mut rx, _, _) = super::super::tests::fixture(
        super::super::AgentRuntimeKind::Acp("github_copilot_acp".into()),
        "native",
    );
    request.user_parts = vec![nexa_core::llm::ContentPart::Text {
        text: "/mcp:server:command".into(),
    }];
    request.config.system_prompt = "PROJECT_CONTEXT_MUST_REACH_AGENT".into();
    let db = request.db.clone();
    let conversation = request.conversation_id.clone();
    let answer = run_initialized("github_copilot_acp", request, &mut connection)
        .await
        .unwrap();
    assert!(answer.text_content().is_empty());
    assert_eq!(
        db.get_messages(&conversation).unwrap().len(),
        1,
        "A native command receipt is not assistant dialogue"
    );
    let mut command_receipt = false;
    while let Ok(event) = rx.try_recv() {
        if let AgentEvent::ControllerStatus { code, content, .. } = event {
            if code == "external_agent_command_completed" {
                command_receipt = content == "/mcp:server:command";
            }
        }
    }
    assert!(command_receipt);
    assert!(connection.context.is_empty());
    connection.history = "cached-completed-command".into();
    let (mut request, _rx, _, _) = super::super::tests::fixture(
        super::super::AgentRuntimeKind::Acp("github_copilot_acp".into()),
        "native",
    );
    request.config.system_prompt = "PROJECT_CONTEXT_MUST_REACH_AGENT".into();
    run_initialized("github_copilot_acp", request, &mut connection)
        .await
        .unwrap();
    assert!(!connection.context.is_empty());
}

#[tokio::test]
async fn native_questions_require_the_selected_option_and_never_infer_the_first_answer() {
    for (decision, expected) in [
        (ApprovalDecision::SelectOption(1), "choice-b"),
        (ApprovalDecision::AllowOnce, "deny"),
    ] {
        let (mut request, _rx, _, _) = super::super::tests::fixture(
            super::super::AgentRuntimeKind::Acp("opencode".into()),
            "native",
        );
        request.approval = Arc::new(move |request| {
            assert_eq!(request.choices, vec!["First answer", "Second answer"]);
            Box::pin(async move { decision })
        });
        let turn = request.prepare(false).unwrap();
        let params = json!({"sessionId":"session","toolCall":{"toolCallId":"question","kind":"other","title":"Which target?"},"options":[{"optionId":"choice-a","kind":"allow_once","name":"First answer"},{"optionId":"choice-b","kind":"allow_once","name":"Second answer"},{"optionId":"deny","kind":"reject_once","name":"Skip"}]});
        assert_eq!(
            permission("opencode", &turn, "session", &params)
                .await
                .unwrap()["outcome"]["optionId"],
            expected
        );
    }
}

#[test]
fn reusable_permission_identity_ignores_invocation_ids_but_binds_profile_and_action() {
    let a = json!({"toolCallId":"first","title":"Read file","kind":"read","rawInput":{"path":"file.txt","range":{"start":1,"end":9}}});
    let b: Value = serde_json::from_str(r#"{"rawInput":{"range":{"end":9,"start":1},"path":"file.txt"},"kind":"read","title":"Read file","toolCallId":"second"}"#).unwrap();
    let key = permission_target("profile-a:directory-a", "session-a", "first", &a);
    assert_eq!(
        key,
        permission_target("profile-a:directory-a", "session-b", "second", &b)
    );
    assert_ne!(
        key,
        permission_target("profile-b:directory-b", "session-a", "first", &a)
    );
    let mut changed = a.clone();
    changed["rawInput"]["path"] = json!("different.txt");
    assert_ne!(
        key,
        permission_target("profile-a:directory-a", "session-a", "first", &changed)
    );
    let store = nexa_core::approval::SessionApprovalStore::new();
    store.set(&key, ApprovalDecision::AllowSession);
    assert_eq!(
        store.get(&permission_target(
            "profile-a:directory-a",
            "session-b",
            "second",
            &b
        )),
        Some(ApprovalDecision::AllowSession)
    );
}

fn wire_with_marker(mode: &str, marker: &str) -> Wire {
    let mut command =
        tokio::process::Command::new(if cfg!(windows) { "python" } else { "python3" });
    command
        .args(["-u", "-c", include_str!("fixture.py"), mode, marker])
        .env("PYTHONUTF8", "1")
        .env("PYTHONIOENCODING", "utf-8")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    Wire::spawn(command).unwrap()
}

#[tokio::test]
async fn acp_host_question_suspends_the_driver_before_another_effect_or_final_answer() {
    let (mut request, mut events, effects, _) = super::super::tests::fixture(
        super::super::AgentRuntimeKind::Acp("opencode".into()),
        "vendor/模型",
    );
    request.dependencies.tools.register(Box::new(
        nexa_core::tools::request_user_input_tool::RequestUserInputTool,
    ));
    let directory = tempfile::tempdir().unwrap();
    let python = std::process::Command::new(if cfg!(windows) { "python" } else { "python3" })
        .args(["-c", "import sys; print(sys.executable)"])
        .output()
        .unwrap();
    request.external = Some(super::super::ExternalAgentBinding {
        worker_revision: None,
        profile_id: uuid::Uuid::new_v4().to_string(),
        reasoning_effort: None,
        launch: ExternalAgentLaunch {
            executable: Some(String::from_utf8(python.stdout).unwrap().trim().into()),
            working_directory: directory.path().to_string_lossy().into_owned(),
            args: Some(vec![
                "-u".into(),
                "-c".into(),
                include_str!("fixture.py").into(),
                "host_question".into(),
            ]),
            ..Default::default()
        },
    });
    let db = request.db.clone();
    let conversation = request.conversation_id.clone();
    let turn = request.turn_id.clone();
    let user = db.get_messages(&conversation).unwrap().remove(0);
    db.create_agent_task_run(
        &conversation,
        &turn,
        &user.id,
        "Question fixture",
        Some("opencode"),
        None,
    )
    .unwrap();
    let result = tokio::time::timeout(Duration::from_secs(20), run("opencode", request))
        .await
        .unwrap();
    let requests = db
        .list_interaction_requests(Some(&conversation), false)
        .unwrap();
    assert_eq!(requests.len(), 1);
    assert!(
        matches!(result, Err(CoreError::AwaitingUserInput { ref interaction_id }) if interaction_id == &requests[0].interaction_id),
        "expected durable suspension, got {result:?}"
    );
    assert_eq!(
        db.get_agent_task_run_by_turn(&turn)
            .unwrap()
            .unwrap()
            .status,
        "awaiting_user_input"
    );
    assert_eq!(effects.load(Ordering::SeqCst), 0);
    assert!(!db
        .get_messages(&conversation)
        .unwrap()
        .iter()
        .any(|row| row.content.contains("stale final after question")));
    let mut displayed_wait = false;
    while let Ok(event) = events.try_recv() {
        assert!(!matches!(event, AgentEvent::Done { .. }));
        displayed_wait |= matches!(event, AgentEvent::ControllerStatus { ref code, .. } if code == "awaiting_user_input");
    }
    assert!(
        displayed_wait,
        "the waiting status reaches the renderer before suspension"
    );
}

struct ClearFixtureSessions(std::path::PathBuf);
impl Drop for ClearFixtureSessions {
    fn drop(&mut self) {
        pool::discard_test_connections(&self.0.to_string_lossy());
    }
}

fn fixture_launch(
    directory: &std::path::Path,
    mode: &str,
    log: &std::path::Path,
) -> ExternalAgentLaunch {
    let python = std::process::Command::new(if cfg!(windows) { "python" } else { "python3" })
        .args(["-c", "import sys; print(sys.executable)"])
        .output()
        .unwrap();
    assert!(python.status.success());
    ExternalAgentLaunch {
        executable: Some(String::from_utf8(python.stdout).unwrap().trim().into()),
        working_directory: directory.to_string_lossy().into(),
        args: Some(vec![
            "-X".into(),
            "utf8".into(),
            "-u".into(),
            "-c".into(),
            include_str!("fixture.py").into(),
            mode.into(),
            log.to_string_lossy().into(),
        ]),
        ..Default::default()
    }
}

#[tokio::test]
async fn tool_turns_reuse_only_the_negotiated_transport_and_rotate_each_bridge() {
    let directory = tempfile::tempdir().unwrap();
    let _cleanup = ClearFixtureSessions(directory.path().to_owned());
    let log = directory.path().join("setup.jsonl");
    let provider = "custom_acp";
    let binding = super::super::ExternalAgentBinding {
        worker_revision: None,
        profile_id: uuid::Uuid::new_v4().to_string(),
        launch: fixture_launch(directory.path(), "options_reuse", &log),
        reasoning_effort: None,
    };
    let fixture = || {
        super::super::tests::fixture(
            super::super::AgentRuntimeKind::Acp(provider.into()),
            "vendor/模型",
        )
    };
    let (mut first, _events, first_calls, first_nonce) = fixture();
    let db = first.db.clone();
    let chat = first.conversation_id.clone();
    first.external = Some(binding.clone());
    let start = std::time::Instant::now();
    let reply = run(provider, first).await.unwrap();
    let cold = start.elapsed();
    assert_eq!(reply.text_content(), first_nonce);
    assert_eq!(first_calls.load(Ordering::SeqCst), 1);

    let (mut next, _events2, next_calls, next_nonce) = fixture();
    let history = db.get_messages(&chat).unwrap();
    let mut user = history[0].clone();
    user.id = uuid::Uuid::new_v4().to_string();
    user.sort_order = history.last().unwrap().sort_order + 1;
    db.add_message(&user).unwrap();
    next.turn_id = db
        .create_conversation_turn(&chat, &user.id, None)
        .unwrap()
        .id;
    next.conversation_id = chat;
    next.next_sort_order = user.sort_order + 1;
    next.db = db;
    next.external = Some(binding);
    let start = std::time::Instant::now();
    let reply = run(provider, next).await.unwrap();
    eprintln!("ACP fixture cold={cold:?} warm={:?}", start.elapsed());
    assert_eq!(reply.text_content(), next_nonce);
    assert_eq!(next_calls.load(Ordering::SeqCst), 1);
    assert_eq!(first_calls.load(Ordering::SeqCst), 1);
    let frames = option_requests(&log);
    let count = |name: &str| frames.iter().filter(|f| f["method"] == name).count();
    assert_eq!(count("initialize"), 1);
    assert_eq!(count("session/options"), 1);
    assert_eq!(count("session/new"), 2);
    assert!(count("session/close") >= 1);
}

#[tokio::test]
async fn acp_login_retires_idle_sessions_and_worker_pins_without_changing_profile() {
    let directory = tempfile::tempdir().unwrap();
    let _cleanup = ClearFixtureSessions(directory.path().to_owned());
    let log = directory.path().join("probe.jsonl");
    let launch = fixture_launch(directory.path(), "record", &log);
    let provider = "custom_acp";
    let fixture = || {
        super::super::tests::fixture(
            super::super::AgentRuntimeKind::Acp(provider.into()),
            "vendor/模型",
        )
    };
    let (mut first, _rx, _, _) = fixture();
    let db = first.db.clone();
    let conversation = first.conversation_id.clone();
    let config = db.save_external_agent_profile(
        &serde_json::from_value(json!({"provider":provider,"model":"vendor/模型","name":"Local fixture","apiKey":"","isDefault":false})).unwrap(),
        &launch,
    ).unwrap();
    let (saved, revision) = db.external_agent_launch_snapshot(&config.id).unwrap();
    let mut binding = super::super::ExternalAgentBinding {
        profile_id: config.id.clone(),
        launch: saved,
        reasoning_effort: None,
        worker_revision: Some(revision),
    };
    super::check_worker_revision(&db, &binding).unwrap();
    let pin = binding.clone();
    binding.worker_revision = None;
    first.external = Some(binding.clone());
    first.dependencies.tools = nexa_core::tools::ToolRegistry::new();
    run(provider, first).await.unwrap();
    for (phase, expected_sessions) in [("same identity", 1), ("new identity", 2)] {
        if phase == "new identity" {
            let login = db.begin_acp_sign_in(provider).unwrap();
            login.rotate().unwrap();
            drop(login);
            assert!(super::check_worker_revision(&db, &pin).is_err());
            super::check_worker_revision(&db, &binding).unwrap();
        }
        let (mut next, _next_rx, _, _) = fixture();
        let messages = db.get_messages(&conversation).unwrap();
        let mut user = messages[0].clone();
        user.id = uuid::Uuid::new_v4().to_string();
        user.sort_order = messages.iter().map(|m| m.sort_order).max().unwrap() + 1;
        user.content = phase.into();
        db.add_message(&user).unwrap();
        next.turn_id = db
            .create_conversation_turn(&conversation, &user.id, None)
            .unwrap()
            .id;
        next.next_sort_order = user.sort_order + 1;
        next.conversation_id = conversation.clone();
        next.db = db.clone();
        next.dependencies.tools = nexa_core::tools::ToolRegistry::new();
        next.external = Some(binding.clone());
        next.user_parts = vec![nexa_core::llm::ContentPart::Text { text: phase.into() }];
        run(provider, next).await.unwrap();
        let sessions = std::fs::read_to_string(&log)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .filter(|frame| frame["method"] == "session/new")
            .count();
        assert_eq!(sessions, expected_sessions, "{phase}");
    }
}

#[tokio::test]
async fn clearing_reasoning_override_reconnects_and_restores_native_default() {
    let directory = tempfile::tempdir().unwrap();
    let _cleanup = ClearFixtureSessions(directory.path().to_path_buf());
    let log = directory.path().join("effective-effort.txt");
    let launch = ExternalAgentLaunch {
        config_options: std::collections::BTreeMap::from([
            ("custom-effort".into(), "eco".into()),
            ("thought_level".into(), "retired".into()),
            ("effort".into(), "fast".into()),
        ]),
        ..fixture_launch(directory.path(), "opaque_record", &log)
    };
    let binding = super::super::ExternalAgentBinding {
        worker_revision: None,
        profile_id: uuid::Uuid::new_v4().to_string(),
        launch,
        reasoning_effort: Some("deep".into()),
    };
    let (mut first, _rx, _, _) = super::super::tests::fixture(
        super::super::AgentRuntimeKind::Acp("opencode".into()),
        "vendor/模型",
    );
    let db = first.db.clone();
    let conversation = first.conversation_id.clone();
    first.external = Some(binding.clone());
    run("opencode", first).await.unwrap();

    let (mut next, _next_rx, _, _) = super::super::tests::fixture(
        super::super::AgentRuntimeKind::Acp("opencode".into()),
        "vendor/模型",
    );
    let mut user = db.get_messages(&conversation).unwrap()[0].clone();
    user.id = uuid::Uuid::new_v4().to_string();
    user.sort_order = db
        .get_messages(&conversation)
        .unwrap()
        .iter()
        .map(|message| message.sort_order)
        .max()
        .unwrap()
        + 1;
    user.content = "Use the native default for this turn".into();
    db.add_message(&user).unwrap();
    next.turn_id = db
        .create_conversation_turn(&conversation, &user.id, None)
        .unwrap()
        .id;
    next.next_sort_order = user.sort_order + 1;
    next.db = db;
    next.conversation_id = conversation;
    next.external = Some(super::super::ExternalAgentBinding {
        reasoning_effort: None,
        ..binding
    });
    run("opencode", next).await.unwrap();
    // Windows pipe readers keep the Tokio test runtime alive until the cached
    // children exit. Remove only this fixture's sessions before runtime teardown.
    pool::discard_test_connections(&directory.path().to_string_lossy());
    assert_eq!(
        std::fs::read_to_string(log)
            .unwrap()
            .lines()
            .collect::<Vec<_>>(),
        ["deep", "balanced"]
    );
}

#[tokio::test]
async fn cold_prompt_keeps_current_input_ahead_of_history_and_skill_catalogs() {
    use nexa_core::llm::{ContentPart, Role};
    let directory = tempfile::tempdir().unwrap();
    let log = directory.path().join("protocol.jsonl");
    let wire = wire_with_marker("record", log.to_str().unwrap());
    let provider = "acp_antigravity_acp";
    let (mut request, _rx, _, _) = super::super::tests::fixture(
        super::super::AgentRuntimeKind::Acp(provider.into()),
        "vendor/模型",
    );
    let current = "继续上轮，保留用户指令尾部。🚀";
    request.user_parts = vec![ContentPart::Text {
        text: current.into(),
    }];
    request.config.system_prompt = "NEXA_POLICY".into();
    request.history = vec![
        Message::text(Role::Assistant, "旧内容".repeat(25_000)),
        Message::text(Role::User, "RECENT_NOTE"),
    ];
    let mut available = request.db.list_builtin_skills().unwrap().remove(0);
    available.id = "themes".into();
    available.name = "themes".into();
    available.source_path = Some("/private/skills/never-disclose".into());
    available.enabled = true;
    available.content = "UNLOADED_BODY".repeat(10_000);
    let mut loaded = available.clone();
    loaded.id = "active".into();
    loaded.name = "active".into();
    loaded.content = "ACTIVE_INSTRUCTIONS".into();
    let (mut no_tools, _other, _, _) = super::super::tests::fixture(
        super::super::AgentRuntimeKind::Acp(provider.into()),
        "vendor/模型",
    );
    let long_request = format!("{}\n{current}", "输入".repeat(45_000));
    no_tools.config.max_iterations = 0;
    no_tools.user_parts = vec![ContentPart::Text {
        text: long_request.clone(),
    }];
    no_tools.dependencies.auto_loaded_skills = vec![available.clone()];
    let prepared = no_tools.prepare(false).unwrap();
    assert_eq!(prepared.prompt, long_request);
    assert!(!prepared.system_prompt.contains("UNLOADED_BODY"));
    assert!(prepared
        .system_prompt
        .contains("exceeded the available context"));
    request.dependencies.selected_skills = vec![available, loaded.clone()];
    request.dependencies.auto_loaded_skills = vec![loaded];
    request.dependencies.tools.register(Box::new(
        nexa_core::tools::manage_skill_tool::ManageSkillTool::Desktop,
    ));
    run_connected(provider, request, wire, "C:/workspace")
        .await
        .unwrap();

    let log = std::fs::read_to_string(log).unwrap();
    let frame = log
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .find(|frame| frame["method"] == "session/prompt")
        .unwrap();
    let blocks = frame["params"]["prompt"].as_array().unwrap();
    let first = blocks[0]["text"].as_str().unwrap();
    assert!(
        first.starts_with(&format!("Current user message:\n{current}\n")),
        "the peer lost the new instruction in {} bytes of context",
        first.len()
    );
    let text = blocks
        .iter()
        .filter_map(|block| block["text"].as_str())
        .collect::<String>();
    assert!(text.contains("NEXA_POLICY") && text.contains("RECENT_NOTE"));
    assert_eq!(text.matches("ACTIVE_INSTRUCTIONS").count(), 1);
    assert!(text.contains(HOST_GUIDANCE) && text.contains("themes"));
    assert!(!text.contains("UNLOADED_BODY") && !text.contains("never-disclose"));
    assert_eq!(text.matches(current).count(), 1);
}

#[tokio::test]
async fn completed_session_reuses_connection_without_resending_history_or_model_setup() {
    use nexa_core::llm::Role;
    let directory = tempfile::tempdir().unwrap();
    let log = directory.path().join("protocol.jsonl");
    let mut wire = wire_with_marker("record_system", log.to_str().unwrap());
    let session = Session::connect(&mut wire, "C:/workspace").await.unwrap();
    let mut connection = pool::Connected {
        wire,
        session,
        history: String::new(),
        context: String::new(),
    };
    let (mut first, _rx, _, _) = super::super::tests::fixture(
        super::super::AgentRuntimeKind::Acp("gemini_cli".into()),
        "vendor/模型",
    );
    first
        .history
        .push(Message::text(Role::User, "OLD_HISTORY_SENTINEL"));
    let db = first.db.clone();
    let conversation = first.conversation_id.clone();
    run_initialized("gemini_cli", first, &mut connection)
        .await
        .unwrap();
    connection.history = db
        .conversation_replay_fingerprint(&conversation, None)
        .unwrap();
    let key = uuid::Uuid::new_v4().to_string();
    let fingerprint = connection.history.clone();
    pool::put(key.clone(), connection);
    assert!(
        pool::take(&format!("{key}:other-profile-or-workspace"), || {
            panic!("a cold session must not scan the transcript")
        })
        .unwrap()
        .is_none()
    );
    let mut connection = pool::take(&key, || Ok(fingerprint.clone()))
        .unwrap()
        .expect("completed connection remains reusable");
    let (mut next, _next_rx, _, _) = super::super::tests::fixture(
        super::super::AgentRuntimeKind::Acp("gemini_cli".into()),
        "vendor/模型",
    );
    let mut user = db.get_messages(&conversation).unwrap()[0].clone();
    user.id = uuid::Uuid::new_v4().to_string();
    user.sort_order = 2;
    user.content = "SECOND_PROMPT_SENTINEL".into();
    db.add_message(&user).unwrap();
    next.turn_id = db
        .create_conversation_turn(&conversation, &user.id, None)
        .unwrap()
        .id;
    next.conversation_id = conversation.clone();
    next.db = db.clone();
    next.next_sort_order = 3;
    next.history = vec![Message::text(Role::User, "OLD_HISTORY_SENTINEL")];
    next.user_parts = vec![nexa_core::llm::ContentPart::Text { text: user.content }];
    assert_eq!(
        db.conversation_replay_fingerprint(&conversation, Some(2))
            .unwrap(),
        fingerprint
    );
    run_initialized("gemini_cli", next, &mut connection)
        .await
        .unwrap();
    let frames = std::fs::read_to_string(&log)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .collect::<Vec<_>>();
    for method in ["initialize", "session/new", "session/set_config_option"] {
        assert_eq!(
            frames
                .iter()
                .filter(|frame| frame["method"] == method)
                .count(),
            1,
            "{method}"
        );
    }
    let prompts = frames
        .iter()
        .filter(|frame| frame["method"] == "session/prompt")
        .collect::<Vec<_>>();
    assert_eq!(prompts.len(), 2);
    let setup = frames
        .iter()
        .find(|f| f["method"] == "session/new")
        .unwrap();
    assert_eq!(
        setup["params"]["systemPrompt"],
        json!({
            "mode":"append", "content":[{"type":"text","text":HOST_GUIDANCE}]
        })
    );
    assert!(!prompts[0].to_string().contains(HOST_GUIDANCE));
    assert!(prompts[0].to_string().contains("OLD_HISTORY_SENTINEL"));
    assert!(!prompts[1].to_string().contains("OLD_HISTORY_SENTINEL"));
    assert!(prompts[1].to_string().contains("SECOND_PROMPT_SENTINEL"));
    pool::put(key.clone(), connection);
    assert!(pool::take(&key, || db
        .conversation_replay_fingerprint(&conversation, Some(1)))
    .unwrap()
    .is_none());
    assert!(pool::take(&key, || Ok(fingerprint)).unwrap().is_none());
}

#[tokio::test]
async fn external_protocol_supports_config_only_and_legacy_catalogs_without_duplicate_tool_effects()
{
    for mode in ["config", "legacy"] {
        let (mut request, mut rx, effects, _) = super::super::tests::fixture(
            super::super::AgentRuntimeKind::Acp("gemini_cli".into()),
            "vendor/模型",
        );
        let db = request.db.clone();
        let conversation = request.conversation_id.clone();
        let approvals = Arc::new(AtomicUsize::new(0));
        let count = approvals.clone();
        request.approval = Arc::new(move |_| {
            count.fetch_add(1, Ordering::SeqCst);
            Box::pin(async { ApprovalDecision::AllowSession })
        });
        let answer = run_connected("gemini_cli", request, wire(mode), "C:/test")
            .await
            .unwrap();
        assert_eq!(answer.text_content(), "结果 ✓ 日本語 العربية");
        assert_eq!(
            effects.load(Ordering::SeqCst),
            0,
            "native reports are never dispatched as Nexa tools"
        );
        assert_eq!(approvals.load(Ordering::SeqCst), 1);
        let mut done = 0;
        let mut reported = false;
        while let Ok(event) = rx.try_recv() {
            match event {
                AgentEvent::Done {
                    assistant_message_id: Some(id),
                    ..
                } => {
                    done += 1;
                    assert!(db
                        .get_messages(&conversation)
                        .unwrap()
                        .iter()
                        .any(
                            |message| message.id == id && message.content == answer.text_content()
                        ));
                }
                AgentEvent::ToolRunCompleted { run } => {
                    reported = true;
                    assert!(run.provider_executed);
                    assert_eq!(run.status, ToolRunStatus::Completed);
                }
                _ => {}
            }
        }
        assert!(reported);
        assert_eq!(done, 1);
    }
}

#[tokio::test]
async fn cursor_payment_hint_preserves_the_native_reply_and_is_provider_scoped() {
    for provider in ["acp_cursor", "opencode"] {
        let (request, mut events, _, _) = super::super::tests::fixture(
            super::super::AgentRuntimeKind::Acp(provider.into()),
            "first",
        );
        let answer = run_connected(provider, request, wire("cursor_payment"), "fixture")
            .await
            .unwrap();
        assert_eq!(
            answer.text_content().trim(),
            "Add a payment method to continue"
        );
        let mut hints = 0;
        while let Ok(event) = events.try_recv() {
            if matches!(event, AgentEvent::ControllerStatus {code, ..} if code == "external_agent_cursor_payment")
            {
                hints += 1;
            }
        }
        assert_eq!(hints, usize::from(provider == "acp_cursor"));
    }
}

#[tokio::test]
async fn external_protocol_rejects_false_success_and_unconfirmed_model_changes() {
    for mode in [
        "auth",
        "bad_version",
        "unconfirmed",
        "wrong_session",
        "eof",
        "partial",
        "unfinished",
    ] {
        let (request, mut rx, effects, _) = super::super::tests::fixture(
            super::super::AgentRuntimeKind::Acp("opencode".into()),
            "vendor/模型",
        );
        let readiness = request.steering_readiness.clone();
        let result = tokio::time::timeout(
            Duration::from_secs(10),
            run_connected("opencode", request, wire(mode), "C:/test"),
        )
        .await
        .unwrap();
        let failure = result.unwrap_err().to_string();
        if matches!(mode, "auth" | "bad_version" | "unconfirmed") {
            assert!(!readiness.is_ready(), "{mode} must not admit corrections");
        }
        assert!(!failure.contains("credential-secret"));
        assert_eq!(effects.load(Ordering::SeqCst), 0);
        while let Ok(event) = rx.try_recv() {
            assert!(
                !matches!(event, AgentEvent::Done { .. }),
                "{mode} must not finish successfully"
            );
        }
    }
}

#[tokio::test]
async fn steering_preempts_acp_review_before_the_actor_can_start_obsolete_work() {
    use nexa_core::mixture_of_agents::{
        MoaAdvisor, MoaAdvisorModel, MoaPreset, MoaPresetId, MoaReviewGroup,
    };
    struct PendingAdvisor(tokio::sync::mpsc::UnboundedSender<AgentSteeringMessage>);
    #[async_trait::async_trait]
    impl MoaAdvisorModel for PendingAdvisor {
        async fn advise(
            &self,
            _: &nexa_core::llm::CompletionRequest,
        ) -> std::result::Result<nexa_core::llm::CompletionResponse, CoreError> {
            self.0
                .send(AgentSteeringMessage::text("corrected"))
                .unwrap();
            std::future::pending().await
        }
    }
    let (mut request, mut rx, _, _) = super::super::tests::fixture(
        super::super::AgentRuntimeKind::Acp("opencode".into()),
        "first",
    );
    let (sender, receiver) = tokio::sync::mpsc::unbounded_channel();
    request.steering = receiver;
    let preset = MoaPreset::builtin(MoaPresetId::FastReview, "opencode", "first");
    let advisor = MoaAdvisor {
        slot: preset.references[0].clone(),
        provider: Arc::new(PendingAdvisor(sender)),
    };
    request.advisors = Some(MoaReviewGroup::new(preset, vec![advisor]).unwrap());
    let db = request.db.clone();
    let conversation = request.conversation_id.clone();
    let answer = tokio::time::timeout(
        Duration::from_secs(8),
        run_connected("opencode", request, wire("steer_review"), "fixture"),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(answer.text_content(), "corrected answer");
    let mut applied = 0;
    while let Ok(event) = rx.try_recv() {
        if matches!(event, AgentEvent::Steering { .. }) {
            applied += 1;
        }
    }
    assert_eq!(applied, 1);
    assert_eq!(
        db.get_messages(&conversation).unwrap()[1].content,
        "corrected"
    );
}

#[tokio::test]
async fn steering_during_streaming_reaches_the_same_session_once() {
    let directory = tempfile::tempdir().unwrap();
    for mode in [
        "steer_live",
        "steer_race",
        "steer_baseline",
        "steer_terminal",
    ] {
        let terminal = mode == "steer_terminal";
        let (mut request, mut rx, _, _) = super::super::tests::fixture(
            super::super::AgentRuntimeKind::Acp("opencode".into()),
            if terminal { "native" } else { "first" },
        );
        let (wire, cwd) =
            if terminal {
                let cwd = directory.path().to_string_lossy().into_owned();
                request.dependencies.tools = request.dependencies.tools.with_workspace(Some(
                    nexa_core::workspace::Workspace {
                        roots: vec![cwd.clone()],
                    },
                ));
                (client_wire(directory.path(), mode), cwd)
            } else {
                (wire(mode), "fixture".to_string())
            };
        let (sender, receiver) = tokio::sync::mpsc::unbounded_channel();
        request.steering = receiver;
        let db = request.db.clone();
        let conversation = request.conversation_id.clone();
        let readiness = request.steering_readiness.clone();
        let events = tokio::spawn(async move {
            let mut sent = false;
            let mut acknowledged = 0;
            let mut speed = None;
            while let Some(event) = rx.recv().await {
                match event {
                    AgentEvent::StreamBlockDelta { .. } if !sent => {
                        assert!(readiness.is_ready());
                        readiness
                            .enqueue(&sender, AgentSteeringMessage::text("corrected"))
                            .unwrap();
                        sent = true;
                    }
                    AgentEvent::Steering { .. } => acknowledged += 1,
                    AgentEvent::Done {
                        context_breakdown, ..
                    } => speed = context_breakdown.and_then(|b| b.generation),
                    _ => {}
                }
            }
            (acknowledged, speed.unwrap())
        });
        let answer = tokio::time::timeout(
            Duration::from_secs(if terminal { 20 } else { 8 }),
            run_connected("opencode", request, wire, &cwd),
        )
        .await
        .unwrap()
        .unwrap();
        assert!(
            answer.text_content().ends_with("corrected answer"),
            "{mode}"
        );
        let (acknowledged, speed) = events.await.unwrap();
        assert_eq!(acknowledged, 1);
        assert!(speed.external_turn && speed.output_tokens == 3 && speed.request_duration_ms > 0);
        assert_eq!(
            db.get_messages(&conversation)
                .unwrap()
                .iter()
                .filter(|m| m.content == "corrected")
                .count(),
            1
        );
    }
}

#[tokio::test]
async fn external_protocol_cancellation_terminates_a_pending_prompt() {
    let (request, mut rx, _, _) = super::super::tests::fixture(
        super::super::AgentRuntimeKind::Acp("hermes".into()),
        "vendor/模型",
    );
    let cancellation = request.cancellation.clone();
    let run = tokio::spawn(run_connected("hermes", request, wire("hang"), "C:/test"));
    tokio::time::sleep(Duration::from_millis(200)).await;
    cancellation.cancel();
    assert!(tokio::time::timeout(Duration::from_secs(3), run)
        .await
        .unwrap()
        .unwrap()
        .is_err());
    while let Ok(event) = rx.try_recv() {
        assert!(!matches!(event, AgentEvent::Done { .. }));
    }
}

#[tokio::test]
async fn external_protocol_stop_kills_native_descendants_and_retries_in_a_fresh_session() {
    let directory = tempfile::Builder::new()
        .prefix("acp-多語-Δ-")
        .tempdir()
        .unwrap();
    let marker = directory.path().join("orphan.txt");
    let _cleanup = ClearFixtureSessions(directory.path().to_path_buf());
    let binding = super::super::ExternalAgentBinding {
        worker_revision: None,
        profile_id: uuid::Uuid::new_v4().to_string(),
        launch: fixture_launch(directory.path(), "tree", &marker),
        reasoning_effort: None,
    };
    // Use the real connection pool with identical profile, model, workspace
    // and conversation on both attempts. A per-turn MCP bridge would bypass it.
    let fixture = || {
        let (mut request, events, _, _) = super::super::tests::fixture(
            super::super::AgentRuntimeKind::Acp("hermes".into()),
            "vendor/模型",
        );
        request.external = Some(binding.clone());
        request.dependencies.tools = nexa_core::tools::ToolRegistry::new();
        (request, events)
    };
    let (request, mut rx) = fixture();
    let db = request.db.clone();
    let conversation = request.conversation_id.clone();
    let cancellation = request.cancellation.clone();
    let (task, outbox) = super::super::tests::probe_run(&request, "hermes", "vendor/模型").await;
    let run = tokio::spawn(super::super::run(request));
    tokio::time::timeout(Duration::from_secs(10), async {
        while let Some(event) = rx.recv().await {
            if matches!(event, AgentEvent::StreamBlockDelta { ref delta, .. } if delta == "child started") { return; }
        }
        panic!("No child-start receipt");
    }).await.unwrap();
    cancellation.cancel();
    assert!(tokio::time::timeout(Duration::from_secs(3), run)
        .await
        .unwrap()
        .unwrap()
        .is_err());
    tokio::time::sleep(Duration::from_millis(1300)).await;
    assert!(
        !marker.exists(),
        "cancelled agent left an active child process"
    );
    assert!(db
        .get_messages(&conversation)
        .unwrap()
        .iter()
        .any(|message| message.content == "child started"));

    outbox
        .pause_with_checkpoint(
            &task.turn_id,
            "user_stop_requires_action_reconciliation:external_agent_interrupted",
        )
        .await
        .unwrap();
    let prompt = db
        .turn_prompt(&conversation, &task.user_message_id)
        .unwrap();
    let retry = db
        .retry_agent_turn_and_run(
            &prompt,
            &prompt.id,
            &prompt.content,
            task.provider.as_deref(),
            task.model.as_deref(),
            "retry-stopped-acp",
        )
        .unwrap();
    assert_ne!(retry.run_id, task.id);
    assert_eq!(retry.user_message_id, prompt.id);
    assert_eq!(db.get_messages(&conversation).unwrap().len(), 1);

    let (mut next, events) = fixture();
    next.db = db.clone();
    next.conversation_id = conversation.clone();
    next.turn_id = retry.turn_id.clone();
    next.next_sort_order = retry.user_message_sort_order + 1;
    next.user_parts = vec![nexa_core::llm::ContentPart::Text {
        text: prompt.content.clone(),
    }];
    next.history = nexa_core::context_maintenance::load_context_projection(&db, &conversation)
        .unwrap()
        .messages
        .iter()
        .filter(|m| m.sort_order < retry.user_message_sort_order)
        .map(nexa_core::conversation::conversation_message_to_llm)
        .collect();
    let (fresh, delivery) = super::super::tests::probe_run(&next, "hermes", "vendor/模型").await;
    assert_eq!(fresh.id, retry.run_id);
    let bridge = crate::agent_stream_bridge::AgentStreamForwarder::new(
        conversation.clone(),
        fresh.id.clone(),
        retry.turn_id.clone(),
        delivery.as_ref().clone(),
        std::time::Instant::now(),
    );
    tokio::time::timeout(Duration::from_secs(20), async {
        let forwarding = tokio::spawn(bridge.run(events));
        let answer = super::super::run(next).await.unwrap();
        assert_eq!(answer.text_content(), "Fresh answer ✓");
        forwarding.await.unwrap();
        delivery.wait_for_terminal_commit().await.unwrap();
    })
    .await
    .expect("second ACP prompt completed");
    let receipts = std::fs::read_to_string(directory.path().join("orphan.txt.jsonl"))
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(receipts.len(), 2);
    assert_ne!(receipts[0]["session"], receipts[1]["session"]);
    let sent = receipts[1]["prompt"].to_string();
    assert!(sent.contains(&prompt.content));
    assert!(!sent.contains("child started") && !sent.contains("Resume this Nexa task"));
    let messages = db.get_messages(&conversation).unwrap();
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[0].id, prompt.id);
    assert_eq!(messages[1].content, "Fresh answer ✓");
    assert_eq!(
        db.get_agent_task_run(&fresh.id).unwrap().status,
        "completed"
    );
}

#[tokio::test]
async fn external_protocol_permission_denial_is_not_promoted_to_an_allow_option() {
    let (mut request, mut rx, _, _) = super::super::tests::fixture(
        super::super::AgentRuntimeKind::Acp("opencode".into()),
        "vendor/模型",
    );
    request.approval = Arc::new(|_| Box::pin(async { ApprovalDecision::Deny }));
    run_connected("opencode", request, wire("config"), "C:/test")
        .await
        .unwrap();
    let mut denied = false;
    while let Ok(event) = rx.try_recv() {
        if let AgentEvent::ToolRunCompleted { run } = event {
            denied = run.status == ToolRunStatus::Failed;
        }
    }
    assert!(denied, "native tool did not observe the denied permission");
}

#[tokio::test]
async fn external_protocol_prompt_does_not_borrow_nexa_desktop_workflow_gates() {
    let (mut request, _rx, _, _) = super::super::tests::fixture(
        super::super::AgentRuntimeKind::Acp("opencode".into()),
        "vendor/模型",
    );
    request.user_parts = vec![nexa_core::llm::ContentPart::Text {
        text: "Read the visible window and describe the screen.".into(),
    }];
    // Native output remains externally owned evidence; it cannot be assigned
    // Nexa's computer-observe receipt contract just by constructing a transcript.
    run_connected("opencode", request, wire("config"), "C:/test")
        .await
        .unwrap();
}

#[cfg(windows)]
#[tokio::test]
async fn external_protocol_launches_installed_cmd_shims_in_unicode_directories() {
    use nexa_core::external_agent::{ExternalAgentLaunch, ExternalAgentPreset};
    let directory = tempfile::Builder::new()
        .prefix("acp-项目 & 日本語-")
        .tempdir()
        .unwrap();
    let script = directory.path().join("fixture.py");
    std::fs::write(&script, include_str!("fixture.py")).unwrap();
    let launcher = directory.path().join("agent.cmd");
    std::fs::write(
        &launcher,
        "@echo off\r\npython -u \"%~dp0fixture.py\" legacy\r\n",
    )
    .unwrap();
    let preset = ExternalAgentPreset {
        provider: "fixture".into(),
        name: "Fixture".into(),
        command: "unused".into(),
        args: vec![],
        env: Default::default(),
        docs_url: String::new(),
        ..Default::default()
    };
    let launch = ExternalAgentLaunch {
        executable: Some(launcher.to_string_lossy().into_owned()),
        working_directory: directory.path().to_string_lossy().into_owned(),
        ..ExternalAgentLaunch::default()
    };
    let mut wire = Wire::start(&preset, &launch).unwrap();
    let mut session = Session::connect(&mut wire, &launch.working_directory)
        .await
        .unwrap();
    session
        .select_model(&mut wire, "vendor/模型")
        .await
        .unwrap();
}
