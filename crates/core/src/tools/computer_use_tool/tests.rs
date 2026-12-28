use super::*;

#[test]
fn title_inventory_is_a_filtered_screen_disclosure() {
    let input =
        serde_json::json!({"action":"list_windows","app_name":"Example","include_titles":true});
    let args = parse_observe_args(input.clone()).unwrap();
    assert!(computer_observe_approval_message(&args, Some("scope"))
        .unwrap()
        .unwrap()
        .contains("Example"));
    assert!(
        computer_observe_persistent_approval_message(&args, Some("scope"))
            .unwrap()
            .unwrap()
            .contains("window titles")
    );
    let registry = crate::tools::default_tool_registry();
    let invocation = registry.build_invocation("test", "computer_observe", input);
    assert!(invocation.access_profile.needs_approval);
    assert_eq!(
        crate::approval::ToolPermissionKey::from_invocation(&invocation).target_kind,
        "screen_disclosure"
    );
    for denied in [
        serde_json::json!({"action":"list_windows","include_titles":true}),
        serde_json::json!({"action":"list_windows","include_titles":true,"app_name":"Example","approval_scope":"window_session"}),
        serde_json::json!({"action":"cursor_position","include_titles":true,"window_id":42}),
    ] {
        assert!(parse_observe_args(denied).is_err());
    }
}

#[tokio::test]
async fn first_window_read_freezes_identity_and_never_grants_input_or_title_access() {
    let scope = uuid::Uuid::new_v4().to_string();
    let capture = wait_capture_fixture(0);
    let window = capture.snapshot.clone();
    let id = window.id;
    let denied =
        prepare_window_capture_with(&scope, id, false, || panic!("must not enumerate")).await;
    assert!(denied.is_err());
    let current = window.clone();
    let token = prepare_window_capture_with(&scope, id, true, move || Ok(vec![current]))
        .await
        .unwrap();
    let observed = observed_window(Some(&scope), &token, id).unwrap();
    assert_eq!(observed.snapshot, window);
    assert!(observed.screenshot_signature.is_none());
    assert!(captured_inventory_titles(Some(&scope), std::slice::from_ref(&window)).is_empty());
    assert!(observed_window(Some("another"), &token, id).is_err());
    let mut recycled = window.clone();
    recycled.process_started_at_100ns += 1;
    assert!(
        prepare_window_capture_with(&scope, id, true, move || Ok(vec![recycled]))
            .await
            .is_err()
    );
    let current = window.clone();
    assert!(
        prepare_window_capture_with(&scope, id, false, move || Ok(vec![current]))
            .await
            .is_ok()
    );
    remember_capture(Some(&scope), &capture).unwrap();
    assert_eq!(
        captured_inventory_titles(Some(&scope), std::slice::from_ref(&window)),
        [id]
    );
    let mut renamed = window.clone();
    renamed.title.push('!');
    assert!(captured_inventory_titles(Some(&scope), &[renamed]).is_empty());
    assert!(captured_inventory_titles(Some("another"), &[window]).is_empty());
}

#[test]
fn busy_window_inventory_retains_another_windows_latest_frame() {
    let scope = uuid::Uuid::new_v4().to_string();
    let capture = wait_capture_fixture(0);
    let token = remember_capture(Some(&scope), &capture).unwrap();
    let mut other = wait_observed_fixture();
    other.snapshot.id += 1;
    for _ in 0..MAX_OBSERVATIONS_PER_CONVERSATION * 2 {
        remember_observation(Some(&scope), vec![other.clone()]).unwrap();
    }
    assert!(observed_window(Some(&scope), &token, capture.snapshot.id).is_ok());
    assert!(observed_window(Some("another"), &token, capture.snapshot.id).is_err());
}

#[test]
fn failed_observation_reports_target_recovery_without_claiming_an_effect() {
    for (error, code, retryable) in [
        (
            CoreError::NotFound("Window disappeared".into()),
            "computer_target_gone",
            false,
        ),
        (
            CoreError::Internal("GraphicsCaptureItem failed (HRESULT 0x80070057)".into()),
            "computer_capture_unavailable",
            true,
        ),
    ] {
        let result = capture_failure_result("observe", 42, error);
        assert!(result.is_error);
        let data = result.artifacts.unwrap();
        assert_eq!(data["code"], code);
        assert_eq!(data["retryable"], retryable);
        assert_eq!(data["sideEffect"], "not_started");
        assert_eq!(data["expectedFormat"]["windowId"], 42);
        assert!(result.content.contains("Do not repeat an input action"));
    }
}

#[test]
fn consumed_control_observation_can_authorize_only_a_fresh_capture() {
    let conversation = format!("recapture-{}", uuid::Uuid::new_v4());
    let mut frame = wait_capture_fixture(3);
    frame.snapshot.input_epoch = super::super::computer_input::window_epoch(42);
    let token = remember_capture(Some(&conversation), &frame).unwrap();
    let preview = observed_window_for_approval(Some(&conversation), &token, 42).unwrap();
    let evidence = Arc::downgrade(&preview);
    let claimed = claim_observed_window(Some(&conversation), &token, 42).unwrap();
    assert!(Arc::ptr_eq(&claimed, &preview));
    assert!(claimed.screenshot_guard.is_some());
    let retired = observed_window(Some(&conversation), &token, 42).unwrap();
    assert!(retired.screenshot_guard.is_none());
    assert_eq!(retired.screenshot_signature, claimed.screenshot_signature);
    drop((claimed, preview));
    assert!(evidence.upgrade().is_none());
    let args: ObserveArgs = serde_json::from_value(
        serde_json::json!({"action":"capture_window", "window_id":42, "observation_id":token}),
    )
    .unwrap();
    assert!(
        computer_observe_approval_message(&args, Some(&conversation))
            .unwrap()
            .is_some()
    );
    assert!(
        exact_observed_window_for_approval(Some(&conversation), Some(&token), Some(42)).is_err()
    );
    assert!(computer_observe_approval_message(&args, Some("another-conversation")).is_err());
}

#[test]
fn capture_order_and_expiry_are_checked_at_read_approval_and_input() {
    let scope = format!("capture-order-{}", uuid::Uuid::new_v4());
    let mut early = wait_capture_fixture(0);
    early.snapshot.input_epoch = super::super::computer_input::window_epoch(42);
    let mut late = wait_capture_fixture(1);
    late.snapshot.input_epoch = early.snapshot.input_epoch;
    early.started_at = late.started_at - Duration::from_secs(1);
    let older = remember_capture(Some(&scope), &early).unwrap();
    let latest = remember_capture(Some(&scope), &late).unwrap();
    let delayed = remember_capture(Some(&scope), &early).unwrap();
    for id in [&older, &delayed] {
        let retired = observed_window(Some(&scope), id, 42).expect("read-only recapture");
        assert!(retired.screenshot_guard.is_none());
        assert_eq!(
            retired.screenshot_signature.as_ref(),
            Some(&early.signature)
        );
        assert!(observed_window_for_approval(Some(&scope), id, 42).is_err());
        assert!(claim_observed_window(Some(&scope), id, 42).is_err());
    }
    // A new inventory page or an unrelated window does not replace this frame.
    remember_observation(Some(&scope), vec![wait_observed_fixture()]).unwrap();
    late.snapshot.id = 43;
    remember_capture(Some(&scope), &late).unwrap();
    assert!(observed_window_for_approval(Some(&scope), &latest, 42).is_ok());
    let mut store = observation_store().lock().unwrap();
    store
        .iter_mut()
        .find(|r| r.id == latest)
        .unwrap()
        .created_at = Instant::now() - OBSERVATION_TTL - Duration::from_secs(1);
    drop(store);
    assert!(observed_window(Some(&scope), &latest, 42).is_err());
    assert!(observed_window_for_approval(Some(&scope), &latest, 42).is_err());
    assert!(claim_observed_window(Some(&scope), &latest, 42).is_err());
}

#[test]
fn background_input_watch_ignores_other_windows_but_keeps_same_target_takeover() {
    let target = 0x10010;
    let other = 0x11000;
    let tracker = ControlCommitTracker::default();
    let epoch = super::super::computer_input::window_epoch(target);
    *tracker.input_watch.lock().unwrap() = Some((target, epoch, false));
    super::super::computer_input::record(other, false, false);
    tracker.ensure_running().unwrap();
    super::super::computer_input::record(target, false, false);
    let cause = tracker.ensure_running().unwrap_err();
    let failure = tracker.failure(cause);
    assert_eq!(
        failure.pre_commit_kind,
        Some(PreCommitFailureKind::UserTakeover)
    );
    assert!(!tracker.session_stopped.load(AtomicOrdering::Acquire));
}

#[test]
fn foreground_commit_rechecks_same_target_input_from_read_only_preparation() {
    let target = 0x970001;
    let epoch = super::super::computer_input::window_epoch(target);
    super::super::computer_input::record(target, false, false);
    let tracker = ControlCommitTracker::default();
    let error = tracker.begin_input_watch(target, epoch, true).unwrap_err();
    assert_eq!(
        tracker.failure(error).pre_commit_kind,
        Some(PreCommitFailureKind::UserTakeover)
    );
    assert!(!tracker.effect_may_have_occurred());
}

#[tokio::test]
async fn desktop_stop_blocks_only_the_owned_turn_and_keeps_chat_token_live() {
    let conversation = format!("computer-stop-{}", uuid::Uuid::new_v4());
    let chat = crate::agent::CancellationToken::new();
    let session = control_session(Some(&conversation), Some("turn-a"));
    let other = control_session(Some(&conversation), Some("turn-b"));
    stop_desktop_session(&conversation, "turn-a");
    assert!(session.stopped.is_cancelled());
    assert!(session.input_stopped.load(AtomicOrdering::Acquire));
    assert!(!other.stopped.is_cancelled());
    assert!(!chat.is_cancelled());
    let db = crate::db::Database::open_memory().unwrap();
    for tool in [
        &ComputerObserveTool as &dyn Tool,
        &ComputerControlTool as &dyn Tool,
    ] {
        let context = crate::tools::ToolExecutionContext::new("blocked", "{}", &db, &[])
            .with_conversation_id(Some(&conversation))
            .with_turn_id(Some("turn-a"));
        let result = tool.execute(context).await.unwrap();
        assert!(result.is_error);
        assert!(result
            .llm_context_content()
            .contains("stopped Computer Use"));
    }
    // A cancelled call cannot start even outside the agent dispatcher. Unlike
    // an explicit desktop Stop, it leaves the turn eligible for a fresh call.
    chat.cancel();
    let cancelled_call = || {
        let mut context = crate::tools::ToolExecutionContext::new("cancelled", "{}", &db, &[])
            .with_conversation_id(Some(&conversation))
            .with_turn_id(Some("turn-b"));
        context.cancel_token = Some(&chat);
        context
    };
    assert!(matches!(
        ComputerObserveTool.execute(cancelled_call()).await,
        Err(CoreError::Cancelled(_))
    ));
    let result = ComputerControlTool.execute(cancelled_call()).await.unwrap();
    assert_eq!(
        result.artifacts.unwrap()["code"],
        "computer_control_cancelled"
    );
    assert!(!other.stopped.is_cancelled());
    let worker = ControlCommitTracker {
        call_cancel: chat.clone(),
        session_stopped: other.input_stopped.clone(),
        ..Default::default()
    };
    assert!(matches!(worker.mark(), Err(CoreError::Cancelled(_))));
    assert!(!worker.effect_may_have_occurred());
    release_desktop_session(&conversation, "turn-a");
    release_desktop_session(&conversation, "turn-b");
}

fn wait_capture_fixture(level: u8) -> CapturedWindow {
    let image = image::RgbImage::from_pixel(32, 32, image::Rgb([level; 3]));
    let mut png = std::io::Cursor::new(Vec::new());
    image.write_to(&mut png, image::ImageFormat::Png).unwrap();
    CapturedWindow {
        screen: None,
        detail: None,
        menu_images: vec![],
        started_at: Instant::now(),
        snapshot: serde_json::from_value(serde_json::json!({
            "id":42,"pid":7,"processStartedAt100ns":123,"executablePathHash":"fixture",
            "windowClass":"Editor","sessionId":1,"appName":"Editor","title":"Document",
            "x":0,"y":0,"width":32,"height":32,"minimized":false,"maximized":false,"focused":true,
        }))
        .unwrap(),
        png: png.into_inner(),
        signature: frame_signature(&image),
        guard: frame_guard(&image),
        capture_backend: "fixture",
        image_width: 32,
        image_height: 32,
        native_image_width: 32,
        native_image_height: 32,
        elements: Vec::new(),
        semantic_enabled: false,
        semantic_truncated: false,
        semantic_error: None,
        annotated_png: None,
        observation_captured_at_ms: 0,
    }
}

#[cfg(feature = "ocr")]
#[test]
#[ignore = "requires installed local OCR models and a PNG containing NEXA_OCR_EXPECTED_TEXT"]
fn local_screen_ocr_reads_fixture_labels_and_boxes() {
    let png = std::fs::read(std::env::var("NEXA_OCR_FIXTURE").expect("PNG path")).unwrap();
    let image = image::load_from_memory(&png).unwrap();
    let mut capture = wait_capture_fixture(0);
    capture.png = png;
    capture.native_image_width = image.width();
    capture.image_width = image.width();
    capture.native_image_height = image.height();
    capture.image_height = image.height();
    let config = crate::ocr::OcrConfig {
        model_path: std::env::var("NEXA_OCR_MODELS").unwrap_or_default(),
        ..Default::default()
    };
    let hints = visual_text::recognize(&capture, Ok(config), 50);
    let expected = std::env::var("NEXA_OCR_EXPECTED_TEXT")
        .expect("visible label")
        .to_lowercase();
    assert_eq!(hints["status"], "ready", "{hints}");
    assert!(
        hints["regions"].as_array().unwrap().iter().any(|row| {
            row["text"]
                .as_str()
                .is_some_and(|label| label.to_lowercase().contains(&expected))
                && row["bounds"]["width"].as_u64().is_some_and(|w| w > 0)
        }),
        "{hints}"
    );
}

fn wait_observed_fixture() -> ObservedWindow {
    let mut capture = wait_capture_fixture(0);
    capture.snapshot.input_epoch = super::super::computer_input::window_epoch(capture.snapshot.id);
    ObservedWindow {
        screen_mapping: None,
        snapshot: capture.snapshot,
        image_width: Some(32),
        image_height: Some(32),
        native_image_width: Some(32),
        native_image_height: Some(32),
        detail_region: None,
        screenshot_signature: screenshot_signature(&capture.png),
        screenshot_guard: None,
        elements: Vec::new(),
    }
}

#[test]
fn host_observations_reject_control_before_approval_and_advertise_read_only_access() {
    let mut capture = wait_capture_fixture(0);
    capture.snapshot.observation_only = true;
    let data = capture_data("host", &capture);
    let llm: serde_json::Value =
        serde_json::from_str(&semantic_observation_for_llm("host", &capture)).unwrap();
    assert_eq!(data["window"]["observationOnly"], true);
    assert_eq!(llm["window"]["observationOnly"], true);
    assert_eq!(data["singleUseForControl"], false);
    assert_eq!(llm["singleUseForControl"], false);

    let conversation = format!("host-observation-{}", uuid::Uuid::new_v4());
    let mut observed = wait_observed_fixture();
    observed.snapshot = capture.snapshot;
    let observation_id = remember_observation(Some(&conversation), vec![observed]).unwrap();
    let args: ControlArgs = serde_json::from_value(serde_json::json!({
        "action":"focus_window","window_id":42,"observation_id":observation_id,
    }))
    .unwrap();
    for result in [
        computer_control_approval_message(&args, Some(&conversation)),
        computer_control_persistent_approval_message(&args, Some(&conversation)),
    ] {
        assert!(result.unwrap_err().to_string().contains("observation-only"));
    }
    // Rejecting an impossible input must not spend the read-only observation.
    assert!(observed_window(Some(&conversation), &observation_id, 42).is_ok());
}

#[test]
fn computer_receipt_requires_comparable_evidence_to_claim_unchanged() {
    use crate::observed_interaction::{InteractionCommit, ObservedEvidence};
    let commit = InteractionCommit::default();
    let mut outcome = ControlOutcome {
        condition: crate::observed_interaction::RequestedCondition::NotRequested,
        summary: "Restored a minimized window".to_string(),
        capture: Some(wait_capture_fixture(0)),
        observation_error: None,
        cursor_position: None,
        target_verified: true,
        state_changed: false,
        verification: VisualVerification {
            before_hash: "unavailable_before_restore".to_string(),
            after_hash: Some("captured".to_string()),
            difference: None,
            stable_samples: 2,
            sampled_frames: 3,
            elapsed_ms: 200,
        },
        route: "foreground",
        delivery: "native",
        effect: "delivered_unverified",
        window_closed: false,
        modal_owner_handoff: None,
        closed_modal_owner: None,
        modal_child: None,
    };
    assert_eq!(
        outcome.interaction(&commit).evidence,
        ObservedEvidence::Unavailable
    );
    outcome.verification.difference = Some(VisualDifference {
        changed_pixel_ratio: 0.0,
        mean_absolute_difference: 0.0,
        materially_changed: false,
    });
    assert_eq!(
        outcome.interaction(&commit).evidence,
        ObservedEvidence::Unchanged
    );
    outcome.verification.difference = None;
    outcome.state_changed = true;
    assert_eq!(
        outcome.interaction(&commit).evidence,
        ObservedEvidence::Changed
    );
    outcome.capture = None;
    assert_eq!(
        outcome.interaction(&commit).evidence,
        ObservedEvidence::Unavailable
    );
    outcome.modal_child = Some(ModalHandoff {
        target: wait_capture_fixture(0).snapshot,
        observation_not_before_ms: 100,
    });
    assert_eq!(
        outcome.interaction(&commit).evidence,
        ObservedEvidence::Changed
    );
    outcome.modal_child = None;
    outcome.window_closed = true;
    assert_eq!(
        outcome.interaction(&commit).evidence,
        ObservedEvidence::TargetClosed
    );
}

#[test]
fn computer_delivery_fields_agree_after_noop_and_partial_semantic_failure() {
    use crate::observed_interaction::{ObservedEvidence, RequestedCondition};
    let tracker = ControlCommitTracker::default();
    tracker.mark_observation_consumed();
    let noop = tracker.interaction.completed(
        ObservedEvidence::Unchanged,
        RequestedCondition::NotRequested,
    );
    let fields = with_control_delivery(serde_json::json!({}), noop);
    assert_eq!(fields["interaction"]["delivery"], "notCommitted");
    assert_eq!(fields["inputDelivered"], false);
    assert_eq!(fields["deliveryStatus"], "not_committed");
    assert_eq!(fields["effectMayHaveOccurred"], false);

    tracker.mark().unwrap();
    assert!(tracker
        .delivered::<()>(Err(CoreError::Internal("provider failed".into())))
        .is_err());
    let uncertain = with_control_delivery(serde_json::json!({}), tracker.interaction.failure());
    assert!(uncertain["inputDelivered"].is_null());
    assert_eq!(uncertain["deliveryStatus"], "uncertain");
    tracker.delivered(Ok(())).unwrap();
    let failure = tracker
        .result::<()>(Err(CoreError::Internal("readback failed".into())))
        .unwrap_err();
    let sent = with_control_delivery(
        serde_json::json!({}),
        failure.interaction(&tracker.interaction),
    );
    assert_eq!(sent["interaction"]["delivery"], "inputSent");
    assert_eq!(sent["inputDelivered"], true);
    assert_eq!(sent["deliveryStatus"], "delivered");
    assert_eq!(sent["interaction"]["evidence"], "unavailable");
}

#[tokio::test]
async fn computer_wait_change_is_proved_by_the_returned_frame() {
    let mut probes = 0;
    let mut finals = 0;
    let options = CaptureOptions {
        detail_region: None,
        text_context: None,
        include_elements: true,
        max_elements: 20,
        mode: CaptureMode::Raw,
    };
    let result = wait_for_window_change(
        &wait_observed_fixture(),
        Duration::ZERO,
        Duration::from_millis(10),
        options,
        |snapshot, options, _baseline| {
            assert_eq!(snapshot.id, 42);
            let level = if options.include_elements {
                finals += 1;
                0
            } else {
                probes += 1;
                255
            };
            async move { Ok(Some(wait_capture_fixture(level))) }
        },
    )
    .await
    .unwrap();
    assert_eq!((probes, finals), (1, 1));
    assert_eq!(result.sampled_frames, 1);
    assert!(result.transient_change_observed);
    assert!(
        !result.changed,
        "the changed intermediate frame was gone before final capture"
    );
    assert!(!result.difference.unwrap().materially_changed);
}

#[tokio::test]
async fn computer_wait_continues_after_a_transient_until_the_returned_frame_changes() {
    let mut frames = [(false, 255), (true, 0), (false, 170), (true, 160)].into_iter();
    let result = wait_for_window_change(
        &wait_observed_fixture(),
        Duration::from_secs(5),
        Duration::from_millis(1),
        CaptureOptions {
            include_elements: true,
            text_context: Some(TextRangeKind::Selection),
            ..CaptureOptions::pixels_only()
        },
        |_, options, baseline| {
            let (enriched, level) = frames.next().expect("unexpected extra capture");
            assert_eq!(options.include_elements, enriched);
            assert_eq!(
                options.text_context,
                enriched.then_some(TextRangeKind::Selection)
            );
            assert_eq!(baseline.is_none(), enriched);
            async move { Ok(Some(wait_capture_fixture(level))) }
        },
    )
    .await
    .unwrap();
    assert!(result.changed);
    assert_eq!(result.sampled_frames, 2);
    assert!(result.transient_change_observed);
    assert_eq!(result.capture.png, wait_capture_fixture(160).png);
    assert!(frames.next().is_none());
}

#[tokio::test]
async fn pixel_only_wait_returns_the_observed_change_without_another_capture() {
    let mut captures = 0;
    let result = wait_for_window_change(
        &wait_observed_fixture(),
        Duration::from_secs(1),
        Duration::from_millis(10),
        CaptureOptions::pixels_only(),
        |_, _, _baseline| {
            captures += 1;
            async { Ok(Some(wait_capture_fixture(255))) }
        },
    )
    .await
    .unwrap();
    assert_eq!(captures, 1);
    assert!(result.changed);
    assert_eq!(result.capture.png, wait_capture_fixture(255).png);
}

#[tokio::test]
async fn computer_wait_cancellation_stops_new_probes_and_final_capture() {
    use std::sync::atomic::AtomicUsize;
    let probes = AtomicUsize::new(0);
    let finals = AtomicUsize::new(0);
    let observed = wait_observed_fixture();
    let options = CaptureOptions {
        detail_region: None,
        text_context: None,
        include_elements: true,
        max_elements: 20,
        mode: CaptureMode::Raw,
    };
    let waiting = wait_for_window_change(
        &observed,
        Duration::from_secs(10),
        Duration::from_millis(100),
        options,
        |_, options, baseline| {
            let probes = &probes;
            let finals = &finals;
            async move {
                if options.include_elements {
                    finals.fetch_add(1, AtomicOrdering::SeqCst);
                } else {
                    probes.fetch_add(1, AtomicOrdering::SeqCst);
                }
                let frame = wait_capture_fixture(0);
                if baseline.is_some_and(|baseline| baseline.can_discard(&frame.signature)) {
                    return Ok(None);
                }
                Ok(Some(frame))
            }
        },
    );
    assert!(tokio::time::timeout(Duration::from_millis(30), waiting)
        .await
        .is_err());
    let after_cancellation = probes.load(AtomicOrdering::SeqCst);
    tokio::time::sleep(Duration::from_millis(120)).await;
    assert_eq!(after_cancellation, 1);
    assert_eq!(probes.load(AtomicOrdering::SeqCst), after_cancellation);
    assert_eq!(finals.load(AtomicOrdering::SeqCst), 0);
}

#[test]
fn computer_wait_scales_default_polling_for_long_requests_and_honors_explicit_intervals() {
    let mut args: ObserveArgs = serde_json::from_value(serde_json::json!({
        "action": "wait_for_window", "process_id": 7,
    }))
    .unwrap();
    for (timeout, standard, fast) in [
        (3_000, 100, 50),
        (8_000, 100, 80),
        (10_000, 100, 100),
        (60_000, 600, 600),
    ] {
        args.timeout_ms = Some(timeout);
        for (mode, poll) in [
            (ComputerUseMode::Standard, standard),
            (ComputerUseMode::Fast, fast),
        ] {
            assert_eq!(
                window_wait_timing(&args, 2_500, mode).unwrap(),
                (Duration::from_millis(timeout), Duration::from_millis(poll))
            );
        }
    }
    args.poll_interval_ms = Some(250);
    for mode in [ComputerUseMode::Standard, ComputerUseMode::Fast] {
        assert_eq!(
            window_wait_timing(&args, 2_500, mode).unwrap().1,
            Duration::from_millis(250)
        );
    }
    args.timeout_ms = Some(60_001);
    assert!(window_wait_timing(&args, 2_500, ComputerUseMode::Fast).is_err());
}

#[test]
fn released_physical_input_invalidates_an_unchanged_observation() {
    let mut observed = wait_observed_fixture();
    observed.snapshot.id = 0x7fff_1000;
    observed.snapshot.input_epoch =
        super::super::computer_input::window_epoch(observed.snapshot.id);
    let id = remember_observation(Some("physical-revision-test"), vec![observed.clone()]).unwrap();
    super::super::computer_input::record(observed.snapshot.id, false, false);
    assert!(
        claim_observed_window(Some("physical-revision-test"), &id, observed.snapshot.id)
            .unwrap_err()
            .to_string()
            .contains("user interacted")
    );
    observed.snapshot.input_epoch =
        super::super::computer_input::window_epoch(observed.snapshot.id);
    let id = remember_observation(Some("physical-revision-test"), vec![observed.clone()]).unwrap();
    assert!(
        claim_observed_window(Some("physical-revision-test"), &id, observed.snapshot.id).is_ok()
    );
}

#[test]
fn escape_stops_only_the_active_input_owner_and_preserves_other_sessions() {
    let active = ControlCommitTracker::default();
    let queued = ControlCommitTracker::default();
    active.escape_baseline.store(4, AtomicOrdering::Release);
    queued.escape_baseline.store(4, AtomicOrdering::Release);
    active
        .worker_state
        .store(WORKER_STARTED, AtomicOrdering::Release);
    assert!(!queued.stop_if_escape_changed(5));
    assert!(active.stop_if_escape_changed(5));
    assert!(active.session_cancel.is_cancelled());
    assert!(!queued.session_cancel.is_cancelled());
    assert!(active.session_stopped.load(AtomicOrdering::Acquire));
    assert!(!queued.session_stopped.load(AtomicOrdering::Acquire));
    let finished = ControlCommitTracker::default();
    finished
        .worker_state
        .store(WORKER_FINISHED, AtomicOrdering::Release);
    assert!(!finished.stop_if_escape_changed(5));
}

#[test]
fn cancelled_queued_computer_observation_never_captures() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .max_blocking_threads(1)
        .build()
        .unwrap();
    let captures = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    runtime.block_on(async {
        let (release, blocked) = std::sync::mpsc::channel();
        let (started, ready) = tokio::sync::oneshot::channel();
        let occupied = tokio::task::spawn_blocking(move || {
            started.send(()).unwrap();
            blocked.recv_timeout(Duration::from_secs(3)).unwrap();
        });
        ready.await.unwrap();
        let counted = Arc::clone(&captures);
        let observation = blocking(move || {
            counted.fetch_add(1, AtomicOrdering::SeqCst);
            Ok(())
        });
        assert!(tokio::time::timeout(Duration::from_millis(20), observation)
            .await
            .is_err());
        release.send(()).unwrap();
        occupied.await.unwrap();
        // A barrier behind the cancelled job proves the worker drained it.
        tokio::task::spawn_blocking(|| ()).await.unwrap();
    });
    assert_eq!(captures.load(AtomicOrdering::SeqCst), 0);
}

#[test]
fn semantic_values_are_unicode_bounded_and_keep_full_freshness_private() {
    let text = "中文🙂".repeat(600);
    let mut remaining = 1_500;
    let first = UiElementValue::bounded(&text, &mut remaining);
    let second = UiElementValue::bounded(&text, &mut remaining);
    assert_eq!(first.text.chars().count(), 1_024);
    assert_eq!(second.text.chars().count(), 476);
    assert_eq!(remaining, 0);
    assert_eq!(first.total_characters, 1_800);
    assert!(first.truncated && second.truncated);
    assert_eq!(first.fingerprint, second.fingerprint);
    assert!(!serde_json::to_string(&first)
        .unwrap()
        .contains(&first.fingerprint));
    let cleared = UiElementValue::bounded("", &mut remaining);
    assert!(!cleared.truncated);
    assert_eq!(cleared.total_characters, 0);
}

#[test]
fn fast_computer_use_inventory_is_title_free_and_cannot_authorize_clicks() {
    let target = WindowSnapshot {
        dpi: 96,
        input_epoch: Default::default(),
        id: 42,
        pid: 7,
        process_started_at_100ns: 123,
        executable_path_hash: "hash".into(),
        window_class: "EditorWindow".into(),
        session_id: 1,
        app_name: "Editor".into(),
        title: "年度预算 RÉSUMÉ 2026 - Editor".into(),
        x: 0,
        y: 0,
        width: 800,
        height: 600,
        minimized: false,
        maximized: false,
        focused: false,
        observation_only: false,
        layered_tool: false,
        modal_owner: None,
    };
    let mut excluded = target.clone();
    excluded.observation_only = true;
    assert!(compact_inventory("fast-empty", vec![excluded.clone()]).is_none());
    let mut minimized = target.clone();
    minimized.id = 91;
    minimized.minimized = true;
    let mut many: Vec<_> = (0..15)
        .map(|i| {
            let mut w = target.clone();
            w.id = 1000 + i;
            w
        })
        .collect();
    many.push(minimized);
    let complete: serde_json::Value =
        serde_json::from_str(&compact_inventory("fast-many", many).unwrap()).unwrap();
    assert_eq!(complete["visibleWindows"].as_array().unwrap().len(), 15);
    assert_eq!(complete["minimizedApps"], serde_json::json!(["Editor"]));
    assert!(observed_window(
        Some("fast-many"),
        complete["observation_id"].as_str().unwrap(),
        91
    )
    .is_err());
    let inventory = compact_inventory("fast-test", vec![excluded, target]).unwrap();
    assert!(!inventory.contains("RÉSUMÉ"));
    let view: serde_json::Value = serde_json::from_str(&inventory).unwrap();
    assert_eq!(view["visibleWindows"].as_array().unwrap().len(), 1);
    let id = view["observation_id"].as_str().unwrap();
    assert_eq!(view["visibleWindows"][0]["window_id"], 42);
    assert!(observed_window(Some("fast-elsewhere"), id, 42).is_err());
    let window = observed_window(Some("fast-test"), id, 42).unwrap();
    assert!(window.screenshot_signature.is_none() && window.screenshot_guard.is_none());
}

#[tokio::test]
async fn window_inventory_pages_filtered_results_and_waits_for_the_requested_process() {
    let args: ObserveArgs = serde_json::from_value(serde_json::json!({
        "action":"wait_for_window", "process_id":7, "app_name":"editor", "max_results":1, "timeout_ms":200
    })).unwrap();
    let target = WindowSnapshot {
        dpi: 96,
        input_epoch: Default::default(),
        id: 42,
        pid: 7,
        process_started_at_100ns: 123,
        executable_path_hash: "hash".into(),
        window_class: "EditorWindow".into(),
        session_id: 1,
        app_name: "Editor".into(),
        title: "年度预算 RÉSUMÉ 2026 - Editor".into(),
        x: 0,
        y: 0,
        width: 800,
        height: 600,
        minimized: false,
        maximized: false,
        focused: false,
        observation_only: false,
        layered_tool: false,
        modal_owner: None,
    };
    let mut other = target.clone();
    other.pid = 8;
    let mut calls = 0;
    let found = matching_window_inventory(&args, true, ComputerUseMode::Fast, || {
        calls += 1;
        std::future::ready(Ok(if calls == 1 {
            vec![other.clone()]
        } else {
            vec![other.clone(), target.clone()]
        }))
    })
    .await
    .unwrap();
    assert_eq!(found.windows, vec![target.clone()]);
    assert_eq!(calls, 2);
    let mut windows = vec![other];
    windows.extend((0..151).map(|index| {
        let mut window = target.clone();
        window.id = 100 + index;
        window
    }));
    for (offset, expected_count, expected_next) in
        [(0, 100, Some(100)), (100, 51, None), (151, 0, None)]
    {
        let args: ObserveArgs = serde_json::from_value(serde_json::json!({
            "action":"list_windows", "process_id":7, "app_name":"editor", "max_results":100, "offset":offset
        })).unwrap();
        let page = matching_window_inventory(&args, false, ComputerUseMode::Standard, || {
            std::future::ready(Ok(windows.clone()))
        })
        .await
        .unwrap();
        assert_eq!(page.windows.len(), expected_count);
        assert_eq!(page.total_matches, 151);
        assert_eq!(
            page.coverage()["nextOffset"],
            serde_json::json!(expected_next)
        );
        assert_eq!(page.coverage()["hasMore"], expected_next.is_some());
        if let Some(first) = page.windows.first() {
            assert_eq!(
                first.id,
                100 + offset as u64,
                "filtering must precede pagination"
            );
        }
    }
    let args: ObserveArgs = serde_json::from_value(
        serde_json::json!({"action":"wait_for_window","process_id":7,"offset":1}),
    )
    .unwrap();
    assert!(
        matching_window_inventory(&args, true, ComputerUseMode::Standard, || async {
            panic!("wait cannot use an inventory cursor")
        })
        .await
        .is_err()
    );
}

#[tokio::test]
async fn window_wait_times_out_even_when_inventory_stalls_and_rejects_unscoped_waits() {
    let args: ObserveArgs = serde_json::from_value(serde_json::json!({
        "action":"wait_for_window", "process_id":7, "timeout_ms":100
    }))
    .unwrap();
    let found = tokio::time::timeout(
        Duration::from_millis(500),
        matching_window_inventory(&args, true, ComputerUseMode::Fast, || {
            std::future::pending()
        }),
    )
    .await
    .unwrap()
    .unwrap();
    assert!(found.windows.is_empty());
    let args: ObserveArgs =
        serde_json::from_value(serde_json::json!({"action":"wait_for_window"})).unwrap();
    assert!(
        matching_window_inventory(&args, true, ComputerUseMode::Standard, || async {
            panic!("unscoped wait must not enumerate")
        })
        .await
        .is_err()
    );
}

#[tokio::test]
async fn computer_control_fails_closed_without_persistent_action_receipts() {
    let db = crate::db::Database::open_memory().unwrap();
    let runtime = crate::activity::ActivityRuntime::new();
    let source_scope = Vec::new();
    let result = ComputerControlTool
        .execute(
            crate::tools::ToolExecutionContext::new("call", "{}", &db, &source_scope)
                .with_activity_runtime(&runtime),
        )
        .await
        .expect("pre-commit rejection is a structured tool result");
    assert!(result.is_error);
    let artifacts = result.artifacts.expect("typed failure artifacts");
    assert_eq!(artifacts["code"], "computer_control_runtime_unavailable");
    assert_eq!(artifacts["sideEffect"], "not_started");
    assert!(artifacts.get("effectMayHaveOccurred").is_none());
    assert!(artifacts.get("failurePhase").is_none());
    assert_eq!(artifacts["observationConsumed"], false);
}

#[test]
fn invalid_image_coordinates_are_rejected_without_consuming_the_observation() {
    let fixture = wait_observed_fixture();
    let token = remember_observation(Some("coordinate-preflight"), vec![fixture.clone()]).unwrap();
    let args: ControlArgs = serde_json::from_value(serde_json::json!({
        "action": "click", "observation_id": token, "window_id": fixture.snapshot.id,
        "x": fixture.image_width.unwrap(), "y": 0,
    }))
    .unwrap();
    let observation =
        observed_window(Some("coordinate-preflight"), &token, fixture.snapshot.id).unwrap();
    let error = validate_observed_coordinates(&args, &observation).unwrap_err();
    let failure = ControlFailure::pre_commit_as(PreCommitFailureKind::InvalidCoordinates, error);
    let result = control_failure_result("coordinates", &failure, &Default::default());
    assert_eq!(
        result.artifacts.as_ref().unwrap()["code"],
        "computer_coordinates_out_of_bounds"
    );
    assert_eq!(
        result.artifacts.as_ref().unwrap()["observationConsumed"],
        false
    );
    assert!(
        claim_observed_window(Some("coordinate-preflight"), &token, fixture.snapshot.id).is_ok()
    );
}

#[test]
fn control_commit_phase_is_explicit_monotonic_and_independent_of_error_text() {
    let tracker = ControlCommitTracker::default();
    let before = tracker.failure_as(
        PreCommitFailureKind::RuntimeUnavailable,
        CoreError::Internal("effect is uncertain but no input was sent".to_string()),
    );
    let before_result = control_failure_result("before", &before, &tracker.interaction);
    let before_artifacts = before_result.artifacts.expect("pre-commit artifacts");
    assert_eq!(
        before_artifacts["code"],
        "computer_control_runtime_unavailable"
    );
    assert_eq!(before_artifacts["sideEffect"], "not_started");

    tracker.mark_observation_consumed();
    let consumed = tracker.failure_as(
        PreCommitFailureKind::RuntimeUnavailable,
        CoreError::Internal("worker stopped before OS input".to_string()),
    );
    let consumed_artifacts = control_failure_result("consumed", &consumed, &tracker.interaction)
        .artifacts
        .expect("consumed observation artifacts");
    assert_eq!(consumed_artifacts["sideEffect"], "not_started");
    assert_eq!(consumed_artifacts["observationConsumed"], true);

    tracker.mark().unwrap();
    let after = tracker.failure_as(
        PreCommitFailureKind::InvalidAction,
        CoreError::InvalidInput("no input was sent".to_string()),
    );
    let after_result = control_failure_result("after", &after, &tracker.interaction);
    let after_artifacts = after_result.artifacts.expect("post-commit artifacts");
    assert_eq!(after_artifacts["code"], "computer_action_uncertain");
    assert_eq!(after_artifacts["sideEffect"], "may_have_occurred");
    assert!(after_artifacts.get("effectMayHaveOccurred").is_none());
    assert!(after_artifacts.get("failurePhase").is_none());

    tracker.interaction.confirm_input_sent();
    let confirmed = control_failure_result("confirmed", &after, &tracker.interaction)
        .artifacts
        .unwrap();
    assert_eq!(
        confirmed["expectedFormat"]["interaction"]["delivery"],
        "inputSent"
    );
    assert_eq!(
        confirmed["expectedFormat"]["interaction"]["evidence"],
        "unavailable"
    );
    assert_eq!(confirmed["sideEffect"], "may_have_occurred");

    tracker.mark().unwrap();
    assert!(tracker.effect_may_have_occurred());
}

#[test]
fn provider_call_ids_are_namespaced_by_turn_and_observation_for_persistent_activities() {
    let first =
        computer_control_activity_id(Some("conversation"), Some("turn-a"), "call_0", "obs-a");
    let second =
        computer_control_activity_id(Some("conversation"), Some("turn-b"), "call_0", "obs-a");
    let next_round =
        computer_control_activity_id(Some("conversation"), Some("turn-a"), "call_0", "obs-b");
    let retry =
        computer_control_activity_id(Some("conversation"), Some("turn-a"), "call_0", "obs-a");

    assert_ne!(first, second);
    assert_ne!(first, next_round);
    assert_eq!(first, retry);
    assert!(first.contains("turn-a"));
}

#[test]
fn observation_tokens_are_scoped_to_the_listed_window() {
    let snapshot = WindowSnapshot {
        dpi: 96,
        input_epoch: Default::default(),
        id: 42,
        pid: 7,
        process_started_at_100ns: 123,
        executable_path_hash: "exe-hash".to_string(),
        window_class: "EditorWindow".to_string(),
        session_id: 1,
        app_name: "Editor".to_string(),
        title: "Document".to_string(),
        x: 10,
        y: 20,
        width: 800,
        height: 600,
        minimized: false,
        maximized: false,
        focused: true,
        observation_only: false,
        layered_tool: false,
        modal_owner: None,
    };
    let observation_id = remember_observation(
        Some("conversation-1"),
        vec![ObservedWindow {
            screen_mapping: None,
            snapshot: snapshot.clone(),
            image_width: Some(800),
            image_height: Some(600),
            native_image_width: Some(800),
            native_image_height: Some(600),
            detail_region: None,
            screenshot_signature: None,
            screenshot_guard: None,
            elements: Vec::new(),
        }],
    )
    .unwrap();

    assert_eq!(
        observed_window(Some("conversation-1"), &observation_id, snapshot.id)
            .unwrap()
            .snapshot,
        snapshot
    );
    assert!(observed_window(Some("conversation-1"), &observation_id, 99).is_err());
    assert!(observed_window(Some("conversation-2"), &observation_id, snapshot.id).is_err());
}

#[test]
fn approval_preview_is_exact_conversation_scoped_and_hides_typed_text() {
    let snapshot = WindowSnapshot {
        dpi: 96,
        input_epoch: super::super::computer_input::window_epoch(420),
        id: 420,
        pid: 7,
        process_started_at_100ns: 123,
        executable_path_hash: "exe-hash".to_string(),
        window_class: "EditorWindow".to_string(),
        session_id: 1,
        app_name: "Editor".to_string(),
        title: "Quarterly plan".to_string(),
        x: 10,
        y: 20,
        width: 800,
        height: 600,
        minimized: false,
        maximized: false,
        focused: true,
        observation_only: false,
        layered_tool: false,
        modal_owner: None,
    };
    let observation_id = remember_observation(
        Some("approval-conversation"),
        vec![ObservedWindow {
            screen_mapping: None,
            snapshot: snapshot.clone(),
            image_width: Some(800),
            image_height: Some(600),
            native_image_width: Some(800),
            native_image_height: Some(600),
            detail_region: None,
            screenshot_signature: Some(vec![0; 256]),
            screenshot_guard: None,
            elements: vec![UiElementSnapshot {
                menu_target: None,
                menu_image: None,
                id: "e1".to_string(),
                role: "textbox".to_string(),
                name: "Plan title".to_string(),
                automation_id: "title".to_string(),
                bounds: ElementBounds {
                    x: 40,
                    y: 50,
                    width: 240,
                    height: 32,
                },
                enabled: true,
                focused: false,
                keyboard_focusable: true,
                interactive: true,
                password: false,
                actions: vec!["type_text".to_string()],
                state: UiElementState::default(),
                screen_bounds: ElementBounds {
                    x: 50,
                    y: 70,
                    width: 240,
                    height: 32,
                },
            }],
        }],
    )
    .unwrap();
    let control_args = serde_json::json!({
        "action": "type_text",
        "observation_id": observation_id,
        "window_id": snapshot.id,
        "element_id": "e1",
        "text": "secret"
    });
    let message = ComputerControlTool
        .confirmation_message_in_context(&control_args, Some("approval-conversation"))
        .unwrap()
        .unwrap();
    for expected in [
        "Editor",
        "Quarterly plan",
        "Plan title",
        "[40, 50, 240x32]",
        "6 character(s)",
    ] {
        assert!(message.contains(expected), "missing {expected}: {message}");
    }
    assert!(!message.contains("secret"));
    let durable_message = ComputerControlTool
        .confirmation_message_for_persistence_in_context(
            &control_args,
            Some("approval-conversation"),
        )
        .unwrap()
        .unwrap();
    assert!(durable_message.contains("Editor"));
    assert!(durable_message.contains("window title is redacted"));
    assert!(durable_message.contains("element name is redacted"));
    assert!(durable_message.contains("[40, 50, 240x32]"));
    assert!(durable_message.contains("6 character(s)"));
    assert!(!durable_message.contains("Quarterly plan"));
    assert!(!durable_message.contains("Plan title"));
    assert!(!durable_message.contains("secret"));
    assert!(ComputerControlTool
        .confirmation_message_in_context(&control_args, Some("other-conversation"))
        .is_err());

    let invalid_click = serde_json::json!({
        "action": "click",
        "observation_id": control_args["observation_id"],
        "window_id": snapshot.id,
        "element_id": "e1"
    });
    let error = ComputerControlTool
        .confirmation_message_in_context(&invalid_click, Some("approval-conversation"))
        .expect_err("unadvertised semantic action must fail before approval");
    assert!(error.to_string().contains("did not advertise 'click'"));

    let observe_args = serde_json::json!({
        "action": "capture_window",
        "observation_id": control_args["observation_id"],
        "window_id": snapshot.id
    });
    let capture_message = ComputerObserveTool
        .confirmation_message_in_context(&observe_args, Some("approval-conversation"))
        .unwrap()
        .unwrap();
    assert!(capture_message.contains("Editor"));
    assert!(capture_message.contains("Quarterly plan"));
    let scope = Some("approval-conversation");
    let claimed = claim_observed_window(scope, &observation_id, snapshot.id).unwrap();
    assert_eq!(claimed.elements[0].name, "Plan title");
    assert!(observed_window(scope, &observation_id, snapshot.id)
        .unwrap()
        .elements
        .is_empty());
}

#[test]
fn observation_token_is_single_use_for_control() {
    let snapshot = WindowSnapshot {
        dpi: 96,
        input_epoch: super::super::computer_input::window_epoch(84),
        id: 84,
        pid: 9,
        process_started_at_100ns: 456,
        executable_path_hash: "exe-hash-2".to_string(),
        window_class: "TestWindow".to_string(),
        session_id: 1,
        app_name: "TestApp".to_string(),
        title: "Test".to_string(),
        x: 0,
        y: 0,
        width: 100,
        height: 100,
        minimized: false,
        maximized: false,
        focused: false,
        observation_only: false,
        layered_tool: false,
        modal_owner: None,
    };
    let observation_id = remember_observation(
        Some("conversation-once"),
        vec![ObservedWindow {
            screen_mapping: None,
            snapshot: snapshot.clone(),
            image_width: Some(100),
            image_height: Some(100),
            native_image_width: Some(100),
            native_image_height: Some(100),
            detail_region: None,
            screenshot_signature: Some(vec![0; 256]),
            screenshot_guard: None,
            elements: Vec::new(),
        }],
    )
    .unwrap();

    assert!(claim_observed_window(Some("conversation-once"), &observation_id, snapshot.id).is_ok());
    let replay =
        claim_observed_window(Some("conversation-once"), &observation_id, snapshot.id).unwrap_err();
    assert!(replay.to_string().contains("already used"));
}

#[tokio::test(start_paused = true)]
async fn desktop_input_arbiter_serializes_and_bounds_independent_runs() {
    let first = std::sync::Arc::clone(crate::browser_runtime::desktop_input_arbiter())
        .lock_owned()
        .await;
    assert!(crate::browser_runtime::desktop_input_arbiter()
        .try_lock()
        .is_err());
    let blocked = tokio::spawn(crate::browser_runtime::acquire_desktop_input_permit());
    tokio::task::yield_now().await;
    tokio::time::advance(Duration::from_secs(5)).await;
    assert!(blocked
        .await
        .expect("bounded arbiter task")
        .expect_err("busy input must fail instead of hanging")
        .to_string()
        .contains("after 5 seconds"));
    drop(first);
    assert!(crate::browser_runtime::desktop_input_arbiter()
        .try_lock()
        .is_ok());
}

#[test]
fn fast_computer_use_pointer_uses_a_short_glide_to_the_exact_scaled_endpoint() {
    for mode in [ComputerUseMode::Standard, ComputerUseMode::Fast] {
        for (from, to) in [((-1800, 240), (820, -500)), ((80, 10), (100, 35))] {
            let (duration, points) = pointer_motion_path(from, to, 1.5, mode);
            assert_eq!(points.last(), Some(&to));
            if mode.is_fast() {
                assert!((45..=164).contains(&duration.as_millis()));
                assert!((4..=14).contains(&points.len()));
                assert!(points.iter().any(|point| *point != from && *point != to));
            } else {
                assert!((100..=360).contains(&duration.as_millis()));
                assert!(points.iter().any(|point| *point != from && *point != to));
            }
            for point in points {
                assert!((from.0.min(to.0)..=from.0.max(to.0)).contains(&point.0));
                assert!((from.1.min(to.1)..=from.1.max(to.1)).contains(&point.1));
            }
        }
        assert_eq!(
            pointer_motion_path((10, 10), (10, 10), 1.0, mode),
            (Duration::ZERO, vec![(10, 10)])
        );
        assert_eq!(
            pointer_motion_path((0, 0), (600, 0), 2.0, mode).0,
            pointer_motion_path((0, 0), (300, 0), 1.0, mode).0
        );
    }
    assert_eq!(
        pointer_motion_path((5, 5), (13, 5), 1.0, ComputerUseMode::Fast),
        (Duration::ZERO, vec![(13, 5)])
    );
}

#[test]
fn fast_computer_use_pointer_curves_and_brakes_before_the_exact_target() {
    let from = (-1650, 380);
    let to = (450, -510);
    for scale in [1.0, 1.25, 1.5, 2.0] {
        let (duration, points) = pointer_motion_path(from, to, scale, ComputerUseMode::Fast);
        assert_eq!(
            (duration, points.clone()),
            pointer_motion_path(from, to, scale, ComputerUseMode::Fast)
        );
        assert_eq!(points.last(), Some(&to));
        let mut previous = from;
        let mut speeds = Vec::new();
        let mut max_bend: f64 = 0.0;
        for point in points {
            assert!(point.0 >= previous.0 && point.1 <= previous.1);
            let travel = f64::from(point.0 - previous.0).hypot(f64::from(point.1 - previous.1));
            speeds.push(travel);
            let residual = f64::from(point.0 - from.0) * f64::from(to.1 - from.1)
                - f64::from(point.1 - from.1) * f64::from(to.0 - from.0);
            max_bend = max_bend
                .max(residual.abs() / f64::from(to.0 - from.0).hypot(f64::from(to.1 - from.1)));
            previous = point;
        }
        assert!((10.0..19.0).contains(&(max_bend / scale)));
        let peak = speeds[speeds.len() / 2];
        assert!(speeds[0] < peak / 2.0 && speeds.last().unwrap() < &(peak / 2.0));
    }
}

#[test]
fn stopping_an_inflight_worker_signals_motion_without_erasing_committed_effects() {
    let state = Arc::new(AtomicU8::new(WORKER_STARTED));
    let tracker = ControlCommitTracker::default();
    let mut pending = PendingWorkerCancellation::new(Arc::clone(&state));
    pending.running_control = Some(Arc::clone(&tracker.cancelled));
    tracker.mark().unwrap();
    let worker = tracker.clone();
    drop(pending);
    assert_eq!(state.load(AtomicOrdering::Acquire), WORKER_STARTED);
    let failure = worker.failure(
        worker
            .ensure_running()
            .expect_err("remaining frames must stop"),
    );
    assert_eq!(
        failure.pre_commit_kind,
        Some(PreCommitFailureKind::Cancelled)
    );
    assert!(worker.effect_may_have_occurred());
}

#[test]
fn cancelled_pending_worker_cannot_transition_to_started() {
    let state = std::sync::Arc::new(AtomicU8::new(WORKER_PENDING));
    drop(PendingWorkerCancellation::new(std::sync::Arc::clone(
        &state,
    )));
    assert_eq!(state.load(AtomicOrdering::Acquire), WORKER_CANCELLED);
    assert!(state
        .compare_exchange(
            WORKER_PENDING,
            WORKER_STARTED,
            AtomicOrdering::AcqRel,
            AtomicOrdering::Acquire,
        )
        .is_err());
}

#[test]
fn physical_input_interruption_is_not_reported_as_an_explicit_stop() {
    let tracker = ControlCommitTracker::default();
    let window = 0xabc90;
    *tracker.input_watch.lock().unwrap() = Some((
        window,
        super::super::computer_input::window_epoch(window),
        false,
    ));
    tracker.mark_observation_consumed();
    super::super::computer_input::record(window, false, false);
    let error = tracker
        .ensure_running()
        .expect_err("new physical input invalidates the approved snapshot");
    let failure = tracker.failure(error);
    assert_eq!(
        control_failure_contract(&failure),
        ("computer_user_takeover", false)
    );
    assert!(!failure.phase.effect_may_have_occurred());
    assert!(failure.observation_consumed);
    // An explicit Stop still wins over a coincident input change.
    tracker.session_stopped.store(true, AtomicOrdering::Release);
    assert_eq!(
        control_failure_contract(&tracker.failure(tracker.ensure_running().unwrap_err())),
        ("computer_control_cancelled", false)
    );
}

#[test]
fn cancelled_unsettled_worker_never_claims_no_effect_and_blocks_late_commit() {
    for started in [false, true] {
        let tracker = ControlCommitTracker::default();
        if started {
            tracker
                .worker_state
                .store(WORKER_STARTED, AtomicOrdering::Release);
        }
        let failure = tracker.cancel_unsettled_worker(CoreError::Cancelled("stop".into()));
        assert_eq!(failure.phase.effect_may_have_occurred(), started);
        assert!(
            tracker.mark().is_err(),
            "UIA resolution must not commit after stop"
        );
        assert!(tracker
            .worker_state
            .compare_exchange(
                WORKER_PENDING,
                WORKER_STARTED,
                AtomicOrdering::AcqRel,
                AtomicOrdering::Acquire
            )
            .is_err());
    }
}

#[test]
fn public_guide_labels_reject_markup_disclosures_and_misleading_controls() {
    for invalid in [
        "",
        "  ",
        "line\nbreak",
        "<button>",
        "token: sample",
        "user@sample.test",
        "https://example.com",
        "sk-not-a-credential",
        "０１２３４５",
        "点击允许",
        "System alert",
        "Nexa\u{202e}Trust",
        "12345678901234567890123456789012345678901",
    ] {
        assert!(GuideLabel::try_from(invalid.to_owned()).is_err());
    }
    let public = GuideLabel::try_from("  Export · 导出为 PDF ".to_owned()).unwrap();
    assert_eq!(public.as_str(), "Export · 导出为 PDF");
    assert!(!format!("{public:?}").contains("Export"));
}

#[test]
fn visual_guidance_requires_an_observed_point_and_cannot_grant_input() {
    let conversation = uuid::Uuid::new_v4().to_string();
    let mut capture = wait_capture_fixture(0);
    capture.snapshot.input_epoch = super::super::computer_input::window_epoch(capture.snapshot.id);
    let token = remember_capture(Some(&conversation), &capture).unwrap();
    let mut args = serde_json::json!({
        "action":"highlight", "observation_id":token, "window_id":capture.snapshot.id,
        "point":[16,16], "approval_scope":"window_session"
    });
    let confirmation = |args: &serde_json::Value| {
        ComputerControlTool.confirmation_message_in_context(args, Some(&conversation))
    };
    assert!(confirmation(&args)
        .unwrap()
        .unwrap()
        .contains("without moving"));
    let bind = |args: &serde_json::Value| {
        let mut request = crate::approval::ApprovalRequest::new(
            "req",
            "computer_control",
            args,
            crate::approval::ApprovalRisk::High,
            "Highlight",
        );
        bind_window_session_approval(&mut request, args, Some(&conversation), Some("turn"))
            .unwrap();
        request.permission_key
    };
    let guidance = bind(&args);
    let mut labelled = args.clone();
    labelled["guide_label"] = "Chart title · 图表标题".into();
    assert!(confirmation(&labelled).is_err());
    labelled.as_object_mut().unwrap().remove("approval_scope");
    let reason = confirmation(&labelled).unwrap().unwrap();
    assert!(reason.contains("Chart title · 图表标题") && reason.contains("Anyone viewing"));
    let durable = ComputerControlTool
        .confirmation_message_for_persistence_in_context(&labelled, Some(&conversation))
        .unwrap()
        .unwrap();
    assert!(!durable.contains("图表标题") && durable.contains("guide label is redacted"));
    assert_ne!(bind(&labelled), guidance);
    labelled["action"] = "click".into();
    assert!(confirmation(&labelled).is_err());
    for style in ["ring", "arrow", "box"] {
        let mut request = args.clone();
        request["highlight_style"] = style.into();
        assert!(confirmation(&request).unwrap().unwrap().contains(style));
        assert_eq!(bind(&request), guidance);
        request["action"] = "click".into();
        assert!(confirmation(&request).is_err());
    }
    for fields in [
        serde_json::json!({"highlight_style":"label"}),
        serde_json::json!({"button":"left"}),
        serde_json::json!({"text":"no"}),
        serde_json::json!({"delivery":"foreground"}),
        serde_json::json!({"point":[32,0]}),
        serde_json::json!({"element_id":"e1"}),
    ] {
        let mut invalid = args.clone();
        invalid
            .as_object_mut()
            .unwrap()
            .extend(fields.as_object().unwrap().clone());
        assert!(confirmation(&invalid).is_err());
    }
    args["approval_scope"] = "window_screen_session".into();
    assert_ne!(bind(&args), guidance);
    args["approval_scope"] = "window_session".into();
    args["action"] = "click".into();
    assert_ne!(bind(&args), guidance);
    let tracker = ControlCommitTracker {
        highlight_only: true,
        ..Default::default()
    };
    tracker
        .worker_state
        .store(WORKER_STARTED, AtomicOrdering::Release);
    assert!(tracker.mark().is_err());
    let failure = tracker.cancel_unsettled_worker(CoreError::Cancelled("stop".into()));
    assert!(!failure.phase.effect_may_have_occurred());
    assert!(failure.observation_consumed);
    release_desktop_session(&conversation, "turn");
}

#[test]
fn dropping_one_call_does_not_poison_the_turn_but_explicit_stop_does() {
    let session = ControlSession::default();
    let tracker = ControlCommitTracker {
        session_stopped: session.input_stopped.clone(),
        ..Default::default()
    };
    let mut pending = PendingWorkerCancellation::new(tracker.worker_state.clone());
    pending.running_control = Some(tracker.cancelled.clone());
    drop(pending);
    assert!(tracker.ensure_running().is_err());
    let next = ControlCommitTracker {
        session_stopped: session.input_stopped.clone(),
        ..Default::default()
    };
    assert!(next.ensure_running().is_ok());
    session.input_stopped.store(true, AtomicOrdering::Release);
    assert!(next.mark().is_err());
}

#[test]
fn screenshot_point_aliases_share_the_flat_coordinate_validation() {
    let base = serde_json::json!({
        "action": "click", "window_id": 5,
        "observation_id": "00000000-0000-4000-8000-000000000001"
    });
    let decode = |point, extra: serde_json::Value| {
        let mut args = base.clone();
        args["point"] = point;
        args.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        let normalized = crate::tools::normalize_tool_arguments(
            "computer_control",
            &args.to_string(),
            &ComputerControlTool.parameters_schema(),
        )
        .unwrap();
        serde_json::from_value::<ControlArgs>(normalized)
    };
    for point in [
        serde_json::json!({"x":37,"y":18}),
        serde_json::json!([37, 18]),
    ] {
        let args = decode(point, serde_json::json!({})).unwrap();
        assert_eq!((args.x, args.y), (Some(37.0), Some(18.0)));
        validate_control_args(&args, ControlAction::Click).unwrap();
    }
    for point in [
        serde_json::json!([1]),
        serde_json::json!({"x":1,"y":2,"z":3}),
    ] {
        assert!(decode(point, serde_json::json!({})).is_err());
    }
    let point = serde_json::json!([2, 9]);
    assert!(decode(point.clone(), serde_json::json!({"x":0})).is_err());
    for extra in [
        serde_json::json!({"element_id":"e1"}),
        serde_json::json!({"coordinate_space":"normalized_0_1"}),
    ] {
        assert!(validate_control_args(
            &decode(point.clone(), extra).unwrap(),
            ControlAction::Click
        )
        .is_err());
    }
}

#[test]
fn control_validation_accepts_normalized_targets_and_rejects_missing_semantic_ids() {
    let click = ControlArgs {
        action: "click".to_string(),
        highlight_style: None,
        guide_label: None,
        approval_scope: None,
        delivery: None,
        drag_duration_ms: None,
        observation_id: "00000000-0000-4000-8000-000000000001".to_string(),
        window_id: 1,
        element_id: None,
        to_element_id: None,
        point: None,
        coordinate_space: Some("normalized_0_1".to_string()),
        x: Some(0.5),
        y: Some(1.0),
        to_x: None,
        to_y: None,
        button: None,
        click_count: Some(1),
        modifiers: None,
        scroll_x: None,
        scroll_y: None,
        text: None,
        key_sequence: None,
        key_steps: None,
        reason: None,
        include_elements: None,
        max_elements: None,
        capture_mode: None,
        wait_for_previous: None,
        expected_window_title: None,
    };
    assert!(validate_control_args(&click, ControlAction::Click).is_ok());

    let mut invoke = click;
    invoke.action = "invoke".to_string();
    assert!(validate_control_args(&invoke, ControlAction::Invoke).is_err());

    invoke.action = "key".to_string();
    invoke.key_sequence = Some("win+l".to_string());
    assert!(validate_control_args(&invoke, ControlAction::Key).is_err());
}

#[test]
fn semantic_value_input_can_clear_fields_and_replace_multiline_documents() {
    for text in [String::new(), "中文🙂 line\r\n".repeat(120)] {
        let args: ControlArgs = serde_json::from_value(serde_json::json!({
            "action": "set_value", "observation_id": "00000000-0000-4000-8000-000000000001",
            "window_id": 1, "element_id": "e1", "text": text
        }))
        .unwrap();
        assert!(validate_control_args(&args, ControlAction::SetValue).is_ok());
    }
}

#[test]
fn semantic_click_requires_explicit_background_delivery() {
    for (delivery, semantic) in [
        (None, false),
        (Some("auto"), false),
        (Some("foreground"), false),
        (Some("background"), true),
    ] {
        let mut args = serde_json::json!({"action":"click","window_id":1,
            "observation_id":"00000000-0000-4000-8000-000000000001","element_id":"e1"});
        if let Some(delivery) = delivery {
            args["delivery"] = serde_json::json!(delivery);
        }
        let args: ControlArgs = serde_json::from_value(args).unwrap();
        validate_control_args(&args, ControlAction::Click).unwrap();
        assert_eq!(permits_semantic_click(&args), semantic);
    }
}

#[test]
fn ordered_shortcuts_validate_every_step_and_clicks_keep_modifiers_foreground() {
    let validate = |action: &str, patch: serde_json::Value| {
        let mut args = serde_json::json!({"action":action,"window_id":1,"observation_id":"00000000-0000-4000-8000-000000000001"});
        args.as_object_mut()
            .unwrap()
            .extend(patch.as_object().unwrap().clone());
        serde_json::from_value::<ControlArgs>(args).is_ok_and(|args| {
            validate_control_args(&args, ControlAction::parse(action).unwrap()).is_ok()
        })
    };
    assert!(validate(
        "key",
        serde_json::json!({"key_steps":["alt","h","b"]})
    ));
    assert!(validate(
        "key",
        serde_json::json!({"key_steps":["ctrl+k","ctrl+s"]})
    ));
    for patch in [
        serde_json::json!({"key_steps":["alt"]}),
        serde_json::json!({"key_steps":["a","b"]}),
        serde_json::json!({"key_steps":["alt","escape","b"]}),
        serde_json::json!({"key_steps":["alt","ctrl+alt+delete"]}),
        serde_json::json!({"key_steps":["alt","win+l"]}),
        serde_json::json!({"key_steps":["alt","h"],"key_sequence":"f1"}),
        serde_json::json!({"key_steps":["alt","a","a","a","a","a","a","a","a"]}),
    ] {
        assert!(!validate("key", patch));
    }
    assert!(validate(
        "click",
        serde_json::json!({"element_id":"e1","modifiers":["shift","ctrl","alt"]})
    ));
    for options in [
        serde_json::json!({"element_id":"e1","modifiers":["ctrl","ctrl"]}),
        serde_json::json!({"element_id":"e1","modifiers":["meta"]}),
        serde_json::json!({"element_id":"e1","modifiers":["shift"],"delivery":"background"}),
    ] {
        assert!(!validate("click", options));
    }
}

#[test]
fn background_delivery_never_accepts_coordinate_or_double_click_fallbacks() {
    let args = serde_json::json!({"action":"click", "observation_id":"00000000-0000-4000-8000-000000000001", "window_id":1, "delivery":"background", "element_id":"e1"});
    let valid: ControlArgs = serde_json::from_value(args.clone()).unwrap();
    assert!(validate_control_args(&valid, ControlAction::Click).is_ok());
    for patch in [
        serde_json::json!({"click_count":2}),
        serde_json::json!({"button":"right"}),
        serde_json::json!({"element_id":null,"x":10,"y":10}),
    ] {
        let mut invalid = args.clone();
        invalid
            .as_object_mut()
            .unwrap()
            .extend(patch.as_object().unwrap().clone());
        let invalid: ControlArgs = serde_json::from_value(invalid).unwrap();
        assert!(validate_control_args(&invalid, ControlAction::Click).is_err());
    }
}

#[test]
fn reusable_grants_bind_verified_process_window_and_task_not_observation_tokens() {
    let observe = |started, modal_owner: Option<Box<WindowSnapshot>>| {
        remember_observation(
            Some("window-scope-test"),
            vec![ObservedWindow {
                screen_mapping: None,
                snapshot: WindowSnapshot {
                    dpi: 96,
                    input_epoch: Default::default(),
                    id: 400,
                    pid: 7,
                    process_started_at_100ns: started,
                    executable_path_hash: "editor-binary".into(),
                    window_class: "Editor".into(),
                    session_id: 1,
                    app_name: "Editor".into(),
                    title: "Untitled".into(),
                    x: 0,
                    y: 0,
                    width: 640,
                    height: 480,
                    minimized: false,
                    maximized: false,
                    focused: false,
                    observation_only: false,
                    layered_tool: false,
                    modal_owner,
                },
                image_width: None,
                image_height: None,
                native_image_width: None,
                native_image_height: None,
                detail_region: None,
                screenshot_signature: None,
                screenshot_guard: None,
                elements: vec![],
            }],
        )
        .unwrap()
    };
    let bind = |token: &str, task, scope: Option<&str>| {
        let mut args =
            serde_json::json!({"action":"focus_window", "window_id":400,"observation_id":token});
        if let Some(scope) = scope {
            args["approval_scope"] = scope.into();
        }
        let mut request = crate::approval::ApprovalRequest::new(
            "req",
            "computer_control",
            &args,
            crate::approval::ApprovalRisk::High,
            "Focus editor",
        );
        bind_window_session_approval(&mut request, &args, Some("window-scope-test"), Some(task))
            .unwrap();
        assert_eq!(
            request.target_kind,
            if scope == Some("action") {
                "desktop_action"
            } else {
                "desktop_window_task"
            }
        );
        request.permission_key
    };
    let first = observe(123, None);
    let next = observe(123, None);
    let key = bind(&first, "task-a", Some("window_session"));
    assert_eq!(key, bind(&next, "task-a", None));
    let screen_key = bind(&first, "task-a", Some("window_screen_session"));
    assert_ne!(key, screen_key);
    assert_eq!(
        screen_key,
        bind(&next, "task-a", Some("window_screen_session"))
    );
    assert_ne!(key, bind(&next, "task-a", Some("action")));
    assert_ne!(key, bind(&first, "task-b", None));
    assert_ne!(key, bind(&observe(456, None), "task-a", None));
    let original = observed_window(Some("window-scope-test"), &first, 400).unwrap();
    let mut owner = original.snapshot.clone();
    owner.id = 401;
    let owner_key = |owner: WindowSnapshot| {
        let mut window = original.as_ref().clone();
        window.snapshot = owner;
        let token = remember_observation(Some("window-scope-test"), vec![window]).unwrap();
        let args =
            serde_json::json!({"action":"focus_window","window_id":401,"observation_id":token});
        let mut req = crate::approval::ApprovalRequest::new(
            "request",
            "computer_control",
            &args,
            crate::approval::ApprovalRisk::High,
            "Focus",
        );
        bind_window_session_approval(&mut req, &args, Some("window-scope-test"), Some("task-a"))
            .unwrap();
        req.permission_key
    };
    assert_eq!(
        bind(&observe(123, Some(Box::new(owner.clone()))), "task-a", None),
        owner_key(owner.clone())
    );
    owner.pid += 1;
    assert_ne!(
        bind(&observe(123, Some(Box::new(owner.clone()))), "task-a", None),
        owner_key(owner)
    );
}

#[cfg(all(windows, feature = "desktop-control"))]
#[test]
#[ignore = "requires an interactive Windows desktop; operates a disposable tree and popup menu"]
fn windows_tree_and_popup_menu_verify_requested_results() {
    verify_native_fixture(NativeFixture::Win32Menu);
}

#[cfg(all(windows, feature = "desktop-control"))]
#[test]
#[ignore = "requires an interactive Windows desktop; operates a WPF context menu"]
fn windows_wpf_popup_verifies_parent_result() {
    verify_native_fixture(NativeFixture::WpfMenu);
}

#[cfg(all(windows, feature = "desktop-control"))]
#[test]
#[ignore = "requires an interactive Windows desktop; selects an item from a native ComboLBox"]
fn windows_combobox_popup_verifies_parent_selection() {
    verify_native_fixture(NativeFixture::Combo);
}

#[cfg(all(windows, feature = "desktop-control"))]
#[test]
#[ignore = "requires an interactive Windows desktop; selects a date from a native calendar popup"]
fn windows_date_picker_popup_verifies_parent_date() {
    verify_native_fixture(NativeFixture::Date);
}

#[cfg(all(windows, feature = "desktop-control"))]
#[test]
#[ignore = "requires an interactive Windows desktop; delivers shortcuts and modified clicks"]
fn windows_win32_ordered_input_reaches_requested_control() {
    verify_native_fixture(NativeFixture::Win32Input);
}

#[cfg(all(windows, feature = "desktop-control"))]
#[test]
#[ignore = "requires an interactive Windows desktop; delivers shortcuts and modified clicks"]
fn windows_wpf_ordered_input_reaches_requested_control() {
    verify_native_fixture(NativeFixture::WpfInput);
}

#[cfg(all(windows, feature = "desktop-control"))]
enum NativeFixture {
    Win32Menu,
    WpfMenu,
    Combo,
    Date,
    Win32Input,
    WpfInput,
}

#[cfg(all(windows, feature = "desktop-control"))]
fn verify_native_fixture(case: NativeFixture) {
    let wpf = matches!(case, NativeFixture::WpfMenu | NativeFixture::WpfInput);
    let combo = matches!(case, NativeFixture::Combo);
    let date = matches!(case, NativeFixture::Date);
    let popup_case = combo || date;
    let input = matches!(case, NativeFixture::Win32Input | NativeFixture::WpfInput);
    use std::os::windows::process::CommandExt;
    use std::process::{Child, Command, Stdio};
    struct Fixture(Child);
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let fixture = Fixture(
        Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-STA",
                "-File",
                concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/src/tools/computer_use_tool/windows/menu_fixture.ps1"
                ),
            ])
            .creation_flags(0x08000000)
            .env("NEXA_FIXTURE_WPF_MENU", if wpf { "1" } else { "0" })
            .env("NEXA_FIXTURE_INPUT", if input { "1" } else { "0" })
            .env("NEXA_FIXTURE_DATE", if date { "1" } else { "0" })
            .env("NEXA_FIXTURE_COMBO", if combo { "1" } else { "0" })
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let deadline = Instant::now() + Duration::from_secs(16);
    let options = CaptureOptions {
        detail_region: None,
        include_elements: true,
        max_elements: 80,
        mode: CaptureMode::Raw,
        text_context: None,
    };
    let (parent, other, first) = loop {
        let windows = platform::list_windows().unwrap();
        let find = |title| {
            windows
                .iter()
                .find(|w| w.pid == fixture.0.id() && w.title == title)
        };
        if let (Some(parent), Some(other)) = (
            find("Nexa owned menu fixture"),
            find("Nexa unrelated menu fixture"),
        ) {
            if (popup_case || input) && !parent.focused {
                assert!(
                    Instant::now() < deadline,
                    "Fixture could not activate its own window"
                );
                std::thread::sleep(Duration::from_millis(80));
                continue;
            }
            if let Ok(first) = platform::capture_window(parent, options) {
                if (popup_case && !first.menu_images.is_empty())
                    || (!popup_case
                        && first.elements.iter().any(|e| {
                            e.state.expand_collapse_state == Some("collapsed")
                                && e.actions.iter().any(|a| a == "expand")
                        }))
                {
                    break (parent.clone(), other.clone(), first);
                }
                assert!(
                    Instant::now() < deadline,
                    "Tree not observed: {:?}",
                    first.elements
                );
            }
        }
        assert!(Instant::now() < deadline, "Fixture did not appear");
        std::thread::sleep(Duration::from_millis(80));
    };
    let db = crate::db::Database::open_memory().unwrap();
    let activities = crate::activity::ActivityRuntime::with_database(db.clone()).unwrap();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let first_id = remember_capture(None, &first).unwrap();
    let mut view = capture_data(&first_id, &first);
    let execute = |args: serde_json::Value| {
        let args = args.to_string();
        let call = uuid::Uuid::new_v4().to_string();
        let result = runtime
            .block_on(
                ComputerControlTool.execute(
                    crate::tools::ToolExecutionContext::new(&call, &args, &db, &[])
                        .with_activity_runtime(&activities),
                ),
            )
            .unwrap();
        assert!(
            !result.is_error,
            "{args}: {} {:?}",
            result.content, result.artifacts
        );
        let output = result.output_channels();
        (output.data.unwrap(), output.attachments.len())
    };
    let run = |view: &serde_json::Value, action: &str, name: &str, expected: Option<&str>| {
        let item = view["elements"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| {
                if name == "Folder" {
                    e["actions"]
                        .as_array()
                        .is_some_and(|a| a.iter().any(|v| v == "expand"))
                        && e["role"] != "menu_item"
                        && e["role"] != "combobox"
                } else {
                    e["name"] == name && (name == "Open commands" || e.get("menuImage").is_some())
                }
            })
            .expect(name);
        let args = serde_json::json!({"action":action, "window_id":parent.id, "observation_id":view["observationId"], "element_id":item["id"], "expected_window_title":expected});
        execute(args)
    };
    if input {
        let args = serde_json::json!({"action":"key","window_id":parent.id,
            "observation_id":view["observationId"],"key_steps":["alt","h","b"]});
        let (result, _) = execute(args);
        view = result["observation"].clone();
        assert_eq!(view["window"]["title"], "Nexa KeyTips completed");
        for (keys, expected) in [
            (vec!["shift"], "Nexa click 4"),
            (vec!["ctrl", "alt"], "Nexa click 3"),
        ] {
            let button = view["elements"]
                .as_array()
                .unwrap()
                .iter()
                .find(|e| e["name"] == "Open commands")
                .expect("fixture input button");
            let (result, _) = execute(serde_json::json!({"action":"click","window_id":parent.id,
                "observation_id":view["observationId"],"element_id":button["id"],"modifiers":keys,"expected_window_title":expected}));
            assert_eq!(result["interaction"]["condition"], "matched");
            view = result["observation"].clone();
            assert_eq!(view["window"]["title"], expected);
        }
        return;
    }
    if popup_case {
        assert_eq!(first.menu_images.len(), 1, "owned native popup");
        if date {
            let next = view["elements"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|e| e["role"] == "button" && e.get("menuImage").is_some())
                .max_by_key(|e| e["bounds"]["x"].as_i64())
                .expect("next month button in the LTR calendar");
            // Calendar providers can expose both navigation buttons with the
            // same localized name. Preserve the exact observed element ID.
            let (changed, images) = execute(serde_json::json!({
                "action":"click", "window_id":parent.id,
                "observation_id":view["observationId"], "element_id":next["id"]
            }));
            assert_eq!(images, 2, "calendar remains open after navigating");
            view = changed["observation"].clone();
        }
        let popup = &view;
        let entry = popup["elements"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| {
                if date {
                    e["role"] == "data_item"
                        && e["name"]
                            .as_str()
                            .is_some_and(|name| name.trim_matches(['\u{200e}', '\u{200f}']) == "16")
                } else {
                    e["name"] == "Wide layout" && e["role"] == "list_item"
                }
            })
            .expect("observed item in the native popup");
        let expected = if date {
            "Nexa selected 2026-12-16"
        } else {
            "Nexa selected Wide layout"
        };
        assert_eq!(entry["menuImage"], popup["menuImages"][0]["image"]);
        assert!(platform::capture_window(&other, options)
            .unwrap()
            .menu_images
            .is_empty());
        let (selected, images) = execute(serde_json::json!({
            "action":"click", "window_id":parent.id,
            "observation_id":popup["observationId"], "element_id":entry["id"],
            "expected_window_title":expected
        }));
        assert_eq!(selected["route"], "menu_item_click");
        assert_eq!(selected["interaction"]["condition"], "matched");
        assert_eq!(selected["observation"]["window"]["title"], expected);
        assert_eq!(images, 1);
        return;
    }
    for (action, state, delivered) in [
        ("expand", "expanded", true),
        ("expand", "expanded", false),
        ("collapse", "collapsed", true),
    ] {
        let (data, _) = run(&view, action, "Folder", None);
        assert_eq!(data["interaction"]["condition"], "matched");
        assert_eq!(data["inputDelivered"], delivered);
        view = data["observation"].clone();
        assert!(view["elements"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["role"] != "menu_item" && e["state"]["expandCollapseState"] == state));
    }
    let (opened, attachments) = run(&view, "click", "Open commands", None);
    view = opened["observation"].clone();
    assert_eq!(attachments, 2, "parent and menu screenshots: {view}");
    let frame = &view["menuImages"][0];
    assert!(
        frame["screenBounds"]["x"].as_i64().unwrap()
            + frame["screenBounds"]["width"].as_i64().unwrap()
            > i64::from(parent.x) + i64::from(parent.width)
    );
    let item = view["elements"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["name"] == "Apply choice")
        .unwrap();
    assert_eq!(item["menuImage"], frame["image"]);
    assert!(platform::capture_window(&other, options)
        .unwrap()
        .menu_images
        .is_empty());
    let (applied, attachments) = run(
        &view,
        "click",
        "Apply choice",
        Some("Nexa menu choice applied"),
    );
    assert_eq!(applied["route"], "menu_item_click");
    assert_eq!(applied["interaction"]["condition"], "matched");
    assert_eq!(
        applied["observation"]["window"]["title"],
        "Nexa menu choice applied"
    );
    assert_eq!(attachments, 1);
    if !wpf {
        let (opened, _) = run(&applied["observation"], "click", "Open commands", None);
        let (dismissed, images) = run(
            &opened["observation"],
            "click",
            "Keep editing",
            Some("Different document"),
        );
        assert_eq!(images, 1);
        assert_eq!(dismissed["inputDelivered"], true);
        assert_eq!(dismissed["interaction"]["condition"], "pending");
    }
}

#[test]
fn control_actions_always_require_confirmation() {
    let tool = ComputerControlTool;
    for action in [
        "focus_window",
        "highlight",
        "move_mouse",
        "click",
        "drag",
        "scroll",
        "type_text",
        "key",
        "invoke",
        "expand",
        "collapse",
        "set_value",
    ] {
        assert!(tool.requires_confirmation(&serde_json::json!({
            "action": action,
            "observation_id": "observation",
            "window_id": 1
        })));
    }
    let profile = tool.access_profile(&serde_json::json!({
        "action": "click",
        "observation_id": "observation",
        "window_id": 1,
        "x": 1,
        "y": 1
    }));
    assert!(profile.needs_approval);
    assert!(profile.can_access_network);
}

#[test]
fn perceptual_screenshot_validation_tolerates_incidental_pixels() {
    let expected = vec![100; (SCREENSHOT_SIGNATURE_EDGE * SCREENSHOT_SIGNATURE_EDGE * 3) as usize];
    let mut cursor_moved = expected.clone();
    cursor_moved[42] = 255;
    assert!(screenshot_signatures_match(&expected, &cursor_moved));

    let materially_changed = vec![220; expected.len()];
    assert!(!screenshot_signatures_match(&expected, &materially_changed));
}

#[test]
fn target_patch_guard_detects_local_changes_without_rejecting_distant_changes() {
    let expected = ScreenshotGuard {
        width: 32,
        height: 32,
        rgb: vec![100; 32 * 32 * 3],
        #[cfg(all(windows, feature = "desktop-control"))]
        frame_hashes: None,
        #[cfg(all(windows, feature = "desktop-control"))]
        desktop: None,
        #[cfg(all(windows, feature = "desktop-control"))]
        prefer_semantic: false,
        #[cfg(all(windows, feature = "desktop-control"))]
        search_box: None,
        #[cfg(all(windows, feature = "desktop-control"))]
        form_field: None,
        #[cfg(all(windows, feature = "desktop-control"))]
        route: Vec::new(),
        #[cfg(all(windows, feature = "desktop-control"))]
        guide_points: Vec::new(),
        #[cfg(all(windows, feature = "desktop-control"))]
        guide_ink: None,
        #[cfg(all(windows, feature = "desktop-control"))]
        hold_ms: 0,
    };
    let mut target_changed = expected.clone();
    for y in 12..20 {
        for x in 12..20 {
            let offset = (y * 32 + x) * 3;
            target_changed.rgb[offset..offset + 3].fill(220);
        }
    }
    assert!(!screenshot_guard_patch_matches(
        &expected,
        &target_changed,
        0.5,
        0.5,
        true,
    ));

    let mut distant_change = expected.clone();
    distant_change.rgb[0..12].fill(220);
    assert!(screenshot_guard_patch_matches(
        &expected,
        &distant_change,
        0.5,
        0.5,
        false,
    ));

    let mut textured = expected.clone();
    for row in (0..32).step_by(2) {
        textured.rgb[row * 96..(row + 1) * 96].fill(180);
    }
    let mut tinted = textured.clone();
    tinted.rgb.iter_mut().for_each(|value| *value += 18);
    assert!(screenshot_guard_patch_matches(
        &textured, &tinted, 0.5, 0.5, true
    ));
    assert!(!screenshot_guard_patch_matches(
        &textured, &tinted, 0.5, 0.5, false
    ));
    tinted.rgb[(16 * 32 + 16) * 3] = 0;
    assert!(!screenshot_guard_patch_matches(
        &textured, &tinted, 0.5, 0.5, true
    ));
}

#[test]
fn computer_observation_is_read_only_but_capture_requires_egress_consent() {
    let tool = ComputerObserveTool;
    assert!(!tool.requires_confirmation(&serde_json::json!({
        "action": "capture_window"
    })));
    assert!(tool.is_read_only(&serde_json::json!({
        "action": "capture_window"
    })));
    let profile = tool.access_profile(&serde_json::json!({
        "action": "capture_window"
    }));
    assert!(profile.needs_approval);
    assert!(profile.can_access_network);
    assert!(!profile.can_write);
    assert!(!profile.can_execute);

    let list_profile = tool.access_profile(&serde_json::json!({
        "action": "list_windows"
    }));
    assert!(!list_profile.needs_approval);
    assert!(!list_profile.can_access_network);

    let noncanonical_capture = serde_json::json!({ "action": " CAPTURE_WINDOW " });
    let noncanonical_profile = tool.access_profile(&noncanonical_capture);
    assert!(noncanonical_profile.needs_approval);
    assert!(noncanonical_profile.can_access_network);
    assert!(tool.confirmation_message(&noncanonical_capture).is_some());
}

#[cfg(all(target_os = "windows", feature = "desktop-control"))]
#[test]
#[ignore = "requires an interactive Windows desktop"]
fn windows_computer_control_helper_window() {
    if std::env::var_os("NEXA_COMPUTER_USE_HELPER").is_none() {
        return;
    }
    if std::env::var_os("NEXA_COMPUTER_USE_HELPER_DPI_AWARE").is_some() {
        unsafe {
            windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(
                windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
            );
        }
    }
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::Graphics::Gdi::{GetSysColorBrush, ScreenToClient, COLOR_WINDOW};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DispatchMessageW, GetDlgItem, GetMessageW,
        GetWindowLongPtrW, RegisterClassW, SendMessageW, SetForegroundWindow, SetWindowLongPtrW,
        SetWindowTextW, ShowWindow, TranslateMessage, BM_GETCHECK, BN_CLICKED, BS_AUTOCHECKBOX,
        CW_USEDEFAULT, ES_AUTOVSCROLL, ES_MULTILINE, ES_PASSWORD, ES_READONLY, GWLP_USERDATA,
        HMENU, MSG, SW_SHOW, SW_SHOWNOACTIVATE, WINDOW_EX_STYLE, WINDOW_STYLE, WM_COMMAND,
        WNDCLASSW, WS_BORDER, WS_CHILD, WS_OVERLAPPEDWINDOW, WS_VISIBLE,
    };

    unsafe extern "system" fn helper_proc(
        window: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        use windows::Win32::UI::WindowsAndMessaging::{
            GetCursorPos, GetForegroundWindow, GetWindowRect, GetWindowThreadProcessId, KillTimer,
            PostQuitMessage, SetTimer, WM_APP, WM_DESTROY, WM_TIMER, WS_EX_TOOLWINDOW,
            WS_EX_TOPMOST, WS_POPUP,
        };
        if message == WM_DESTROY {
            unsafe { PostQuitMessage(0) };
            return LRESULT(0);
        }
        if message == WM_APP + 95 {
            // Exercise background delivery against another window owned by
            // this disposable helper, without bringing a user's app forward.
            let front = unsafe { GetForegroundWindow() };
            let mut pid = 0;
            unsafe { GetWindowThreadProcessId(front, Some(&mut pid)) };
            if pid != std::process::id() {
                return LRESULT(0);
            }
            let next = if front == window {
                let mut bounds = Default::default();
                if unsafe { GetWindowRect(window, &mut bounds) }.is_err() {
                    return LRESULT(0);
                }
                let Ok(peer) = (unsafe {
                    CreateWindowExW(
                        WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                        windows::core::w!("STATIC"),
                        windows::core::w!("Nexa test"),
                        WS_POPUP | WS_VISIBLE | WS_BORDER,
                        bounds.right - 128,
                        bounds.bottom - 48,
                        100,
                        24,
                        None,
                        None,
                        None,
                        None,
                    )
                }) else {
                    return LRESULT(0);
                };
                peer
            } else {
                window
            };
            let _ = unsafe { SetForegroundWindow(next) };
            return LRESULT(next.0 as isize);
        }
        if message == WM_COMMAND && (wparam.0 & 0xffff) == 104 {
            let title = wide(&std::env::var("NEXA_COMPUTER_USE_HELPER_TITLE").unwrap());
            create_owned_modal_smoke_window(window, &title);
            return LRESULT(0);
        }
        if message == WM_APP + 98 {
            return LRESULT(
                unsafe {
                    windows::Win32::UI::WindowsAndMessaging::SetWindowDisplayAffinity(
                        window,
                        windows::Win32::UI::WindowsAndMessaging::WINDOW_DISPLAY_AFFINITY(
                            wparam.0 as u32,
                        ),
                    )
                }
                .is_ok() as isize,
            );
        }
        if message == WM_APP + 99 {
            unsafe {
                SetTimer(Some(window), 909, 10, None);
            }
            return LRESULT(0);
        }
        if message == WM_APP + 96 {
            // Repaint an existing fixture label without creating more HWNDs.
            let Ok(label) = (unsafe { GetDlgItem(Some(window), 102) }) else {
                return LRESULT(0);
            };
            let text = wide(&format!("Readback fixture frame {}", wparam.0));
            return LRESULT(
                unsafe { SetWindowTextW(label, PCWSTR(text.as_ptr())) }.is_ok() as isize,
            );
        }
        if message == WM_APP + 97 {
            // Simulate a distant repaint without taking focus from the checkbox.
            let panel = unsafe {
                CreateWindowExW(
                    WINDOW_EX_STYLE::default(),
                    windows::core::w!("STATIC"),
                    windows::core::w!(""),
                    WS_CHILD | WS_VISIBLE | WINDOW_STYLE(4 /* SS_BLACKRECT */),
                    30,
                    75,
                    530,
                    90,
                    Some(window),
                    None,
                    None,
                    None,
                )
            };
            return LRESULT(panel.is_ok() as isize);
        }
        if message == WM_TIMER && wparam.0 == 909 {
            let mut cursor = windows::Win32::Foundation::POINT::default();
            if unsafe { GetCursorPos(&mut cursor) }.is_ok()
                && unsafe { ScreenToClient(window, &mut cursor) }.as_bool()
                && cursor.y >= 0
            {
                let _ = unsafe { KillTimer(Some(window), 909) };
                // A hover-triggered overlay inside the same top-level HWND.
                let _ = unsafe {
                    CreateWindowExW(
                        WINDOW_EX_STYLE::default(),
                        windows::core::w!("STATIC"),
                        windows::core::w!("Changed hover target"),
                        WS_CHILD | WS_VISIBLE | WINDOW_STYLE(4 /* SS_BLACKRECT */),
                        16,
                        12,
                        260,
                        56,
                        Some(window),
                        None,
                        None,
                        None,
                    )
                };
            }
            return LRESULT(0);
        }
        if message == WM_COMMAND
            && (wparam.0 & 0xffff) == 101
            && (wparam.0 >> 16) == BN_CLICKED as usize
        {
            if let (Ok(checkbox), Ok(label)) = (unsafe { GetDlgItem(Some(window), 101) }, unsafe {
                GetDlgItem(Some(window), 102)
            }) {
                if checkbox.0 as isize == lparam.0 {
                    let count = unsafe { GetWindowLongPtrW(window, GWLP_USERDATA) } + 1;
                    unsafe { SetWindowLongPtrW(window, GWLP_USERDATA, count) };
                    let checked = unsafe {
                        SendMessageW(checkbox, BM_GETCHECK, Some(WPARAM(0)), Some(LPARAM(0)))
                    }
                    .0;
                    let state = if checked == 1 { "on" } else { "off" };
                    let text: Vec<u16> = format!("Checkbox business event: {count}, state {state}")
                        .encode_utf16()
                        .chain(std::iter::once(0))
                        .collect();
                    let _ = unsafe { SetWindowTextW(label, PCWSTR(text.as_ptr())) };
                }
            }
            return LRESULT(0);
        }
        unsafe { DefWindowProcW(window, message, wparam, lparam) }
    }

    fn wide(value: &str) -> Vec<u16> {
        value.encode_utf16().chain(std::iter::once(0)).collect()
    }

    let title = wide(
        &std::env::var("NEXA_COMPUTER_USE_HELPER_TITLE").expect("helper title must be supplied"),
    );
    let helper_class = windows::core::w!("NexaComputerControlSmoke");
    let instance = HINSTANCE(unsafe { GetModuleHandleW(None) }.unwrap().0);
    let class = WNDCLASSW {
        lpfnWndProc: Some(helper_proc),
        lpszClassName: helper_class,
        hInstance: instance,
        hbrBackground: unsafe { GetSysColorBrush(COLOR_WINDOW) },
        ..Default::default()
    };
    assert_ne!(
        unsafe { RegisterClassW(&class) },
        0,
        "register isolated helper class"
    );
    let edit_class = wide("EDIT");
    let initial = wide("Initial text");
    let background = std::env::var_os("NEXA_COMPUTER_USE_HELPER_BACKGROUND").is_some();
    let window = unsafe {
        CreateWindowExW(
            if background {
                WINDOW_EX_STYLE::default()
            } else {
                windows::Win32::UI::WindowsAndMessaging::WS_EX_TOPMOST
            },
            helper_class,
            PCWSTR(title.as_ptr()),
            WS_OVERLAPPEDWINDOW,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            640,
            330,
            None,
            None,
            Some(instance),
            None,
        )
    }
    .expect("create isolated computer-use smoke window");
    unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            PCWSTR(edit_class.as_ptr()),
            PCWSTR(initial.as_ptr()),
            WS_CHILD
                | WS_VISIBLE
                | WS_BORDER
                | WINDOW_STYLE((ES_MULTILINE | ES_AUTOVSCROLL) as u32),
            32,
            64,
            560,
            110,
            Some(window),
            None,
            None,
            None,
        )
    }
    .expect("create isolated editable target");
    unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            windows::core::w!("BUTTON"),
            windows::core::w!("Enable option"),
            WS_CHILD | WS_VISIBLE | WINDOW_STYLE(BS_AUTOCHECKBOX as u32),
            32,
            24,
            180,
            28,
            Some(window),
            Some(HMENU(101_usize as *mut _)),
            None,
            None,
        )
    }
    .expect("create isolated checkbox target");
    unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            windows::core::w!("STATIC"),
            windows::core::w!("Checkbox business event: 0, state off"),
            WS_CHILD | WS_VISIBLE,
            32,
            262,
            560,
            22,
            Some(window),
            Some(HMENU(102_usize as *mut _)),
            None,
            None,
        )
    }
    .expect("create isolated checkbox business feedback");
    if std::env::var_os("NEXA_COMPUTER_USE_HELPER_SEMANTICS").is_some() {
        for (value, style, y) in [
            ("Read-only evidence", ES_READONLY, 184),
            ("Nexa-private-password-fixture", ES_PASSWORD, 222),
        ] {
            let value = wide(value);
            unsafe {
                CreateWindowExW(
                    WINDOW_EX_STYLE::default(),
                    PCWSTR(edit_class.as_ptr()),
                    PCWSTR(value.as_ptr()),
                    WS_CHILD | WS_VISIBLE | WS_BORDER | WINDOW_STYLE(style as u32),
                    32,
                    y,
                    560,
                    28,
                    Some(window),
                    None,
                    None,
                    None,
                )
            }
            .expect("create isolated semantic state target");
        }
    }
    let _ = unsafe {
        ShowWindow(
            window,
            if background {
                SW_SHOWNOACTIVATE
            } else {
                SW_SHOW
            },
        )
    };
    if !background {
        let _ = unsafe { SetForegroundWindow(window) };
    }
    if std::env::var_os("NEXA_COMPUTER_USE_HELPER_MODAL").is_some() {
        unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                windows::core::w!("BUTTON"),
                windows::core::w!("Open dialog"),
                WS_CHILD | WS_VISIBLE,
                32,
                205,
                180,
                32,
                Some(window),
                Some(HMENU(104_usize as *mut _)),
                None,
                None,
            )
        }
        .expect("create isolated modal opener");
    }
    let mut message = MSG::default();
    while unsafe { GetMessageW(&mut message, None, 0, 0) }.as_bool() {
        let _ = unsafe { TranslateMessage(&message) };
        unsafe { DispatchMessageW(&message) };
    }
}

#[cfg(all(target_os = "windows", feature = "desktop-control"))]
fn create_owned_modal_smoke_window(owner: windows::Win32::Foundation::HWND, owner_title: &[u16]) {
    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, FindWindowExW, GetWindow, RegisterClassW,
        SetWindowTextW, ShowWindow, GW_OWNER, HMENU, SW_SHOWNOACTIVATE, WINDOW_EX_STYLE,
        WM_COMMAND, WNDCLASSW, WS_BORDER, WS_CAPTION, WS_CHILD, WS_POPUP, WS_SYSMENU, WS_VISIBLE,
    };
    unsafe extern "system" fn modal_proc(
        window: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if message == WM_COMMAND && (wparam.0 & 0xffff) == 1 {
            if let Ok(owner) = unsafe { GetWindow(window, GW_OWNER) } {
                if std::env::var_os("NEXA_COMPUTER_USE_HELPER_MODAL_CLOSE_OWNER").is_some() {
                    let _ = unsafe { DestroyWindow(owner) };
                    return LRESULT(0);
                }
                let _ = unsafe { EnableWindow(owner, true) };
                if let Ok(edit) =
                    unsafe { FindWindowExW(Some(owner), None, w!("EDIT"), PCWSTR::null()) }
                {
                    let _ = unsafe { SetWindowTextW(edit, w!("Confirmed through modal")) };
                }
            }
            let _ = unsafe { DestroyWindow(window) };
            return LRESULT(0);
        }
        unsafe { DefWindowProcW(window, message, wparam, lparam) }
    }
    let class_name = w!("NexaOwnedModalSmoke");
    let instance = HINSTANCE(unsafe { GetModuleHandleW(None) }.unwrap().0);
    let class = WNDCLASSW {
        lpfnWndProc: Some(modal_proc),
        lpszClassName: class_name,
        hInstance: instance,
        ..Default::default()
    };
    assert_ne!(
        unsafe { RegisterClassW(&class) },
        0,
        "register isolated modal class"
    );
    let mut title = owner_title[..owner_title.len() - 1].to_vec();
    title.extend(" dialog".encode_utf16());
    title.push(0);
    let modal = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            class_name,
            PCWSTR(title.as_ptr()),
            WS_POPUP | WS_CAPTION | WS_SYSMENU | WS_BORDER,
            160,
            160,
            360,
            180,
            Some(owner),
            None,
            Some(instance),
            None,
        )
    }
    .expect("create isolated owned modal window");
    unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("BUTTON"),
            w!("OK"),
            WS_CHILD | WS_VISIBLE,
            100,
            65,
            120,
            32,
            Some(modal),
            Some(HMENU(1_usize as *mut _)),
            None,
            None,
        )
    }
    .expect("create isolated modal confirmation button");
    let _ = unsafe { EnableWindow(owner, false) };
    let _ = unsafe { ShowWindow(modal, SW_SHOWNOACTIVATE) };
}

#[cfg(all(target_os = "windows", feature = "desktop-control"))]
#[test]
#[ignore = "requires an interactive Windows desktop and confirms an owned modal fixture"]
fn windows_owned_modal_handoff_smoke_test() {
    owned_modal_handoff_smoke(false);
    owned_modal_handoff_smoke(true);
}

#[cfg(all(target_os = "windows", feature = "desktop-control"))]
fn owned_modal_handoff_smoke(confirm_exit: bool) {
    use std::process::{Command, Stdio};
    let directory = tempfile::tempdir().unwrap();
    let executable = directory.path().join("nexa-owned-modal-helper.exe");
    let current = std::env::current_exe().unwrap();
    std::fs::copy(&current, &executable).unwrap();
    let title = format!("Nexa Modal Owner {}", uuid::Uuid::new_v4());
    let original_path = std::env::var_os("PATH").unwrap_or_default();
    let path = std::env::join_paths(
        std::iter::once(current.parent().unwrap().to_path_buf())
            .chain(std::env::split_paths(&original_path)),
    )
    .unwrap();
    let mut command = Command::new(executable);
    if confirm_exit {
        command.env("NEXA_COMPUTER_USE_HELPER_MODAL_CLOSE_OWNER", "1");
    } else {
        command.env_remove("NEXA_COMPUTER_USE_HELPER_MODAL_CLOSE_OWNER");
    }
    let mut child = command
        .args([
            "--ignored",
            "--exact",
            "tools::computer_use_tool::tests::windows_computer_control_helper_window",
            "--nocapture",
        ])
        .env("NEXA_COMPUTER_USE_HELPER", "1")
        .env("NEXA_COMPUTER_USE_HELPER_TITLE", &title)
        .env("NEXA_COMPUTER_USE_HELPER_BACKGROUND", "1")
        .env("NEXA_COMPUTER_USE_HELPER_MODAL", "1")
        .env("PATH", path)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let result = (|| -> Result<(), String> {
        let deadline = Instant::now() + Duration::from_secs(15);
        let owner = loop {
            let windows = platform::list_windows().map_err(|error| error.to_string())?;
            if let Some(owner) = windows.into_iter().find(|window| window.title == title) {
                break owner;
            }
            if Instant::now() >= deadline {
                return Err("owned modal fixture did not become capturable".into());
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        let options = CaptureOptions {
            detail_region: None,
            text_context: None,
            include_elements: true,
            max_elements: 120,
            mode: CaptureMode::Raw,
        };
        let db = crate::db::Database::open_memory().map_err(|error| error.to_string())?;
        let activities = crate::activity::ActivityRuntime::with_database(db.clone())
            .map_err(|error| error.to_string())?;
        let runtime = tokio::runtime::Runtime::new().map_err(|error| error.to_string())?;
        let owner_capture = platform::capture_window(&owner, options).map_err(|e| e.to_string())?;
        let opener = owner_capture
            .elements
            .iter()
            .find(|e| e.name == "Open dialog" && e.role == "button")
            .ok_or("missing fixture opener")?;
        let owner_token = remember_capture(None, &owner_capture).map_err(|e| e.to_string())?;
        let args =
            serde_json::json!({"action":"invoke","delivery":"background","window_id":owner.id,
            "observation_id":owner_token, "element_id":opener.id})
            .to_string();
        let opened = runtime
            .block_on(
                ComputerControlTool.execute(
                    crate::tools::ToolExecutionContext::new("open-modal", &args, &db, &[])
                        .with_activity_runtime(&activities),
                ),
            )
            .map_err(|e| e.to_string())?;
        if opened.is_error {
            return Err(format!("modal opener failed: {}", opened.content));
        }
        let data = opened
            .artifacts
            .as_ref()
            .and_then(|v| v.get("data"))
            .ok_or("missing opening result")?;
        if data["effect"] != "modal_child_handoff"
            || !data["observation"].is_null()
            || !data["observationId"].is_null()
        {
            return Err(format!(
                "opening a modal must return only its inventory target: {data}"
            ));
        }
        let child = &data["modalChildTarget"];
        let modal_id = child["windowId"].as_u64().ok_or("missing modal HWND")?;
        let modal = observed_window(
            None,
            child["observationId"]
                .as_str()
                .ok_or("missing modal token")?,
            modal_id,
        )
        .map_err(|e| e.to_string())?;
        if !modal.elements.is_empty()
            || modal.screenshot_signature.is_some()
            || modal.snapshot.modal_owner.as_ref().map(|w| w.id) != Some(owner.id)
        {
            return Err("modal inventory included content or lost its exact owner".into());
        }
        let modal = &modal.snapshot;
        let inventoried = platform::list_windows()
            .map_err(|e| e.to_string())?
            .into_iter()
            .find(|w| w.id == modal.id)
            .ok_or("missing inventoried dialog")?;
        if inventoried.modal_owner.as_ref().map(|w| w.id) != Some(owner.id) {
            return Err("list_windows lost the verified fixture owner".into());
        }
        {
            use windows::Win32::Foundation::HWND;
            use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
            let owner_handle = HWND(owner.id as usize as *mut _);
            let _ = unsafe { EnableWindow(owner_handle, true) };
            let stale = platform::capture_window(&inventoried, CaptureOptions::pixels_only());
            let _ = unsafe { EnableWindow(owner_handle, false) };
            if stale.is_ok() {
                return Err("a stale inventoried modal relationship was accepted".into());
            }
        }
        let capture =
            platform::capture_window(modal, options).map_err(|error| error.to_string())?;
        let button = capture
            .elements
            .iter()
            .find(|element| element.role == "button" && element.name == "OK")
            .ok_or("modal OK control was not observed")?
            .id
            .clone();
        let token = remember_capture(None, &capture).map_err(|error| error.to_string())?;
        let arguments = serde_json::json!({"action":"invoke", "delivery":"background", "window_id":modal.id, "observation_id":token, "element_id":button}).to_string();
        runtime.block_on(async {
            let result = ComputerControlTool
                .execute(
                    crate::tools::ToolExecutionContext::new(
                        "modal-confirm",
                        &arguments,
                        &db,
                        &[],
                    )
                    .with_activity_runtime(&activities),
                )
                .await
                .map_err(|error| error.to_string())?;
            if result.is_error {
                return Err(format!("modal confirmation failed: {}", result.content));
            }
            if confirm_exit {
                let closed_owner = result.artifacts.as_ref()
                    .and_then(|v| v.pointer("/data/terminalWindowReceipt/closedModalOwner"))
                    .ok_or("confirming exit did not return the original owner's disappearance")?;
                if closed_owner["windowId"] != owner.id || closed_owner["targetIdentity"] != desktop_target_identity(&owner)
                    || closed_owner["windowExists"] != false || closed_owner["ownerObservedBeforeAction"] != true {
                    return Err("owner closure did not match the exact pre-action window".into());
                }
                return Ok(());
            }
            let mut owner_capture =
                platform::capture_window(&owner, options).map_err(|error| error.to_string())?;
            if !semantic_observation_for_llm("owner-after", &owner_capture)
                .contains("Confirmed through modal")
            {
                return Err(
                    "modal confirmation did not update the actual owner document".into(),
                );
            }
            let data = result
                .artifacts
                .as_ref()
                .and_then(|value| value.get("data"))
                .ok_or("missing control data")?;
            let handoff = data
                .get("modalOwnerHandoffReceipt")
                .ok_or("closed modal did not return an exact owner handoff receipt")?;
            if handoff["kind"] != "computerModalOwnerHandoff"
                || handoff["windowId"] != modal.id
                || handoff["owner"]["windowId"] != owner.id
                || handoff["owner"]["targetIdentity"] != desktop_target_identity(&owner)
                || handoff["consumedObservationId"] != token
            {
                return Err("modal handoff did not bind the observed source and owner".into());
            }
            let boundary = handoff["ownerObservationNotBeforeMs"]
                .as_u64()
                .ok_or("modal handoff omitted the host observation boundary")?;
            // Windows can report the same clock tick for the returned
            // receipt and an immediate capture. Follow the real workflow's
            // fresh-observation retry without weakening its strict fence.
            let retry_started = Instant::now();
            while owner_capture.observation_captured_at_ms <= boundary
                && retry_started.elapsed() < Duration::from_millis(100)
            {
                std::thread::sleep(Duration::from_millis(2));
                owner_capture = platform::capture_window(&owner, options)
                    .map_err(|error| error.to_string())?;
            }
            let owner_data = capture_data("owner-after", &owner_capture);
            let captured = owner_data["observationCapturedAtMs"]
                .as_u64()
                .ok_or("owner capture omitted its host start time")?;
            if captured <= boundary {
                return Err(format!(
                    "owner recapture did not follow the host handoff boundary: captured={captured}, boundary={boundary}"
                ));
            }
            if !semantic_observation_for_llm("owner-after", &owner_capture)
                .contains("Confirmed through modal")
            {
                return Err("fresh owner capture lost the confirmed document state".into());
            }
            let activity_id = data["actionReceiptId"]
                .as_str()
                .ok_or("missing action receipt")?;
            let observation = activities
                .observe(activity_id, 0, Duration::ZERO)
                .await
                .map_err(|error| error.to_string())?;
            let durable = observation
                .events
                .iter()
                .rev()
                .find(|event| event.kind == crate::activity::ActivityEventKind::Completed)
                .and_then(|event| event.payload.pointer("/detail/modalOwnerHandoffReceipt"));
            if durable != Some(handoff) {
                return Err("durable modal handoff differs from the live tool result".into());
            }
            Ok(())
        })
    })();
    let _ = child.kill();
    let output = child.wait_with_output().unwrap();
    if let Err(error) = result {
        panic!(
            "{error}; helper stderr={}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[cfg(all(target_os = "windows", feature = "desktop-control"))]
#[test]
#[ignore = "requires an interactive Windows desktop and sends input to an isolated helper"]
fn windows_capture_control_recapture_smoke_test() {
    windows_control_smoke(false, false, false, false);
}

#[cfg(all(target_os = "windows", feature = "desktop-control"))]
#[test]
#[ignore = "requires an interactive Windows desktop; replaces an isolated target while approaching it"]
fn windows_hover_target_change_prevents_click_smoke_test() {
    windows_control_smoke(false, false, false, true);
}

#[cfg(all(target_os = "windows", feature = "desktop-control"))]
#[test]
#[ignore = "requires an interactive Windows desktop and uses UI Automation on an isolated helper"]
fn windows_background_controls_smoke_test() {
    windows_control_smoke(true, false, false, false);
}

#[cfg(all(target_os = "windows", feature = "desktop-control"))]
#[test]
#[ignore = "requires an interactive Windows desktop and verifies agent-visible UI Automation state"]
fn windows_semantic_observations_are_actionable_smoke_test() {
    windows_control_smoke(true, true, false, false);
}

#[cfg(all(target_os = "windows", feature = "desktop-control"))]
#[test]
#[ignore = "requires an interactive Windows desktop and closes only an isolated helper window"]
fn windows_window_closure_receipt_smoke_test() {
    windows_control_smoke(false, false, true, false);
}

#[cfg(all(target_os = "windows", feature = "desktop-control"))]
fn windows_control_smoke(
    background_only: bool,
    verify_semantic_state: bool,
    verify_closure: bool,
    verify_hover_change: bool,
) {
    let _physical_pixels =
        platform::PhysicalPixels::enter().expect("physical test input coordinates");
    use std::process::{Command, Stdio};
    use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowExW, GetCursorPos, GetDlgItem, GetForegroundWindow, GetWindowThreadProcessId,
        IsWindowVisible, PostMessageW, SendMessageW, SetCursorPos, SetForegroundWindow, WM_APP,
        WM_CLOSE,
    };
    fn input_tick() -> Option<u32> {
        let mut info = LASTINPUTINFO {
            cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
            ..Default::default()
        };
        unsafe { GetLastInputInfo(&mut info) }
            .as_bool()
            .then_some(info.dwTime)
    }

    fn fixture_owns(window: HWND, pid: u32) -> bool {
        let mut owner = 0;
        (unsafe { GetWindowThreadProcessId(window, Some(&mut owner)) }) != 0
            && owner == pid
            && unsafe { IsWindowVisible(window) }.as_bool()
    }
    fn activate_isolated_window(
        target: &WindowSnapshot,
        child_pid: u32,
        initial: bool,
    ) -> Result<POINT, String> {
        let handle = HWND(target.id as usize as *mut _);
        let mut original = POINT::default();
        unsafe { GetCursorPos(&mut original) }
            .map_err(|error| format!("read original cursor position: {error}"))?;
        let point = (
            target.x.saturating_add((target.width / 2) as i32),
            target.y.saturating_add(16),
        );
        let verify = || {
            if target.pid != child_pid || !fixture_owns(handle, child_pid) {
                return Err("Isolated helper changed owner or visibility".into());
            }
            platform::ensure_point_targets_window(point, target)
                .map_err(|error| format!("isolated fixture is occluded: {error}"))
        };
        verify()?;
        if unsafe { GetForegroundWindow() } != handle {
            if initial {
                let _ = unsafe { SetForegroundWindow(handle) };
                if unsafe { GetForegroundWindow() } != handle {
                    let mut client = POINT::default();
                    if !unsafe {
                        windows::Win32::Graphics::Gdi::ClientToScreen(handle, &mut client)
                    }
                    .as_bool()
                        || point.1 >= client.y
                    {
                        return Err("The test activation point is outside the title bar".into());
                    }
                    platform::activate_visible_fixture(target, child_pid, point)
                        .map_err(|error| error.to_string())?;
                    std::thread::sleep(Duration::from_millis(120));
                }
            } else if fixture_owns(unsafe { GetForegroundWindow() }, child_pid) {
                unsafe { SendMessageW(handle, WM_APP + 95, None, None) };
            }
        }
        verify()?;
        if unsafe { GetForegroundWindow() } != handle {
            return Err("No verified foreground fixture. Skipping input.".into());
        }
        unsafe { SetCursorPos(point.0, point.1) }
            .map_err(|error| format!("move cursor to isolated helper: {error}"))?;
        verify()?;
        if platform::cursor_position().map_err(|error| error.to_string())? != point {
            return Err("Cursor left the isolated helper before activation".into());
        }
        std::thread::sleep(Duration::from_millis(150));
        Ok(original)
    }

    let helper_dir = tempfile::tempdir().expect("create helper directory");
    let helper_path = helper_dir.path().join("nexa-cua-smoke-helper.exe");
    let current_exe = std::env::current_exe().expect("resolve test executable");
    std::fs::copy(&current_exe, &helper_path).expect("copy isolated helper executable");
    let helper_title = format!("Nexa Computer Use Smoke {}", uuid::Uuid::new_v4().simple());
    let original_path = std::env::var_os("PATH").unwrap_or_default();
    let helper_path_env = std::env::join_paths(
        std::iter::once(
            current_exe
                .parent()
                .expect("test executable has a parent")
                .to_path_buf(),
        )
        .chain(std::env::split_paths(&original_path)),
    )
    .expect("build helper PATH");
    let mut command = Command::new(&helper_path);
    if background_only {
        command.env("NEXA_COMPUTER_USE_HELPER_BACKGROUND", "1");
    }
    if verify_semantic_state {
        command.env("NEXA_COMPUTER_USE_HELPER_SEMANTICS", "1");
    }
    let mut child = command
        .args([
            "--ignored",
            "--exact",
            "tools::computer_use_tool::tests::windows_computer_control_helper_window",
            "--nocapture",
        ])
        .env("NEXA_COMPUTER_USE_HELPER", "1")
        .env("NEXA_COMPUTER_USE_HELPER_TITLE", &helper_title)
        .env("PATH", helper_path_env)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("launch isolated helper window");

    let mut original_cursor = None;
    let result = (|| -> Result<(u64, ControlOutcome), String> {
        let deadline = Instant::now() + Duration::from_secs(15);
        let target = loop {
            if let Some(target) = platform::list_windows()
                .map_err(|error| error.to_string())?
                .into_iter()
                .find(|window| window.pid == child.id() && window.title == helper_title)
            {
                break target;
            }
            if Instant::now() >= deadline {
                return Err("isolated helper window did not become visible".to_string());
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        if !background_only {
            original_cursor = Some(activate_isolated_window(&target, child.id(), true)?);
        }
        {
            use base64::Engine;
            let sources = list_user_share_windows().map_err(|error| error.to_string())?;
            let source = sources
                .iter()
                .find(|source| source.title == helper_title)
                .ok_or("helper missing from native share picker")?;
            let picked: WindowSnapshot = serde_json::from_slice(
                &base64::engine::general_purpose::STANDARD
                    .decode(&source.id)
                    .map_err(|error| error.to_string())?,
            )
            .map_err(|error| error.to_string())?;
            if !same_window_identity(&target, &picked) {
                return Err("Native share picker returned a different helper".into());
            }
            let jpeg = capture_user_share_window(&source.id).map_err(|error| error.to_string())?;
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(jpeg)
                .map_err(|error| error.to_string())?;
            let frame = image::load_from_memory(&bytes).map_err(|error| error.to_string())?;
            if frame.width() == 0
                || frame.height() == 0
                || frame.width().max(frame.height()) > crate::media::MAX_LLM_IMAGE_DIMENSION
            {
                return Err("native shared window frame exceeded its image envelope".into());
            }
            let mut stale = target.clone();
            stale.pid += 1;
            let stale = base64::engine::general_purpose::STANDARD
                .encode(serde_json::to_vec(&stale).map_err(|error| error.to_string())?);
            if capture_user_share_window(&stale).is_ok() {
                return Err("native sharing accepted a changed window owner".into());
            }
        }
        let mut capture = platform::capture_window(
            &target,
            CaptureOptions {
                detail_region: None,
                text_context: None,
                include_elements: true,
                max_elements: 120,
                mode: CaptureMode::SetOfMarks,
            },
        )
        .map_err(|error| error.to_string())?;
        if !background_only {
            let focus: ControlArgs = serde_json::from_value(serde_json::json!({
                "action":"focus_window", "window_id":target.id,
                "observation_id":uuid::Uuid::new_v4().to_string(),
            }))
            .map_err(|error| error.to_string())?;
            // An activation request is not proof that Windows granted focus.
            // Establish it through the real adapter, then test the repeated no-op.
            let mut observed = ObservedWindow {
                screen_mapping: None,
                snapshot: capture.snapshot.clone(),
                image_width: None,
                image_height: None,
                native_image_width: None,
                native_image_height: None,
                detail_region: None,
                screenshot_signature: None,
                screenshot_guard: None,
                elements: Vec::new(),
            };
            let focused = platform::control_window(
                ControlAction::FocusWindow,
                &focus,
                &observed,
                CaptureOptions::from_control(&focus).map_err(|error| error.to_string())?,
                &ControlCommitTracker::default(),
            )
            .map_err(|error| format!("establish fixture focus: {error:?}"))?;
            observed.snapshot = focused
                .capture
                .ok_or_else(|| {
                    format!(
                        "fixture focus had no fresh capture: {:?}",
                        focused.observation_error
                    )
                })?
                .snapshot;
            if !observed.snapshot.focused {
                return Err("fixture lost foreground before the no-op check".into());
            }
            let tracker = ControlCommitTracker::default();
            let outcome = platform::control_window(
                ControlAction::FocusWindow,
                &focus,
                &observed,
                CaptureOptions::from_control(&focus).map_err(|error| error.to_string())?,
                &tracker,
            )
            .map_err(|error| {
                format!(
                    "focus no-op failed: {error:?}; expected {:?}; physical {:?}",
                    *tracker.input_watch.lock().unwrap(),
                    super::super::computer_input::physical_epoch()
                )
            })?;
            let receipt = with_control_delivery(
                serde_json::json!({}),
                outcome.interaction(&tracker.interaction),
            );
            if receipt["inputDelivered"] != false
                || receipt["interaction"]["delivery"] != "notCommitted"
                || receipt["interaction"]["condition"] != "matched"
            {
                return Err(format!(
                    "the focused window no-op did not verify focus without input: {receipt}"
                ));
            }
            capture = outcome.capture.ok_or_else(|| {
                format!(
                    "focus no-op had no fresh capture: {:?}",
                    outcome.observation_error
                )
            })?;
            eprintln!(
                "Already-focused native window: no dispatched input in shared and legacy receipts"
            );
        }
        if let Some(error) = &capture.semantic_error {
            return Err(format!(
                "Initial window observation could not resolve controls: {error}"
            ));
        }
        if verify_semantic_state {
            let model_view = semantic_observation_for_llm("initial", &capture);
            let model_view: serde_json::Value =
                serde_json::from_str(&model_view).map_err(|error| error.to_string())?;
            let elements = model_view["elements"]
                .as_array()
                .ok_or("missing elements")?;
            if !elements.iter().any(|element| {
                element
                    .pointer("/state/value/text")
                    .and_then(serde_json::Value::as_str)
                    == Some("Initial text")
            }) {
                return Err("Agent-visible observation omitted the existing editable value".into());
            }
            if !elements.iter().any(|element| {
                element["role"] == "checkbox" && element["state"]["toggleState"] == "off"
            }) {
                return Err(
                    "Agent cannot tell whether the checkbox already meets the request".into(),
                );
            }
            let read_only = elements
                .iter()
                .find(|element| {
                    element
                        .pointer("/state/value/text")
                        .and_then(serde_json::Value::as_str)
                        == Some("Read-only evidence")
                })
                .ok_or("read-only value was not observed")?;
            if read_only["state"]["readOnly"] != true
                || read_only["actions"]
                    .as_array()
                    .is_some_and(|actions| actions.iter().any(|action| action == "set_value"))
            {
                return Err("read-only control advertised an unusable set_value action".into());
            }
            let password = elements
                .iter()
                .find(|element| element["password"] == true)
                .ok_or("password fixture missing")?;
            if !password["state"]["value"].is_null()
                || model_view
                    .to_string()
                    .contains("Nexa-private-password-fixture")
            {
                return Err("password value leaked into model-visible semantics".into());
            }
        }
        let element = capture
            .elements
            .iter()
            .find(|element| element.keyboard_focusable && element.role == "edit")
            .ok_or_else(|| {
                format!(
                    "isolated editable UI Automation target was not captured; observed {:?}",
                    capture
                        .elements
                        .iter()
                        .map(|element| (
                            element.id.as_str(),
                            element.role.as_str(),
                            element.name.as_str(),
                            element.keyboard_focusable,
                            element.actions.as_slice(),
                        ))
                        .collect::<Vec<_>>()
                )
            })?
            .id
            .clone();
        let observed = ObservedWindow::from_capture(&capture);
        if !background_only {
            // Exercise the screenshot coordinate route, not only UIA element ids.
            // WGC and Win32 window bounds must describe the same physical surface.
            let geometry = (capture.native_image_width, capture.native_image_height);
            let bounds = (capture.snapshot.width, capture.snapshot.height);
            if geometry != bounds {
                return Err(format!("captured-image click geometry mismatch: screenshot {geometry:?}, screen bounds {bounds:?}"));
            }
        }
        let initial_action = if background_only {
            ControlAction::SetValue
        } else {
            ControlAction::TypeText
        };
        let args = ControlArgs {
            action: initial_action.label().to_string(),
            highlight_style: None,
            guide_label: None,
            approval_scope: None,
            delivery: None,
            drag_duration_ms: None,
            observation_id: uuid::Uuid::new_v4().to_string(),
            window_id: target.id,
            element_id: Some(element),
            to_element_id: None,
            coordinate_space: None,
            point: None,
            x: None,
            y: None,
            to_x: None,
            to_y: None,
            button: None,
            click_count: None,
            modifiers: None,
            scroll_x: None,
            scroll_y: None,
            text: Some(" - Nexa 中文🙂\r\n第二行".to_string()),
            key_sequence: None,
            key_steps: None,
            reason: Some("interactive smoke test".to_string()),
            include_elements: Some(true),
            max_elements: Some(120),
            capture_mode: Some("som".to_string()),
            wait_for_previous: None,
            expected_window_title: None,
        };
        validate_control_args(&args, initial_action).map_err(|error| error.to_string())?;
        let commit_tracker = ControlCommitTracker::default();
        let outcome = platform::control_window(
            initial_action,
            &args,
            &observed,
            CaptureOptions::from_control(&args).map_err(|error| error.to_string())?,
            &commit_tracker,
        )
        .map_err(|error| format!("{error:?}"))?;
        if outcome.capture.is_none() || outcome.verification.after_hash.is_none() {
            return Err(format!(
                "post-action capture was not returned: {:?}",
                outcome.observation_error
            ));
        }
        let hwnd = HWND(target.id as usize as *mut _);
        if !background_only {
            if !fixture_owns(hwnd, child.id()) || unsafe { GetForegroundWindow() } != hwnd {
                return Err("The input fixture lost focus before the background check".into());
            }
            let peer = HWND(unsafe { SendMessageW(hwnd, WM_APP + 95, None, None) }.0 as *mut _);
            if peer == hwnd
                || !fixture_owns(peer, child.id())
                || unsafe { GetForegroundWindow() } != peer
            {
                return Err("The isolated focus peer did not activate".into());
            }
        }
        let initial_input = input_tick();
        let mut cursor = POINT::default();
        unsafe { GetCursorPos(&mut cursor) }.map_err(|e| e.to_string())?;
        let edit = unsafe {
            FindWindowExW(
                Some(hwnd),
                None,
                windows::core::w!("EDIT"),
                windows::core::PCWSTR::null(),
            )
        }
        .map_err(|e| e.to_string())?;
        let checkbox = unsafe {
            FindWindowExW(
                Some(hwnd),
                None,
                windows::core::w!("BUTTON"),
                windows::core::PCWSTR::null(),
            )
        }
        .map_err(|e| e.to_string())?;
        let mut last = outcome;
        let typed_length =
            unsafe { SendMessageW(edit, 0x000e, Some(WPARAM(0)), Some(LPARAM(0))) }.0 as usize;
        let mut typed = vec![0_u16; typed_length + 1];
        let typed_count = unsafe {
            SendMessageW(
                edit,
                0x000d,
                Some(WPARAM(typed.len())),
                Some(LPARAM(typed.as_mut_ptr() as isize)),
            )
        }
        .0 as usize;
        let typed = String::from_utf16_lossy(&typed[..typed_count]);
        if !typed.contains("中文🙂") || !typed.contains("第二行") {
            return Err("Unicode or multiline keyboard input was lost".into());
        }
        let captured = last.capture.as_ref().ok_or("missing capture")?;
        last.capture = Some(
            platform::capture_window(
                &captured.snapshot,
                CaptureOptions::from_control(&args).map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())?,
        );
        for text in ["中文🙂 line\r\n".repeat(120), String::new()] {
            let fresh = last.capture.as_ref().ok_or("missing capture")?;
            let observed = ObservedWindow::from_capture(fresh);
            let element = fresh
                .elements
                .iter()
                .find(|element| element.role == "edit")
                .ok_or("missing edit element")?;
            let input: ControlArgs = serde_json::from_value(serde_json::json!({"action":"set_value", "delivery":"background", "observation_id":uuid::Uuid::new_v4().to_string(), "window_id":target.id,"element_id":element.id,"text":text})).map_err(|e| e.to_string())?;
            validate_control_args(&input, ControlAction::SetValue).map_err(|e| e.to_string())?;
            let foreground = unsafe { GetForegroundWindow() };
            last = platform::control_window(
                ControlAction::SetValue,
                &input,
                &observed,
                CaptureOptions::from_control(&input).map_err(|e| e.to_string())?,
                &ControlCommitTracker::default(),
            )
            .map_err(|e| format!("{e:?}"))?;
            let length =
                unsafe { SendMessageW(edit, 0x000e, Some(WPARAM(0)), Some(LPARAM(0))) }.0 as usize;
            let mut value = vec![0_u16; length + 1];
            let len = unsafe {
                SendMessageW(
                    edit,
                    0x000d,
                    Some(WPARAM(value.len())),
                    Some(LPARAM(value.as_mut_ptr() as isize)),
                )
            }
            .0 as usize;
            if String::from_utf16_lossy(&value[..len]) != text {
                return Err("background value input did not preserve the exact document".into());
            }
            if verify_semantic_state {
                let observed = last.capture.as_ref().ok_or_else(|| {
                    format!("missing semantic recapture: {:?}", last.observation_error)
                })?;
                let model_view: serde_json::Value =
                    serde_json::from_str(&semantic_observation_for_llm("updated", observed))
                        .map_err(|error| error.to_string())?;
                let value = model_view["elements"]
                    .as_array()
                    .ok_or("missing elements")?
                    .iter()
                    .find(|element| {
                        element["role"] == "edit"
                            && element["password"] != true
                            && element["state"]["readOnly"] != true
                    })
                    .and_then(|element| element.pointer("/state/value"))
                    .ok_or("Agent-visible post-action observation omitted the edited value")?;
                let visible = value["text"].as_str().ok_or("missing visible value")?;
                if !text.starts_with(visible)
                    || value["totalCharacters"].as_u64() != Some(text.chars().count() as u64)
                    || value["truncated"].as_bool() != Some(visible != text)
                    || visible.chars().count() > 1024
                {
                    return Err(
                        "Agent-visible value readback lost bounded Unicode or truncation evidence"
                            .into(),
                    );
                }
            }
            if unsafe { GetForegroundWindow() } != foreground
                && unsafe { GetForegroundWindow() } == hwnd
            {
                return Err(format!("background edit changed foreground focus: before={foreground:?}, after={:?}, target={}", unsafe { GetForegroundWindow() }, target.id));
            }
        }
        let fresh = last.capture.as_ref().ok_or("missing capture")?;
        let observed = ObservedWindow::from_capture(fresh);
        let element = fresh
            .elements
            .iter()
            .find(|element| element.role == "checkbox")
            .ok_or("missing checkbox")?;
        let click: ControlArgs = serde_json::from_value(serde_json::json!({"action":"click", "delivery":"background", "observation_id":uuid::Uuid::new_v4().to_string(), "window_id":target.id,"element_id":element.id})).map_err(|e| e.to_string())?;
        let foreground = unsafe { GetForegroundWindow() };
        if foreground == hwnd {
            return Err("background checkbox fixture was already foreground before input; background focus preservation was not tested".into());
        }
        last = platform::control_window(
            ControlAction::Click,
            &click,
            &observed,
            CaptureOptions::from_control(&click).map_err(|e| e.to_string())?,
            &ControlCommitTracker::default(),
        )
        .map_err(|e| format!("{e:?}"))?;
        eprintln!(
            "Checkbox execution: route={}, delivery={}, before={foreground:?}, after={:?}, target={}",
            last.route, last.delivery, unsafe { GetForegroundWindow() }, target.id
        );
        // BM_GETCHECK: verify the native checkbox, not just the tool receipt.
        if unsafe { SendMessageW(checkbox, 0x00f0, Some(WPARAM(0)), Some(LPARAM(0))) }.0 != 1 {
            return Err("background click did not toggle the checkbox".into());
        }
        let business_label = unsafe { GetDlgItem(Some(hwnd), 102) }
            .map_err(|error| format!("missing checkbox business label: {error}"))?;
        let mut business_text = [0_u16; 256];
        let business_length = unsafe {
            SendMessageW(
                business_label,
                0x000d,
                Some(WPARAM(business_text.len())),
                Some(LPARAM(business_text.as_mut_ptr() as isize)),
            )
        }
        .0 as usize;
        let business_text = String::from_utf16_lossy(&business_text[..business_length]);
        if business_text != "Checkbox business event: 1, state on" {
            return Err(format!("checkbox did not deliver exactly one business notification with the new state: {business_text}"));
        }
        if verify_semantic_state {
            let observed = last.capture.as_ref().ok_or_else(|| {
                format!("missing checkbox recapture: {:?}", last.observation_error)
            })?;
            if !semantic_observation_for_llm("toggled", observed)
                .contains("Checkbox business event: 1, state on")
            {
                return Err(
                    "Agent-visible observation omitted the actual checkbox business result".into(),
                );
            }
            let model_view: serde_json::Value =
                serde_json::from_str(&semantic_observation_for_llm("toggled", observed))
                    .map_err(|error| error.to_string())?;
            if !model_view["elements"]
                .as_array()
                .ok_or("missing elements")?
                .iter()
                .any(|element| {
                    element["role"] == "checkbox" && element["state"]["toggleState"] == "on"
                })
            {
                return Err("Agent-visible checkbox state did not acknowledge the action".into());
            }
            if !last.state_changed || last.effect != "observed_change" {
                return Err("verified checkbox change was reported as unverified delivery".into());
            }
        }
        if unsafe { GetForegroundWindow() } != foreground
            && unsafe { GetForegroundWindow() } == hwnd
        {
            return Err(format!("background click changed foreground focus: route={}, delivery={}, before={foreground:?}, after={:?}, target={}", last.route, last.delivery, unsafe { GetForegroundWindow() }, target.id));
        }
        let mut after = POINT::default();
        unsafe { GetCursorPos(&mut after) }.map_err(|e| e.to_string())?;
        if initial_input != input_tick() || initial_input.is_none() {
            eprintln!("Native value/checkbox effects verified; pointer preservation was not assessed because user input occurred or input history was unavailable.");
        } else if (after.x, after.y) != (cursor.x, cursor.y) {
            return Err("background controls moved the pointer".into());
        }
        if !background_only && !verify_closure {
            activate_isolated_window(&target, child.id(), false)?;
            let fresh = platform::capture_window(
                &target,
                CaptureOptions::from_control(&args).map_err(|error| error.to_string())?,
            )
            .map_err(|error| error.to_string())?;
            let element = fresh
                .elements
                .iter()
                .find(|element| element.role == "checkbox")
                .ok_or("missing checkbox coordinate target")?;
            let observed = ObservedWindow::from_capture(&fresh);
            let click: ControlArgs = serde_json::from_value(serde_json::json!({
                "action":"click", "delivery":"foreground", "observation_id":uuid::Uuid::new_v4().to_string(),
                "window_id":target.id, "coordinate_space":"captured_image_pixels",
                "point": [element.bounds.x + (element.bounds.width / 2) as i32,
                    element.bounds.y + (element.bounds.height / 2) as i32],
            })).map_err(|error| error.to_string())?;
            let sampling = Arc::new(AtomicBool::new(true));
            let sampler_flag = Arc::clone(&sampling);
            let sampler = std::thread::spawn(move || {
                let mut points = Vec::new();
                while sampler_flag.load(AtomicOrdering::Acquire) {
                    if let Ok(point) = platform::cursor_position() {
                        if points.last() != Some(&point) {
                            points.push(point);
                        }
                    }
                    std::thread::sleep(Duration::from_millis(4));
                }
                points
            });
            if verify_hover_change {
                unsafe {
                    SendMessageW(
                        hwnd,
                        windows::Win32::UI::WindowsAndMessaging::WM_APP + 99,
                        Some(WPARAM(0)),
                        Some(LPARAM(0)),
                    )
                };
            }
            let click_tracker = ControlCommitTracker {
                mode: if verify_hover_change {
                    ComputerUseMode::Fast
                } else {
                    ComputerUseMode::Standard
                },
                ..Default::default()
            };
            if !verify_hover_change {
                let painted = unsafe {
                    SendMessageW(
                        hwnd,
                        windows::Win32::UI::WindowsAndMessaging::WM_APP + 97,
                        None,
                        None,
                    )
                };
                if painted.0 == 0 {
                    return Err("could not repaint the distant fixture panel".into());
                }
                let changed =
                    platform::capture_window(&fresh.snapshot, CaptureOptions::pixels_only())
                        .map_err(|error| error.to_string())?;
                if screenshot_signatures_match(&fresh.signature, &changed.signature) {
                    return Err("fixture repaint must materially change the whole window".into());
                }
                // The unchanged checkbox is still clickable below, but a drag
                // to the repainted panel must fail before any button press.
                let bounds = element.screen_bounds;
                let source = (
                    bounds.x + (bounds.width / 2) as i32,
                    bounds.y + (bounds.height / 2) as i32,
                );
                let panel = (
                    target.x + (target.width / 2) as i32,
                    target.y + (target.height / 2) as i32,
                );
                if platform::ensure_target_patches_fresh(&observed, &target, [source, panel])
                    .is_ok()
                {
                    return Err("a stale drag destination passed the paired frame check".into());
                }
            }
            let clicked = platform::control_window(
                ControlAction::Click,
                &click,
                &observed,
                CaptureOptions::from_control(&click).map_err(|error| error.to_string())?,
                &click_tracker,
            );
            sampling.store(false, AtomicOrdering::Release);
            let trajectory = sampler.join().map_err(|_| "pointer sampler failed")?;
            if verify_hover_change {
                let failure = match clicked {
                    Err(failure) => failure,
                    Ok(_) => return Err("a hover-replaced coordinate target was clicked".into()),
                };
                if failure.pre_commit_kind != Some(PreCommitFailureKind::ObservationStale)
                    || failure.phase != ControlFailurePhase::EffectMayHaveOccurred
                    || failure.interaction(&click_tracker.interaction).delivery
                        != crate::observed_interaction::InputDelivery::InputSent
                    || unsafe { SendMessageW(checkbox, 0x00f0, Some(WPARAM(0)), Some(LPARAM(0))) }.0
                        != 1
                {
                    return Err(format!("hover guard did not retain the original control and uncertain pointer effect: {failure:?}"));
                }
                eprintln!("Same-window hover replacement was rejected after movement without sending a click");
                return Ok((target.id, last));
            }
            last = clicked.map_err(|error| format!("coordinate click failed: {error:?}"))?;
            if last.interaction(&click_tracker.interaction).delivery
                != crate::observed_interaction::InputDelivery::InputSent
            {
                return Err("successful coordinate input was not retained in the receipt".into());
            }
            if trajectory.len() < 4 {
                return Err(format!(
                    "physical pointer jumped instead of moving through frames: {trajectory:?}"
                ));
            }
            if unsafe { SendMessageW(checkbox, 0x00f0, Some(WPARAM(0)), Some(LPARAM(0))) }.0 != 0 {
                return Err(
                    "captured-image coordinate click did not toggle the checkbox off".into(),
                );
            }
            eprintln!("Physical coordinate click verified against {}x{} screenshot and {}x{} visible bounds with {} distinct cursor positions", fresh.native_image_width, fresh.native_image_height, fresh.snapshot.width, fresh.snapshot.height, trajectory.len());
        }
        if verify_closure {
            activate_isolated_window(&target, child.id(), false)?;
            let fresh = last.capture.as_ref().ok_or("missing pre-close capture")?;
            let observed = ObservedWindow::from_capture(fresh);
            let close: ControlArgs = serde_json::from_value(serde_json::json!({
                "action":"key", "observation_id":"isolated-helper-close",
                "window_id":target.id, "key_sequence":"alt+f4",
            }))
            .map_err(|error| error.to_string())?;
            last = platform::control_window(
                ControlAction::Key,
                &close,
                &observed,
                CaptureOptions::from_control(&close).map_err(|error| error.to_string())?,
                &ControlCommitTracker::default(),
            )
            .map_err(|error| format!("{error:?}"))?;
            if !last.window_closed || last.capture.is_some() || last.effect != "window_closed" {
                return Err(
                    "closing the isolated window did not produce verified terminal state".into(),
                );
            }
        }
        Ok((target.id, last))
    })();

    if let Some(original) =
        original_cursor.filter(|_| fixture_owns(unsafe { GetForegroundWindow() }, child.id()))
    {
        let _ = unsafe { SetCursorPos(original.x, original.y) };
    }
    if let Ok((window_id, _)) = &result {
        let handle = HWND(*window_id as usize as *mut _);
        if fixture_owns(handle, child.id()) {
            let _ = unsafe { PostMessageW(Some(handle), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        }
    }
    let exit_deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < exit_deadline {
        if child.try_wait().ok().flatten().is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    if child.try_wait().ok().flatten().is_none() {
        let _ = child.kill();
        let _ = child.wait();
    }
    let (_, outcome) = result.expect("capture-control-recapture must succeed");
    assert!(outcome.target_verified);
    if verify_closure {
        assert!(outcome.window_closed);
        assert!(outcome.capture.is_none());
    } else {
        assert!(outcome.capture.is_some());
        assert!(outcome.verification.sampled_frames > 0);
    }
}

#[cfg(all(target_os = "windows", feature = "desktop-control"))]
#[test]
#[ignore = "requires an interactive Windows desktop"]
fn windows_window_capture_smoke_test() {
    let screen =
        super::monitors::capture_desktop().expect("read visible desktop without changing focus");
    assert!(screen.monitors > 0);
    assert_eq!(
        image::load_from_memory(&screen.jpeg).unwrap().width(),
        screen.width as u32
    );
    drop(screen);
    let windows = platform::list_windows().expect("enumerate Windows windows");
    let target = windows
        .into_iter()
        .find(|window| !window.minimized)
        .expect("at least one non-minimized capturable window");
    let capture = platform::capture_window(
        &target,
        CaptureOptions {
            detail_region: None,
            text_context: None,
            include_elements: true,
            max_elements: 120,
            mode: CaptureMode::SetOfMarks,
        },
    )
    .expect("capture Windows window");
    assert!(!capture.png.is_empty());
    assert!(capture.image_width > 0);
    assert!(capture.image_height > 0);
    assert!(capture.semantic_error.is_none());
    assert!(capture.annotated_png.is_some());
}

#[cfg(all(target_os = "windows", feature = "desktop-control"))]
#[test]
#[ignore = "requires an interactive Windows desktop; observes an isolated window from the host executable"]
fn windows_host_window_observation_smoke_test() {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    let title = format!("Nexa Host Observation {}", uuid::Uuid::new_v4().simple());
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--ignored",
            "--exact",
            "tools::computer_use_tool::tests::windows_computer_control_helper_window",
            "--nocapture",
        ])
        .env("NEXA_COMPUTER_USE_HELPER", "1")
        .env("NEXA_COMPUTER_USE_HELPER_TITLE", &title)
        .env("NEXA_COMPUTER_USE_HELPER_BACKGROUND", "1")
        .creation_flags(0x08000000)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("launch host executable fixture");
    let result = (|| -> Result<(), String> {
        let deadline = Instant::now() + Duration::from_secs(8);
        let target = loop {
            if let Some(target) = platform::list_windows()
                .map_err(|e| e.to_string())?
                .into_iter()
                .find(|window| window.title == title)
            {
                break target;
            }
            if Instant::now() >= deadline {
                return Err("host window was filtered out of observation".into());
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        if !target.observation_only {
            return Err("host window was not marked observation-only".into());
        }
        let capture = platform::capture_window(
            &target,
            CaptureOptions {
                detail_region: None,
                text_context: None,
                include_elements: true,
                max_elements: 120,
                mode: CaptureMode::SetOfMarks,
            },
        )
        .map_err(|e| e.to_string())?;
        let frame = image::load_from_memory(&capture.png).map_err(|e| e.to_string())?;
        if frame.width() == 0 || frame.height() == 0 {
            return Err("host screenshot is empty".into());
        }
        if capture.semantic_error.is_some() || capture.elements.is_empty() {
            return Err(format!(
                "host UI Automation unavailable: {:?}",
                capture.semantic_error
            ));
        }
        let mut observed = wait_observed_fixture();
        observed.snapshot = capture.snapshot;
        // Native access must recompute host identity even if a stale or forged
        // snapshot claims the surface accepts input.
        observed.snapshot.observation_only = false;
        let args: ControlArgs = serde_json::from_value(serde_json::json!({"action":"focus_window","window_id":target.id,"observation_id":"host"})).unwrap();
        let tracker = ControlCommitTracker::default();
        let error = platform::control_window(
            ControlAction::FocusWindow,
            &args,
            &observed,
            CaptureOptions::pixels_only(),
            &tracker,
        )
        .expect_err("observing the host must not authorize input to its approval controls");
        if error.phase != ControlFailurePhase::PreCommit
            || error.pre_commit_kind != Some(PreCommitFailureKind::TargetUnavailable)
            || error.observation_consumed
            || tracker.interaction.effect_may_have_occurred()
        {
            return Err(format!("unexpected control rejection: {error:?}"));
        }
        Ok(())
    })();
    let _ = child.kill();
    let _ = child.wait();
    result.expect("host observation contract");
}

#[test]
fn delayed_target_survives_other_conversation_churn_but_still_enforces_single_use() {
    let conversation = format!("delayed-{}", uuid::Uuid::new_v4());
    let noisy = format!("busy-{}", uuid::Uuid::new_v4());
    let mut fixture = wait_observed_fixture();
    fixture.snapshot.id = 0x98765;
    fixture.snapshot.input_epoch = super::super::computer_input::window_epoch(fixture.snapshot.id);
    let token = remember_observation(Some(&conversation), vec![fixture.clone()]).unwrap();
    observation_store()
        .lock()
        .unwrap()
        .iter_mut()
        .find(|record| record.id == token)
        .unwrap()
        .created_at = Instant::now() - Duration::from_secs(600);
    for _ in 0..MAX_OBSERVATIONS + 1 {
        remember_observation(Some(&noisy), vec![fixture.clone()]).unwrap();
    }
    assert!(observed_window(Some(&conversation), &token, fixture.snapshot.id).is_ok());
    assert!(observed_window_for_approval(Some(&conversation), &token, fixture.snapshot.id).is_ok());
    assert!(claim_observed_window(Some(&noisy), &token, fixture.snapshot.id).is_err());
    assert!(claim_observed_window(Some(&conversation), &token, fixture.snapshot.id).is_ok());
    assert!(claim_observed_window(Some(&conversation), &token, fixture.snapshot.id).is_err());
}
