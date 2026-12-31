//! Durable, ordered publication for one Agent Run's Run Events.

use std::borrow::Cow;
use std::collections::HashMap;
use std::fs::File;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::Duration;

use rusqlite::{OptionalExtension, TransactionBehavior};

use crate::agent::CancellationToken;
use crate::agent_run::{AgentRunEvent, AgentRunEventKind};
use crate::conversation::AgentTaskRun;
use crate::db::Database;
use crate::db_executor::DatabaseExecutor;
use crate::error::CoreError;
use crate::task_run::{AgentRunFailClosedOutcome, AgentTaskRuntime};
use crate::workflow_automation::TaskResumeCheckpoint;

const RUN_EVENT_OUTBOX_CAPACITY: usize = 512;
// Coalesce two display frames per write on a responsive host. If a writer
// slows down, back off to the original cadence instead of piling up writes.
const LIVE_JOURNAL_FLUSH_INTERVAL: Duration = Duration::from_millis(32);
fn journal_interval(commit_time: Duration) -> Duration {
    commit_time
        .saturating_mul(3)
        .clamp(LIVE_JOURNAL_FLUSH_INTERVAL, Duration::from_millis(100))
}
const LIVE_JOURNAL_MAX_BATCH: usize = 32;
const AGENT_STARTED_LABEL: &str = "Agent started";

/// Host delivery seam owned by the outbox. Durable events are delivered only
/// after commit; explicitly ephemeral live snapshots are sequenced and
/// delivered without entering the ledger.
pub trait AgentRunEventDelivery: Send + Sync + 'static {
    fn deliver_run_event(&self, conversation_id: &str, event: &AgentRunEvent);

    fn deliver_task_run_snapshot(&self, conversation_id: &str, snapshot: AgentTaskRun);
}

/// An outbox can retain events after its producer is cancelled. Never release
/// old fragments or previews after revocation; terminal identity still closes
/// the UI and a subsequent reload obtains the redacted durable conversation.
struct PrivacyEventDelivery {
    lease: crate::privacy::PrivacyLease,
    inner: Arc<dyn AgentRunEventDelivery>,
    stale_run: bool,
}

impl AgentRunEventDelivery for PrivacyEventDelivery {
    fn deliver_run_event(&self, conversation_id: &str, event: &AgentRunEvent) {
        self.lease.release(|revoked| {
            if !(revoked || self.stale_run) {
                self.inner.deliver_run_event(conversation_id, event);
            } else if event.closes_run() {
                let status = event.status.as_deref().unwrap_or("cancelled");
                let safe = if event.kind == AgentRunEventKind::Error {
                    AgentRunEvent::terminal_error(
                        &event.run_id,
                        Some(&event.turn_id),
                        event.event_seq,
                        "Privacy settings changed; earlier generated output was revoked",
                        status,
                        None,
                    )
                } else {
                    AgentRunEvent::terminal_status(
                        &event.run_id,
                        Some(&event.turn_id),
                        event.event_seq,
                        "Privacy settings changed; reload the redacted conversation",
                        status,
                        None,
                    )
                };
                self.inner.deliver_run_event(conversation_id, &safe);
            }
        });
    }
    fn deliver_task_run_snapshot(&self, conversation_id: &str, mut snapshot: AgentTaskRun) {
        self.lease.release(|revoked| {
            if revoked || self.stale_run {
                snapshot.summary = None;
                snapshot.error_message = None;
                snapshot.plan = None;
                snapshot.artifacts = None;
            }
            self.inner
                .deliver_task_run_snapshot(conversation_id, snapshot);
        });
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentRunEventOutboxCompletion {
    pub event_seq: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AgentRunEventOutboxFailure {
    #[error("Run Event persistence failed: {message}")]
    Persistence { message: String },
    #[error("Run Event outbox queue filled before another ordered event could be accepted")]
    QueueFull,
    #[error("Run Event outbox actor became unavailable before terminal commit")]
    ActorUnavailable,
}

impl AgentRunEventOutboxFailure {
    pub fn reason_code(&self) -> &'static str {
        match self {
            Self::Persistence { .. } => "run_event_persistence_failed",
            Self::QueueFull => "run_event_queue_saturated",
            Self::ActorUnavailable => "run_event_outbox_unavailable",
        }
    }
}

enum AgentRunEventOutboxCommand {
    Event(AgentRunEvent),
    PauseCheckpoint {
        turn_id: String,
        reason: String,
        response:
            tokio::sync::oneshot::Sender<Result<TaskResumeCheckpoint, AgentRunEventOutboxFailure>>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AgentRunEventSubmitError {
    #[error("Run Event outbox is already closed")]
    AlreadyClosed,
    #[error("Run Event producer is suspended at a resumable checkpoint boundary")]
    Suspended,
    #[error("Run Event producers must submit an unsequenced event, got {event_seq}")]
    SequencedEvent { event_seq: u64 },
    #[error("Run Event belongs to {actual_run_id}, expected {expected_run_id}")]
    RunMismatch {
        expected_run_id: String,
        actual_run_id: String,
    },
    #[error("durable Run Event submission cannot accept an ephemeral preview")]
    EphemeralEvent,
    #[error("Run Event contract is invalid: {message}")]
    InvalidEvent { message: String },
    #[error("Run Event outbox queue is full; retry when capacity is available")]
    QueueFull,
    #[error("Run Event outbox actor is unavailable")]
    ActorUnavailable,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum AgentRunEventOutboxOutcome {
    Open,
    TerminalCommitted(AgentRunEventOutboxCompletion),
    Failed(AgentRunEventOutboxFailure),
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum AgentRunEventOutboxDurability {
    Processed { through: u64, durable_head: u64 },
    Failed(AgentRunEventOutboxFailure),
}

/// Opens or reuses the single Run Event outbox for each Agent Run.
#[derive(Clone)]
pub struct AgentRunEventOutboxes {
    inner: Arc<AgentRunEventOutboxesInner>,
}

struct AgentRunEventOutboxesInner {
    database: DatabaseExecutor,
    delivery: Arc<dyn AgentRunEventDelivery>,
    active: tokio::sync::Mutex<HashMap<String, Weak<AgentRunEventOutbox>>>,
    // None records an unavailable lock so a later call cannot mistake an
    // already running process for a fresh startup.
    live_host: OnceLock<Option<File>>,
}

/// Result of reconciling incomplete Agent Runs before the host accepts new
/// launches. The Run Event ledger is authoritative; task and turn rows are
/// materialized projections of the selected durable boundary.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AgentRunStartupRecovery {
    pub restored_suspensions: usize,
    pub repaired_terminals: usize,
    pub cancelled_runs: usize,
}

#[derive(Debug, Default)]
struct StartupRecoveryPlan {
    recovery: AgentRunStartupRecovery,
    interrupted: Vec<(InterruptedRun, Interruption)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Interruption {
    Restart,
    QuestionUnavailable,
}

#[derive(Debug, Clone)]
struct InterruptedRun {
    conversation_id: String,
    turn_id: String,
    run_id: String,
}

#[derive(Debug)]
struct DurableRunBoundary {
    event_seq: u64,
    kind: String,
    phase: String,
    label: String,
    status: Option<String>,
}

impl AgentRunEventOutboxes {
    pub fn new(database: DatabaseExecutor, delivery: Arc<dyn AgentRunEventDelivery>) -> Self {
        Self {
            inner: Arc::new(AgentRunEventOutboxesInner {
                database,
                delivery,
                active: tokio::sync::Mutex::new(HashMap::new()),
                live_host: OnceLock::new(),
            }),
        }
    }

    pub async fn open(
        &self,
        conversation_id: &str,
        run_id: &str,
    ) -> Result<Arc<AgentRunEventOutbox>, CoreError> {
        let mut active = self.inner.active.lock().await;
        active.retain(|_, outbox| outbox.strong_count() > 0);
        if let Some(outbox) = active.get(run_id).and_then(Weak::upgrade) {
            if outbox.conversation_id != conversation_id {
                return Err(CoreError::InvalidInput(format!(
                    "Agent Run {run_id} belongs to a different conversation"
                )));
            }
            return Ok(outbox);
        }

        let durable_run_id = run_id.to_string();
        let (initial_sequence, already_closed) = self
            .inner
            .database
            .read_control(move |database| database.agent_run_event_head(&durable_run_id))
            .await?
            .value;
        let (sender, receiver) = tokio::sync::mpsc::channel(RUN_EVENT_OUTBOX_CAPACITY);
        let terminal_submitted = Arc::new(Mutex::new(already_closed));
        let cancellation = CancellationToken::new();
        let initial_outcome = if already_closed {
            AgentRunEventOutboxOutcome::TerminalCommitted(AgentRunEventOutboxCompletion {
                event_seq: initial_sequence,
            })
        } else {
            AgentRunEventOutboxOutcome::Open
        };
        let (completion_sender, completion) = tokio::sync::watch::channel(initial_outcome);
        let (durability_sender, durability) =
            tokio::sync::watch::channel(AgentRunEventOutboxDurability::Processed {
                through: initial_sequence,
                durable_head: initial_sequence,
            });
        let outbox = Arc::new(AgentRunEventOutbox {
            run_id: run_id.to_string(),
            conversation_id: conversation_id.to_string(),
            sender,
            terminal_submitted: Arc::clone(&terminal_submitted),
            submissions_paused: Arc::new(AtomicBool::new(false)),
            cancellation: cancellation.clone(),
            completion,
            accepted_high_water: Arc::new(AtomicU64::new(initial_sequence)),
            durability,
        });
        if already_closed {
            drop(receiver);
            drop(completion_sender);
            drop(durability_sender);
        } else {
            let lease_cancellation = cancellation.clone();
            let privacy_run_id = run_id.to_string();
            let (lease, run_revision) = self
                .inner
                .database
                .read_control(move |db| {
                    let lease = db.privacy_lease(&lease_cancellation)?;
                    let revision: String = db
                        .conn()
                        .query_row(
                            "SELECT privacy_revision FROM agent_task_runs WHERE id=?1",
                            [&privacy_run_id],
                            |row| row.get(0),
                        )
                        .optional()?
                        .unwrap_or_else(|| lease.policy.revision().to_owned());
                    Ok((lease, revision))
                })
                .await?
                .value;
            let stale_run = run_revision != lease.policy.revision();
            let delivery = Arc::new(PrivacyEventDelivery {
                lease,
                stale_run,
                inner: Arc::clone(&self.inner.delivery),
            });
            spawn_outbox_actor(
                AgentRunEventOutboxActorContext {
                    database: self.inner.database.clone(),
                    delivery,
                    conversation_id: conversation_id.to_string(),
                    run_id: run_id.to_string(),
                    _outbox_lifetime: Arc::clone(&outbox),
                    terminal_submitted,
                    cancellation,
                    completion: completion_sender,
                    durability: durability_sender,
                },
                initial_sequence,
                receiver,
            );
        }
        active.insert(run_id.to_string(), Arc::downgrade(&outbox));
        Ok(outbox)
    }

    /// Reconcile Agent Runs left between durable lifecycle boundaries by a
    /// previous app process.
    ///
    /// Resumable pauses are restored from the ledger when no later committed
    /// `Agent started` marker exists. Existing true terminals repair stale
    /// projections in place. Every other active run is closed through its Run
    /// Event outbox, and its turn converges only after the terminal barrier.
    pub async fn recover_after_restart(&self) -> Result<AgentRunStartupRecovery, CoreError> {
        self.recover_restart(false).await
    }

    /// Desktop chat may resume an interrupted, nonterminal run after explicit
    /// user action. Scheduled work and required user-input barriers keep their
    /// existing recovery policy. Never resurrect an already terminal run.
    pub async fn recover_after_restart_with_checkpoints(
        &self,
    ) -> Result<AgentRunStartupRecovery, CoreError> {
        self.recover_restart(true).await
    }

    async fn recover_restart(
        &self,
        checkpoint_chat: bool,
    ) -> Result<AgentRunStartupRecovery, CoreError> {
        let host = Arc::clone(&self.inner);
        let plan = self
            .inner
            .database
            .write_control(move |db| build_startup_recovery_plan(db, &host.live_host))
            .await?
            .value;
        let mut recovery = plan.recovery;

        for (interrupted, reason) in plan.interrupted {
            let outbox = self
                .open(&interrupted.conversation_id, &interrupted.run_id)
                .await?;
            if checkpoint_chat && reason == Interruption::Restart {
                let run_id = interrupted.run_id.clone();
                let can_checkpoint = self.inner.database.read(move |db| {
                    let run = db.get_agent_task_run(&run_id)?;
                    let conn = db.conn();
                    let scheduled: bool = conn.query_row(
                        "SELECT EXISTS(SELECT 1 FROM workflow_automation_runs WHERE task_run_id = ?1)
                         OR EXISTS(SELECT 1 FROM agent_task_runs t JOIN messages m ON m.id=t.user_message_id
                                   WHERE t.id=?1 AND json_valid(m.artifacts_json)
                                     AND json_type(m.artifacts_json,'$.phoneScheduledTools')='array')",
                        [&run_id], |row| row.get(0))?;
                    Ok(!scheduled && matches!(run.status.as_str(), "queued" | "running" | "waiting_approval")
                        && !Database::agent_run_has_unresolved_interactions_on_connection(&conn, &run_id)?)
                }).await?.value;
                if can_checkpoint {
                    outbox
                        .pause_with_checkpoint(
                            &interrupted.turn_id,
                            "user_stop_requires_action_reconciliation:app_restart_interrupted",
                        )
                        .await
                        .map_err(|error| CoreError::Internal(error.to_string()))?;
                    recovery.restored_suspensions += 1;
                    continue;
                }
            }
            let terminal = match reason {
                Interruption::Restart => AgentRunEvent::terminal_status(
                    &interrupted.run_id,
                    Some(&interrupted.turn_id),
                    0,
                    "Agent execution cancelled after app restart",
                    "cancelled",
                    Some(&serde_json::json!({
                        "reason": "app_restart_interrupted",
                    })),
                ),
                Interruption::QuestionUnavailable => AgentRunEvent::terminal_error(
                    &interrupted.run_id,
                    Some(&interrupted.turn_id),
                    0,
                    "The previous question failed or expired. Send a new message to continue.",
                    "failed",
                    Some(&serde_json::json!({"reason": "question_unavailable"})),
                ),
            };
            let submitted = match outbox.submit_wait(terminal).await {
                Ok(()) => true,
                Err(AgentRunEventSubmitError::AlreadyClosed) => false,
                Err(error) => {
                    return Err(CoreError::Internal(format!(
                        "Could not terminalize interrupted Agent Run {}: {error}",
                        interrupted.run_id
                    )))
                }
            };
            outbox.wait_for_terminal_commit().await.map_err(|error| {
                CoreError::Internal(format!(
                    "Interrupted Agent Run {} did not reach its durable terminal barrier: {error}",
                    interrupted.run_id
                ))
            })?;

            let run_id = interrupted.run_id.clone();
            self.inner
                .database
                .write_control(move |database| converge_terminal_projection(database, &run_id))
                .await?;
            if submitted {
                match reason {
                    Interruption::Restart => recovery.cancelled_runs += 1,
                    Interruption::QuestionUnavailable => recovery.repaired_terminals += 1,
                }
            }
        }

        Ok(recovery)
    }
}

// The caller's IMMEDIATE transaction serializes the exclusive probe and
// registration with other hosts and turn launches. A shared lock survives for
// each host's lifetime, including when the first of several windows exits.
fn register_agent_host(path: &std::path::Path) -> std::io::Result<(File, bool)> {
    let mut marker = path.canonicalize()?.into_os_string();
    marker.push(".agent-hosts");
    let file = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(marker)?;
    let first = match file.try_lock() {
        Ok(()) => {
            file.unlock()?;
            true
        }
        Err(std::fs::TryLockError::WouldBlock) => false,
        Err(error) => return Err(error.into()),
    };
    file.try_lock_shared()?;
    Ok((file, first))
}

fn build_startup_recovery_plan(
    database: &Database,
    live_host: &OnceLock<Option<File>>,
) -> Result<StartupRecoveryPlan, CoreError> {
    let mut connection = database.conn();
    crate::interaction::expire_due_requests(&mut connection)?;
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if let Some(path) = database.db_path() {
        if live_host.get().is_some() {
            return Ok(StartupRecoveryPlan::default());
        }
        let (file, first) = match register_agent_host(path) {
            Ok(registration) => registration,
            Err(error) => {
                let _ = live_host.set(None);
                tracing::warn!(%error, "Could not verify exclusive startup. Leaving agent runs intact");
                return Ok(StartupRecoveryPlan::default());
            }
        };
        if live_host.set(Some(file)).is_err() || !first {
            return Ok(StartupRecoveryPlan::default());
        }
    }
    Database::recover_pending_file_changes_on(&transaction)?;
    // A process exit can bypass a worker's drop guard. No such executor
    // survives startup. Keep its evidence and stop advertising it as live
    // work that would otherwise block Retry and workspace rewind forever.
    transaction.execute(
        "UPDATE agent_subtask_runs SET status='cancelled', phase='done',
             error_message=COALESCE(error_message, 'Worker interrupted by app restart. Verify prior actions before continuing.'),
             finished_at=COALESCE(finished_at, datetime('now')), updated_at=datetime('now')
         WHERE status IN ('queued','running','cancelling')",
        [],
    )?;
    let candidates = {
        let mut statement = transaction.prepare(
            "SELECT task.conversation_id, task.turn_id, task.id, task.status, turn.status
             FROM agent_task_runs task
             JOIN conversation_turns turn ON turn.id = task.turn_id
             WHERE task.status IN ('queued', 'running', 'waiting_approval', 'cancelling', 'awaiting_user_input')
                OR (task.status = 'paused' AND turn.status <> 'paused')
                OR (
                     task.status = 'paused'
                     AND EXISTS (
                       SELECT 1 FROM agent_run_events terminal
                       WHERE terminal.run_id = task.id
                         AND terminal.kind IN ('done', 'error')
                         AND NOT (
                              terminal.kind = 'done'
                              AND COALESCE(terminal.status, '') = 'paused'
                         )
                     )
                )
                OR (task.status = 'completed' AND turn.status <> 'success')
                OR (task.status IN ('failed', 'timed_out') AND turn.status <> 'error')
                OR (task.status = 'cancelled' AND turn.status <> 'cancelled')
             ORDER BY task.created_at ASC, task.id ASC",
        )?;
        let rows = statement
            .query_map([], |row| {
                Ok((
                    InterruptedRun {
                        conversation_id: row.get(0)?,
                        turn_id: row.get(1)?,
                        run_id: row.get(2)?,
                    },
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        rows
    };

    let mut recovery = AgentRunStartupRecovery::default();
    let mut interrupted = Vec::new();
    for (candidate, task_status, turn_status) in candidates {
        if let Some(terminal) = first_true_terminal(&transaction, &candidate.run_id)? {
            if materialize_terminal_boundary(&transaction, &candidate, &terminal)? {
                recovery.repaired_terminals += 1;
            }
            let task_status = terminal_projection(
                terminal.kind.as_str(),
                terminal.status.as_deref(),
                &terminal.label,
            )
            .0;
            converge_workflow_run_terminal(&transaction, &candidate.run_id, task_status)?;
            continue;
        }

        if is_terminal_task_status(&task_status) {
            materialize_turn_from_task_status(&transaction, &candidate.turn_id, &task_status)?;
            converge_workflow_run_terminal(&transaction, &candidate.run_id, &task_status)?;
            recovery.repaired_terminals += 1;
            continue;
        }

        if task_status == "awaiting_user_input" {
            if question_unavailable(&transaction, &candidate)? {
                interrupted.push((candidate, Interruption::QuestionUnavailable));
                continue;
            }
            if turn_status == "awaiting_user_input" {
                continue;
            }
        }
        if let Some(suspension) = latest_resumable_boundary(&transaction, &candidate.run_id)? {
            // Older stop flows durably marked the task as cancelling before
            // they had a canonical Run Event for that intent. Never let an
            // earlier suspension boundary undo that durable stop during an
            // upgrade restart.
            let resumption_invalidated = task_status == "cancelling"
                || transaction.query_row(
                    "SELECT EXISTS(
                    SELECT 1 FROM agent_run_events
                    WHERE run_id = ?1
                      AND event_seq > ?2
                      AND kind = 'status'
                      AND (
                           status = 'cancelling'
                           OR (
                                phase = 'routing'
                                AND status = 'running'
                                AND label = ?3
                           )
                      )
                 )",
                    rusqlite::params![&candidate.run_id, suspension.event_seq, AGENT_STARTED_LABEL],
                    |row| row.get(0),
                )?;
            if !resumption_invalidated {
                if suspension.phase == "awaiting_user_input"
                    && question_unavailable(&transaction, &candidate)?
                {
                    interrupted.push((candidate, Interruption::QuestionUnavailable));
                    continue;
                }
                materialize_suspension_boundary(&transaction, &candidate, &suspension)?;
                recovery.restored_suspensions += 1;
                continue;
            }
        }

        interrupted.push((candidate, Interruption::Restart));
    }

    transaction.commit()?;
    Ok(StartupRecoveryPlan {
        recovery,
        interrupted,
    })
}

fn question_unavailable(
    connection: &rusqlite::Connection,
    run: &InterruptedRun,
) -> Result<bool, CoreError> {
    crate::interaction::question_unavailable(
        connection,
        &run.conversation_id,
        &run.turn_id,
        &run.run_id,
    )
}

fn first_true_terminal(
    connection: &rusqlite::Connection,
    run_id: &str,
) -> Result<Option<DurableRunBoundary>, CoreError> {
    connection
        .query_row(
            "SELECT event_seq, kind, phase, label, status
             FROM agent_run_events
             WHERE run_id = ?1
               AND kind IN ('done', 'error')
               AND NOT (kind = 'done' AND COALESCE(status, '') = 'paused')
             ORDER BY event_seq ASC
             LIMIT 1",
            [run_id],
            durable_boundary_from_row,
        )
        .optional()
        .map_err(CoreError::Database)
}

fn latest_resumable_boundary(
    connection: &rusqlite::Connection,
    run_id: &str,
) -> Result<Option<DurableRunBoundary>, CoreError> {
    connection
        .query_row(
            "SELECT event_seq, kind, phase, label, status
             FROM agent_run_events
             WHERE run_id = ?1
               AND (
                    (kind = 'status' AND (
                         (phase = 'paused' AND status = 'paused')
                         OR (
                              phase = 'awaiting_user_input'
                              AND COALESCE(status, '') <> 'cancelling'
                         )
                    ))
                    OR (kind = 'done' AND status = 'paused')
               )
             ORDER BY event_seq DESC
             LIMIT 1",
            [run_id],
            durable_boundary_from_row,
        )
        .optional()
        .map_err(CoreError::Database)
}

/// A stopped private panel run has no active producer. Retire its durable
/// pause in the same immediate transaction as the new, user-confirmed grant.
/// A resumed run, a competing event or an open question wins over transfer.
pub(crate) fn retire_paused_control_run(
    conn: &rusqlite::Connection,
    chat: &str,
    run_id: &str,
    turn_id: &str,
) -> Result<(), CoreError> {
    let (head, closed) = Database::agent_run_event_head_on_connection(conn, run_id)?;
    if closed
        || conn.is_autocommit()
        || !chat.starts_with("fast-control-")
        || Database::agent_run_has_unresolved_interactions_on_connection(conn, run_id)?
        || !latest_resumable_boundary(conn, run_id)?
            .is_some_and(|b| b.event_seq == head && b.phase == "paused")
        || !conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM agent_task_runs r JOIN conversation_turns t ON t.id=r.turn_id
             WHERE r.id=?1 AND t.id=?2 AND r.conversation_id=?3 AND t.conversation_id=?3
             AND r.status='paused' AND t.status='paused' AND r.finished_at IS NULL)",
            rusqlite::params![run_id, turn_id, chat], |r| r.get::<_, bool>(0)
        )?
    {
        return Err(CoreError::Conflict("The previous panel run has changed.".into()));
    }
    let event = AgentRunEvent::terminal_status(
        run_id,
        Some(turn_id),
        head + 1,
        "Control continued in a new turn",
        "cancelled",
        None,
    );
    crate::db::insert_agent_run_events(conn, &[event])?;
    let run = InterruptedRun {
        conversation_id: chat.into(),
        run_id: run_id.into(),
        turn_id: turn_id.into(),
    };
    let boundary = first_true_terminal(conn, run_id)?
        .ok_or_else(|| CoreError::Conflict("Could not close the previous panel run.".into()))?;
    materialize_terminal_boundary(conn, &run, &boundary)?;
    Ok(())
}

fn durable_boundary_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<DurableRunBoundary> {
    let event_seq = row.get::<_, i64>(0)?;
    let event_seq = u64::try_from(event_seq)
        .map_err(|_| rusqlite::Error::IntegralValueOutOfRange(0, event_seq))?;
    Ok(DurableRunBoundary {
        event_seq,
        kind: row.get(1)?,
        phase: row.get(2)?,
        label: row.get(3)?,
        status: row.get(4)?,
    })
}

fn materialize_suspension_boundary(
    connection: &rusqlite::Connection,
    run: &InterruptedRun,
    boundary: &DurableRunBoundary,
) -> Result<(), CoreError> {
    let suspension_status = if boundary.phase == "awaiting_user_input" {
        "awaiting_user_input"
    } else {
        "paused"
    };
    let task_updated = connection.execute(
        "UPDATE agent_task_runs
         SET status = ?2, phase = ?2, summary = ?3, error_message = NULL,
             finished_at = NULL, updated_at = datetime('now')
         WHERE id = ?1",
        rusqlite::params![&run.run_id, suspension_status, &boundary.label],
    )?;
    let turn_updated = connection.execute(
        "UPDATE conversation_turns
         SET status = ?2, finished_at = NULL, updated_at = datetime('now')
         WHERE id = ?1",
        rusqlite::params![&run.turn_id, suspension_status],
    )?;
    require_materialized_rows(run, task_updated, turn_updated)
}

fn materialize_terminal_boundary(
    connection: &rusqlite::Connection,
    run: &InterruptedRun,
    boundary: &DurableRunBoundary,
) -> Result<bool, CoreError> {
    let (task_status, turn_status, summary, error_message) = terminal_projection(
        boundary.kind.as_str(),
        boundary.status.as_deref(),
        &boundary.label,
    );
    let task_updated = connection.execute(
        "UPDATE agent_task_runs
         SET status = ?2, phase = 'done', summary = ?3, error_message = ?4,
             finished_at = COALESCE(finished_at, datetime('now')),
             updated_at = datetime('now')
         WHERE id = ?1
           AND (
                status IS NOT ?2
                OR phase <> 'done'
                OR summary IS NOT ?3
                OR error_message IS NOT ?4
                OR finished_at IS NULL
           )",
        rusqlite::params![&run.run_id, task_status, summary, error_message],
    )?;
    let turn_updated = connection.execute(
        "UPDATE conversation_turns
         SET status = ?2,
             finished_at = COALESCE(finished_at, datetime('now')),
             updated_at = datetime('now')
         WHERE id = ?1
           AND (status IS NOT ?2 OR finished_at IS NULL)",
        rusqlite::params![&run.turn_id, turn_status],
    )?;
    Ok(task_updated > 0 || turn_updated > 0)
}

fn materialize_turn_from_task_status(
    connection: &rusqlite::Connection,
    turn_id: &str,
    task_status: &str,
) -> Result<(), CoreError> {
    let turn_status = turn_status_for_task_status(task_status).ok_or_else(|| {
        CoreError::Internal(format!(
            "Agent task terminal status {task_status} has no turn projection"
        ))
    })?;
    let updated = connection.execute(
        "UPDATE conversation_turns
         SET status = ?2,
             finished_at = COALESCE(finished_at, datetime('now')),
             updated_at = datetime('now')
         WHERE id = ?1",
        rusqlite::params![turn_id, turn_status],
    )?;
    if updated != 1 {
        return Err(CoreError::NotFound(format!("Conversation turn {turn_id}")));
    }
    Ok(())
}

fn converge_terminal_projection(database: &Database, run_id: &str) -> Result<(), CoreError> {
    let mut connection = database.conn();
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let run = transaction
        .query_row(
            "SELECT conversation_id, turn_id, id, status
             FROM agent_task_runs WHERE id = ?1",
            [run_id],
            |row| {
                Ok((
                    InterruptedRun {
                        conversation_id: row.get(0)?,
                        turn_id: row.get(1)?,
                        run_id: row.get(2)?,
                    },
                    row.get::<_, String>(3)?,
                ))
            },
        )
        .optional()?
        .ok_or_else(|| CoreError::NotFound(format!("Agent task run {run_id}")))?;
    if let Some(terminal) = first_true_terminal(&transaction, run_id)? {
        let _ = materialize_terminal_boundary(&transaction, &run.0, &terminal)?;
        let task_status = terminal_projection(
            terminal.kind.as_str(),
            terminal.status.as_deref(),
            &terminal.label,
        )
        .0;
        converge_workflow_run_terminal(&transaction, run_id, task_status)?;
    } else if is_terminal_task_status(&run.1) {
        materialize_turn_from_task_status(&transaction, &run.0.turn_id, &run.1)?;
        converge_workflow_run_terminal(&transaction, run_id, &run.1)?;
    } else {
        return Err(CoreError::Internal(format!(
            "Agent Run {run_id} crossed its terminal barrier without a terminal projection"
        )));
    }
    transaction.commit()?;
    Ok(())
}

/// Converges the product-level workflow projection in the same transaction as
/// its Agent Run terminal. This releases occurrence/source locks after a
/// restart instead of leaving a permanently `running` scheduler record.
fn converge_workflow_run_terminal(
    connection: &rusqlite::Connection,
    task_run_id: &str,
    task_status: &str,
) -> Result<(), CoreError> {
    let workflow_status = match task_status {
        "completed" => "completed",
        "failed" => "failed",
        "timed_out" => "timed_out",
        "cancelled" => "cancelled",
        _ => return Ok(()),
    };
    let bindings = {
        let mut statement = connection.prepare(
            "SELECT id, automation_id, occurrence_id
             FROM workflow_automation_runs
             WHERE task_run_id = ?1
               AND status IN ('queued', 'running', 'waiting_approval', 'paused',
                              'resuming', 'cancelling')",
        )?;
        let rows = statement
            .query_map([task_run_id], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<String>>(2)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        rows
    };
    for (workflow_run_id, automation_id, occurrence_id) in bindings {
        connection.execute(
            "UPDATE workflow_automation_runs
             SET status = ?2,
                 summary = CASE
                     WHEN ?2 = 'cancelled'
                     THEN 'Agent execution was interrupted by app restart'
                     ELSE summary
                 END,
                 finished_at = COALESCE(finished_at, datetime('now'))
             WHERE id = ?1",
            rusqlite::params![&workflow_run_id, workflow_status],
        )?;
        if let Some(occurrence_id) = occurrence_id {
            connection.execute(
                "UPDATE workflow_automation_occurrences
                 SET status = ?2, retry_at = NULL, lease_token = NULL,
                     lease_expires_at = NULL,
                     last_error = CASE
                         WHEN ?2 = 'cancelled' THEN 'app_restart_interrupted' ELSE last_error
                     END,
                     updated_at = datetime('now')
                 WHERE id = ?1",
                rusqlite::params![&occurrence_id, workflow_status],
            )?;
        }
        connection.execute(
            "UPDATE workflow_automations
             SET status = ?2, updated_at = datetime('now')
             WHERE id = ?1
               AND NOT EXISTS (
                   SELECT 1 FROM workflow_automation_runs active
                   WHERE active.automation_id = ?1
                     AND active.id != ?3
                     AND active.status IN ('queued', 'running', 'waiting_approval',
                                           'paused', 'resuming', 'cancelling')
               )",
            rusqlite::params![&automation_id, workflow_status, &workflow_run_id],
        )?;
    }
    Ok(())
}

fn terminal_projection<'a>(
    kind: &str,
    status: Option<&str>,
    label: &'a str,
) -> (&'static str, &'static str, &'a str, Option<&'a str>) {
    match (kind, status) {
        ("done", Some("cancelled")) => {
            ("cancelled", "cancelled", "Agent execution cancelled", None)
        }
        ("done", Some("timed_out")) => ("timed_out", "error", "Agent execution timed out", None),
        ("done", _) => ("completed", "success", label, None),
        ("error", Some("cancelled")) => (
            "cancelled",
            "cancelled",
            "Agent execution cancelled",
            Some(label),
        ),
        ("error", Some("timed_out")) => (
            "timed_out",
            "error",
            "Agent execution timed out",
            Some(label),
        ),
        ("error", _) => ("failed", "error", "Agent execution failed", Some(label)),
        _ => ("failed", "error", "Agent execution failed", Some(label)),
    }
}

fn turn_status_for_task_status(task_status: &str) -> Option<&'static str> {
    match task_status {
        "completed" => Some("success"),
        "failed" | "timed_out" => Some("error"),
        "cancelled" => Some("cancelled"),
        _ => None,
    }
}

fn is_terminal_task_status(status: &str) -> bool {
    turn_status_for_task_status(status).is_some()
}

fn require_materialized_rows(
    run: &InterruptedRun,
    task_updated: usize,
    turn_updated: usize,
) -> Result<(), CoreError> {
    if task_updated != 1 {
        return Err(CoreError::NotFound(format!(
            "Agent task run {}",
            run.run_id
        )));
    }
    if turn_updated != 1 {
        return Err(CoreError::NotFound(format!(
            "Conversation turn {}",
            run.turn_id
        )));
    }
    Ok(())
}

/// Bounded producer interface for one Agent Run's ordered publication
/// stream and durable ledger.
#[derive(Clone)]
pub struct AgentRunEventOutbox {
    run_id: String,
    conversation_id: String,
    sender: tokio::sync::mpsc::Sender<AgentRunEventOutboxCommand>,
    terminal_submitted: Arc<Mutex<bool>>,
    submissions_paused: Arc<AtomicBool>,
    cancellation: CancellationToken,
    completion: tokio::sync::watch::Receiver<AgentRunEventOutboxOutcome>,
    accepted_high_water: Arc<AtomicU64>,
    durability: tokio::sync::watch::Receiver<AgentRunEventOutboxDurability>,
}

struct AgentRunEventOutboxActorContext {
    database: DatabaseExecutor,
    delivery: Arc<dyn AgentRunEventDelivery>,
    conversation_id: String,
    run_id: String,
    _outbox_lifetime: Arc<AgentRunEventOutbox>,
    terminal_submitted: Arc<Mutex<bool>>,
    cancellation: CancellationToken,
    completion: tokio::sync::watch::Sender<AgentRunEventOutboxOutcome>,
    durability: tokio::sync::watch::Sender<AgentRunEventOutboxDurability>,
}

impl Drop for AgentRunEventOutboxActorContext {
    fn drop(&mut self) {
        let unsettled = matches!(*self.completion.borrow(), AgentRunEventOutboxOutcome::Open);
        if unsettled {
            // A runtime shutdown or actor unwind can skip the commit path.
            // Wake producers and settlement waiters even if a terminal was queued.
            *self
                .terminal_submitted
                .lock()
                .unwrap_or_else(|e| e.into_inner()) = true;
            self.cancellation.cancel();
            let failure = AgentRunEventOutboxFailure::ActorUnavailable;
            self.durability
                .send_replace(AgentRunEventOutboxDurability::Failed(failure.clone()));
            self.completion
                .send_replace(AgentRunEventOutboxOutcome::Failed(failure));
        }
    }
}

impl AgentRunEventOutbox {
    /// Highest sequence whose durable ledger commit is already visible to readers.
    pub fn durable_high_water(&self) -> Option<u64> {
        match &*self.durability.borrow() {
            AgentRunEventOutboxDurability::Processed { durable_head, .. } => Some(*durable_head),
            AgentRunEventOutboxDurability::Failed(_) => None,
        }
    }

    /// Try immediate admission. A full queue leaves the run open for retry.
    pub fn submit(&self, event: AgentRunEvent) -> Result<(), AgentRunEventSubmitError> {
        if !event.is_durable() {
            return Err(AgentRunEventSubmitError::EphemeralEvent);
        }
        let event = self.validate_event(event)?;
        self.enqueue_validated(event, None)
    }

    /// Suspend the producer while the ledger is busy. No admission state changes
    /// until the event has a slot, so dropping a waiting future is safe.
    pub async fn submit_wait(&self, event: AgentRunEvent) -> Result<(), AgentRunEventSubmitError> {
        if !event.is_durable() {
            return Err(AgentRunEventSubmitError::EphemeralEvent);
        }
        let event = self.validate_event(event)?;
        let permit = self.sender.reserve().await.map_err(|_| {
            if self.is_closed_for_submission() {
                AgentRunEventSubmitError::AlreadyClosed
            } else {
                AgentRunEventSubmitError::ActorUnavailable
            }
        })?;
        self.enqueue_validated(event, Some(permit))
    }

    /// Publish a replaceable live snapshot through the same ordered seam as
    /// durable Run Events without amplifying the SQLite ledger. Terminals and
    /// resumable lifecycle boundaries must always use [`Self::submit`].
    pub fn publish_ephemeral(&self, event: AgentRunEvent) -> Result<(), AgentRunEventSubmitError> {
        if event.is_durable() {
            return Err(AgentRunEventSubmitError::InvalidEvent {
                message: "ephemeral publication requires persistence=ephemeral".to_string(),
            });
        }
        if event.closes_run() {
            return Err(AgentRunEventSubmitError::InvalidEvent {
                message: "terminal Run Events must be durable".to_string(),
            });
        }
        let event = self.validate_event(event)?;
        self.enqueue_validated(event, None)
    }

    fn validate_event(
        &self,
        mut event: AgentRunEvent,
    ) -> Result<AgentRunEvent, AgentRunEventSubmitError> {
        if event.event_seq != 0 {
            return Err(AgentRunEventSubmitError::SequencedEvent {
                event_seq: event.event_seq,
            });
        }
        if event.run_id != self.run_id {
            return Err(AgentRunEventSubmitError::RunMismatch {
                expected_run_id: self.run_id.clone(),
                actual_run_id: event.run_id,
            });
        }
        validate_producer_lifecycle(&event).map_err(|message| {
            AgentRunEventSubmitError::InvalidEvent {
                message: message.to_string(),
            }
        })?;
        // Validate the owned payload without copying cumulative previews or tool output.
        // The actor assigns the real sequence after admission.
        event.event_seq = 1;
        event.validate_durable_contract().map_err(|error| {
            AgentRunEventSubmitError::InvalidEvent {
                message: error.to_string(),
            }
        })?;
        event.event_seq = 0;
        Ok(event)
    }

    fn enqueue_validated(
        &self,
        event: AgentRunEvent,
        permit: Option<tokio::sync::mpsc::Permit<'_, AgentRunEventOutboxCommand>>,
    ) -> Result<(), AgentRunEventSubmitError> {
        let mut terminal_submitted = self
            .terminal_submitted
            .lock()
            .map_err(|_| AgentRunEventSubmitError::ActorUnavailable)?;
        if *terminal_submitted {
            return Err(AgentRunEventSubmitError::AlreadyClosed);
        }
        if self.submissions_paused.load(Ordering::Acquire) {
            return Err(AgentRunEventSubmitError::Suspended);
        }
        let terminal = event.closes_run();
        let ephemeral = !event.is_durable();
        // All producers hold the same admission lock. Leave room for a batch of
        // authoritative events, including a pause or terminal, during a slow write.
        if ephemeral && !self.sender.is_closed() && self.sender.capacity() <= LIVE_JOURNAL_MAX_BATCH
        {
            return Ok(());
        }
        let command = AgentRunEventOutboxCommand::Event(event);
        if let Some(permit) = permit {
            permit.send(command);
        } else if let Err(error) = self.sender.try_send(command) {
            return match error {
                tokio::sync::mpsc::error::TrySendError::Full(_) if ephemeral => Ok(()),
                tokio::sync::mpsc::error::TrySendError::Full(_) => {
                    Err(AgentRunEventSubmitError::QueueFull)
                }
                tokio::sync::mpsc::error::TrySendError::Closed(_) => {
                    Err(AgentRunEventSubmitError::ActorUnavailable)
                }
            };
        }
        #[allow(
            deprecated,
            reason = "Keep Rust 1.94 support; Atomic::try_update stabilized in Rust 1.95"
        )]
        let _ =
            self.accepted_high_water
                .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |current| {
                    Some(current.saturating_add(1))
                });
        *terminal_submitted = terminal;
        Ok(())
    }

    /// Persist a resumable checkpoint through the same sequencer that owns
    /// this Run's event ledger. The returned checkpoint is visible only after
    /// its paused event and task/turn projections have committed together.
    pub async fn pause_with_checkpoint(
        &self,
        turn_id: &str,
        reason: &str,
    ) -> Result<TaskResumeCheckpoint, AgentRunEventOutboxFailure> {
        let permit = self
            .sender
            .reserve()
            .await
            .map_err(|_| AgentRunEventOutboxFailure::ActorUnavailable)?;
        let result = self.enqueue_pause_checkpoint(turn_id, reason, permit)?;
        result
            .await
            .map_err(|_| AgentRunEventOutboxFailure::ActorUnavailable)?
    }

    fn enqueue_pause_checkpoint(
        &self,
        turn_id: &str,
        reason: &str,
        permit: tokio::sync::mpsc::Permit<'_, AgentRunEventOutboxCommand>,
    ) -> Result<
        tokio::sync::oneshot::Receiver<Result<TaskResumeCheckpoint, AgentRunEventOutboxFailure>>,
        AgentRunEventOutboxFailure,
    > {
        let (response, result) = tokio::sync::oneshot::channel();
        let terminal_submitted = self
            .terminal_submitted
            .lock()
            .map_err(|_| AgentRunEventOutboxFailure::ActorUnavailable)?;
        if *terminal_submitted {
            return Err(AgentRunEventOutboxFailure::ActorUnavailable);
        }
        if self.submissions_paused.swap(true, Ordering::AcqRel) {
            return Err(AgentRunEventOutboxFailure::ActorUnavailable);
        }
        permit.send(AgentRunEventOutboxCommand::PauseCheckpoint {
            turn_id: turn_id.to_string(),
            reason: reason.to_string(),
            response,
        });
        #[allow(
            deprecated,
            reason = "Keep Rust 1.94 support; Atomic::try_update stabilized in Rust 1.95"
        )]
        let _ =
            self.accepted_high_water
                .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |current| {
                    Some(current.saturating_add(1))
                });
        Ok(result)
    }

    /// Re-open producer submission only after the durable run has been
    /// atomically re-queued from its checkpoint and before its new executor is
    /// spawned. The terminal lock serializes this with terminal acceptance.
    pub fn resume_submissions(&self) -> Result<(), AgentRunEventSubmitError> {
        let terminal_submitted = self
            .terminal_submitted
            .lock()
            .map_err(|_| AgentRunEventSubmitError::ActorUnavailable)?;
        if *terminal_submitted {
            return Err(AgentRunEventSubmitError::AlreadyClosed);
        }
        self.submissions_paused.store(false, Ordering::Release);
        Ok(())
    }

    pub fn is_closed_for_submission(&self) -> bool {
        self.terminal_submitted
            .lock()
            .map(|closed| *closed)
            .unwrap_or(true)
    }

    pub fn turn_cancellation_token(&self) -> CancellationToken {
        self.cancellation.child_token()
    }

    pub async fn flush(&self) -> Result<u64, AgentRunEventOutboxFailure> {
        let target = self.accepted_high_water.load(Ordering::SeqCst);
        let mut durability = self.durability.clone();
        loop {
            let progress = durability.borrow().clone();
            match progress {
                AgentRunEventOutboxDurability::Processed { through, .. } if through >= target => {
                    return Ok(through);
                }
                AgentRunEventOutboxDurability::Processed { .. } => durability
                    .changed()
                    .await
                    .map_err(|_| AgentRunEventOutboxFailure::ActorUnavailable)?,
                AgentRunEventOutboxDurability::Failed(failure) => return Err(failure),
            }
        }
    }

    pub async fn wait_for_terminal_commit(
        &self,
    ) -> Result<AgentRunEventOutboxCompletion, AgentRunEventOutboxFailure> {
        let mut completion = self.completion.clone();
        loop {
            let outcome = completion.borrow().clone();
            match outcome {
                AgentRunEventOutboxOutcome::Open => completion
                    .changed()
                    .await
                    .map_err(|_| AgentRunEventOutboxFailure::ActorUnavailable)?,
                AgentRunEventOutboxOutcome::TerminalCommitted(completion) => {
                    return Ok(completion);
                }
                AgentRunEventOutboxOutcome::Failed(failure) => return Err(failure),
            }
        }
    }
}

fn spawn_outbox_actor(
    actor: AgentRunEventOutboxActorContext,
    initial_sequence: u64,
    mut receiver: tokio::sync::mpsc::Receiver<AgentRunEventOutboxCommand>,
) {
    tokio::spawn(async move {
        // The registry holds only a Weak reference. The actor keeps the outbox
        // reachable for the whole open lifecycle, then releases it when a true
        // terminal or fail-closed outcome ends the actor.
        let mut sequence = initial_sequence;
        let mut durable_sequence = initial_sequence;
        let mut last_turn_id = String::new();
        let mut pending = Vec::with_capacity(LIVE_JOURNAL_MAX_BATCH);
        let mut blank_answer_block = None;
        let mut flush_tick = tokio::time::interval(LIVE_JOURNAL_FLUSH_INTERVAL);
        flush_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        flush_tick.tick().await;

        loop {
            tokio::select! {
                biased;
                maybe_command = receiver.recv() => {
                    let Some(command) = maybe_command else {
                        let _ = commit_and_deliver(
                            &actor.database,
                            actor.delivery.as_ref(),
                            &actor.conversation_id,
                            &actor.run_id,
                            &mut pending,
                            &mut durable_sequence,
                        ).await;
                        break;
                    };
                    match command {
                        AgentRunEventOutboxCommand::Event(mut event) => {
                            sequence = sequence.saturating_add(1);
                            event.event_seq = sequence;
                            last_turn_id = event.turn_id.clone();
                            if event.validate_durable_contract().is_err() {
                                break;
                            }
                            if !event.is_durable() && pending.is_empty() {
                                let event = approval_event_for_delivery(event);
                                actor.delivery.deliver_run_event(
                                    &actor.conversation_id,
                                    &event,
                                );
                                // `flush` waits for every accepted command to
                                // be processed, not for an ephemeral preview to
                                // materialize in SQLite. With no pending durable
                                // events, this sequence
                                // is a safe processed-through high-water mark.
                                actor.mark_processed(sequence, durable_sequence);
                                continue;
                            }
                            // Previews following pending deltas share their commit barrier.
                            // Keep FIFO delivery without forcing a partial SQLite transaction.
                            let deferred = !event.is_durable()
                                || (!first_answer_after_whitespace(&event, &mut blank_answer_block)
                                    && is_deferred_event(&event));
                            let terminal = event.closes_run();
                            pending.push(event);
                            if !deferred || pending.len() >= LIVE_JOURNAL_MAX_BATCH {
                                let started = std::time::Instant::now();
                                if let Err(error) = commit_and_deliver(
                                    &actor.database,
                                    actor.delivery.as_ref(),
                                    &actor.conversation_id,
                                    &actor.run_id,
                                    &mut pending,
                                    &mut durable_sequence,
                                ).await {
                                    actor.fail_closed(
                                        &last_turn_id,
                                        sequence,
                                        AgentRunEventOutboxFailure::Persistence {
                                            message: error.to_string(),
                                        },
                                    ).await;
                                    break;
                                }
                                flush_tick.reset_after(journal_interval(started.elapsed()));
                                actor.mark_processed(sequence, durable_sequence);
                            }
                            if terminal {
                                actor.completion.send_replace(
                                    AgentRunEventOutboxOutcome::TerminalCommitted(
                                        AgentRunEventOutboxCompletion { event_seq: sequence },
                                    ),
                                );
                                break;
                            }
                        }
                        AgentRunEventOutboxCommand::PauseCheckpoint {
                            turn_id,
                            reason,
                            response,
                        } => {
                            last_turn_id = turn_id.clone();
                            if !pending.is_empty() {
                                if let Err(error) = commit_and_deliver(
                                    &actor.database,
                                    actor.delivery.as_ref(),
                                    &actor.conversation_id,
                                    &actor.run_id,
                                    &mut pending,
                                    &mut durable_sequence,
                                ).await {
                                    let failure = AgentRunEventOutboxFailure::Persistence {
                                        message: error.to_string(),
                                    };
                                    actor.fail_closed(
                                        &last_turn_id,
                                        sequence,
                                        failure.clone(),
                                    ).await;
                                    let _ = response.send(Err(failure));
                                    break;
                                }
                                actor.mark_processed(sequence, durable_sequence);
                            }
                            sequence = sequence.saturating_add(1);
                            match commit_pause_checkpoint_and_deliver(
                                &actor.database,
                                actor.delivery.as_ref(),
                                &actor.conversation_id,
                                &actor.run_id,
                                &turn_id,
                                sequence,
                                durable_sequence,
                                &reason,
                            ).await {
                                Ok(checkpoint) => {
                                    durable_sequence = sequence;
                                    actor.mark_processed(sequence, durable_sequence);
                                    let _ = response.send(Ok(checkpoint));
                                }
                                Err(error) => {
                                    let failure = AgentRunEventOutboxFailure::Persistence {
                                        message: error.to_string(),
                                    };
                                    actor.fail_closed(
                                        &last_turn_id,
                                        sequence,
                                        failure.clone(),
                                    ).await;
                                    let _ = response.send(Err(failure));
                                    break;
                                }
                            }
                        }
                    }
                }
                _ = flush_tick.tick(), if !pending.is_empty() => {
                    let started = std::time::Instant::now();
                    if let Err(error) = commit_and_deliver(
                        &actor.database,
                        actor.delivery.as_ref(),
                        &actor.conversation_id,
                        &actor.run_id,
                        &mut pending,
                        &mut durable_sequence,
                    ).await {
                        actor.fail_closed(
                            &last_turn_id,
                            sequence,
                            AgentRunEventOutboxFailure::Persistence {
                                message: error.to_string(),
                            },
                        ).await;
                        break;
                    }
                    flush_tick.reset_after(journal_interval(started.elapsed()));
                    actor.mark_processed(sequence, durable_sequence);
                }
            }
        }
    });
}

impl AgentRunEventOutboxActorContext {
    fn mark_processed(&self, through: u64, durable_head: u64) {
        self.durability
            .send_replace(AgentRunEventOutboxDurability::Processed {
                through,
                durable_head,
            });
    }

    async fn fail_closed(
        &self,
        turn_id: &str,
        live_high_water: u64,
        failure: AgentRunEventOutboxFailure,
    ) {
        if let Ok(mut closed) = self.terminal_submitted.lock() {
            *closed = true;
        }
        self.cancellation.cancel();

        let failure_reason = failure.reason_code();
        let task_run_id = self.run_id.clone();
        let failure_claim = self
            .database
            .write_control(move |database| {
                AgentTaskRuntime::new(database)
                    .fail_run_event_outbox_if_open(&task_run_id, failure_reason)
            })
            .await;
        let (durable_head, task_snapshot) = match failure_claim {
            Ok(execution) => match execution.value {
                AgentRunFailClosedOutcome::Claimed {
                    event_seq,
                    snapshot,
                } => (event_seq, snapshot),
                AgentRunFailClosedOutcome::AlreadyClosed { event_seq } => {
                    // Another actor won the database transaction. Its durable
                    // terminal (or fail-closed task projection) is authoritative;
                    // this stale actor must not publish a second live terminal.
                    self.mark_processed(event_seq, event_seq);
                    self.completion
                        .send_replace(AgentRunEventOutboxOutcome::TerminalCommitted(
                            AgentRunEventOutboxCompletion { event_seq },
                        ));
                    return;
                }
            },
            Err(_) => {
                // Without a successful transactional claim we cannot prove that a
                // competing terminal publisher did not win. Fail the waiters but
                // avoid an unowned second ephemeral terminal.
                self.durability
                    .send_replace(AgentRunEventOutboxDurability::Failed(failure.clone()));
                self.completion
                    .send_replace(AgentRunEventOutboxOutcome::Failed(failure));
                return;
            }
        };
        // The durable head omits ephemeral previews and may also trail the
        // durable batch whose commit just failed. Keep the safety terminal
        // strictly above every sequence this actor has already assigned.
        let terminal_sequence = durable_head.max(live_high_water).saturating_add(1);

        let mut terminal = AgentRunEvent::terminal_error(
            &self.run_id,
            Some(turn_id),
            terminal_sequence,
            "The response stream could not be stored safely. Check for completed actions before continuing.",
            "failed",
            Some(&serde_json::json!({ "reason": failure_reason })),
        );
        terminal.persistence = crate::agent_run::AgentRunEventPersistence::Ephemeral;
        self.delivery
            .deliver_run_event(&self.conversation_id, &terminal);
        self.delivery
            .deliver_task_run_snapshot(&self.conversation_id, *task_snapshot);
        self.durability
            .send_replace(AgentRunEventOutboxDurability::Failed(failure.clone()));
        self.completion
            .send_replace(AgentRunEventOutboxOutcome::Failed(failure));
    }
}

// Retry only a short writer contention failure. commit_run_event_batch is a
// single transaction. The retry never includes model or tool execution.
fn journal_busy(error: &CoreError) -> bool {
    matches!(error, CoreError::Database(err) if matches!(err.sqlite_error_code(),
        Some(rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked)))
}

async fn commit_and_deliver(
    database: &DatabaseExecutor,
    delivery: &dyn AgentRunEventDelivery,
    conversation_id: &str,
    run_id: &str,
    pending: &mut Vec<AgentRunEvent>,
    durable_sequence: &mut u64,
) -> Result<(), CoreError> {
    if pending.is_empty() {
        return Ok(());
    }
    // Keep one immutable owner for the original live events until SQLite
    // commits. The writer borrows full tool payloads and snapshots, copying
    // only the entries whose journal representation actually differs.
    let events = Arc::new(std::mem::take(pending));
    let snapshots = if let Some(last) = events.iter().rfind(|event| event.is_durable()) {
        let durable_high_water = last.event_seq;
        let durable_run_id = run_id.to_string();
        let started = std::time::Instant::now();
        let mut attempt = 0;
        let snapshots = loop {
            let batch = Arc::clone(&events);
            let key = durable_run_id.clone();
            let result = database
                .write_control(move |database| {
                    let journal = journal_projection(&batch);
                    AgentTaskRuntime::new(database).commit_run_event_batch(&key, &journal)
                })
                .await;
            match result {
                Ok(committed) => break committed.value,
                Err(error)
                    if attempt < 2
                        && journal_busy(&error)
                        && started.elapsed() < Duration::from_millis(120) =>
                {
                    attempt += 1;
                    tokio::time::sleep(Duration::from_millis(12 * attempt)).await;
                }
                Err(error) => {
                    let category = match &error {
                        CoreError::Database(e) => format!("{:?}", e.sqlite_error_code()),
                        CoreError::Conflict(_) => "closed".into(),
                        CoreError::InvalidInput(_) => "contract".into(),
                        _ => "other".into(),
                    };
                    tracing::warn!(%category, attempt, durable_high_water, previous = *durable_sequence,
                        batch_size = events.len(), "Failed to commit run events");
                    return Err(error);
                }
            }
        };
        *durable_sequence = durable_high_water;
        snapshots
    } else {
        Vec::new()
    };

    let mut live = Arc::unwrap_or_clone(events);
    for event in live.drain(..).map(approval_event_for_delivery) {
        delivery.deliver_run_event(conversation_id, &event);
    }
    // Return the bounded queue buffer to the actor for its next frame.
    *pending = live;
    for snapshot in snapshots {
        delivery.deliver_task_run_snapshot(conversation_id, snapshot);
    }
    Ok(())
}

#[test]
fn fast_journal_never_retries_conflicts_or_constraints() {
    let db_error = |code| {
        CoreError::Database(rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error::new(code),
            None,
        ))
    };
    assert!(journal_busy(&db_error(rusqlite::ffi::SQLITE_BUSY)));
    assert!(journal_busy(&db_error(rusqlite::ffi::SQLITE_LOCKED)));
    assert!(!journal_busy(&db_error(rusqlite::ffi::SQLITE_CONSTRAINT)));
    assert!(!journal_busy(&CoreError::Conflict("closed".into())));
}

/// Compact only adjacent, offset-contiguous canonical fragments in one commit.
/// Live delivery keeps every original sequence; recovery reads the equivalent
/// combined fragment at its last sequence and may trim an already-seen prefix.
/// Lifecycle boundaries and unknown payload extensions are never compacted.
fn journal_projection(events: &[AgentRunEvent]) -> Vec<Cow<'_, AgentRunEvent>> {
    let mut compacted: Vec<Cow<'_, AgentRunEvent>> = Vec::with_capacity(events.len());
    for event in events.iter().filter(|event| event.is_durable()) {
        let merge = compacted.last().is_some_and(|previous| {
            previous.kind == AgentRunEventKind::OutputDelta
                && event.kind == previous.kind
                && event.event_seq == previous.event_seq.saturating_add(1)
                && event.run_id == previous.run_id
                && event.turn_id == previous.turn_id
                && event.phase == previous.phase
                && event.status == previous.status
                && event.label == previous.label
                && event.visibility == previous.visibility
                && event.persistence == previous.persistence
                && event.display_kind == previous.display_kind
                && event.importance == previous.importance
                && previous
                    .payload
                    .as_object()
                    .is_some_and(|payload| payload.len() == 4)
                && event
                    .payload
                    .as_object()
                    .is_some_and(|payload| payload.len() == 4)
                && event.payload["blockId"] == previous.payload["blockId"]
                && event.payload["channel"] == previous.payload["channel"]
                && previous.payload["offset"]
                    .as_u64()
                    .zip(previous.payload["delta"].as_str())
                    .is_some_and(|(offset, delta)| {
                        event.payload["offset"].as_u64()
                            == Some(offset.saturating_add(delta.len() as u64))
                            && event.payload["delta"].as_str().is_some_and(|next| {
                                delta.len().saturating_add(next.len()) <= 64 * 1024
                            })
                    })
        });
        if merge {
            let previous = compacted
                .last_mut()
                .expect("merge requires previous event")
                .to_mut();
            // The merge predicate verified both fragments and byte offsets.
            // Grow the existing buffer instead of copying its entire prefix.
            if let serde_json::Value::String(text) = &mut previous.payload["delta"] {
                text.push_str(event.payload["delta"].as_str().unwrap_or_default());
            }
            previous.event_seq = event.event_seq;
            previous.created_at.clone_from(&event.created_at);
        } else if event.kind == AgentRunEventKind::ApprovalRequested {
            compacted.push(Cow::Owned(approval_event_for_persistence(event.clone())));
        } else {
            compacted.push(Cow::Borrowed(event));
        }
    }
    compacted
}

fn approval_event_for_persistence(mut event: AgentRunEvent) -> AgentRunEvent {
    if event.kind != AgentRunEventKind::ApprovalRequested {
        return event;
    }
    let Some(payload) = event.payload.as_object_mut() else {
        return event;
    };
    if let Some(request) = payload.remove("_durableRequest") {
        payload.insert("request".to_string(), request);
    }
    event
}

fn approval_event_for_delivery(mut event: AgentRunEvent) -> AgentRunEvent {
    if event.kind == AgentRunEventKind::ApprovalRequested {
        if let Some(payload) = event.payload.as_object_mut() {
            payload.remove("_durableRequest");
        }
    }
    event
}

#[allow(clippy::too_many_arguments)]
async fn commit_pause_checkpoint_and_deliver(
    database: &DatabaseExecutor,
    delivery: &dyn AgentRunEventDelivery,
    conversation_id: &str,
    run_id: &str,
    turn_id: &str,
    event_seq: u64,
    expected_durable_head: u64,
    reason: &str,
) -> Result<TaskResumeCheckpoint, CoreError> {
    let durable_run_id = run_id.to_string();
    let durable_turn_id = turn_id.to_string();
    let durable_reason = reason.to_string();
    let (checkpoint, event, snapshot) = database
        .write_control(move |database| {
            AgentTaskRuntime::new(database).commit_pause_checkpoint(
                &durable_run_id,
                &durable_turn_id,
                event_seq,
                expected_durable_head,
                &durable_reason,
            )
        })
        .await?
        .value;

    delivery.deliver_run_event(conversation_id, &event);
    delivery.deliver_task_run_snapshot(conversation_id, snapshot);
    Ok(checkpoint)
}

// Keep the first block commit and its exact UTF-8 offsets. Also treat the
// first nonblank delta of a whitespace-prefixed answer as an immediate commit.
// Never concatenate across channels, resets or distinct output blocks.
fn first_answer_after_whitespace(event: &AgentRunEvent, waiting: &mut Option<String>) -> bool {
    if event.kind == AgentRunEventKind::StreamReset {
        *waiting = None;
        return false;
    }
    if event.kind != AgentRunEventKind::OutputDelta || event.payload["channel"] != "answer" {
        return false;
    }
    let (Some(id), Some(delta)) = (
        event.payload["blockId"].as_str(),
        event.payload["delta"].as_str(),
    ) else {
        return false;
    };
    if event.payload["offset"].as_u64() == Some(0) {
        *waiting = delta.trim().is_empty().then(|| id.to_owned());
        return false;
    }
    if waiting.as_deref() == Some(id) && !delta.trim().is_empty() {
        *waiting = None;
        return true;
    }
    false
}

fn is_deferred_event(event: &AgentRunEvent) -> bool {
    // Internal launch timings have no task projection. Share the next FIFO
    // commit (or the journal's normal timer/count bound) instead of flushing
    // one transaction for every timestamp before the first answer.
    if event.kind == AgentRunEventKind::Status
        && event.visibility == crate::agent_run::AgentRunEventVisibility::Internal
        && event.phase == crate::agent_run::AgentRunPhase::Routing
        && event.status.is_none()
        && event.payload["kind"] == "turnLaunchMetric"
        && event.payload["elapsedMs"].is_u64()
        && event.payload["stage"].is_string()
    {
        return true;
    }
    // Commit the first real text of a block with all prior lifecycle events.
    // The UI can paint it immediately without weakening commit-before-delivery;
    // subsequent deltas still share the journal's bounded batch interval.
    if event.kind == AgentRunEventKind::OutputDelta
        && event.payload["offset"].as_u64() == Some(0)
        && event.payload["delta"]
            .as_str()
            .is_some_and(|delta| !delta.is_empty())
    {
        return false;
    }
    matches!(
        event.kind,
        AgentRunEventKind::OutputDelta
            | AgentRunEventKind::Thinking
            | AgentRunEventKind::UsageUpdated
    )
}

fn validate_producer_lifecycle(event: &AgentRunEvent) -> Result<(), &'static str> {
    match event.kind {
        AgentRunEventKind::Done
            if !matches!(
                event.status.as_deref(),
                Some("completed" | "cancelled" | "timed_out")
            ) =>
        {
            Err("done events require completed, cancelled, or timed_out status")
        }
        AgentRunEventKind::Error
            if !matches!(
                event.status.as_deref(),
                Some("failed" | "cancelled" | "timed_out")
            ) =>
        {
            Err("error events require failed, cancelled, or timed_out status")
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::AgentEvent;
    use crate::agent_run::{
        AgentRunDisplayKind, AgentRunEventImportance, AgentRunEventKind, AgentRunEventPersistence,
        AgentRunEventVisibility, AgentRunPhase, AGENT_RUN_EVENT_VERSION,
    };
    use crate::approval::{ApprovalRequest, ApprovalRisk};
    use crate::conversation::{ConversationMessage, CreateConversationInput};
    use crate::db::Database;
    use crate::llm::Role;
    use crate::workflow_automation::{
        SaveWorkflowAutomationInput, WorkflowAutomationApprovalPolicy,
        WorkflowAutomationOccurrenceStatus, WorkflowAutomationRunStatus, WorkflowAutomationTrigger,
    };
    use crate::workflow_scheduler::WorkflowAutomationScheduleConfig;

    #[derive(Default)]
    struct CaptureDelivery {
        events: Mutex<Vec<AgentRunEvent>>,
    }

    fn ephemeral_tool_preview(run_id: &str, turn_id: &str) -> AgentRunEvent {
        AgentRunEvent {
            version: AGENT_RUN_EVENT_VERSION,
            run_id: run_id.into(),
            turn_id: turn_id.into(),
            event_seq: 0,
            kind: AgentRunEventKind::ToolProgress,
            phase: AgentRunPhase::Tooling,
            visibility: AgentRunEventVisibility::User,
            persistence: AgentRunEventPersistence::Ephemeral,
            display_kind: AgentRunDisplayKind::Tool,
            importance: AgentRunEventImportance::Normal,
            label: "create_file".to_string(),
            status: Some("preparing".to_string()),
            payload: serde_json::json!({
                "run": {
                    "callId": "call-preview",
                    "toolName": "create_file",
                    "status": "preparing"
                }
            }),
            created_at: None,
        }
    }

    #[test]
    fn durable_stream_compaction_preserves_unicode_offsets_and_lifecycle_boundaries() {
        use crate::agent::StreamBlockChannel;
        let delta = |seq, offset, text| {
            AgentRunEvent::output_delta(
                "run",
                Some("turn"),
                seq,
                "answer",
                StreamBlockChannel::Answer,
                offset,
                text,
            )
        };
        let reset = AgentRunEvent::from_agent_event(&AgentEvent::TextDelta {
            delta: "legacy".into(),
        });
        let live = [
            delta(1, 0, "你"),
            delta(2, 3, "🙂"),
            reset.clone(),
            delta(4, 7, "好"),
            delta(5, 99, "gap"),
        ];
        let events = journal_projection(&live);
        assert!(matches!(events[0], Cow::Owned(_)));
        assert!(matches!(events[1], Cow::Borrowed(_)));
        assert_eq!(live[0].payload["delta"], "你");
        assert_eq!(events.len(), 4);
        assert_eq!(events[0].event_seq, 2);
        assert_eq!(events[0].payload["offset"], 0);
        assert_eq!(events[0].payload["delta"], "你🙂");
        assert_eq!(events[1].payload, reset.payload);
        assert_eq!(events[2].payload["offset"], 7);
        assert_eq!(events[3].payload["offset"], 99);
    }

    impl AgentRunEventDelivery for CaptureDelivery {
        fn deliver_run_event(&self, _conversation_id: &str, event: &AgentRunEvent) {
            self.events
                .lock()
                .expect("capture lock")
                .push(event.clone());
        }

        fn deliver_task_run_snapshot(&self, _conversation_id: &str, _snapshot: AgentTaskRun) {}
    }

    fn create_started_run(database: &Database) -> (String, String, String) {
        let conversation = database
            .create_conversation(&CreateConversationInput {
                provider: "test".to_string(),
                model: "test-model".to_string(),
                system_prompt: None,
                collection_context: None,
                project_id: None,
                persona_id: None,
            })
            .expect("conversation");
        let message = ConversationMessage {
            id: "message-1".to_string(),
            conversation_id: conversation.id.clone(),
            role: Role::User,
            content: "Run the task".to_string(),
            tool_call_id: None,
            tool_calls: Vec::new(),
            artifacts: None,
            token_count: 3,
            created_at: String::new(),
            sort_order: 0,
            thinking: None,
            image_attachments: None,
        };
        database.add_message(&message).expect("user message");
        let turn = database
            .create_conversation_turn(&conversation.id, &message.id, None)
            .expect("conversation turn");
        let run = database
            .create_agent_task_run(
                &conversation.id,
                &turn.id,
                &message.id,
                "Run the task",
                Some("test"),
                Some("test-model"),
            )
            .expect("task run");
        database
            .mark_agent_task_run_started(&run.id, "responding")
            .expect("started task run");
        (conversation.id, turn.id, run.id)
    }

    #[test]
    fn leading_whitespace_preserves_first_answer_priority_only_for_the_same_block() {
        use crate::agent::StreamBlockChannel::{Answer, Thinking};
        let mut pending = None;
        let delta = |id, channel, offset, text| {
            AgentRunEvent::output_delta("run", Some("turn"), 0, id, channel, offset, text)
        };
        for event in [
            delta("a", Answer, 0, "\n"),
            delta("a", Answer, 1, "\u{3000}"),
            delta("thought", Thinking, 0, "reasoning"),
            delta("other", Answer, 3, "other"),
        ] {
            assert!(!first_answer_after_whitespace(&event, &mut pending));
        }
        let start = delta("a", Answer, 4, "答");
        assert!(is_deferred_event(&start));
        assert!(first_answer_after_whitespace(&start, &mut pending));
        assert!(!first_answer_after_whitespace(
            &delta("a", Answer, 7, "案"),
            &mut pending
        ));
        first_answer_after_whitespace(&delta("b", Answer, 0, " "), &mut pending);
        let reset = AgentRunEvent::stream_reset("run", Some("turn"), 0, "retry", true);
        first_answer_after_whitespace(&reset, &mut pending);
        assert!(!first_answer_after_whitespace(
            &delta("b", Answer, 1, "old"),
            &mut pending
        ));
    }

    #[tokio::test]
    async fn launch_metrics_share_the_first_answer_commit_and_preserve_fifo() {
        use crate::agent_run::{AgentRunEventVisibility, AgentRunPhase};
        let db = Database::open_memory().unwrap();
        let (conversation, turn, run) = create_started_run(&db);
        let executor = DatabaseExecutor::new(db.clone(), 8).unwrap();
        let delivery = Arc::new(CaptureDelivery::default());
        let outboxes = AgentRunEventOutboxes::new(executor, delivery.clone());
        let outbox = outboxes.open(&conversation, &run).await.unwrap();
        let mut timing = AgentRunEvent::status_update(
            &run,
            Some(&turn),
            0,
            AgentRunPhase::Routing,
            "history_load_ms",
            None,
            Some(&serde_json::json!({
                "kind":"turnLaunchMetric","stage":"history_load_ms","elapsedMs":7
            })),
        );
        timing.visibility = AgentRunEventVisibility::Internal;
        assert!(is_deferred_event(&timing));
        let mut ordinary = timing.clone();
        ordinary.payload = serde_json::json!({"phase":"generating"});
        assert!(!is_deferred_event(&ordinary));
        let mut visible = timing.clone();
        visible.visibility = AgentRunEventVisibility::User;
        assert!(!is_deferred_event(&visible));
        let answer = AgentRunEvent::output_delta(
            &run,
            Some(&turn),
            0,
            "answer",
            crate::agent::StreamBlockChannel::Answer,
            0,
            "好",
        );
        assert!(!is_deferred_event(&answer));
        outbox.submit(timing.clone()).unwrap();
        outbox.submit(answer).unwrap();
        outbox.flush().await.unwrap();
        let stored = db.list_agent_run_events(&run).unwrap();
        assert_eq!(stored.len(), 2);
        assert_eq!(stored[0].payload["stage"], "history_load_ms");
        assert_eq!(stored[1].payload["delta"], "好");
        assert_eq!(delivery.events.lock().unwrap().len(), 2);
        // A timing with no subsequent output still becomes durable.
        outbox.submit(timing).unwrap();
        tokio::time::timeout(Duration::from_secs(3), async {
            while delivery.events.lock().unwrap().len() < 3 {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        assert_eq!(db.list_agent_run_events(&run).unwrap().len(), 3);
        outbox
            .submit(AgentRunEvent::terminal_status(
                &run,
                Some(&turn),
                0,
                "completed",
                "completed",
                None,
            ))
            .unwrap();
        outbox.wait_for_terminal_commit().await.unwrap();
    }

    #[tokio::test]
    async fn durable_compaction_reduces_rows_without_changing_live_delivery_or_cursor() {
        let database = Database::open_memory().unwrap();
        let (conversation_id, turn_id, run_id) = create_started_run(&database);
        let executor = DatabaseExecutor::new(database.clone(), 8).unwrap();
        let delivery = CaptureDelivery::default();
        let mut pending = (1..=100)
            .map(|seq| {
                AgentRunEvent::output_delta(
                    &run_id,
                    Some(&turn_id),
                    seq,
                    "answer",
                    crate::agent::StreamBlockChannel::Answer,
                    ((seq - 1) * 3) as usize,
                    "好",
                )
            })
            .collect::<Vec<_>>();
        let mut durable_sequence = 0;
        commit_and_deliver(
            &executor,
            &delivery,
            &conversation_id,
            &run_id,
            &mut pending,
            &mut durable_sequence,
        )
        .await
        .unwrap();
        assert!(pending.is_empty());
        assert_eq!(durable_sequence, 100);
        let stored = database.list_agent_run_events(&run_id).unwrap();
        assert_eq!(stored.len(), 1);
        assert_eq!(stored[0].event_seq, 100);
        assert_eq!(stored[0].payload["delta"], "好".repeat(100));
        let live = delivery.events.lock().unwrap();
        assert_eq!(live.len(), 100);
        assert_eq!(live[49].event_seq, 50);
        assert_eq!(live[49].payload["offset"], 147);
    }

    #[tokio::test]
    async fn privacy_revocation_fences_buffered_delivery_and_split_output_fragments() {
        let database = Database::open_memory().unwrap();
        database
            .save_privacy_config(&crate::privacy::PrivacyConfig {
                enabled: false,
                ..Default::default()
            })
            .unwrap();
        let (conversation, turn, run) = create_started_run(&database);
        let delivery = Arc::new(CaptureDelivery::default());
        let outboxes = AgentRunEventOutboxes::new(
            DatabaseExecutor::new(database.clone(), 8).unwrap(),
            delivery.clone(),
        );
        let outbox = outboxes.open(&conversation, &run).await.unwrap();
        let fragment = |offset, delta: &str| {
            AgentRunEvent::from_agent_event(&AgentEvent::StreamBlockDelta {
                block_id: "answer-block".into(),
                channel: crate::agent::StreamBlockChannel::Answer,
                offset,
                delta: delta.into(),
            })
            .with_context(Some(&run), Some(&turn), None)
        };
        outbox.submit(fragment(0, "pri")).unwrap();
        outbox.flush().await.unwrap();
        let mut policy = database.load_privacy_config().unwrap();
        policy.enabled = true;
        policy.redact_patterns.push(crate::privacy::RedactRule {
            name: "source".into(),
            pattern: "privateCODE".into(),
            replacement: "[PRIVATE]".into(),
        });
        database.save_privacy_config(&policy).unwrap();
        let delivered_before = delivery.events.lock().unwrap().len();
        outbox.submit(fragment(3, "vateCODE")).unwrap();
        outbox
            .submit(AgentRunEvent::terminal_status(
                &run,
                Some(&turn),
                0,
                "privateCODE answer",
                "completed",
                Some(&serde_json::json!({"content":"privateCODE"})),
            ))
            .unwrap();
        outbox.flush().await.unwrap();
        let events = delivery.events.lock().unwrap();
        assert_eq!(
            events[delivered_before..].len(),
            1,
            "only the content-free terminal may escape the old outbox"
        );
        assert!(events[delivered_before].closes_run());
        assert!(!serde_json::to_string(&events[delivered_before..])
            .unwrap()
            .contains("privateCODE"));
        let fragments=database.conn().prepare("SELECT payload_json FROM agent_run_events WHERE run_id=?1 AND kind='outputDelta' ORDER BY event_seq").unwrap()
            .query_map([&run],|r|r.get::<_,String>(0)).unwrap().collect::<Result<Vec<_>,_>>().unwrap();
        assert_eq!(fragments.len(), 2);
        assert!(fragments
            .iter()
            .all(|raw| serde_json::from_str::<serde_json::Value>(raw).unwrap()["delta"] == ""));
    }

    #[tokio::test]
    async fn approval_delivery_keeps_live_target_while_durable_ledger_uses_safe_summary() {
        let database = Database::open_memory().expect("in-memory database");
        let (conversation_id, turn_id, run_id) = create_started_run(&database);
        let executor = DatabaseExecutor::new(database.clone(), 8).expect("database executor");
        let delivery = Arc::new(CaptureDelivery::default());
        let outboxes = AgentRunEventOutboxes::new(executor, delivery.clone());
        let outbox = outboxes
            .open(&conversation_id, &run_id)
            .await
            .expect("run outbox");
        let sentinel = "private-window-title-and-element-98d4";
        let request = ApprovalRequest::new(
            "approval-sensitive",
            "computer_control",
            &serde_json::json!({
                "action": "click",
                "observation_id": "observation-a",
                "window_id": 42,
                "element_id": "e7"
            }),
            ApprovalRisk::High,
            format!("Allow click in Editor window '{sentinel}' element '{sentinel}'?"),
        )
        .with_durable_reason(Some(
            "Allow click in app 'Editor'; window title redacted (39 character(s)); target e7 button with element name redacted (39 character(s)) at [1, 2, 30x20]."
                .to_string(),
        ));
        outbox
            .submit(
                AgentRunEvent::from_agent_event(&AgentEvent::ApprovalRequested { request })
                    .with_context(Some(&run_id), Some(&turn_id), None),
            )
            .expect("approval submission");
        outbox
            .submit(AgentRunEvent::terminal_status(
                &run_id,
                Some(&turn_id),
                0,
                "completed",
                "completed",
                None,
            ))
            .expect("terminal submission");
        outbox
            .wait_for_terminal_commit()
            .await
            .expect("terminal durability");

        let stored = database
            .list_agent_run_events(&run_id)
            .expect("durable run ledger");
        let stored_approval = stored
            .iter()
            .find(|event| event.kind == AgentRunEventKind::ApprovalRequested)
            .expect("stored approval");
        let stored_json = stored_approval.payload.to_string();
        assert!(!stored_json.contains(sentinel));
        assert!(stored_json.contains("window title redacted"));
        assert!(stored_json.contains("element name redacted"));
        assert!(!stored_json.contains("_durableRequest"));

        let delivered = delivery.events.lock().expect("capture lock").clone();
        let delivered_approval = delivered
            .iter()
            .find(|event| event.kind == AgentRunEventKind::ApprovalRequested)
            .expect("delivered approval");
        let delivered_json = delivered_approval.payload.to_string();
        assert!(delivered_json.contains(sentinel));
        assert!(!delivered_json.contains("_durableRequest"));
    }

    #[tokio::test]
    async fn ephemeral_tool_preview_is_ordered_but_not_written_to_the_durable_ledger() {
        let database = Database::open_memory().expect("in-memory database");
        let (conversation_id, turn_id, run_id) = create_started_run(&database);
        let executor = DatabaseExecutor::new(database.clone(), 8).expect("database executor");
        let delivery = Arc::new(CaptureDelivery::default());
        let outboxes = AgentRunEventOutboxes::new(executor, delivery.clone());
        let outbox = outboxes
            .open(&conversation_id, &run_id)
            .await
            .expect("run outbox");

        outbox
            .publish_ephemeral(ephemeral_tool_preview(&run_id, &turn_id))
            .expect("ephemeral preview submission");
        assert_eq!(
            tokio::time::timeout(Duration::from_secs(1), outbox.flush())
                .await
                .expect("ephemeral publication must not strand flush")
                .expect("ephemeral publication processed"),
            1
        );
        assert_eq!(
            outbox.durable_high_water(),
            Some(0),
            "live previews cannot be replayed from SQLite"
        );
        outbox
            .submit(AgentRunEvent::terminal_status(
                &run_id,
                Some(&turn_id),
                0,
                "completed",
                "completed",
                None,
            ))
            .expect("terminal submission");
        outbox
            .wait_for_terminal_commit()
            .await
            .expect("terminal durability");

        let stored = database
            .list_agent_run_events(&run_id)
            .expect("durable run ledger");
        assert_eq!(stored.len(), 1, "preview snapshots must not amplify SQLite");
        assert_eq!(stored[0].kind, AgentRunEventKind::Done);
        assert_eq!(
            stored[0].event_seq, 2,
            "the live sequence remains monotonic"
        );

        let delivered = delivery.events.lock().expect("capture lock").clone();
        assert_eq!(delivered.len(), 2);
        assert_eq!(delivered[0].kind, AgentRunEventKind::ToolProgress);
        assert_eq!(
            delivered[0].persistence,
            AgentRunEventPersistence::Ephemeral
        );
        assert_eq!(delivered[0].event_seq, 1);
        assert_eq!(delivered[1].kind, AgentRunEventKind::Done);
        assert_eq!(delivered[1].event_seq, 2);
    }

    #[test]
    fn saturated_ephemeral_preview_is_dropped_without_closing_the_run() {
        let run_id = "run-preview-pressure".to_string();
        let turn_id = "turn-preview-pressure".to_string();
        let preview = ephemeral_tool_preview(&run_id, &turn_id);
        let (sender, _receiver) = tokio::sync::mpsc::channel(LIVE_JOURNAL_MAX_BATCH + 1);
        let (_completion_tx, completion) =
            tokio::sync::watch::channel(AgentRunEventOutboxOutcome::Open);
        let (_durability_tx, durability) =
            tokio::sync::watch::channel(AgentRunEventOutboxDurability::Processed {
                through: 0,
                durable_head: 0,
            });
        let terminal_submitted = Arc::new(Mutex::new(false));
        let cancellation = CancellationToken::new();
        let outbox = AgentRunEventOutbox {
            run_id,
            conversation_id: "conversation-preview-pressure".to_string(),
            sender,
            terminal_submitted: terminal_submitted.clone(),
            submissions_paused: Arc::new(AtomicBool::new(false)),
            cancellation: cancellation.clone(),
            completion,
            accepted_high_water: Arc::new(AtomicU64::new(0)),
            durability,
        };

        for _ in 0..RUN_EVENT_OUTBOX_CAPACITY {
            outbox.publish_ephemeral(preview.clone()).unwrap();
        }
        assert_eq!(outbox.sender.capacity(), LIVE_JOURNAL_MAX_BATCH);
        assert_eq!(outbox.accepted_high_water.load(Ordering::Acquire), 1);
        outbox
            .submit(AgentRunEvent::terminal_status(
                &outbox.run_id,
                Some(&turn_id),
                0,
                "completed",
                "completed",
                None,
            ))
            .unwrap();
        assert_eq!(outbox.accepted_high_water.load(Ordering::Acquire), 2);
        assert!(!cancellation.is_cancelled());
        assert!(*terminal_submitted.lock().expect("terminal lock"));
    }

    #[tokio::test]
    async fn desktop_restart_creates_one_resumable_checkpoint_without_replaying_work() {
        let database = Database::open_memory().unwrap();
        let (_conversation, turn, run) = create_started_run(&database);
        let child = database
            .create_agent_subtask_run(&run, "worker", "review", None, None)
            .unwrap();
        database
            .mark_agent_subtask_run_started(&child.id, "running")
            .unwrap();
        let executor = DatabaseExecutor::new(database.clone(), 8).unwrap();
        let outboxes = AgentRunEventOutboxes::new(executor, Arc::new(CaptureDelivery::default()));
        let recovered = outboxes
            .recover_after_restart_with_checkpoints()
            .await
            .unwrap();
        assert_eq!(recovered.restored_suspensions, 1);
        assert_eq!(recovered.cancelled_runs, 0);
        assert_eq!(database.get_agent_task_run(&run).unwrap().status, "paused");
        assert_eq!(
            database.get_agent_subtask_run(&child.id).unwrap().status,
            "cancelled"
        );
        let checkpoint = database.build_task_resume_prompt(&run).unwrap();
        assert!(checkpoint.prompt.contains("app_restart_interrupted"));
        assert!(checkpoint.prompt.contains("Never redispatch"));
        assert_eq!(checkpoint.run.turn_id, turn);
        outboxes
            .recover_after_restart_with_checkpoints()
            .await
            .unwrap();
        assert_eq!(
            database.list_task_resume_checkpoints(&run).unwrap().len(),
            1
        );
    }

    #[tokio::test]
    async fn restart_recovery_terminalizes_bound_workflow_and_occurrence() {
        let database = Database::open_memory().expect("in-memory database");
        let (_conversation_id, _turn_id, task_run_id) = create_started_run(&database);
        let automation = database
            .save_workflow_automation_with_schedule_config(
                &SaveWorkflowAutomationInput {
                    id: None,
                    name: "restart-bound-workflow".into(),
                    description: String::new(),
                    workflow_template_id: "report_brief".into(),
                    prompt: "Run and survive restart reconciliation.".into(),
                    trigger: WorkflowAutomationTrigger::Schedule {
                        cron: "0 9 * * *".into(),
                    },
                    source_scope: Vec::new(),
                    approval_policy: WorkflowAutomationApprovalPolicy {
                        require_before_run: false,
                        allowed_tools: Vec::new(),
                        risk_level: "low".into(),
                    },
                    enabled: true,
                },
                &WorkflowAutomationScheduleConfig::default(),
            )
            .unwrap();
        let at = "2099-01-01T09:00:00Z";
        let due = database
            .list_due_workflow_automations(at)
            .unwrap()
            .into_iter()
            .find(|item| item.automation.id == automation.id)
            .unwrap();
        let claim = database
            .claim_workflow_automation_due_run_at(due, at, None)
            .unwrap();
        let workflow_run = claim.run.as_ref().unwrap();
        database
            .start_workflow_automation_run_at(&workflow_run.id, &task_run_id, None, at)
            .unwrap();

        let executor = DatabaseExecutor::new(database.clone(), 8).unwrap();
        let outboxes = AgentRunEventOutboxes::new(executor, Arc::new(CaptureDelivery::default()));
        let recovery = outboxes.recover_after_restart().await.unwrap();
        assert_eq!(recovery.cancelled_runs, 1);
        assert_eq!(
            database
                .get_workflow_automation_run(&workflow_run.id)
                .unwrap()
                .status,
            WorkflowAutomationRunStatus::Cancelled
        );
        assert_eq!(
            database
                .get_workflow_automation_occurrence(workflow_run.occurrence_id.as_deref().unwrap(),)
                .unwrap()
                .status,
            WorkflowAutomationOccurrenceStatus::Cancelled
        );
    }

    #[tokio::test]
    async fn persistence_failure_fails_closed_with_one_ephemeral_terminal() {
        let database = Database::open_memory().expect("in-memory database");
        let (conversation_id, turn_id, run_id) = create_started_run(&database);
        database
            .execute_batch_for_test(
                "CREATE TRIGGER fail_run_event_insert
                 BEFORE INSERT ON agent_run_events
                 BEGIN
                   SELECT RAISE(FAIL, 'forced run event persistence failure');
                 END;",
            )
            .expect("failure trigger");
        let executor = DatabaseExecutor::new(database.clone(), 8).expect("database executor");
        let delivery = Arc::new(CaptureDelivery::default());
        let outboxes = AgentRunEventOutboxes::new(executor.clone(), delivery.clone());
        let outbox = outboxes
            .open(&conversation_id, &run_id)
            .await
            .expect("run outbox");
        let cancellation = outbox.turn_cancellation_token();

        outbox
            .submit(AgentRunEvent::status_update(
                &run_id,
                Some(&turn_id),
                0,
                AgentRunPhase::Routing,
                "Routing",
                Some("running"),
                None,
            ))
            .expect("queued status event");
        assert!(matches!(
            outbox.wait_for_terminal_commit().await,
            Err(AgentRunEventOutboxFailure::Persistence { .. })
        ));

        assert!(cancellation.is_cancelled());
        assert_eq!(
            outbox.submit(AgentRunEvent::status_update(
                &run_id,
                Some(&turn_id),
                0,
                AgentRunPhase::Responding,
                "late",
                Some("running"),
                None,
            )),
            Err(AgentRunEventSubmitError::AlreadyClosed)
        );
        let events = delivery.events.lock().expect("capture lock").clone();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].persistence, AgentRunEventPersistence::Ephemeral);
        assert!(events[0].is_terminal());
        assert_eq!(events[0].event_seq, 2);
        assert_eq!(events[0].payload["reason"], "run_event_persistence_failed");
        let failed_run = database
            .get_agent_task_run(&run_id)
            .expect("failed task run");
        assert_eq!(failed_run.status, "failed");
        assert_eq!(
            failed_run.error_message.as_deref(),
            Some("run_event_persistence_failed")
        );

        drop(outbox);
        drop(outboxes);
        let restarted = AgentRunEventOutboxes::new(executor, delivery);
        let reopened = restarted
            .open(&conversation_id, &run_id)
            .await
            .expect("failed run outbox restores as closed");
        assert!(reopened.is_closed_for_submission());
        assert!(matches!(
            reopened.submit(AgentRunEvent::status_update(
                &run_id,
                Some(&turn_id),
                0,
                AgentRunPhase::Responding,
                "late after restart",
                Some("running"),
                None,
            )),
            Err(AgentRunEventSubmitError::AlreadyClosed)
        ));
    }

    #[tokio::test]
    async fn fail_closed_terminal_stays_above_ephemeral_and_failed_sequences() {
        let database = Database::open_memory().expect("in-memory database");
        let (conversation_id, turn_id, run_id) = create_started_run(&database);
        let executor = DatabaseExecutor::new(database.clone(), 8).expect("database executor");
        let delivery = Arc::new(CaptureDelivery::default());
        let outboxes = AgentRunEventOutboxes::new(executor, delivery.clone());
        let outbox = outboxes
            .open(&conversation_id, &run_id)
            .await
            .expect("run outbox");

        outbox
            .submit(AgentRunEvent::status_update(
                &run_id,
                Some(&turn_id),
                0,
                AgentRunPhase::Routing,
                "Stored status",
                Some("running"),
                None,
            ))
            .expect("durable status");
        assert_eq!(outbox.flush().await.expect("durable flush"), 1);

        outbox
            .publish_ephemeral(AgentRunEvent {
                version: AGENT_RUN_EVENT_VERSION,
                run_id: run_id.clone(),
                turn_id: turn_id.clone(),
                event_seq: 0,
                kind: AgentRunEventKind::ToolProgress,
                phase: AgentRunPhase::Tooling,
                visibility: AgentRunEventVisibility::User,
                persistence: AgentRunEventPersistence::Ephemeral,
                display_kind: AgentRunDisplayKind::Tool,
                importance: AgentRunEventImportance::Normal,
                label: "create_file".to_string(),
                status: Some("preparing".to_string()),
                payload: serde_json::json!({
                    "run": {
                        "callId": "call-preview",
                        "toolName": "create_file",
                        "status": "preparing"
                    }
                }),
                created_at: None,
            })
            .expect("ephemeral preview");
        assert_eq!(outbox.flush().await.expect("preview publication"), 2);

        database
            .execute_batch_for_test(
                "CREATE TRIGGER fail_later_run_event_insert
                 BEFORE INSERT ON agent_run_events
                 BEGIN
                   SELECT RAISE(FAIL, 'forced later persistence failure');
                 END;",
            )
            .expect("failure trigger");
        outbox
            .submit(AgentRunEvent::status_update(
                &run_id,
                Some(&turn_id),
                0,
                AgentRunPhase::Responding,
                "Cannot store",
                Some("running"),
                None,
            ))
            .expect("failed durable status");
        assert!(matches!(
            outbox.wait_for_terminal_commit().await,
            Err(AgentRunEventOutboxFailure::Persistence { .. })
        ));

        let stored = database
            .list_agent_run_events(&run_id)
            .expect("durable ledger");
        assert_eq!(stored.len(), 1);
        assert_eq!(stored[0].event_seq, 1);
        let delivered = delivery.events.lock().expect("capture lock").clone();
        assert_eq!(
            delivered
                .iter()
                .map(|event| event.event_seq)
                .collect::<Vec<_>>(),
            vec![1, 2, 4],
            "the safety terminal must exceed the failed durable sequence"
        );
        assert!(delivered[2].is_terminal());
        assert_eq!(
            delivered[2].persistence,
            AgentRunEventPersistence::Ephemeral
        );
    }

    #[tokio::test]
    async fn task_projection_failure_rolls_back_the_inserted_run_event_batch() {
        let database = Database::open_memory().expect("in-memory database");
        let (conversation_id, turn_id, run_id) = create_started_run(&database);
        database
            .execute_batch_for_test(
                "CREATE TRIGGER fail_task_projection
                 BEFORE UPDATE ON agent_task_runs
                 WHEN NEW.summary = 'Projection must fail'
                 BEGIN
                   SELECT RAISE(FAIL, 'forced task projection failure');
                 END;",
            )
            .expect("projection failure trigger");
        let executor = DatabaseExecutor::new(database.clone(), 8).expect("database executor");
        let delivery = Arc::new(CaptureDelivery::default());
        let outboxes = AgentRunEventOutboxes::new(executor, delivery.clone());
        let outbox = outboxes
            .open(&conversation_id, &run_id)
            .await
            .expect("run outbox");
        let cancellation = outbox.turn_cancellation_token();

        outbox
            .submit(AgentRunEvent::output_delta(
                &run_id,
                Some(&turn_id),
                0,
                "answer",
                crate::agent::StreamBlockChannel::Answer,
                4,
                " more",
            ))
            .unwrap();
        outbox
            .publish_ephemeral(ephemeral_tool_preview(&run_id, &turn_id))
            .unwrap();
        outbox
            .submit(AgentRunEvent::status_update(
                &run_id,
                Some(&turn_id),
                0,
                AgentRunPhase::Routing,
                "Projection must fail",
                Some("running"),
                None,
            ))
            .expect("queued semantic event");

        assert!(matches!(
            outbox.wait_for_terminal_commit().await,
            Err(AgentRunEventOutboxFailure::Persistence { .. })
        ));
        assert!(cancellation.is_cancelled());
        assert!(
            database
                .list_agent_run_events(&run_id)
                .expect("rolled-back run event ledger")
                .is_empty(),
            "the event insert must roll back with its failed task projection"
        );

        let events = delivery.events.lock().expect("capture lock").clone();
        assert_eq!(events.len(), 1);
        assert!(events[0].is_terminal());
        assert_eq!(events[0].event_seq, 4);
        assert_eq!(events[0].persistence, AgentRunEventPersistence::Ephemeral);
        assert_eq!(events[0].payload["reason"], "run_event_persistence_failed");

        let failed_run = database
            .get_agent_task_run(&run_id)
            .expect("best-effort failed task projection");
        assert_eq!(failed_run.status, "failed");
        assert_eq!(
            failed_run.error_message.as_deref(),
            Some("run_event_persistence_failed")
        );
    }

    #[tokio::test]
    async fn pause_after_ephemeral_tool_progress_keeps_a_resumable_run() {
        let database = Database::open_memory().unwrap();
        let (conversation_id, turn_id, run_id) = create_started_run(&database);
        let executor = DatabaseExecutor::new(database.clone(), 8).unwrap();
        let delivery = Arc::new(CaptureDelivery::default());
        let outboxes = AgentRunEventOutboxes::new(executor, delivery.clone());
        let outbox = outboxes.open(&conversation_id, &run_id).await.unwrap();
        for (offset, text) in [(0, "one"), (3, "two")] {
            outbox
                .submit(AgentRunEvent::output_delta(
                    &run_id,
                    Some(&turn_id),
                    0,
                    "answer",
                    crate::agent::StreamBlockChannel::Answer,
                    offset,
                    text,
                ))
                .unwrap();
        }
        outbox
            .publish_ephemeral(ephemeral_tool_preview(&run_id, &turn_id))
            .unwrap();
        let paused = outbox.pause_with_checkpoint(&turn_id, "user_stop").await;
        assert!(
            paused.is_ok(),
            "ephemeral preview gaps must not turn Stop into a persistence failure: {paused:?}"
        );
        assert_eq!(
            database.get_agent_task_run(&run_id).unwrap().status,
            "paused"
        );
        let persisted = database.list_agent_run_events(&run_id).unwrap();
        assert_eq!(
            persisted
                .iter()
                .map(|event| event.event_seq)
                .collect::<Vec<_>>(),
            [1, 2, 4]
        );
        let delivered = delivery.events.lock().unwrap();
        assert_eq!(
            delivered
                .iter()
                .map(|event| event.event_seq)
                .collect::<Vec<_>>(),
            [1, 2, 3, 4]
        );
    }

    #[tokio::test]
    async fn pause_projection_failure_rolls_back_checkpoint_and_run_event_together() {
        let database = Database::open_memory().expect("in-memory database");
        let (conversation_id, turn_id, run_id) = create_started_run(&database);
        database
            .execute_batch_for_test(
                "CREATE TRIGGER fail_pause_turn_projection
                 BEFORE UPDATE ON conversation_turns
                 WHEN NEW.status = 'paused'
                 BEGIN
                   SELECT RAISE(FAIL, 'forced pause turn projection failure');
                 END;",
            )
            .expect("pause boundary failure trigger");
        let executor = DatabaseExecutor::new(database.clone(), 8).expect("database executor");
        let delivery = Arc::new(CaptureDelivery::default());
        let outboxes = AgentRunEventOutboxes::new(executor, delivery.clone());
        let outbox = outboxes
            .open(&conversation_id, &run_id)
            .await
            .expect("run outbox");

        assert!(outbox
            .pause_with_checkpoint(&turn_id, "user_pause")
            .await
            .is_err());

        assert!(database
            .list_task_resume_checkpoints(&run_id)
            .expect("rolled-back checkpoints")
            .is_empty());
        assert!(database
            .list_agent_run_events(&run_id)
            .expect("rolled-back run ledger")
            .is_empty());
        assert_eq!(
            database
                .get_agent_task_run(&run_id)
                .expect("fail-closed task")
                .status,
            "failed"
        );
        assert_eq!(
            database
                .get_conversation_turn(&turn_id)
                .expect("uncommitted turn projection")
                .status,
            "running"
        );
        let delivered = delivery.events.lock().expect("capture lock").clone();
        assert_eq!(delivered.len(), 1);
        assert!(delivered[0].is_terminal());
        assert_eq!(
            delivered[0].persistence,
            AgentRunEventPersistence::Ephemeral
        );
        assert_ne!(delivered[0].phase, AgentRunPhase::Paused);
    }

    #[tokio::test]
    async fn provider_connection_pause_is_resumable_and_preserves_action_reconciliation() {
        let database = Database::open_memory().unwrap();
        let (conversation_id, turn_id, run_id) = create_started_run(&database);
        let executor = DatabaseExecutor::new(database.clone(), 8).unwrap();
        let delivery = Arc::new(CaptureDelivery::default());
        let outboxes = AgentRunEventOutboxes::new(executor, delivery);
        let outbox = outboxes.open(&conversation_id, &run_id).await.unwrap();
        let checkpoint = outbox
            .pause_with_checkpoint(
                &turn_id,
                "connection_interrupted_requires_action_reconciliation:provider_hosted_action",
            )
            .await
            .unwrap();
        assert!(checkpoint.resume_prompt.contains("provider_hosted_action"));
        assert!(checkpoint.resume_prompt.contains("Never redispatch"));
        assert_eq!(
            database.get_agent_task_run(&run_id).unwrap().status,
            "paused"
        );
        assert_eq!(
            database.get_conversation_turn(&turn_id).unwrap().status,
            "paused"
        );
        let events = database.list_agent_run_events(&run_id).unwrap();
        assert_eq!(events.len(), 1);
        assert!(!events[0].is_terminal());
        assert_eq!(
            database
                .list_task_resume_checkpoints(&run_id)
                .unwrap()
                .len(),
            1
        );
    }
}
