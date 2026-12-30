//! Interactive control workflows have no unattended scheduler entry point.
//! The open panel requests a ticket, then drives the ordinary agent launch.
//! A ticket opens one run. The run can advance through all remaining steps,
//! but only one fresh, class-matched gesture can be in flight. The host
//! checks each result before releasing the next operation.
use super::{validate_task_transition, TaskOrchestratorState as State};
use crate::{
    control_history::{self as history, task::Checklist},
    db::Database,
    error::CoreError,
    workflow_automation::WorkflowAutomationApprovalPolicy,
    workflow_scheduler::WorkflowScheduleWorkspacePolicy,
};
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use uuid::Uuid;
type Receiver = (u64, u32, u64);
const MAX_RENEWALS: u8 = 24;
const MAX_RECOVERY_READS: u8 = 2;

/// Ordinary progress does not spend renewals. They cover interrupted
/// turns, exhausted model budgets and explicit retries of unstarted work.
fn budget(steps: usize) -> (u8, i64) {
    // Even a provider ending each turn after a single verified gesture
    // can complete the checklist. No-progress retries still cost tickets.
    let count = steps.min(usize::from(MAX_RENEWALS)) as u8;
    (count.max(3), (i64::from(count) * 75).clamp(300, 1800))
}

fn eligible_workspace(conn: &Connection, chat: &str) -> Result<bool, CoreError> {
    Ok(conn.query_row("SELECT EXISTS(SELECT 1 FROM conversations WHERE id=?1 AND archived_at IS NULL AND project_id IS NULL)",[chat],|r|r.get(0))?)
}

pub fn enabled() -> bool {
    cfg!(all(windows, feature = "desktop-control"))
        && ["NEXA_CONTROL_WORKFLOWS", "NEXA_CONTROL_TASK_DRIVER"]
            .iter()
            .all(|key| {
                std::env::var(key).map_or(true, |s| !matches!(s.trim(), "0" | "off" | "false"))
            })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Command {
    pub workspace: String,
    pub owner: String,
    pub epoch: String,
    pub action: String,
    pub connection_id: String,
    pub model: String,
    pub id: Option<String>,
    pub message: Option<String>,
    #[serde(default)]
    pub approved: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    id: String,
    state: &'static str,
    matched_steps: usize,
    total_steps: usize,
    remaining: u8,
    limit: u8,
    expires_at: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    ticket: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Lease {
    workspace: String,
    id: String,
    run: String,
    turn: String,
    owner: String,
    live: Option<Arc<AtomicBool>>,
    // Bound before admission so Stop also reaches a gesture queued behind
    // the camera or an OS worker. Never look up a replacement turn on Stop.
    session: Arc<std::sync::OnceLock<crate::tools::computer_use_tool::ControlSession>>,
}

#[derive(Serialize, Deserialize)]
struct Grant {
    owner: String,
    actor: String,
    model: String,
    route: String,
    privacy: String,
    statement: String,
    #[serde(default)]
    origin_turn: Option<String>,
    policy: WorkflowAutomationApprovalPolicy,
    workspace_policy: WorkflowScheduleWorkspacePolicy,
    expires: i64,
    state: State,
    remaining: u8,
    ticket: Option<String>,
    run: Option<String>,
    turn: Option<String>,
    target: Option<Receiver>,
    observed: bool,
    in_flight: bool,
    #[serde(default)]
    last_input_frame: Option<u64>,
    #[serde(default)]
    recovery_reads: u8,
    verified: bool,
    task: Checklist,
    reason: Option<String>,
}

fn refused() -> CoreError {
    CoreError::InvalidInput("The interactive control workflow is unavailable, expired or no longer matches this task. No further input is authorized.".into())
}
fn digest(text: &str) -> String {
    blake3::hash(text.as_bytes()).to_hex().to_string()
}
fn now(conn: &Connection) -> Result<i64, CoreError> {
    Ok(conn.query_row("SELECT unixepoch()", [], |r| r.get(0))?)
}
fn route(conn: &Connection, actor: &str) -> Result<String, CoreError> {
    let raw:String=conn.query_row("SELECT json_array(id,provider,base_url,provider_endpoint_id,model,updated_at,hex(api_key))
        FROM agent_configs WHERE id=?1",[actor],|r|r.get(0)).optional()?.ok_or_else(refused)?;
    Ok(digest(&raw))
}
fn privacy(conn: &Connection) -> Result<String, CoreError> {
    Ok(conn.query_row(
        "SELECT revision FROM privacy_chat_state WHERE id=1",
        [],
        |r| r.get(0),
    )?)
}

fn load(conn: &Connection, chat: &str, id: &str) -> Result<Grant, CoreError> {
    let blob: String = conn
        .query_row(
            "SELECT sealed FROM control_workflows WHERE workspace=?1 AND workflow_id=?2",
            params![chat, id],
            |r| r.get(0),
        )
        .optional()?
        .ok_or_else(refused)?;
    Ok(serde_json::from_str(&history::open(
        chat,
        id,
        "control_workflow",
        &blob,
    )?)?)
}
fn store(conn: &Connection, chat: &str, id: &str, g: &Grant) -> Result<(), CoreError> {
    let blob = history::seal(chat, id, "control_workflow", &serde_json::to_string(g)?)?;
    conn.execute("INSERT INTO control_workflows(workspace,workflow_id,sealed,expires_at) VALUES(?1,?2,?3,?4)
        ON CONFLICT(workspace) DO UPDATE SET workflow_id=excluded.workflow_id,sealed=excluded.sealed,expires_at=excluded.expires_at",
        params![chat,id,blob,g.expires])?;
    Ok(())
}
fn newest(conn: &Connection, chat: &str) -> Result<Option<String>, CoreError> {
    Ok(conn
        .query_row(
            "SELECT id FROM agent_task_runs WHERE conversation_id=?1 ORDER BY rowid DESC LIMIT 1",
            [chat],
            |r| r.get(0),
        )
        .optional()?)
}
fn busy(conn: &Connection, chat: &str) -> Result<bool, CoreError> {
    Ok(conn.query_row("SELECT EXISTS(SELECT 1 FROM agent_task_runs WHERE conversation_id=?1 AND finished_at IS NULL)",[chat],|r|r.get(0))?)
}

/// Read-only history lookup. Return the original user request even when
/// the most recent turn merely said "continue". Never expose a ticket or
/// an observation. The same checks run again under the writer transaction.
pub(crate) fn recovery_preview(
    conn: &Connection,
    chat: &str,
    actor: &str,
    model: &str,
) -> Result<Option<Value>, CoreError> {
    if !enabled()
        || !chat.starts_with("fast-control-")
        || !crate::app_settings::control_workflow_allowed(conn)?
    {
        return Ok(None);
    }
    let Some(id) = conn.query_row(
        "SELECT workflow_id FROM control_workflows WHERE workspace=?1 AND expires_at>unixepoch()",
        [chat], |r| r.get::<_,String>(0),
    ).optional()? else { return Ok(None) };
    let g = load(conn, chat, &id)?;
    if g.actor != actor || g.model != model || g.valid(conn, chat).is_err() {
        return Ok(None);
    }
    g.preview(conn, chat, &id)
}

impl Grant {
    fn transition(&mut self, to: State) -> Result<(), CoreError> {
        validate_task_transition(self.state, to).map_err(|_| refused())?;
        self.state = to;
        Ok(())
    }
    fn valid(&self, conn: &Connection, chat: &str) -> Result<(), CoreError> {
        if now(conn)? >= self.expires
            || !eligible_workspace(conn, chat)?
            || !self.task.workflow_navigation()
            || route(conn, &self.actor)? != self.route
            || privacy(conn)? != self.privacy
            || !self.policy.require_before_run
            || self.policy.allowed_tools != ["computer_use"]
            || self.workspace_policy != WorkflowScheduleWorkspacePolicy::DenyWrites
            || self.remaining > budget(self.task.position() + self.task.remaining()).0
        {
            return Err(refused());
        }
        Ok(())
    }
    fn issue(&mut self, id: &str) -> String {
        let token = format!("{id}.{}", Uuid::new_v4());
        self.ticket = Some(digest(&token));
        token
    }
    fn stop(&mut self, reason: &str) {
        self.state = State::Failed;
        self.reason = Some(reason.into());
        self.ticket = None;
    }
    fn status(&self, id: String, ticket: Option<String>) -> Status {
        let state = match self.state {
            State::Queued => "queued",
            State::Running => "running",
            State::Resuming => "ready",
            State::Completed => "done",
            State::Cancelled => "cancelled",
            State::Paused => "paused",
            State::TimedOut => "expired",
            _ => "blocked",
        };
        Status {
            id,
            state,
            matched_steps: self.task.position(),
            total_steps: self.task.position() + self.task.remaining(),
            remaining: self.remaining,
            limit: budget(self.task.position() + self.task.remaining()).0,
            expires_at: self.expires,
            ticket,
            reason: self.reason.clone(),
        }
    }
    fn preview(&self, conn: &Connection, chat: &str, id: &str) -> Result<Option<Value>, CoreError> {
        let (Some(previous), Some(turn)) = (self.run.as_deref(), self.turn.as_deref()) else {
            return Ok(None);
        };
        if !matches!(self.state, State::Running | State::Paused | State::Resuming)
            || self.in_flight
            || self.target.is_none()
            || !self.task.can_continue()
            || self.remaining == 0
            || newest(conn, chat)?.as_deref() != Some(previous)
        {
            return Ok(None);
        }
        let Some(note) =
            history::read_note(conn, chat, turn)?.filter(|n| !n.uncertain && n.task == self.task)
        else {
            return Ok(None);
        };
        let ready: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM agent_task_runs WHERE id=?1 AND turn_id=?2
                AND conversation_id=?3 AND status='completed' AND finished_at IS NOT NULL)",
            params![previous, turn, chat],
            |r| r.get(0),
        )?;
        if !ready && self.pause_reason(conn, chat)?.is_none() {
            return Ok(None);
        }
        let Some(request) = history::task::original_request(conn, chat, turn, &note)? else {
            return Ok(None);
        };
        if self.origin_turn.as_deref() != Some(note.task_id.as_deref().unwrap_or(turn))
            || digest(&request) != self.statement
        {
            return Ok(None);
        }
        let key = digest(&serde_json::to_string(&(
            id,
            previous,
            &self.owner,
            self.remaining,
            self.task.position(),
            &self.statement,
            &self.ticket,
        ))?);
        Ok(Some(serde_json::json!({
            "request":request,"workflowId":id,"recoveryKey":key,"remaining":self.task.remaining(),
            "delivered":self.task.position(),"uncertain":false
        })))
    }

    /// Only a durable provider interruption, application restart, or the
    /// panel's own Pause decision can transfer a parked run. A user Stop
    /// or any per-action reconciliation requirement stays fenced.
    fn pause_reason(
        &self,
        conn: &Connection,
        chat: &str,
    ) -> Result<Option<&'static str>, CoreError> {
        let reason = conn.query_row(
            "SELECT c.reason FROM agent_task_runs r JOIN task_resume_checkpoints c ON c.run_id=r.id
             WHERE r.id=?1 AND r.turn_id=?2 AND r.conversation_id=?3 AND r.status='paused'
             AND r.finished_at IS NULL AND c.response_message_id IS NULL
             AND c.rowid=(SELECT max(rowid) FROM task_resume_checkpoints WHERE run_id=r.id)",
            params![self.run, self.turn, chat], |r| r.get::<_,String>(0)
        ).optional()?;
        Ok(match reason.as_deref() {
            Some("provider_connection_interrupted") => Some("connection_interrupted"),
            Some("user_stop_requires_action_reconciliation:app_restart_interrupted") => {
                Some("restarted")
            }
            Some("user_stop")
                if self.state == State::Paused && self.reason.as_deref() == Some("paused") =>
            {
                Some("paused")
            }
            _ => None,
        })
    }

    fn settle(&mut self, conn: &Connection, chat: &str, manual: bool) -> Result<(), CoreError> {
        let previous = self.run.as_deref().ok_or_else(refused)?;
        if newest(conn, chat)?.as_deref() != Some(previous) {
            self.stop("superseded");
            return Ok(());
        }
        let (status,finished):(String,bool)=conn.query_row(
            "SELECT status,finished_at IS NOT NULL FROM agent_task_runs WHERE id=?1 AND conversation_id=?2 AND turn_id=?3",
            params![previous,chat,self.turn],|r|Ok((r.get(0)?,r.get(1)?)))?;
        if !finished && status != "paused" {
            return Ok(());
        }
        let Some(note) = history::read_note(conn, chat, self.turn.as_deref().ok_or_else(refused)?)?
        else {
            self.stop("missing_checkpoint");
            return Ok(());
        };
        if self.in_flight || note.uncertain || note.task.paused() || note.task != self.task {
            self.stop("unverified");
            return Ok(());
        }
        if !self.task.pending() {
            if self.state == State::Running && self.verified && status == "completed" {
                self.transition(State::Completed)?
            } else {
                self.stop("unverified")
            }
            return Ok(());
        }
        if self.remaining == 0 {
            self.stop("budget");
            return Ok(());
        }
        if status == "cancelled" {
            self.transition(State::Cancelled)?;
            return Ok(());
        }
        if status == "paused" {
            let Some(reason) = self.pause_reason(conn, chat)? else {
                self.stop("unverified");
                return Ok(());
            };
            if !manual {
                self.transition(State::Paused)?;
                self.reason = Some(reason.into());
                return Ok(());
            }
            crate::run_event_outbox::retire_paused_control_run(
                conn,
                chat,
                previous,
                self.turn.as_deref().ok_or_else(refused)?,
            )?;
        }
        if busy(conn, chat)? {
            return Err(refused());
        }
        if self.state == State::Running {
            self.transition(State::Paused)?;
            if !manual && (!self.verified || status != "completed") {
                self.reason = Some("no_progress".into());
                return Ok(());
            }
        }
        if self.state == State::Paused && (manual || self.verified) {
            self.transition(State::Resuming)?;
            self.reason = None;
            self.remaining -= 1;
        }
        Ok(())
    }
}

impl Database {
    /// Called exclusively by the main-window control-panel command. Each
    /// claim, cancellation and continuation consumes the same row under an
    /// immediate transaction. Concurrent polls cannot obtain two tickets.
    pub fn control_workflow_command(&self, cmd: Command) -> Result<Status, CoreError> {
        let mut db = self.conn();
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if cmd.action != "cancel"
            && (!enabled() || !crate::app_settings::control_workflow_allowed(&tx)?)
        {
            return Err(refused());
        }
        let status = command(&tx, cmd)?;
        tx.commit()?;
        Ok(status)
    }

    /// Consume an opaque ticket before the executor gets any tools. A
    /// resume message alone cannot grant workflow authority.
    #[allow(clippy::too_many_arguments)]
    pub fn bind_control_workflow(
        &self,
        chat: &str,
        run: &str,
        turn: &str,
        actor: &str,
        model: &str,
        words: &str,
        ticket: &str,
    ) -> Result<Lease, CoreError> {
        let id = ticket.split_once('.').ok_or_else(refused)?.0;
        let mut db = self.conn();
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if !enabled() || !crate::app_settings::control_workflow_allowed(&tx)? {
            return Err(refused());
        }
        let mut g = load(&tx, chat, id)?;
        g.valid(&tx, chat)?;
        let latest:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM agent_task_runs r JOIN messages m ON m.id=r.user_message_id
             JOIN agent_configs a ON a.id=?4
             WHERE r.conversation_id=?1 AND r.id=?2 AND r.turn_id=?3 AND r.finished_at IS NULL
             AND m.conversation_id=?1 AND m.display_artifact_kind='fastComputerUse'
             AND r.provider=a.provider AND r.model=?5 AND r.privacy_revision=?6
             AND NOT EXISTS(SELECT 1 FROM agent_task_runs other WHERE other.conversation_id=?1 AND other.id<>?2 AND other.finished_at IS NULL))",
             params![chat,run,turn,actor,model,g.privacy],|r|r.get(0))?;
        if !latest
            || newest(&tx, chat)?.as_deref() != Some(run)
            || g.actor != actor
            || g.model != model
            || g.ticket.as_deref() != Some(digest(ticket).as_str())
        {
            return Err(refused());
        }
        match g.state {
            State::Queued if digest(words) == g.statement => {
                g.origin_turn = Some(turn.into());
            }
            State::Resuming if matches!(words, "继续" | "continue") => {
                let prior:Option<String>=tx.query_row("SELECT id FROM agent_task_runs WHERE conversation_id=?1 AND id<>?2 ORDER BY rowid DESC LIMIT 1",
                    params![chat,run],|r|r.get(0)).optional()?;
                if prior != g.run {
                    return Err(refused());
                }
                g.task.resumed = true;
            }
            _ => return Err(refused()),
        }
        g.transition(State::Running)?;
        g.ticket = None;
        g.run = Some(run.into());
        g.turn = Some(turn.into());
        g.verified = false;
        g.observed = false;
        g.in_flight = false;
        g.last_input_frame = None;
        store(&tx, chat, id, &g)?;
        tx.commit()?;
        Ok(Lease {
            workspace: chat.into(),
            id: id.into(),
            run: run.into(),
            turn: turn.into(),
            owner: g.owner,
            live: None,
            session: Arc::default(),
        })
    }
}

fn command(conn: &Connection, cmd: Command) -> Result<Status, CoreError> {
    let chat = &cmd.workspace;
    if !chat.starts_with("fast-control-")
        || chat.len() > 128
        || cmd.owner.is_empty()
        || cmd.epoch.is_empty()
        || cmd.model.is_empty()
    {
        return Err(refused());
    }
    let owner = digest(&serde_json::to_string(&(&cmd.owner, &cmd.epoch))?);
    let mut ticket = None;
    let (id, mut g) = if cmd.action == "approve" {
        let words = cmd.message.as_deref().ok_or_else(refused)?;
        let task = Checklist::start(words);
        if !cmd.approved
            || !task.workflow_navigation()
            || busy(conn, chat)?
            || history::task::request_body(words) != words
            || crate::live_analysis::control_session::sensitive_words(words)
            || !eligible_workspace(conn, chat)?
        {
            return Err(refused());
        }
        conn.execute(
            "DELETE FROM control_workflows WHERE expires_at<=unixepoch()",
            [],
        )?;
        if let Some(old) = conn
            .query_row(
                "SELECT workflow_id FROM control_workflows WHERE workspace=?1",
                [chat],
                |r| r.get::<_, String>(0),
            )
            .optional()?
        {
            if !load(conn, chat, &old)?.state.is_terminal() {
                return Err(refused());
            }
        }
        let id = Uuid::new_v4().to_string();
        let (limit, ttl) = budget(task.remaining());
        let mut grant = Grant {
            owner,
            route: route(conn, &cmd.connection_id)?,
            actor: cmd.connection_id,
            model: cmd.model,
            privacy: privacy(conn)?,
            statement: digest(words),
            origin_turn: None,
            task,
            expires: now(conn)? + ttl,
            state: State::Draft,
            remaining: limit,
            last_input_frame: None,
            recovery_reads: 0,
            target: None,
            ticket: None,
            run: None,
            turn: None,
            in_flight: false,
            verified: false,
            observed: false,
            reason: None,
            workspace_policy: WorkflowScheduleWorkspacePolicy::DenyWrites,
            policy: WorkflowAutomationApprovalPolicy {
                require_before_run: true,
                allowed_tools: vec!["computer_use".into()],
                risk_level: "high".into(),
            },
        };
        grant.transition(State::Queued)?;
        ticket = Some(grant.issue(&id));
        (id, grant)
    } else {
        let id = cmd.id.ok_or_else(refused)?;
        let mut g = load(conn, chat, &id)?;
        if g.actor != cmd.connection_id || g.model != cmd.model {
            return Err(refused());
        }
        if cmd.action == "rebind" {
            g.valid(conn, chat)?;
            let preview = g.preview(conn, chat, &id)?.ok_or_else(refused)?;
            if !cmd.approved
                || owner == g.owner
                || cmd.message.as_deref() != preview["recoveryKey"].as_str()
            {
                return Err(refused());
            }
            if g.state == State::Resuming {
                // A lost, unconsumed ticket is invalidated, never replayed.
                g.remaining -= 1;
            } else {
                g.settle(conn, chat, true)?;
            }
            if g.state != State::Resuming {
                return Err(refused());
            }
            g.owner = owner;
            g.ticket = None;
            g.observed = false;
        } else if g.owner != owner {
            return Err(refused());
        } else if cmd.action == "progress" {
            // An active stream can outlive the database commit. A UI refresh
            // must never settle the run, consume a renewal or issue a ticket.
            g.valid(conn, chat)?;
            return Ok(g.status(id, None));
        } else if !g.state.is_terminal() {
            if cmd.action == "cancel" {
                g.transition(State::Cancelled)?;
                g.ticket = None
            } else if now(conn)? >= g.expires {
                g.state = State::TimedOut;
                g.ticket = None
            } else if g.valid(conn, chat).is_err() {
                g.stop("route_changed")
            } else {
                match cmd.action.as_str() {
                    "pause" if g.state == State::Running => {
                        g.transition(State::Paused)?;
                        g.reason = Some("paused".into());
                    }
                    "poll" if g.state == State::Running => g.settle(conn, chat, false)?,
                    "poll" => {}
                    "resume" | "retry" if g.state == State::Paused && cmd.approved => {
                        g.settle(conn, chat, true)?
                    }
                    _ => return Err(refused()),
                }
            }
        }
        (id, g)
    };
    if g.state == State::Resuming && g.ticket.is_none() {
        ticket = Some(g.issue(&id))
    }
    store(conn, chat, &id, &g)?;
    Ok(g.status(id, ticket))
}

impl Lease {
    /// A durable ticket alone cannot survive a closed panel or renderer.
    pub fn attach_panel(
        mut self,
        owner: &str,
        epoch: &str,
        live: Arc<AtomicBool>,
    ) -> Result<Self, CoreError> {
        if !live.load(Ordering::Acquire)
            || digest(&serde_json::to_string(&(owner, epoch))?) != self.owner
        {
            return Err(refused());
        }
        self.live = Some(live);
        Ok(self)
    }
    fn active(&self) -> bool {
        self.live
            .as_ref()
            .is_some_and(|v| v.load(Ordering::Acquire))
    }
    pub fn revoke(&self) {
        if let Some(live) = &self.live {
            live.store(false, Ordering::Release)
        }
        if let Some(session) = self.session.get() {
            session.stop();
        }
    }
    #[cfg(all(windows, feature = "desktop-control"))]
    fn bind_native_stop(&self) -> Result<(), CoreError> {
        self.session.get_or_init(|| {
            crate::tools::computer_use_tool::control_session(
                Some(&self.workspace),
                Some(&self.turn),
            )
        });
        // Revoke can race the first binding. In either order, the native
        // input fence closes before the gesture can pass admission.
        if !self.active() {
            self.revoke();
            return Err(refused());
        }
        Ok(())
    }
    fn access<T>(
        &self,
        db: &Database,
        edit: impl FnOnce(&mut Grant) -> Result<T, CoreError>,
    ) -> Result<T, CoreError> {
        if !self.active() || !enabled() {
            self.revoke();
            return Err(refused());
        }
        let mut db = db.conn();
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if !crate::app_settings::control_workflow_allowed(&tx)? {
            self.revoke();
            return Err(refused());
        }
        let mut g = load(&tx, &self.workspace, &self.id)?;
        if g.valid(&tx, &self.workspace).is_err() {
            self.revoke();
            if !g.state.is_terminal() {
                if now(&tx)? >= g.expires {
                    g.state = State::TimedOut;
                    g.ticket = None;
                } else {
                    g.stop("route_changed");
                }
                store(&tx, &self.workspace, &self.id, &g)?;
                tx.commit()?;
            }
            return Err(refused());
        }
        if g.state!=State::Running || g.owner != self.owner || g.run.as_ref()!=Some(&self.run) || g.turn.as_ref()!=Some(&self.turn)
            || newest(&tx,&self.workspace)?.as_ref()!=Some(&self.run)
            || !tx.query_row("SELECT EXISTS(SELECT 1 FROM agent_task_runs WHERE id=?1 AND finished_at IS NULL AND status='running')",[&self.run],|r|r.get::<_,bool>(0))?
        {return Err(refused())}
        let result = edit(&mut g)?;
        if !self.active() {
            return Err(refused());
        }
        store(&tx, &self.workspace, &self.id, &g)?;
        tx.commit()?;
        Ok(result)
    }

    pub(crate) fn validate(
        &self,
        db: &Database,
        note: &history::Note,
    ) -> Result<String, CoreError> {
        self.access(db,|g|{
            if note.uncertain || note.task!=g.task || note.task.paused() || g.in_flight || g.verified
                || g.origin_turn.as_deref() != Some(note.task_id.as_deref().unwrap_or(&self.turn)) {
                return Err(refused());
            }
            if g.task.workflow_action().is_none() {
                return Err(refused());
            }
            Ok(format!("This run starts with {} operations matched. Use the current computer_use definition for the next step as the host confirms each effect. Continue in the original window with one fresh frame-bound gesture at a time. Never replay a completed step, submit, change apps or combine gestures. Only an explicit Tab or ReverseTab step permits press with tab or shift+tab respectively, after review. Stop on ambiguity, refusal, cancellation or unconfirmed effects. Report the outcome after all steps or a blocker.",g.task.position()))
        })
    }
    pub(crate) fn receipt(
        &self,
        db: &Database,
        note: &history::Note,
        verified_ir: bool,
    ) -> Result<(), CoreError> {
        self.access(db, |g| {
            if g.in_flight {
                if verified_ir
                    && !note.uncertain
                    && !note.task.paused()
                    && note.task.advances(&g.task)
                {
                    g.task = note.task.clone();
                    g.in_flight = false;
                    g.verified = true;
                    g.recovery_reads = 0;
                } else {
                    g.stop("unverified");
                }
            } else if note.uncertain || note.task.paused() {
                g.stop("unverified");
            }
            Ok(())
        })
    }
    /// Release the active slot solely for host-proven, pre-dispatch races.
    /// A new read and a newly planned gesture are required. Never replay.
    pub(crate) fn recover(
        &self,
        db: &Database,
        note: &history::Note,
        meta: &Value,
    ) -> Result<bool, CoreError> {
        if !history::task::retryable_desktop_read(meta) {
            return Ok(false);
        }
        self.access(db, |g| {
            if g.recovery_reads >= MAX_RECOVERY_READS
                || note.uncertain
                || note.task.paused()
                || g.task != note.task
                || !g.task.pending()
            {
                return Ok(false);
            }
            g.in_flight = false;
            g.observed = false;
            g.recovery_reads += 1;
            Ok(true)
        })
    }
    pub(crate) fn admit(
        &self,
        ctx: &crate::tools::ToolExecutionContext<'_>,
        tool: &dyn crate::tools::Tool,
        args: &Value,
    ) -> Result<(), CoreError> {
        if ctx.conversation_id != Some(self.workspace.as_str())
            || ctx.turn_id != Some(self.turn.as_str())
            || ctx.cancel_token.is_some_and(|c| c.is_cancelled())
            || tool.name() != "nexa_desktop"
        {
            return Err(refused());
        }
        #[cfg(all(windows, feature = "desktop-control"))]
        {
            self.bind_native_stop()?;
            let camera = tool.desktop_camera(&self.workspace).ok_or_else(refused)?;
            self.access(ctx.db, |g| {
                let target =
                    crate::tools::computer_use_tool::workflow_foreground().ok_or_else(refused)?;
                if g.in_flight || !g.task.pending() || g.target.is_some_and(|old| old != target) {
                    return Err(refused());
                }
                if args["action"] == "observe" {
                    if !crate::live_analysis::fast_control::valid_proposal(args)
                        || args.as_object().is_none_or(|a| {
                            a.keys()
                                .any(|k| !matches!(k.as_str(), "action" | "wait_ms"))
                        })
                    {
                        return Err(refused());
                    }
                    g.target = Some(target);
                    g.observed = false;
                    return Ok(());
                }
                let frame = args["frame"].as_u64().ok_or_else(refused)?;
                if !camera.non_shell_foreground(frame) || camera.receiver(args) != Some(target) {
                    return Err(refused());
                }
                g.reserve_input(args, target)
            })
        }
        #[cfg(not(all(windows, feature = "desktop-control")))]
        {
            let _ = args;
            Err(refused())
        }
    }

    pub(crate) fn observed(
        &self,
        db: &Database,
        tool: &dyn crate::tools::Tool,
        meta: Option<&Value>,
    ) -> Result<(), CoreError> {
        #[cfg(all(windows, feature = "desktop-control"))]
        {
            let camera = tool.desktop_camera(&self.workspace).ok_or_else(refused)?;
            let frame = meta
                .and_then(|v| v["data"]["frame"].as_u64())
                .ok_or_else(refused)?;
            self.access(db, |g| {
                if !camera.non_shell_foreground(frame)
                    || camera.inventory_foreground(frame) != g.target
                    || g.target.is_none()
                {
                    return Err(refused());
                }
                g.observed = true;
                Ok(())
            })
        }
        #[cfg(not(all(windows, feature = "desktop-control")))]
        {
            let _ = (tool, meta, db);
            Err(refused())
        }
    }
}

fn gesture_fields(action: &str) -> Option<&'static [&'static str]> {
    Some(match action {
        "click" => &["action", "frame", "x", "y", "button", "click_count"],
        "move" => &["action", "frame", "x", "y"],
        "type" => &["action", "frame", "text"],
        "press" => &["action", "frame", "key_sequence"],
        "drag" => &["action", "frame", "x", "y", "to_x", "to_y"],
        "scroll" => &["action", "frame", "x", "y", "scroll_x", "scroll_y"],
        _ => return None,
    })
}

/// Project only the current approved operation and a fresh observation.
/// Never advertise a compound click/type or a batch the lease would deny.
/// The projection cannot enable an action the original tool did not offer.
pub(crate) fn step_definition(
    original: &crate::llm::ToolDefinition,
    task: &Checklist,
) -> Option<crate::llm::ToolDefinition> {
    let action = task.workflow_action()?;
    let allowed = gesture_fields(action)?;
    let mut tool = original.clone();
    let fields = tool.parameters["properties"].as_object_mut()?;
    let actions = fields.get_mut("action")?["enum"].as_array_mut()?;
    actions.retain(|op| op == "observe" || op == action);
    if !actions.iter().any(|op| op == action) || !actions.iter().any(|op| op == "observe") {
        return None;
    }
    fields.retain(|name, _| {
        allowed.contains(&name.as_str())
            || name == "wait_ms"
            || (name == "wait_for" && !matches!(action, "type" | "press"))
    });
    if let Some(key) = task.workflow_key() {
        *fields.get_mut("key_sequence")? = serde_json::json!({"type":"string","enum":[key]});
    }
    if let Some(button) = fields.get_mut("button") {
        *button = serde_json::json!({"type":"string","enum":["left"]});
    }
    if let Some(count) = fields.get_mut("click_count") {
        *count = serde_json::json!({"type":"integer","enum":[1]});
    }
    tool.description = format!(
        "Step {} of {}. Use {action} for the next requested target in the original window. Use only the latest FRAME number for input. Coordinates are normalized 0 to 1000 over the entire image. One gesture only. If the target is still loading, use observe without a frame. A receipt includes the next view. Never repeat a previous step. Stop on a blocker or uncertain effect.",
        task.position() + 1, task.position() + task.remaining()
    );
    Some(tool)
}

impl Grant {
    #[cfg(any(test, all(windows, feature = "desktop-control")))]
    fn reserve_input(&mut self, args: &Value, target: Receiver) -> Result<(), CoreError> {
        let action = args["action"].as_str().ok_or_else(refused)?;
        let allowed = gesture_fields(action).ok_or_else(refused)?;
        if action == "press"
            && (self.task.workflow_key().is_none()
                || self.task.workflow_key() != args["key_sequence"].as_str())
        {
            return Err(refused());
        }
        let frame = args["frame"]
            .as_u64()
            .filter(|n| *n > 0)
            .ok_or_else(refused)?;
        if self.state != State::Running
            || self.in_flight
            || !crate::live_analysis::fast_control::valid_proposal(args)
            || self.last_input_frame.is_some_and(|old| frame <= old)
            || self.task.paused()
            || !self.observed
            || self.target != Some(target)
            || self.task.workflow_action() != Some(action)
            || args.get("button").is_some_and(|v| v != "left")
            || args.get("click_count").is_some_and(|v| v != 1)
            // The adapter validates bounded waits. They affect observation
            // timing only and cannot authorize another gesture.
            || args.as_object().is_none_or(|a| a.iter().any(|(k,v)| match k.as_str() {
                "wait_ms" | "wait_for" => false,
                "submit" => v != false,
                name => !allowed.contains(&name),
            }))
            || crate::live_analysis::control_session::sensitive_action("", args)
            // Single-line typing already has the desktop adapter's payload
            // bound and a fresh human review. A second byte limit here
            // rejected ordinary multi-byte drafts after they were approved.
            || args["text"].as_str().is_some_and(|s| s.chars().any(char::is_control))
        {
            return Err(refused());
        }
        self.in_flight = true;
        self.last_input_frame = Some(frame);
        Ok(())
    }
}

#[cfg(all(test, windows, feature = "desktop-control"))]
mod tests {
    use super::*;
    use crate::{app_settings::ComputerUseMode, conversation::ConversationMessage, llm::Role};
    use serde_json::json;
    const TASK: &str = "click History; scroll down; move to May";
    const WINDOW: Receiver = (222, 44, 52);

    fn prepare(db: &Database) -> String {
        db.conn().execute("INSERT INTO agent_configs(id,name,provider,model,api_key) VALUES('a','A','open_ai','test','')",[]).unwrap();
        db.save_computer_use_mode(ComputerUseMode::Fast).unwrap();
        db.create_fast_workspace("a").unwrap()
    }
    fn command_for(chat: &str, id: Option<&str>, action: &str) -> Command {
        Command {
            workspace: chat.into(),
            owner: "panel".into(),
            epoch: "epoch".into(),
            action: action.into(),
            connection_id: "a".into(),
            model: "test".into(),
            id: id.map(str::to_owned),
            message: (action == "approve").then(|| TASK.into()),
            approved: matches!(action, "approve" | "resume" | "retry"),
        }
    }
    fn start(db: &Database, chat: &str, status: &Status, words: &str) -> (Lease, history::Note) {
        start_on(db, chat, status, words, "epoch")
    }
    fn start_on(
        db: &Database,
        chat: &str,
        status: &Status,
        words: &str,
        epoch: &str,
    ) -> (Lease, history::Note) {
        let msg = ConversationMessage {
            id: Uuid::new_v4().to_string(),
            conversation_id: chat.into(),
            role: Role::User,
            content: words.into(),
            tool_call_id: None,
            tool_calls: vec![],
            artifacts: Some(json!({"kind":"fastComputerUse","computerUseFast":true})),
            token_count: 3,
            created_at: String::new(),
            sort_order: 0,
            thinking: None,
            image_attachments: None,
        };
        let launch = db
            .create_agent_turn_and_run(&msg, "Fixture", Some("open_ai"), Some("test"), &msg.id)
            .unwrap();
        let bind = |actor: &str, model: &str, token: &str| {
            db.bind_control_workflow(
                chat,
                &launch.run_id,
                &launch.turn_id,
                actor,
                model,
                words,
                token,
            )
        };
        let ticket = status.ticket.as_deref().unwrap();
        assert!(bind("other", "test", ticket).is_err());
        assert!(bind("a", "other", ticket).is_err());
        assert!(bind("a", "test", &format!("{}.forged", status.id)).is_err());
        let lease = bind("a", "test", ticket)
            .unwrap()
            .attach_panel("panel", epoch, Arc::new(AtomicBool::new(true)))
            .unwrap();
        assert!(bind("a", "test", ticket).is_err(), "ticket replay");
        db.update_agent_task_run_progress(
            &lease.run,
            Some("running"),
            Some("planning"),
            None,
            None,
            None,
            None,
        )
        .unwrap();
        let note = db
            .previous_control_progress(chat, &lease.turn, words)
            .unwrap()
            .unwrap_or_else(|| history::Note {
                task: Checklist::start(words),
                ..Default::default()
            });
        db.save_control_note(chat, &lease.turn, &note).unwrap();
        lease.validate(db, &note).unwrap();
        (lease, note)
    }
    // Simulate only native observation and input. Keep the durable turn,
    // sealed grant, controller, verification receipt and scheduler real.
    fn step(db: &Database, lease: &Lease, note: &mut history::Note, action: &str) {
        verified_step(db, lease, note, action);
        db.finish_agent_task_run(&lease.run, "completed", None, None, None)
            .unwrap();
    }
    fn verified_step(db: &Database, lease: &Lease, note: &mut history::Note, action: &str) {
        let mut args = json!({"action":action,"frame":7,"x":200,"y":300});
        if action == "scroll" {
            args["scroll_y"] = json!(1);
        }
        lease
            .access(db, |g| {
                assert!(!g.observed);
                assert!(g.reserve_input(&args, WINDOW).is_err());
                g.target.get_or_insert(WINDOW);
                g.observed = true;
                assert!(g.reserve_input(&args, (222, 44, 53)).is_err(), "PID reuse");
                for forbidden in [
                    json!({"action":"press","frame":7,"key_sequence":"enter"}),
                    json!({"action":"click","frame":7,"submit":true}),
                    json!({"action":"click","frame":7,"click_count":2}),
                    json!({"action":"click","frame":7,"text":"unrequested"}),
                    json!({"action":"switch_app","frame":7}),
                    json!({"action":"verified_sequence","frame":7}),
                ] {
                    assert!(g.reserve_input(&forbidden, WINDOW).is_err())
                }
                g.reserve_input(&args, WINDOW)?;
                assert!(g.reserve_input(&args, WINDOW).is_err());
                Ok(())
            })
            .unwrap();
        let mut fence = note.clone();
        fence.uncertain = true;
        db.save_control_note(&lease.workspace, &lease.turn, &fence)
            .unwrap();
        let result = json!({"data":{"inputEpochMatched":true,"targetRegionChanged":true,
            "evidence":{"delivery":"delivered","effectObserved":true,"effectVerified":true,"uncertain":false}}});
        note.record("computer_use", false, Some(&result));
        note.task.observe(&args, &result, false);
        db.save_control_note(&lease.workspace, &lease.turn, note)
            .unwrap();
        lease.receipt(db, note, true).unwrap();
    }

    #[test]
    fn control_workflow_rebind_after_restart_requires_new_consent_and_a_verified_idle_prefix() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("rebind.db");
        let db = Database::new(&path).unwrap();
        let chat = prepare(&db);
        let first = db
            .control_workflow_command(command_for(&chat, None, "approve"))
            .unwrap();
        let poll = || command_for(&chat, Some(&first.id), "poll");
        let (lease, mut note) = start(&db, &chat, &first, TASK);
        step(&db, &lease, &mut note, "click");
        let second = db.control_workflow_command(poll()).unwrap();
        let (lease, mut note) = start(&db, &chat, &second, "continue");
        verified_step(&db, &lease, &mut note, "scroll");
        crate::task_run::AgentTaskRuntime::new(&db)
            .commit_pause_checkpoint(
                &lease.run,
                &lease.turn,
                1,
                0,
                "user_stop_requires_action_reconciliation:app_restart_interrupted",
            )
            .unwrap();
        drop(db);
        let db = Database::new(&path).unwrap();
        let preview = || db.fast_bar_checkpoint(&chat, "a", "test").unwrap().unwrap();
        let info = preview();
        assert_eq!(info["workflowId"], first.id);
        assert_eq!(info["request"], TASK);
        assert_eq!(info["remaining"], 1);
        assert!(info.get("ticket").is_none());
        let rebind = || {
            let mut cmd = command_for(&chat, Some(&first.id), "rebind");
            cmd.approved = true;
            cmd.epoch = "fresh".into();
            cmd.message = info["recoveryKey"].as_str().map(str::to_owned);
            cmd
        };
        let mut missing = rebind();
        missing.approved = false;
        assert!(db.control_workflow_command(missing).is_err());
        let mut forged = rebind();
        forged.message = Some("continue".into());
        assert!(db.control_workflow_command(forged).is_err());
        note.uncertain = true;
        db.save_control_note(&chat, &lease.turn, &note).unwrap();
        assert!(preview().get("workflowId").is_none());
        assert!(db.control_workflow_command(rebind()).is_err());
        note.uncertain = false;
        db.save_control_note(&chat, &lease.turn, &note).unwrap();
        let rebound = db.control_workflow_command(rebind()).unwrap();
        assert_eq!(rebound.remaining, second.remaining - 1);
        assert_eq!(rebound.expires_at, first.expires_at);
        assert_eq!(db.agent_task_run_status(&lease.run).unwrap(), "cancelled");
        assert!(db.control_workflow_command(rebind()).is_err());
        assert!(db.control_workflow_command(poll()).is_err());
        let (third, mut note) = start_on(&db, &chat, &rebound, "continue", "fresh");
        assert_eq!(note.task.position(), 2);
        assert!(lease.validate(&db, &note).is_err());
        step(&db, &third, &mut note, "move");
    }

    #[test]
    fn control_workflow_connection_pause_requires_a_user_retry_and_never_transfers_unknown_actions()
    {
        for (reason, safe) in [
            ("provider_connection_interrupted", true),
            (
                "connection_interrupted_requires_action_reconciliation:provider_hosted_action",
                false,
            ),
            ("user_stop", false),
        ] {
            let db = Database::open_memory().unwrap();
            let chat = prepare(&db);
            let first = db
                .control_workflow_command(command_for(&chat, None, "approve"))
                .unwrap();
            let (lease, mut note) = start(&db, &chat, &first, TASK);
            verified_step(&db, &lease, &mut note, "click");
            crate::task_run::AgentTaskRuntime::new(&db)
                .commit_pause_checkpoint(&lease.run, &lease.turn, 1, 0, reason)
                .unwrap();
            let call = |verb| {
                db.control_workflow_command(command_for(&chat, Some(&first.id), verb))
                    .unwrap()
            };
            let paused = call("poll");
            assert_eq!(paused.state, if safe { "paused" } else { "blocked" });
            assert!(call("poll").ticket.is_none());
            let retry = call("retry");
            assert_eq!(retry.ticket.is_some(), safe);
            if safe {
                let (_, note) = start(&db, &chat, &retry, "continue");
                assert_eq!(note.task.position(), 1);
            }
        }
    }

    #[test]
    fn control_workflow_uses_the_desktop_text_budget_without_accepting_an_enter() {
        let db = Database::open_memory().unwrap();
        let chat = prepare(&db);
        let draft = "项目评审记录".repeat(50);
        let words = format!("输入{draft}；向下滚动");
        let mut cmd = command_for(&chat, None, "approve");
        cmd.message = Some(words.clone());
        let first = db.control_workflow_command(cmd).unwrap();
        let (lease, _) = start(&db, &chat, &first, &words);
        lease
            .access(&db, |g| {
                g.target = Some(WINDOW);
                g.observed = true;
                let type_text = |text: &str| json!({"action":"type","frame":3,"text":text});
                assert!(g.reserve_input(&type_text("line\n"), WINDOW).is_err());
                assert!(g
                    .reserve_input(&type_text(&"x".repeat(4097)), WINDOW)
                    .is_err());
                g.reserve_input(&type_text(&draft), WINDOW)
            })
            .unwrap();
    }

    #[test]
    fn control_workflow_step_definition_tracks_only_the_next_authorized_gesture() {
        use crate::live_analysis::fast_control;
        let mut tool = fast_control::desktop_definition(fast_control::definition(), false, true);
        let mut task = Checklist::start("点击搜索再输入杭州再按下 Tab");
        let click = step_definition(&tool, &task).unwrap();
        let properties = &click.parameters["properties"];
        let actions = properties["action"]["enum"].as_array().unwrap();
        assert!(
            actions.len() == 2
                && actions.contains(&json!("observe"))
                && actions.contains(&json!("click"))
        );
        assert_eq!(properties["button"]["enum"], json!(["left"]));
        assert_eq!(properties["click_count"]["enum"], json!([1]));
        for forbidden in [
            "text",
            "submit",
            "intent",
            "commands",
            "key_sequence",
            "hover_ms",
        ] {
            assert!(properties.get(forbidden).is_none(), "{forbidden}");
        }
        let mut receipt = json!({"data":{"status":"input_delivered","inputEpochMatched":true,
            "frame":2,"sourceFrame":1,"baselineFrame":1,"sameView":true,"sameReceiver":true,
            "foregroundChanged":false,"focusChanged":true,
            "evidence":{"delivery":"delivered","effectObserved":true,"effectVerified":false,
            "viewCheck":"focus_changed","uncertain":false}}});
        task.observe(
            &json!({"action":"click","frame":1,"x":200,"y":300}),
            &receipt,
            false,
        );
        let typing = step_definition(&tool, &task).unwrap();
        let properties = &typing.parameters["properties"];
        assert!(properties.get("text").is_some() && properties.get("x").is_none());
        assert!(typing.description.contains("Step 2 of 3"));
        receipt["data"]["status"] = json!("field_filled");
        receipt["data"]["taskCheck"] = json!("field_value_matched");
        receipt["data"]["focusChanged"] = json!(false);
        receipt["data"]["evidence"]["viewCheck"] = json!("inspect_view");
        task.observe(
            &json!({"action":"type","frame":1,"text":"杭州"}),
            &receipt,
            false,
        );
        let tab = step_definition(&tool, &task).unwrap();
        assert_eq!(
            tab.parameters["properties"]["key_sequence"]["enum"],
            json!(["tab"])
        );
        assert!(tab.description.contains("Step 3 of 3"));
        tool.parameters["properties"]["action"]["enum"] = json!(["observe"]);
        assert!(step_definition(&tool, &task).is_none());
    }

    #[test]
    fn control_workflow_focus_step_is_exact_and_pinned_to_verified_focus_change() {
        let db = Database::open_memory().unwrap();
        let chat = prepare(&db);
        let words = "press Tab; press Shift+Tab; click History";
        let mut cmd = command_for(&chat, None, "approve");
        cmd.message = Some(words.into());
        let first = db.control_workflow_command(cmd).unwrap();
        let (lease, mut note) = start(&db, &chat, &first, words);
        let key = |s: &str| json!({"action":"press","frame":2,"key_sequence":s});
        let tab = key("tab");
        lease
            .access(&db, |g| {
                g.target = Some(WINDOW);
                g.observed = true;
                for chord in [
                    "shift+tab",
                    "alt+tab",
                    "ctrl+tab",
                    "enter",
                    "tab+enter",
                    "win",
                    "ctrl+v",
                ] {
                    assert!(g.reserve_input(&key(chord), WINDOW).is_err());
                }
                g.reserve_input(&tab, WINDOW)
            })
            .unwrap();
        let mut receipt = json!({"data":{"inputEpochMatched":true,"sameReceiver":true,"foregroundChanged":false,
            "focusChanged":false,"evidence":{"delivery":"delivered","effectObserved":true,"uncertain":false}}});
        note.task.observe(&tab, &receipt, false);
        assert_eq!(note.task.position(), 0);
        receipt["data"]["focusChanged"] = json!(true);
        note.task.observe(&tab, &receipt, false);
        lease.receipt(&db, &note, true).unwrap();
        assert_eq!(note.task.workflow_key(), Some("shift+tab"));
        assert!(!Checklist::start("press alt+tab; click History").workflow_navigation());
        assert!(!Checklist::start("press tab and enter; click History").workflow_navigation());
    }

    #[test]
    fn control_workflow_one_verified_step_per_run_can_finish_the_longest_list() {
        let db = Database::open_memory().unwrap();
        let chat = prepare(&db);
        let words = (1..=24)
            .map(|n| format!("scroll down in the project list to item {n}"))
            .collect::<Vec<_>>()
            .join("; ");
        assert!(words.len() > 480);
        let mut cmd = command_for(&chat, None, "approve");
        cmd.message = Some(words.clone());
        let mut grant = db.control_workflow_command(cmd).unwrap();
        let expires = grant.expires_at;
        assert_eq!(grant.limit, 24);
        for index in 0..24 {
            let (lease, mut note) = start(
                &db,
                &chat,
                &grant,
                if index == 0 { &words } else { "continue" },
            );
            assert_eq!(note.task.position(), index);
            if index > 0 {
                assert_eq!(
                    db.resume_control_objective(&chat, &lease.turn, &note)
                        .unwrap(),
                    words
                );
                let mut wrong = note.clone();
                wrong.task_id = Some(lease.turn.clone());
                assert!(lease.validate(&db, &wrong).is_err());
                assert!(db
                    .resume_control_objective(&chat, &lease.turn, &wrong)
                    .is_err());
            }
            step(&db, &lease, &mut note, "scroll");
            grant = db
                .control_workflow_command(command_for(&chat, Some(&grant.id), "poll"))
                .unwrap();
            assert_eq!(grant.expires_at, expires);
        }
        assert_eq!(grant.state, "done");
        assert_eq!(grant.remaining, 1);
        assert!(grant.ticket.is_none());
    }
    #[test]
    fn control_workflow_cross_request_uses_one_ticket_per_verified_step_and_restores_the_same_task()
    {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("control.db");
        let db = Database::new(&path).unwrap();
        let chat = prepare(&db);
        let first = db
            .control_workflow_command(command_for(&chat, None, "approve"))
            .unwrap();
        assert!(db
            .control_workflow_command(command_for(&chat, None, "approve"))
            .is_err());
        let poll = || command_for(&chat, Some(&first.id), "poll");
        let (lease, mut note) = start(&db, &chat, &first, TASK);
        assert_eq!(
            db.control_workflow_command(poll()).unwrap().state,
            "running"
        );
        step(&db, &lease, &mut note, "click");
        drop(db);
        let db = Database::new(&path).unwrap();
        let next = db.control_workflow_command(poll()).unwrap();
        assert_eq!(next.state, "ready");
        assert_eq!(next.remaining, 2);
        assert!(db
            .control_workflow_command(poll())
            .unwrap()
            .ticket
            .is_none());
        let (second, mut note) = start(&db, &chat, &next, "continue");
        assert_eq!(note.task.position(), 1);
        assert_eq!(note.task_id.as_deref(), Some(lease.turn.as_str()));
        assert!(lease.validate(&db, &note).is_err());
        step(&db, &second, &mut note, "scroll");
        let next = db.control_workflow_command(poll()).unwrap();
        let (third, mut note) = start(&db, &chat, &next, "continue");
        assert_eq!(note.task.position(), 2);
        step(&db, &third, &mut note, "move");
        let done = db.control_workflow_command(poll()).unwrap();
        assert_eq!(done.state, "done");
        assert!(done.ticket.is_none());
        let raw: String = db
            .conn()
            .query_row("SELECT sealed FROM control_workflows", [], |r| r.get(0))
            .unwrap();
        assert!(!raw.contains("History") && !raw.contains(first.ticket.as_ref().unwrap()));
    }

    #[test]
    fn control_workflow_native_stop_revokes_admitted_input_without_touching_a_replacement() {
        use crate::tools::computer_use_tool::{
            desktop_session_stop_token, release_desktop_session,
        };
        let db = Database::open_memory().unwrap();
        let chat = prepare(&db);
        let grant = db
            .control_workflow_command(command_for(&chat, None, "approve"))
            .unwrap();
        let (lease, _) = start(&db, &chat, &grant, TASK);
        let panel = lease.clone();
        lease.bind_native_stop().unwrap();
        lease
            .access(&db, |g| {
                g.target = Some(WINDOW);
                g.observed = true;
                g.reserve_input(&json!({"action":"click","frame":7,"x":200,"y":300}), WINDOW)
            })
            .unwrap();
        let existing = desktop_session_stop_token(Some(&chat), Some(&lease.turn));
        assert!(!existing.is_cancelled());
        panel.revoke();
        assert!(existing.is_cancelled());
        assert!(lease.bind_native_stop().is_err());
        release_desktop_session(&chat, &lease.turn);
        let replacement = desktop_session_stop_token(Some(&chat), Some(&lease.turn));
        panel.revoke();
        assert!(!replacement.is_cancelled());
        release_desktop_session(&chat, &lease.turn);
    }

    #[test]
    fn control_workflow_never_reopens_paused_cancelled_or_unconfirmed_input() {
        for action in [
            "pause",
            "cancel",
            "uncertain",
            "ir_pending",
            "changed_account",
            "denied",
        ] {
            let db = Database::open_memory().unwrap();
            let chat = prepare(&db);
            let first = db
                .control_workflow_command(command_for(&chat, None, "approve"))
                .unwrap();
            let (lease, mut note) = start(&db, &chat, &first, TASK);
            let call = |op| db.control_workflow_command(command_for(&chat, Some(&first.id), op));
            let mut forged = command_for(&chat, Some(&first.id), "poll");
            forged.epoch = "other".into();
            assert!(db.control_workflow_command(forged).is_err());
            if action == "changed_account" {
                db.conn()
                    .execute(
                        "UPDATE agent_configs SET base_url='changed' WHERE id='a'",
                        [],
                    )
                    .unwrap();
            } else if action == "denied" {
                let mut config = db.load_app_config().unwrap();
                config.tool_approval_mode = crate::approval::ToolApprovalMode::DenyAll;
                db.save_app_config(&config).unwrap();
            } else if matches!(action, "pause" | "cancel") {
                call(action).unwrap();
            } else {
                lease
                    .access(&db, |g| {
                        g.in_flight = true;
                        Ok(())
                    })
                    .unwrap();
                note.uncertain = action == "uncertain";
                lease.receipt(&db, &note, action != "ir_pending").unwrap();
            }
            assert!(lease.receipt(&db, &note, true).is_err(), "{action}");
            db.finish_agent_task_run(&lease.run, "completed", None, None, None)
                .unwrap();
            if action == "denied" {
                assert!(call("poll").is_err());
                assert_eq!(call("cancel").unwrap().state, "cancelled");
                continue;
            }
            let paused = call("poll").unwrap();
            assert!(paused.ticket.is_none(), "{action}");
            if action == "pause" {
                assert_eq!(paused.state, "paused");
                let resumed = call("resume").unwrap();
                assert_eq!(resumed.state, "ready");
                assert!(resumed.ticket.is_some());
            }
        }
    }
    #[test]
    fn control_workflow_within_one_request_charges_no_renewal_and_requires_fresh_frames() {
        let db = Database::open_memory().unwrap();
        let chat = prepare(&db);
        let words =
            "1. 点击历史记录\n2. 向下滚动\n3. 选择五月\n4. 鼠标移到日期\n5. 点击详情\n6. 向下滚动";
        let mut grant = command_for(&chat, None, "approve");
        grant.message = Some(words.into());
        let status = db.control_workflow_command(grant).unwrap();
        assert_eq!(status.limit, 6);
        assert!(status.expires_at - now(&db.conn()).unwrap() > 300);
        let (lease, mut note) = start(&db, &chat, &status, words);
        for (i, action) in ["click", "scroll", "click", "move", "click", "scroll"]
            .into_iter()
            .enumerate()
        {
            let frame = 8 + i;
            let mut args = json!({"action":action,"frame":frame,"x":200,"y":300,"wait_ms":150});
            if action == "scroll" {
                args["scroll_y"] = json!(1);
                args["wait_for"] = json!("stable");
            } else {
                args["submit"] = json!(false);
            }
            lease
                .access(&db, |g| {
                    if i == 0 {
                        g.target = Some(WINDOW);
                        g.observed = true;
                        let mut invalid = args.clone();
                        invalid["wait_ms"] = json!(1201);
                        assert!(g.reserve_input(&invalid, WINDOW).is_err());
                    }
                    if i > 0 {
                        let mut stale = args.clone();
                        stale["frame"] = json!(frame - 1);
                        assert!(g.reserve_input(&stale, WINDOW).is_err());
                    }
                    assert!(g.reserve_input(&args, (223, 44, 52)).is_err());
                    g.reserve_input(&args, WINDOW)?;
                    assert!(g.reserve_input(&args, WINDOW).is_err());
                    Ok(())
                })
                .unwrap();
            let receipt = json!({"data":{"inputEpochMatched":true,"targetRegionChanged":true,
                "frame":frame+1,"evidence":{"delivery":"delivered","effectObserved":true,"effectVerified":true,"uncertain":false}}});
            note.record("computer_use", false, Some(&receipt));
            note.task.observe(&args, &receipt, false);
            assert_eq!(note.task.position(), i + 1);
            db.save_control_note(&chat, &lease.turn, &note).unwrap();
            lease.receipt(&db, &note, true).unwrap();
            let progress = db
                .control_workflow_command(command_for(&chat, Some(&status.id), "progress"))
                .unwrap();
            assert_eq!(progress.matched_steps, i + 1);
            assert_eq!(progress.total_steps, 6);
            assert_eq!(progress.remaining, status.limit);
            assert!(progress.ticket.is_none());
            assert_eq!(
                db.control_workflow_command(command_for(&chat, Some(&status.id), "poll"))
                    .unwrap()
                    .state,
                "running"
            );
        }
        db.finish_agent_task_run(&lease.run, "completed", None, None, None)
            .unwrap();
        let done = db
            .control_workflow_command(command_for(&chat, Some(&status.id), "poll"))
            .unwrap();
        assert_eq!(done.state, "done");
        assert_eq!(done.remaining, status.limit);
        println!("control_workflow_multi steps={} requests=1 continuation_tickets=0 stale_frames_refused=5",note.task.position());
    }

    #[test]
    fn control_workflow_transient_no_input_requires_a_new_view_and_a_new_frame() {
        let db = Database::open_memory().unwrap();
        let chat = prepare(&db);
        let status = db
            .control_workflow_command(command_for(&chat, None, "approve"))
            .unwrap();
        let (lease, mut note) = start(&db, &chat, &status, TASK);
        let retry = json!({"code":"computer_observation_stale","sideEffect":"not_started","data":{
            "evidence":{"delivery":"not_sent","uncertain":false}}});
        for i in 0..=MAX_RECOVERY_READS {
            let args = json!({"action":"click","frame":7+i,"x":200,"y":300});
            lease
                .access(&db, |g| {
                    assert!(!g.observed);
                    assert!(g.reserve_input(&args, WINDOW).is_err());
                    g.target = Some(WINDOW);
                    g.observed = true;
                    g.reserve_input(&args, WINDOW)
                })
                .unwrap();
            for (key, value) in [
                ("code", json!("control_review_declined")),
                ("code", json!("computer_user_takeover")),
                ("sideEffect", json!("may_have_occurred")),
                ("actionOutcomeUnknown", json!(true)),
            ] {
                let mut unsafe_receipt = retry.clone();
                unsafe_receipt[key] = value;
                assert!(!lease.recover(&db, &note, &unsafe_receipt).unwrap())
            }
            note.task.observe(&args, &retry, true);
            assert_eq!(note.task.position(), 0);
            assert!(!note.task.paused());
            assert_eq!(
                lease.recover(&db, &note, &retry).unwrap(),
                i < MAX_RECOVERY_READS
            );
        }
        lease.receipt(&db, &note, false).unwrap();
        assert!(lease.validate(&db, &note).is_err());
    }

    #[test]
    fn control_workflow_permission_matrix_checks_each_admission_even_under_allow_all() {
        use crate::approval::ToolApprovalMode;
        for mode in [
            ToolApprovalMode::Ask,
            ToolApprovalMode::AllowAll,
            ToolApprovalMode::DenyAll,
        ] {
            let db = Database::open_memory().unwrap();
            let chat = prepare(&db);
            let mut config = db.load_app_config().unwrap();
            config.tool_approval_mode = mode;
            db.save_app_config(&config).unwrap();
            let approve = || db.control_workflow_command(command_for(&chat, None, "approve"));
            db.conn()
                .execute(
                    "UPDATE conversations SET archived_at=datetime('now') WHERE id=?1",
                    [&chat],
                )
                .unwrap();
            assert!(approve().is_err());
            let project = db
                .create_project(&serde_json::from_value(json!({"name":"private-project"})).unwrap())
                .unwrap();
            db.conn()
                .execute(
                    "UPDATE conversations SET archived_at=NULL,project_id=?1 WHERE id=?2",
                    params![project.id, chat],
                )
                .unwrap();
            assert!(approve().is_err());
            db.conn()
                .execute(
                    "UPDATE conversations SET project_id=NULL WHERE id=?1",
                    [&chat],
                )
                .unwrap();
            if mode == ToolApprovalMode::DenyAll {
                assert!(approve().is_err());
                continue;
            }
            let status = approve().unwrap();
            let (lease, note) = start(&db, &chat, &status, TASK);
            lease
                .access(&db, |g| {
                    g.target = Some(WINDOW);
                    g.observed = true;
                    let args = json!({"action":"click","frame":7,"x":120,"y":300});
                    for (key, value) in [
                        ("intent", json!("submit")),
                        ("submit", json!(true)),
                        ("button", json!("middle")),
                        ("text", json!("other")),
                    ] {
                        let mut altered = args.clone();
                        altered[key] = value;
                        assert!(g.reserve_input(&altered, WINDOW).is_err());
                    }
                    assert!(g.reserve_input(&args, (222, 45, 52)).is_err());
                    Ok(())
                })
                .unwrap();
            let mut policy = load(&db.conn(), &chat, &status.id).unwrap();
            policy.policy.allowed_tools.push("run_shell".into());
            assert!(policy.valid(&db.conn(), &chat).is_err());
            policy.policy.allowed_tools.pop();
            policy.workspace_policy = WorkflowScheduleWorkspacePolicy::IsolatedPatch;
            assert!(policy.valid(&db.conn(), &chat).is_err());
            let mut stopped = lease.clone();
            stopped.live = Some(Arc::new(AtomicBool::new(false)));
            assert!(stopped.validate(&db, &note).is_err());
            db.conn()
                .execute(
                    "UPDATE privacy_chat_state SET revision='different-privacy-policy' WHERE id=1",
                    [],
                )
                .unwrap();
            assert!(lease.validate(&db, &note).is_err());
            let closed = db
                .control_workflow_command(command_for(&chat, Some(&status.id), "poll"))
                .unwrap();
            assert_eq!(closed.state, "blocked");
            assert_eq!(closed.reason.as_deref(), Some("route_changed"));
            assert!(closed.ticket.is_none());
            assert!(lease.receipt(&db, &note, true).is_err());
        }
    }
    #[test]
    fn control_workflow_archival_or_project_binding_permanently_retires_the_lease() {
        for archived in [true, false] {
            let db = Database::open_memory().unwrap();
            let chat = prepare(&db);
            let mut config = db.load_app_config().unwrap();
            config.tool_approval_mode = crate::approval::ToolApprovalMode::AllowAll;
            db.save_app_config(&config).unwrap();
            let status = db
                .control_workflow_command(command_for(&chat, None, "approve"))
                .unwrap();
            let (lease, note) = start(&db, &chat, &status, TASK);
            if archived {
                db.conn()
                    .execute(
                        "UPDATE conversations SET archived_at=datetime('now') WHERE id=?1",
                        [&chat],
                    )
                    .unwrap();
            } else {
                let project = db
                    .create_project(
                        &serde_json::from_value(json!({"name":"changed-project"})).unwrap(),
                    )
                    .unwrap();
                db.conn()
                    .execute(
                        "UPDATE conversations SET project_id=?1 WHERE id=?2",
                        params![project.id, chat],
                    )
                    .unwrap();
            }
            assert!(lease.validate(&db, &note).is_err());
            db.conn()
                .execute(
                    "UPDATE conversations SET project_id=NULL,archived_at=NULL WHERE id=?1",
                    [&chat],
                )
                .unwrap();
            assert!(lease.validate(&db, &note).is_err());
            assert_eq!(
                db.control_workflow_command(command_for(&chat, Some(&status.id), "poll"))
                    .unwrap()
                    .state,
                "blocked"
            );
        }
    }

    #[test]
    fn control_workflow_ablation_dispatches_only_for_the_granted_verified_prefix() {
        // Same recorded local tool receipt and task in both arms. The
        // independent variable is an explicit task grant. No model or OS
        // gesture runs in this dispatch test.
        const PAIRS: usize = 6;
        let mut issued = [0; 2];
        let mut completed = [0; 2];
        for _ in 0..PAIRS {
            for arm in 0..2 {
                let db = Database::open_memory().unwrap();
                let chat = prepare(&db);
                let status = if arm == 1 {
                    Some(
                        db.control_workflow_command(command_for(&chat, None, "approve"))
                            .unwrap(),
                    )
                } else {
                    None
                };
                if let Some(grant) = &status {
                    let (lease, mut note) = start(&db, &chat, grant, TASK);
                    step(&db, &lease, &mut note, "click");
                } else {
                    let msg = ConversationMessage {
                        id: Uuid::new_v4().to_string(),
                        conversation_id: chat.clone(),
                        role: Role::User,
                        content: TASK.into(),
                        tool_call_id: None,
                        tool_calls: vec![],
                        artifacts: Some(json!({"kind":"fastComputerUse","computerUseFast":true})),
                        token_count: 3,
                        created_at: String::new(),
                        sort_order: 0,
                        thinking: None,
                        image_attachments: None,
                    };
                    let launch = db
                        .create_agent_turn_and_run(
                            &msg,
                            "Fixture",
                            Some("open_ai"),
                            Some("test"),
                            &msg.id,
                        )
                        .unwrap();
                    let mut note = history::Note {
                        task: Checklist::start(TASK),
                        ..Default::default()
                    };
                    let result = json!({"data":{"inputEpochMatched":true,"targetRegionChanged":true,
                        "evidence":{"delivery":"delivered","effectObserved":true,"effectVerified":true,"uncertain":false}}});
                    note.record("computer_use", false, Some(&result));
                    note.task.observe(
                        &json!({"action":"click","frame":7,"x":200,"y":300}),
                        &result,
                        false,
                    );
                    db.save_control_note(&chat, &launch.turn_id, &note).unwrap();
                    db.finish_agent_task_run(&launch.run_id, "completed", None, None, None)
                        .unwrap();
                    assert_eq!(note.task.position(), 1);
                }
                let poll = || {
                    db.control_workflow_command(command_for(
                        &chat,
                        status.as_ref().map(|s| s.id.as_str()),
                        "poll",
                    ))
                };
                let next = poll().ok().filter(|s| s.ticket.is_some());
                if let Some(next) = next {
                    issued[arm] += 1;
                    let (lease, mut note) = start(&db, &chat, &next, "continue");
                    step(&db, &lease, &mut note, "scroll");
                    let (lease, mut note) = start(&db, &chat, &poll().unwrap(), "continue");
                    step(&db, &lease, &mut note, "move");
                    completed[arm] += usize::from(poll().unwrap().state == "done");
                }
            }
        }
        println!("control_workflow_ablation pairs={PAIRS} task_steps=3 first_receipt=verified next_ticket_without_grant={} next_ticket_with_grant={} completed_without_manual_resume={completed:?} provider_calls=0 physical_inputs=0",issued[0],issued[1]);
        assert_eq!(issued, [0, PAIRS]);
        assert_eq!(completed, [0, PAIRS]);
    }
    #[test]
    fn control_workflow_revoked_mount_and_expired_grant_block_delivery() {
        let db = Database::open_memory().unwrap();
        let chat = prepare(&db);
        let first = db
            .control_workflow_command(command_for(&chat, None, "approve"))
            .unwrap();
        let (lease, note) = start(&db, &chat, &first, TASK);
        assert!(lease
            .clone()
            .attach_panel("panel", "new-epoch", Arc::new(AtomicBool::new(true)))
            .is_err());
        lease.live.as_ref().unwrap().store(false, Ordering::Release);
        assert!(lease.validate(&db, &note).is_err());
        let mut grant = load(&db.conn(), &chat, &first.id).unwrap();
        grant.expires = 0;
        store(&db.conn(), &chat, &first.id, &grant).unwrap();
        let expired = db
            .control_workflow_command(command_for(&chat, Some(&first.id), "poll"))
            .unwrap();
        assert!(expired.ticket.is_none());
        assert_eq!(expired.state, "expired");
    }
    #[test]
    fn control_workflow_requires_approval_and_bounds_manual_retries() {
        let db = Database::open_memory().unwrap();
        let chat = prepare(&db);
        let mut unapproved = command_for(&chat, None, "approve");
        unapproved.approved = false;
        assert!(db.control_workflow_command(unapproved).is_err());
        for words in [
            "open Mail; click Send",
            "点击支付；点击确认",
            "click A",
            "scroll down; open calculator",
            "执行命令",
        ] {
            let mut cmd = command_for(&chat, None, "approve");
            cmd.message = Some(words.into());
            assert!(db.control_workflow_command(cmd).is_err(), "{words}");
        }
        let mut ticket = db
            .control_workflow_command(command_for(&chat, None, "approve"))
            .unwrap();
        for i in 0..=3 {
            let (lease, _note) = start(&db, &chat, &ticket, if i == 0 { TASK } else { "continue" });
            db.finish_agent_task_run(&lease.run, "completed", None, None, None)
                .unwrap();
            let status = db
                .control_workflow_command(command_for(&chat, Some(&ticket.id), "poll"))
                .unwrap();
            if i == 3 {
                assert_eq!(status.reason.as_deref(), Some("budget"));
                assert!(status.ticket.is_none());
                break;
            }
            assert_eq!(status.state, "paused");
            assert!(status.ticket.is_none());
            ticket = db
                .control_workflow_command(command_for(&chat, Some(&ticket.id), "retry"))
                .unwrap();
            assert_eq!(ticket.remaining, 2 - i);
        }
    }
}
