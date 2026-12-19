use std::time::Duration;

use super::{ActivityEventKind, ActivityRuntime, ActivitySpec, ActivityState, ActivitySurface};
use crate::db::Database;

#[test]
fn action_receipts_can_distinguish_persistent_from_ephemeral_runtimes() {
    assert!(!ActivityRuntime::new().is_persistent());
    let persistent = ActivityRuntime::with_database(Database::open_memory().unwrap()).unwrap();
    assert!(persistent.is_persistent());
}

#[tokio::test]
async fn tool_dispatch_scopes_share_the_journal_without_replacing_adapter_sessions() {
    let runtime = ActivityRuntime::new();
    let first = runtime.for_tool_dispatch("dispatch-one".into());
    let second = first.for_tool_dispatch("dispatch-two".into());
    for (scoped, expected) in [(&first, "dispatch-one"), (&second, "dispatch-two")] {
        let record = scoped
            .start(
                ActivitySpec::new(ActivitySurface::Browser, "browser_session")
                    .with_session_id("same-browser-session"),
            )
            .unwrap();
        let observed = runtime
            .observe(&record.activity_id, 0, Duration::ZERO)
            .await
            .unwrap();
        assert_eq!(
            observed.record.session_id.as_deref(),
            Some("same-browser-session")
        );
        assert_eq!(
            observed.events[0].payload["sessionId"],
            "same-browser-session"
        );
        assert_eq!(observed.events[0].payload["toolDispatchId"], expected);
    }
    let unscoped = runtime
        .start(ActivitySpec::new(ActivitySurface::Process, "run_shell"))
        .unwrap();
    assert!(runtime
        .observe(&unscoped.activity_id, 0, Duration::ZERO)
        .await
        .unwrap()
        .events[0]
        .payload["toolDispatchId"]
        .is_null());
}

#[tokio::test]
async fn malformed_history_is_quarantined_without_disabling_new_durable_activities() {
    let db = Database::open_memory().unwrap();
    let runtime = ActivityRuntime::with_database(db.clone()).unwrap();
    for id in ["healthy", "broken-record", "broken-event"] {
        runtime
            .start(ActivitySpec::new(ActivitySurface::Process, "run_shell").with_activity_id(id))
            .unwrap();
    }
    runtime
        .transition("healthy", ActivityState::Completed, serde_json::json!({}))
        .unwrap();
    drop(runtime);
    db.conn().execute("UPDATE activity_records SET record_json = '{broken' WHERE activity_id = 'broken-record'",[]).unwrap();
    db.conn()
        .execute(
            "UPDATE activity_events SET event_json = '{broken' WHERE activity_id = 'broken-event'",
            [],
        )
        .unwrap();
    let recovered = ActivityRuntime::with_database(db.clone()).unwrap();
    assert!(recovered.is_persistent());
    assert_eq!(
        recovered.get("healthy").unwrap().state,
        ActivityState::Completed
    );
    for id in ["broken-record", "broken-event"] {
        assert!(recovered
            .observe(id, 0, Duration::ZERO)
            .await
            .unwrap_err()
            .to_string()
            .contains("unreadable"));
        assert!(recovered
            .start(ActivitySpec::new(ActivitySurface::Process, "run_shell").with_activity_id(id))
            .is_err());
    }
    recovered
        .start(
            ActivitySpec::new(ActivitySurface::Process, "run_shell").with_activity_id("new-chat"),
        )
        .unwrap();
    recovered
        .transition(
            "new-chat",
            ActivityState::Completed,
            serde_json::json!({"receipt":"durable"}),
        )
        .unwrap();
    drop(recovered);
    let next = ActivityRuntime::with_database(db.clone()).unwrap();
    assert_eq!(
        next.get("new-chat").unwrap().state,
        ActivityState::Completed
    );
    assert_eq!(
        db.conn()
            .query_row(
                "SELECT record_json FROM activity_records WHERE activity_id = 'broken-record'",
                [],
                |row| row.get::<_, String>(0)
            )
            .unwrap(),
        "{broken"
    );
    assert_eq!(
        db.conn()
            .query_row(
                "SELECT event_json FROM activity_events WHERE activity_id = 'broken-event'",
                [],
                |row| row.get::<_, String>(0)
            )
            .unwrap(),
        "{broken"
    );
}

#[test]
fn mismatched_journal_identity_is_not_replayed_under_another_activity() {
    let db = Database::open_memory().unwrap();
    let runtime = ActivityRuntime::with_database(db.clone()).unwrap();
    for id in ["source", "target"] {
        runtime
            .start(ActivitySpec::new(ActivitySurface::Process, "run_shell").with_activity_id(id))
            .unwrap();
    }
    drop(runtime);
    db.conn().execute("UPDATE activity_events SET event_json = json_set(event_json, '$.activityId', 'target') WHERE activity_id = 'source'",[]).unwrap();
    let recovered = ActivityRuntime::with_database(db).unwrap();
    assert!(recovered.get("source").is_none());
    assert_eq!(
        recovered.get("target").unwrap().state,
        ActivityState::Orphaned
    );
    assert!(recovered
        .start(ActivitySpec::new(ActivitySurface::Process, "run_shell").with_activity_id("source"))
        .is_err());
}

#[test]
fn storage_failures_still_prevent_an_ephemeral_runtime_from_being_reported_as_durable() {
    let db = Database::open_memory().unwrap();
    db.conn().execute("DROP TABLE activity_events", []).unwrap();
    assert!(ActivityRuntime::with_database(db).is_err());
}

#[tokio::test]
async fn failed_journal_writes_roll_back_state_sequence_and_notifications_then_retry() {
    let db = Database::open_memory().unwrap();
    let runtime = ActivityRuntime::with_database(db.clone()).unwrap();
    let mut notifications = runtime.subscribe();
    let install_failure = || {
        db.conn().execute_batch(
        "CREATE TRIGGER reject_activity_event BEFORE INSERT ON activity_events BEGIN SELECT RAISE(FAIL, 'injected journal failure'); END;",
    ).unwrap()
    };
    install_failure();
    let spec = ActivitySpec::new(ActivitySurface::Process, "spawn_subagent")
        .with_activity_id("atomic-worker");
    assert!(runtime.start(spec.clone()).is_err());
    assert!(runtime.get("atomic-worker").is_none());
    assert_eq!(
        db.conn()
            .query_row("SELECT COUNT(*) FROM activity_records", [], |row| row
                .get::<_, u64>(0))
            .unwrap(),
        0
    );
    assert!(notifications.try_recv().is_err());

    db.conn()
        .execute_batch("DROP TRIGGER reject_activity_event;")
        .unwrap();
    let original = runtime.start(spec).unwrap();
    assert_eq!(notifications.try_recv().unwrap().seq, 1);
    install_failure();
    assert!(runtime
        .append(
            "atomic-worker",
            ActivityEventKind::Progress,
            serde_json::json!({"step": 1})
        )
        .is_err());
    assert!(runtime
        .transition(
            "atomic-worker",
            ActivityState::Completed,
            serde_json::json!({"result": "done"})
        )
        .is_err());
    assert_eq!(runtime.get("atomic-worker").unwrap(), original);
    assert_eq!(
        db.conn()
            .query_row(
                "SELECT record_json FROM activity_records WHERE activity_id = 'atomic-worker'",
                [],
                |row| row.get::<_, String>(0)
            )
            .unwrap(),
        serde_json::to_string(&original).unwrap()
    );
    assert_eq!(
        db.conn()
            .query_row(
                "SELECT COUNT(*) FROM activity_events WHERE activity_id = 'atomic-worker'",
                [],
                |row| row.get::<_, u64>(0)
            )
            .unwrap(),
        1
    );
    assert!(runtime
        .observe("atomic-worker", 1, Duration::ZERO)
        .await
        .unwrap()
        .events
        .is_empty());
    assert!(notifications.try_recv().is_err());

    db.conn()
        .execute_batch("DROP TRIGGER reject_activity_event;")
        .unwrap();
    assert_eq!(
        runtime
            .append(
                "atomic-worker",
                ActivityEventKind::Progress,
                serde_json::json!({"step": 1})
            )
            .unwrap()
            .seq,
        2
    );
    assert_eq!(
        runtime
            .transition(
                "atomic-worker",
                ActivityState::Completed,
                serde_json::json!({"result": "done"})
            )
            .unwrap()
            .seq,
        3
    );
    assert_eq!(notifications.try_recv().unwrap().seq, 2);
    assert_eq!(notifications.try_recv().unwrap().seq, 3);
    let restored = ActivityRuntime::with_database(db).unwrap();
    assert_eq!(
        restored.get("atomic-worker").unwrap().state,
        ActivityState::Completed
    );
    assert_eq!(
        restored
            .observe("atomic-worker", 0, Duration::ZERO)
            .await
            .unwrap()
            .events
            .iter()
            .map(|event| event.seq)
            .collect::<Vec<_>>(),
        [1, 2, 3]
    );
}

#[tokio::test]
async fn activity_journal_uses_strictly_increasing_incremental_cursors() {
    let runtime = ActivityRuntime::new();
    let activity = runtime
        .start(
            ActivitySpec::new(ActivitySurface::Process, "run_shell")
                .with_conversation_id("conversation-1")
                .with_task_run_id("run-1"),
        )
        .expect("start activity");

    runtime
        .append(
            &activity.activity_id,
            ActivityEventKind::StdoutChunk,
            serde_json::json!({ "data": "first" }),
        )
        .expect("append first chunk");
    let first = runtime
        .observe(&activity.activity_id, 0, Duration::ZERO)
        .await
        .expect("observe first delta");
    assert_eq!(
        first
            .events
            .iter()
            .map(|event| event.seq)
            .collect::<Vec<_>>(),
        vec![1, 2]
    );

    runtime
        .append(
            &activity.activity_id,
            ActivityEventKind::StderrChunk,
            serde_json::json!({ "data": "second" }),
        )
        .expect("append second chunk");
    let second = runtime
        .observe(&activity.activity_id, first.cursor, Duration::ZERO)
        .await
        .expect("observe second delta");
    assert_eq!(second.events.len(), 1);
    assert_eq!(second.events[0].seq, 3);
    assert_eq!(second.cursor, 3);
}

#[tokio::test]
async fn activity_observe_wakes_when_a_decision_worthy_event_arrives() {
    let runtime = ActivityRuntime::new();
    let activity = runtime
        .start(ActivitySpec::new(ActivitySurface::Process, "run_shell"))
        .expect("start activity");
    let cursor = activity.last_event_seq;
    let observer = runtime.clone();
    let activity_id = activity.activity_id.clone();
    let waiting = tokio::spawn(async move {
        observer
            .observe(&activity_id, cursor, Duration::from_secs(10))
            .await
            .expect("observe activity")
    });
    let observer = runtime.clone();
    let activity_id = activity.activity_id.clone();
    let terminal =
        tokio::spawn(async move { observer.wait_for_terminal_state(&activity_id).await });

    tokio::task::yield_now().await;
    runtime
        .transition(
            &activity.activity_id,
            ActivityState::Completed,
            serde_json::json!({ "exitCode": 0 }),
        )
        .expect("complete activity");

    let observed = tokio::time::timeout(Duration::from_millis(500), waiting)
        .await
        .expect("observer should wake promptly")
        .expect("observer task");
    assert_eq!(observed.record.state, ActivityState::Completed);
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(1), terminal)
            .await
            .unwrap()
            .unwrap(),
        Some(ActivityState::Completed)
    );
    assert_eq!(
        runtime.wait_for_terminal_state(&activity.activity_id).await,
        Some(ActivityState::Completed)
    );
    assert!(observed
        .events
        .iter()
        .any(|event| event.kind == ActivityEventKind::Completed));
}

#[tokio::test]
async fn activity_observe_clamps_long_waits_to_a_short_quantum() {
    let runtime = ActivityRuntime::new();
    let activity = runtime
        .start(ActivitySpec::new(
            ActivitySurface::Browser,
            "browser_session",
        ))
        .expect("start activity");
    let started = std::time::Instant::now();

    let observed = runtime
        .observe(
            &activity.activity_id,
            activity.last_event_seq,
            Duration::from_secs(30),
        )
        .await
        .expect("observe activity");

    assert_eq!(observed.record.state, ActivityState::Running);
    assert!(started.elapsed() < Duration::from_secs(4));
}

#[tokio::test]
async fn persisted_unfinished_activities_recover_as_orphaned() {
    let db = Database::open_memory().expect("database");
    let runtime = ActivityRuntime::with_database(db.clone()).expect("activity runtime");
    let activity = runtime
        .start(
            ActivitySpec::new(ActivitySurface::Terminal, "terminal_session")
                .with_session_id("terminal-1"),
        )
        .expect("start activity");
    drop(runtime);

    let recovered = ActivityRuntime::with_database(db).expect("recover activity runtime");
    let observed = recovered
        .observe(&activity.activity_id, 0, Duration::ZERO)
        .await
        .expect("observe recovered activity");

    assert_eq!(observed.record.state, ActivityState::Orphaned);
    assert!(observed
        .events
        .iter()
        .any(|event| event.kind == ActivityEventKind::StateChanged));
}

#[tokio::test]
async fn file_backed_runtime_is_shared_while_live_activities_are_owned() {
    let dir = tempfile::tempdir().expect("tempdir");
    let db = Database::new(dir.path().join("activity.db")).expect("database");
    let owner = ActivityRuntime::with_database(db.clone()).expect("activity runtime");
    let activity = owner
        .start(ActivitySpec::new(ActivitySurface::Process, "run_shell"))
        .expect("start activity");

    let next_turn = ActivityRuntime::with_database(db).expect("reuse activity runtime");
    let observed = next_turn
        .observe(&activity.activity_id, 0, Duration::ZERO)
        .await
        .expect("observe live activity");

    assert_eq!(observed.record.state, ActivityState::Running);
}

#[tokio::test]
async fn subscribers_receive_activity_events_as_they_are_appended() {
    let runtime = ActivityRuntime::new();
    let mut events = runtime.subscribe();
    let record = runtime
        .start(ActivitySpec::new(ActivitySurface::Process, "run_shell"))
        .unwrap();
    runtime
        .append(
            &record.activity_id,
            ActivityEventKind::StdoutChunk,
            serde_json::json!({ "data": "hello" }),
        )
        .unwrap();

    let started = events.recv().await.unwrap();
    let stdout = events.recv().await.unwrap();
    assert_eq!(started.seq, 1);
    assert_eq!(stdout.seq, 2);
    assert_eq!(stdout.kind, ActivityEventKind::StdoutChunk);
}

#[tokio::test]
async fn activity_journal_bounds_replay_without_resetting_the_cursor() {
    let runtime = ActivityRuntime::new();
    let record = runtime
        .start(ActivitySpec::new(ActivitySurface::Process, "run_shell"))
        .expect("start activity");
    for index in 0..2_055 {
        runtime
            .append(
                &record.activity_id,
                ActivityEventKind::StdoutChunk,
                serde_json::json!({ "data": index.to_string() }),
            )
            .expect("append output");
    }

    let observed = runtime
        .observe(&record.activity_id, 0, Duration::ZERO)
        .await
        .expect("observe bounded replay");
    assert_eq!(observed.events.len(), 2_048);
    assert_eq!(observed.cursor, 2_056);
    assert_eq!(observed.events.first().map(|event| event.seq), Some(9));
    runtime
        .transition(
            &record.activity_id,
            ActivityState::Completed,
            serde_json::json!({}),
        )
        .unwrap();
    let tail = runtime
        .wait_for_completion(&record.activity_id, 2_055, Duration::ZERO)
        .await
        .unwrap();
    assert_eq!(tail.events.len(), 2);
    assert_eq!(tail.events[0].seq, 2_056);
    assert_eq!(tail.events[1].kind, ActivityEventKind::Completed);
    assert!(!tail.timed_out);
}

#[tokio::test]
async fn completed_journals_release_their_buffers_and_replay_only_the_requested_tail() {
    let db = Database::open_memory().unwrap();
    let runtime = ActivityRuntime::with_database(db.clone()).unwrap();
    let spec = ActivitySpec::new(ActivitySurface::Process, "run_shell")
        .with_activity_id("build")
        .with_turn_id("turn");
    runtime.start(spec.clone()).unwrap();
    runtime
        .append(
            "build",
            ActivityEventKind::StdoutChunk,
            serde_json::json!({"data":"ok"}),
        )
        .unwrap();
    assert!(runtime.resident_events() > 0);
    runtime
        .transition(
            "build",
            ActivityState::Completed,
            serde_json::json!({"code":0}),
        )
        .unwrap();
    assert_eq!(runtime.resident_events(), 0);
    drop(runtime);
    let recovered = ActivityRuntime::with_database(db.clone()).unwrap();
    assert_eq!(recovered.resident_events(), 0);
    assert!(recovered.start(spec).is_err());
    assert!(recovered.turn_headers("other").is_empty());
    assert_eq!(recovered.turn_headers("turn")[0].activity_id, "build");
    let tail = recovered
        .wait_for_completion("build", 1, Duration::ZERO)
        .await
        .unwrap();
    assert_eq!(tail.cursor, 3);
    assert_eq!(tail.events.len(), 2);
    assert_eq!(tail.events[0].payload["data"], "ok");
    assert_eq!(tail.events[1].kind, ActivityEventKind::Completed);
    assert!(!tail.timed_out);
    assert_eq!(recovered.resident_events(), 0);
    assert!(recovered
        .observe("build", u64::MAX, Duration::ZERO)
        .await
        .unwrap()
        .events
        .is_empty());
    drop(recovered);
    db.conn()
        .execute(
            "UPDATE activity_events SET event_json = '{bad' WHERE activity_id='build' AND seq=2",
            [],
        )
        .unwrap();
    let damaged = ActivityRuntime::with_database(db).unwrap();
    assert!(damaged.get("build").is_none());
    assert!(damaged.list().is_empty());
    assert_eq!(damaged.turn_headers("turn").len(), 1);
    assert!(damaged
        .observe("build", 2, Duration::ZERO)
        .await
        .unwrap_err()
        .to_string()
        .contains("unreadable"));
}
