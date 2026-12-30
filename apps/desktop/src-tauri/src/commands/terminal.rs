use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

use portable_pty::{native_pty_system, CommandBuilder, MasterPty, PtySize};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, State};
use uuid::Uuid;

use super::terminal_presentation::{TerminalAppearance, TerminalTextDecoder};
use crate::app_events::emit_main_window_event;
use tokio::sync::{mpsc, oneshot};

#[path = "terminal_markers.rs"]
pub(crate) mod terminal_markers;
#[path = "terminal_output.rs"]
mod terminal_output;

#[tauri::command]
pub fn terminal_appearance_cmd(shell: Option<String>, light: Option<bool>) -> TerminalAppearance {
    super::terminal_presentation::read_appearance(
        shell.as_deref().unwrap_or("default"),
        light.unwrap_or(false),
    )
}

const TERMINAL_EVENT: &str = "terminal:event";
const MAX_TERMINAL_OUTPUT_CHARS: usize = 180_000;

#[cfg(all(test, windows))]
#[path = "terminal_native_smoke.rs"]
mod native_smoke;

#[derive(Clone, Default)]
pub struct TerminalState {
    sessions: Arc<Mutex<HashMap<String, TerminalSession>>>,
    shutting_down: Arc<AtomicBool>,
    // UI selection survives detach. Tool access additionally requires the
    // live conversation binding on the selected session.
    active_by_conversation: Arc<Mutex<HashMap<String, String>>>,
    pub(crate) active_activities: Arc<Mutex<HashMap<String, String>>>,
}

struct TerminalSession {
    _workspace_lease: Option<nexa_core::chat_worktrees::WorkspaceActivity>,
    // The reader owns the handle. The registry must not keep Tauri alive.
    listener: std::sync::Weak<AppHandle>,
    workspace_owner: Option<String>,
    wsl: Option<Arc<nexa_core::shell_environment::wsl_process::WslProcessLease>>,
    master: Arc<Mutex<Box<dyn MasterPty + Send>>>,
    writer: Arc<Mutex<Box<dyn Write + Send>>>,
    // Taken while Close is in flight. A failed close may restore the handle
    // only if the waiter has not already retired this session.
    killer: Option<TerminalKiller>,
    shell: String,
    shell_kind: String,
    cwd: String,
    process_id: Option<u32>,
    conversation_id: Option<String>,
    output: Arc<Mutex<TerminalOutputBuffer>>,
}

#[derive(Default)]
struct TerminalOutputBuffer {
    text: String,
    chars: usize,
    start_cursor: u64,
    tracker: Option<terminal_markers::CommandTracker>,
    closed: bool,
}

pub(crate) struct TerminalCommandWatch {
    pub conversation_id: String,
    pub cursor: u64,
    pub changes: tokio::sync::watch::Receiver<terminal_markers::CommandProgress>,
}

impl TerminalSession {
    fn check_binding(&self, conversation_id: &str) -> Result<(), String> {
        if self.killer.is_none() {
            return Err("terminal session is closing".into());
        }
        if self.conversation_id.as_deref() != Some(conversation_id) {
            return Err("terminal session is not linked to the current conversation".into());
        }
        Ok(())
    }
}

impl Drop for TerminalSession {
    fn drop(&mut self) {
        // Wake a silent command watcher even if the reader still owns the pipe.
        self.output
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .tracker = None;
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalStartInput {
    cwd: Option<String>,
    shell: Option<String>,
    rows: Option<u16>,
    cols: Option<u16>,
    conversation_id: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalSessionInfo {
    pub id: String,
    pub shell: String,
    /// Runtime interpreter identity, independent from the translated UI label.
    #[serde(skip)]
    pub(crate) shell_kind: String,
    pub cwd: String,
    pub process_id: Option<u32>,
    pub workspace_owner: Option<String>,
    pub conversation_id: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalSessionSnapshot {
    pub session: TerminalSessionInfo,
    pub output: String,
    pub output_start: u64,
    pub output_end: u64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalEvent {
    session_id: String,
    kind: TerminalEventKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    output_start: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    output_end: Option<u64>,
    data: Option<String>,
    exit_code: Option<u32>,
    signal: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
enum TerminalEventKind {
    Data,
    Detached,
    Exit,
    Error,
}

#[tauri::command]
pub fn terminal_start_session_cmd(
    app_handle: AppHandle,
    state: State<'_, TerminalState>,
    app_state: State<'_, super::AppState>,
    input: TerminalStartInput,
) -> Result<TerminalSessionInfo, String> {
    let conversation_id = normalize_conversation_id(input.conversation_id);
    let workspace_lease = conversation_id
        .as_deref()
        .map(|id| nexa_core::chat_worktrees::activity(&app_state.db, id))
        .transpose()
        .map_err(|e| e.to_string())?;
    let workspace = conversation_id
        .as_deref()
        .map(|id| app_state.db.conversation_workspace(id))
        .transpose()
        .map_err(|error| error.to_string())?
        .flatten();
    let cwd = match (input.cwd.filter(|cwd| !cwd.trim().is_empty()), workspace) {
        (Some(cwd), Some(workspace)) => Some(
            workspace
                .resolve_relative(std::path::Path::new(&cwd))
                .map_err(|error| error.to_string())?
                .to_string_lossy()
                .into_owned(),
        ),
        (None, Some(workspace)) => Some(
            workspace
                .cwd()
                .ok_or_else(|| {
                    "Choose a project workspace folder before opening a terminal".to_string()
                })?
                .to_string(),
        ),
        (cwd, None) => cwd,
    };
    let cwd = resolve_terminal_cwd(cwd)?;
    let size = PtySize {
        rows: input.rows.unwrap_or(24).clamp(5, 200),
        cols: input.cols.unwrap_or(80).clamp(20, 400),
        pixel_width: 0,
        pixel_height: 0,
    };
    let requested = input.shell.unwrap_or_else(|| "default".into());
    let saved = app_state
        .db
        .load_app_config()
        .map_err(|e| e.to_string())?
        .default_shell;
    let preference = if requested == "default" {
        &saved
    } else {
        &requested
    };
    let profile = nexa_core::shell_environment::resolve_profile(preference)?;
    let (program, args) = profile.invocation(None, &cwd)?;
    let (args, wsl) = nexa_core::shell_environment::wsl_process::prepare(&program, &args)?;
    let wsl = wsl.map(Arc::new);
    let shell_label = resolved_shell_label(&profile.label, &program);
    let bootstrap = shell_integration_bootstrap(&profile.kind);
    let mut command = CommandBuilder::new(&program);
    command.args(&args);
    start_terminal_process(
        app_handle,
        &state,
        TerminalProcess {
            command,
            cwd,
            size,
            login: None,
            shell_label,
            shell_kind: profile.kind,
            bootstrap,
            conversation_id,
            workspace_lease,
            wsl,
        },
    )
}

struct TerminalProcess {
    command: CommandBuilder,
    login: Option<nexa_core::external_agent::AcpSignIn>,
    cwd: PathBuf,
    size: PtySize,
    shell_label: String,
    shell_kind: String,
    bootstrap: Option<String>,
    conversation_id: Option<String>,
    workspace_lease: Option<nexa_core::chat_worktrees::WorkspaceActivity>,
    wsl: Option<Arc<nexa_core::shell_environment::wsl_process::WslProcessLease>>,
}

/// ACP terminal login shares Nexa's existing PTY, input and disposal lifecycle.
/// This internal interface accepts native argv, never a generated shell script.
pub(crate) fn start_external_login(
    app_handle: AppHandle,
    state: &TerminalState,
    plan: nexa_core::external_agent::launch::LaunchPlan,
    cwd: String,
    label: String,
    login: nexa_core::external_agent::AcpSignIn,
) -> Result<TerminalSessionInfo, String> {
    if cfg!(windows)
        && plan
            .executable
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("cmd") || ext.eq_ignore_ascii_case("bat"))
    {
        return Err("Interactive sign-in requires the native executable or Node entry point. Select that executable in advanced settings.".into());
    }
    let mut command = CommandBuilder::new(&plan.executable);
    command.args(&plan.args);
    for key in &plan.env_remove {
        command.env_remove(key);
    }
    for (key, value) in plan.env {
        command.env(key, value);
    }
    start_terminal_process(
        app_handle,
        state,
        TerminalProcess {
            command,
            login: Some(login),
            cwd: PathBuf::from(cwd),
            shell_label: label,
            shell_kind: "external-agent".into(),
            size: PtySize {
                rows: 24,
                cols: 100,
                pixel_width: 0,
                pixel_height: 0,
            },
            bootstrap: None,
            conversation_id: None,
            workspace_lease: None,
            wsl: None,
        },
    )
}

fn start_terminal_process(
    app_handle: AppHandle,
    state: &TerminalState,
    launch: TerminalProcess,
) -> Result<TerminalSessionInfo, String> {
    state.ensure_running()?;
    let TerminalProcess {
        mut command,
        login,
        cwd,
        size,
        shell_label,
        shell_kind,
        bootstrap,
        conversation_id,
        workspace_lease,
        wsl,
    } = launch;
    let pty_system = native_pty_system();
    {
        let pair = pty_system
            .openpty(size)
            .map_err(|error| format!("failed to create terminal pty: {error}"))?;
        command.cwd(cwd.as_os_str());
        command.env("TERM", "xterm-256color");
        command.env("COLORTERM", "truecolor");
        command.env("TERM_PROGRAM", "Nexa");
        command.env("NEXA_TERMINAL", "1");
        #[cfg(windows)]
        command.env("WSL_UTF8", "1");
        // Pipe setup can fail under handle pressure. Finish it before creating
        // a process, then keep ownership until a waiter accepts the child.
        let reader = pair
            .master
            .try_clone_reader()
            .map_err(|err| format!("failed to attach terminal output: {err}"))?;
        let mut writer = pair
            .master
            .take_writer()
            .map_err(|err| format!("failed to attach terminal input: {err}"))?;
        let child = pair
            .slave
            .spawn_command(command)
            .map_err(|err| format!("failed to start {shell_label}: {err}"))?;
        drop(pair.slave);
        let process_id = child.process_id();
        let killer = TerminalKiller::new(child.as_ref());
        let pending = PendingTerminalChild {
            child: Some(child),
            wsl: wsl.clone(),
        };
        // Once the native login CLI owns the PTY it can update shared
        // credentials independently. Fence reuse until the waiter exits.
        if let Some(login) = &login {
            login.rotate().map_err(|error| error.to_string())?;
        }
        let killer =
            killer.map_err(|err| format!("failed to retain terminal process handle: {err}"))?;
        let session_id = Uuid::new_v4().to_string();
        let output = Arc::new(Mutex::new(TerminalOutputBuffer::default()));
        let app_handle = Arc::new(app_handle);
        let listener = Arc::downgrade(&app_handle);
        let exit = spawn_terminal_reader(
            app_handle,
            state.sessions.clone(),
            session_id.clone(),
            reader,
            output.clone(),
        )?;
        if let Some(integration) = bootstrap {
            writer
                .write_all(integration.as_bytes())
                .and_then(|_| writer.flush())
                .map_err(|err| format!("failed to enable terminal shell integration: {err}"))?;
        }
        let session = TerminalSession {
            _workspace_lease: workspace_lease,
            listener,
            workspace_owner: conversation_id.clone(),
            wsl,
            master: Arc::new(Mutex::new(pair.master)),
            writer: Arc::new(Mutex::new(writer)),
            killer: Some(killer),
            shell: shell_label.clone(),
            shell_kind: shell_kind.clone(),
            cwd: cwd.display().to_string(),
            process_id,
            conversation_id: conversation_id.clone(),
            output,
        };

        let registered = spawn_terminal_waiter(
            exit,
            state.sessions.clone(),
            state.active_by_conversation.clone(),
            session_id.clone(),
            pending,
            login,
        )?;
        // Publish both mappings together, after the workers have started.
        // An immediately exiting child waits for this lock before removal.
        let mut sessions = state
            .sessions
            .lock()
            .map_err(|_| "terminal session state is unavailable")?;
        state.ensure_running()?;
        let mut active = state
            .active_by_conversation
            .lock()
            .map_err(|_| "terminal activity mapping is unavailable")?;
        registered.send(()).map_err(|_| "terminal waiter stopped")?;
        sessions.insert(session_id.clone(), session);
        if let Some(conversation_id) = conversation_id.as_ref() {
            active.insert(conversation_id.clone(), session_id.clone());
        }

        Ok(TerminalSessionInfo {
            id: session_id,
            shell: shell_label,
            shell_kind,
            cwd: cwd.display().to_string(),
            process_id,
            workspace_owner: conversation_id.clone(),
            conversation_id,
        })
    }
}

#[tauri::command]
pub fn terminal_write_session_cmd(
    state: State<'_, TerminalState>,
    session_id: String,
    data: String,
) -> Result<(), String> {
    state.write_session(&session_id, &data)
}

#[tauri::command]
pub fn terminal_resize_session_cmd(
    state: State<'_, TerminalState>,
    session_id: String,
    rows: u16,
    cols: u16,
) -> Result<(), String> {
    let master = {
        let sessions = state
            .sessions
            .lock()
            .map_err(|_| "terminal session state is unavailable".to_string())?;
        sessions
            .get(&session_id)
            .ok_or_else(|| "terminal session is no longer running".to_string())?
            .master
            .clone()
    };
    let master = master
        .lock()
        .map_err(|_| "terminal pty is unavailable".to_string())?;
    master
        .resize(PtySize {
            rows: rows.clamp(5, 200),
            cols: cols.clamp(20, 400),
            pixel_width: 0,
            pixel_height: 0,
        })
        .map_err(|err| format!("failed to resize terminal: {err}"))
}

#[tauri::command]
pub fn terminal_close_session_cmd(
    state: State<'_, TerminalState>,
    session_id: String,
) -> Result<(), String> {
    state.close_session(&session_id)
}

#[tauri::command]
pub fn terminal_select_session_cmd(
    state: State<'_, TerminalState>,
    session_id: String,
    conversation_id: String,
) -> Result<TerminalSessionInfo, String> {
    state.select_session(&session_id, &conversation_id)
}

#[tauri::command]
pub fn terminal_snapshot_session_cmd(
    state: State<'_, TerminalState>,
    session_id: String,
    max_chars: Option<usize>,
) -> Result<TerminalSessionSnapshot, String> {
    state.snapshot_session(&session_id, max_chars.unwrap_or(24_000))
}

#[tauri::command]
pub fn terminal_list_sessions_cmd(
    state: State<'_, TerminalState>,
    conversation_id: Option<String>,
) -> Result<Vec<TerminalSessionInfo>, String> {
    let mut sessions = state.list_sessions()?;
    sessions.retain(|session| session.workspace_owner == conversation_id);
    Ok(sessions)
}

fn spawn_terminal_reader(
    app_handle: Arc<AppHandle>,
    sessions: Arc<Mutex<HashMap<String, TerminalSession>>>,
    session_id: String,
    reader: Box<dyn Read + Send>,
    output: Arc<Mutex<TerminalOutputBuffer>>,
) -> Result<oneshot::Sender<TerminalEvent>, String> {
    // Bound the decoded text in flight if a busy WebView cannot keep up.
    let (chunks, receiver) = mpsc::channel(8);
    let (exit, exit_status) = oneshot::channel();
    let reader_id = session_id.clone();
    thread::Builder::new()
        .spawn(move || {
            let result = terminal_output::read(reader, &output, &chunks);
            {
                let mut buffer = output.lock().unwrap_or_else(|e| e.into_inner());
                buffer.closed = true;
                buffer.tracker = None;
            }
            if let Err(error) = result {
                let still_running = sessions
                    .lock()
                    .ok()
                    .is_some_and(|sessions| sessions.contains_key(&reader_id));
                if still_running {
                    let _ = chunks.blocking_send(Err(format!("terminal read failed: {error}")));
                }
            }
        })
        .map_err(|err| format!("failed to start terminal reader: {err}"))?;
    tauri::async_runtime::spawn(async move {
        terminal_output::emit(receiver, |result, start, end| {
            let (kind, data, output_start, output_end) = match result {
                Ok(data) => (TerminalEventKind::Data, data, Some(start), Some(end)),
                Err(error) => (TerminalEventKind::Error, error, None, None),
            };
            emit_main_window_event(
                &app_handle,
                TERMINAL_EVENT,
                &TerminalEvent {
                    session_id: session_id.clone(),
                    kind,
                    output_start,
                    output_end,
                    data: Some(data),
                    exit_code: None,
                    signal: None,
                },
            );
        })
        .await;
        // Child::wait can finish before the last read. The waiter can drop the
        // ConPTY master independently while this task drains the output pipe.
        if let Ok(event) = exit_status.await {
            emit_main_window_event(&app_handle, TERMINAL_EVENT, &event);
        }
    });
    Ok(exit)
}

impl TerminalState {
    fn ensure_running(&self) -> Result<(), String> {
        if self.shutting_down.load(Ordering::Acquire) {
            return Err("terminal service is shutting down".into());
        }
        Ok(())
    }

    /// Full application exit, including sign-in terminals hidden from the dock.
    /// The reader and waiter retain the registry, so dropping app state alone
    /// cannot release these sessions.
    pub fn shutdown(&self) {
        let mut retired = {
            let mut sessions = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
            self.shutting_down.store(true, Ordering::Release);
            self.active_by_conversation
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clear();
            std::mem::take(&mut *sessions)
        };
        for session in retired.values() {
            if let Some(wsl) = &session.wsl {
                wsl.terminate();
            }
        }
        // Start Linux cleanup in parallel, before terminating Windows proxies.
        // Never hold a registry lock across process or ConPTY operations.
        for session in retired.values_mut() {
            if let Some(wsl) = &session.wsl {
                if let Err(error) = wsl.wait_for_cleanup_blocking() {
                    log::warn!("Terminal shutdown cleanup: {error}");
                }
            }
            if let Some(killer) = session.killer.as_mut() {
                if let Err(error) = killer.kill() {
                    log::warn!("Could not stop terminal at exit: {error}");
                }
            }
        }
    }

    pub(crate) fn watch_command(
        &self,
        session_id: &str,
        conversation_id: &str,
        command_id: &str,
    ) -> Result<TerminalCommandWatch, String> {
        let sessions = self
            .sessions
            .lock()
            .map_err(|_| "terminal session state is unavailable")?;
        let session = sessions
            .get(session_id)
            .ok_or("terminal session is no longer running")?;
        session.check_binding(conversation_id)?;
        let mut output = session
            .output
            .lock()
            .map_err(|_| "terminal output buffer is unavailable")?;
        if output.closed {
            return Err("terminal output stream has closed".into());
        }
        let (tracker, changes) = terminal_markers::CommandTracker::new(command_id);
        output.tracker = Some(tracker);
        Ok(TerminalCommandWatch {
            conversation_id: conversation_id.to_string(),
            cursor: output.start_cursor.saturating_add(output.text.len() as u64),
            changes,
        })
    }

    pub fn write_session_async(
        &self,
        session_id: &str,
        conversation_id: &str,
        data: &str,
    ) -> impl std::future::Future<Output = Result<(), String>> + Send + 'static {
        let state = self.clone();
        let session_id = session_id.to_string();
        let conversation_id = conversation_id.to_string();
        let data = data.to_string();
        async move {
            tauri::async_runtime::spawn_blocking(move || {
                state.write_to_session(&session_id, Some(&conversation_id), &data)
            })
            .await
            .map_err(|error| error.to_string())?
        }
    }

    pub async fn close_session_async(
        &self,
        session_id: &str,
        conversation_id: &str,
    ) -> Result<(), String> {
        let state = self.clone();
        let session_id = session_id.to_string();
        let conversation_id = conversation_id.to_string();
        tauri::async_runtime::spawn_blocking(move || {
            state.close_owned_session(&session_id, Some(&conversation_id))
        })
        .await
        .map_err(|error| error.to_string())?
    }

    pub fn active_session(
        &self,
        conversation_id: &str,
    ) -> Result<Option<TerminalSessionInfo>, String> {
        let session_id = self
            .active_by_conversation
            .lock()
            .map_err(|_| "terminal active-session state is unavailable".to_string())?
            .get(conversation_id)
            .cloned();
        let Some(session_id) = session_id else {
            return Ok(None);
        };
        let sessions = self
            .sessions
            .lock()
            .map_err(|_| "terminal session state is unavailable".to_string())?;
        Ok(sessions
            .get(&session_id)
            .filter(|session| session.conversation_id.as_deref() == Some(conversation_id))
            .map(|session| session_info(&session_id, session)))
    }

    pub fn list_sessions(&self) -> Result<Vec<TerminalSessionInfo>, String> {
        let sessions = self
            .sessions
            .lock()
            .map_err(|_| "terminal session state is unavailable".to_string())?;
        let mut listed = sessions
            .iter()
            // A login PTY is rendered by its own setup flow, never by a new chat.
            .filter(|(_, session)| session.shell_kind != "external-agent")
            .map(|(id, session)| session_info(id, session))
            .collect::<Vec<_>>();
        // Select and list from the same registry snapshot. An immediate Close
        // must refer to this exact list even when the response is delayed.
        let active = self
            .active_by_conversation
            .lock()
            .map_err(|_| "terminal activity mapping is unavailable")?;
        let selected = |entry: &TerminalSessionInfo| {
            entry
                .workspace_owner
                .as_ref()
                .and_then(|owner| active.get(owner))
                == Some(&entry.id)
        };
        listed.sort_by(|a, b| selected(b).cmp(&selected(a)).then_with(|| a.id.cmp(&b.id)));
        Ok(listed)
    }

    pub fn write_session(&self, session_id: &str, data: &str) -> Result<(), String> {
        self.write_to_session(session_id, None, data)
    }

    fn write_to_session(
        &self,
        session_id: &str,
        owner: Option<&str>,
        data: &str,
    ) -> Result<(), String> {
        let writer = {
            let sessions = self
                .sessions
                .lock()
                .map_err(|_| "terminal session state is unavailable".to_string())?;
            sessions
                .get(session_id)
                .filter(|session| session.killer.is_some())
                .map(|session| session.writer.clone())
                .ok_or_else(|| "terminal session is no longer running".to_string())?
        };
        let mut writer = writer
            .lock()
            .map_err(|_| "terminal input stream is unavailable".to_string())?;
        if let Some(conversation_id) = owner {
            // The writer can have waited behind a paste. Check the binding at
            // dispatch without holding the registry during a blocking write.
            self.sessions
                .lock()
                .map_err(|_| "terminal session state is unavailable")?
                .get(session_id)
                .ok_or("terminal session is no longer running")?
                .check_binding(conversation_id)?;
        }
        writer
            .write_all(data.as_bytes())
            .and_then(|_| writer.flush())
            .map_err(|err| format!("failed to write terminal input: {err}"))
    }

    pub fn close_session(&self, session_id: &str) -> Result<(), String> {
        self.close_owned_session(session_id, None)
    }

    fn close_owned_session(&self, session_id: &str, owner: Option<&str>) -> Result<(), String> {
        let (mut killer, wsl) = {
            let mut sessions = self
                .sessions
                .lock()
                .map_err(|_| "terminal session state is unavailable")?;
            let Some(session) = sessions.get_mut(session_id) else {
                return Ok(());
            };
            if let Some(owner) = owner {
                session.check_binding(owner)?;
            }
            (
                session.killer.take().ok_or("terminal session is closing")?,
                session.wsl.clone(),
            )
        };
        if let Some(wsl) = &wsl {
            wsl.terminate();
        }
        let result = killer
            .kill()
            .map_err(|err| format!("failed to stop terminal process: {err}"))
            .and_then(|()| {
                wsl.as_ref()
                    .map_or(Ok(()), |wsl| wsl.wait_for_cleanup_blocking())
            });
        if let Err(error) = result {
            // A natural exit may have won the race. Never put a retired
            // session (or its workspace lease) back in the registry.
            if let Some(session) = self
                .sessions
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get_mut(session_id)
            {
                session.killer = Some(killer);
            }
            return Err(error);
        }
        retire_terminal_session(&self.sessions, &self.active_by_conversation, session_id);
        Ok(())
    }

    fn select_session(
        &self,
        session_id: &str,
        conversation_id: &str,
    ) -> Result<TerminalSessionInfo, String> {
        let sessions = self
            .sessions
            .lock()
            .map_err(|_| "terminal session state is unavailable".to_string())?;
        let session = sessions
            .get(session_id)
            .ok_or_else(|| "terminal session is no longer running".to_string())?;
        if session.killer.is_none() {
            return Err("terminal session is closing".into());
        }
        if session.workspace_owner.as_deref() != Some(conversation_id) {
            return Err("Open a new terminal in the target chat to use its workspace".into());
        }
        // A detached shell remains visible to its user. Selecting it, even
        // automatically after another PTY closes, cannot renew agent access.
        let mut active = self
            .active_by_conversation
            .lock()
            .map_err(|_| "terminal activity mapping is unavailable".to_string())?;
        active.insert(conversation_id.into(), session_id.into());
        Ok(session_info(session_id, session))
    }

    pub(crate) fn detach_session(&self, session_id: &str) -> Result<(), String> {
        let listener = {
            let mut sessions = self
                .sessions
                .lock()
                .map_err(|_| "terminal session state is unavailable")?;
            let session = sessions
                .get_mut(session_id)
                .ok_or("terminal session is no longer running")?;
            if session.conversation_id.take().is_none() {
                return Ok(());
            }
            session
                .output
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .tracker = None;
            session.listener.upgrade()
        };
        if let Some(app) = listener {
            emit_main_window_event(
                &app,
                TERMINAL_EVENT,
                &TerminalEvent {
                    session_id: session_id.into(),
                    kind: TerminalEventKind::Detached,
                    output_start: None,
                    output_end: None,
                    data: None,
                    exit_code: None,
                    signal: None,
                },
            );
        }
        Ok(())
    }

    pub fn snapshot_session(
        &self,
        session_id: &str,
        max_chars: usize,
    ) -> Result<TerminalSessionSnapshot, String> {
        self.snapshot_session_since(session_id, max_chars, 0, None, None)
    }

    pub(crate) fn snapshot_session_since(
        &self,
        session_id: &str,
        max_chars: usize,
        cursor: u64,
        owner: Option<&str>,
        through: Option<u64>,
    ) -> Result<TerminalSessionSnapshot, String> {
        let (info, output) = {
            let sessions = self
                .sessions
                .lock()
                .map_err(|_| "terminal session state is unavailable".to_string())?;
            let session = sessions
                .get(session_id)
                .ok_or_else(|| "terminal session is no longer running".to_string())?;
            if let Some(conversation_id) = owner {
                session.check_binding(conversation_id)?;
            }
            (session_info(session_id, session), session.output.clone())
        };
        let output = output
            .lock()
            .map_err(|_| "terminal output buffer is unavailable".to_string())?;
        let max_chars = max_chars.clamp(1, MAX_TERMINAL_OUTPUT_CHARS);
        let end = through.map_or(output.text.len(), |cursor| {
            let offset = usize::try_from(cursor.saturating_sub(output.start_cursor))
                .unwrap_or(usize::MAX)
                .min(output.text.len());
            output.text.floor_char_boundary(offset)
        });
        let after = usize::try_from(cursor.saturating_sub(output.start_cursor))
            .unwrap_or(usize::MAX)
            .min(end);
        let after = output.text.ceil_char_boundary(after);
        let tail_start = after + terminal_output_tail_start(&output.text[after..end], max_chars);
        Ok(TerminalSessionSnapshot {
            session: info,
            output: output.text[tail_start..end].to_string(),
            output_start: output.start_cursor.saturating_add(tail_start as u64),
            output_end: output.start_cursor.saturating_add(end as u64),
        })
    }

    pub fn snapshot_for_conversation(
        &self,
        conversation_id: &str,
        requested_session_id: Option<&str>,
        max_chars: usize,
    ) -> Result<TerminalSessionSnapshot, String> {
        let session_id = match requested_session_id {
            Some(requested) => requested.to_owned(),
            None => self
                .active_by_conversation
                .lock()
                .map_err(|_| "terminal activity mapping is unavailable")?
                .get(conversation_id)
                .cloned()
                .ok_or("no active terminal is linked to the current conversation")?,
        };
        self.snapshot_session_since(&session_id, max_chars, 0, Some(conversation_id), None)
    }
}

fn session_info(id: &str, session: &TerminalSession) -> TerminalSessionInfo {
    TerminalSessionInfo {
        id: id.to_string(),
        shell: session.shell.clone(),
        shell_kind: session.shell_kind.clone(),
        cwd: session.cwd.clone(),
        process_id: session.process_id,
        workspace_owner: session.workspace_owner.clone(),
        conversation_id: session.conversation_id.clone(),
    }
}

fn normalize_conversation_id(value: Option<String>) -> Option<String> {
    value
        .map(|id| id.trim().to_string())
        .filter(|id| !id.is_empty())
}

const TERMINAL_COMPACTION_SLACK: usize = 32 * 1024;

fn append_terminal_output(output: &mut TerminalOutputBuffer, data: &str) {
    output.text.push_str(data);
    output.chars += data.chars().count();
    let cursor = output.start_cursor.saturating_add(output.text.len() as u64);
    if output
        .tracker
        .as_mut()
        .is_some_and(|tracker| !tracker.push(data, cursor))
    {
        output.tracker = None;
    }
    // Snapshots always expose at most the configured tail. Amortize the
    // backing string compaction across several PTY reads.
    if output.chars <= MAX_TERMINAL_OUTPUT_CHARS + TERMINAL_COMPACTION_SLACK {
        return;
    }
    let start = terminal_output_tail_start(&output.text, MAX_TERMINAL_OUTPUT_CHARS);
    output.text.drain(..start);
    output.chars = MAX_TERMINAL_OUTPUT_CHARS;
    output.start_cursor = output.start_cursor.saturating_add(start as u64);
}

#[cfg(test)]
fn terminal_output_tail(output: &str, max_chars: usize) -> String {
    output[terminal_output_tail_start(output, max_chars)..].to_string()
}

fn terminal_output_tail_start(output: &str, max_chars: usize) -> usize {
    if output.len() <= max_chars {
        return 0;
    }
    if max_chars == 0 {
        return output.len();
    }
    output
        .char_indices()
        .rev()
        .nth(max_chars - 1)
        .map_or(0, |(index, _)| index)
}

type TerminalChild = Box<dyn portable_pty::Child + Send + Sync>;

struct PendingTerminalChild {
    child: Option<TerminalChild>,
    wsl: Option<Arc<nexa_core::shell_environment::wsl_process::WslProcessLease>>,
}

impl Drop for PendingTerminalChild {
    fn drop(&mut self) {
        let Some(mut child) = self.child.take() else {
            return;
        };
        if let Some(wsl) = &self.wsl {
            wsl.terminate();
        }
        #[cfg(windows)]
        let stopped = terminal_process_handle(child.as_ref()).and_then(stop_terminal_process);
        #[cfg(not(windows))]
        let stopped = child.kill();
        if stopped.is_ok() {
            let _ = child.wait();
        }
    }
}

struct TerminalKiller {
    #[cfg(windows)]
    handle: std::os::windows::io::OwnedHandle,
    #[cfg(not(windows))]
    child: Box<dyn portable_pty::ChildKiller + Send + Sync>,
}

impl TerminalKiller {
    fn new(child: &dyn portable_pty::Child) -> std::io::Result<Self> {
        #[cfg(windows)]
        {
            let handle = terminal_process_handle(child)?.try_clone_to_owned()?;
            Ok(Self { handle })
        }
        #[cfg(not(windows))]
        Ok(Self {
            child: child.clone_killer(),
        })
    }

    fn kill(&mut self) -> std::io::Result<()> {
        #[cfg(windows)]
        {
            use std::os::windows::io::AsHandle;
            stop_terminal_process(self.handle.as_handle())
        }
        #[cfg(not(windows))]
        self.child.kill()
    }
}

#[cfg(windows)]
fn terminal_process_handle(
    child: &dyn portable_pty::Child,
) -> std::io::Result<std::os::windows::io::BorrowedHandle<'_>> {
    let raw = child
        .as_raw_handle()
        .ok_or_else(|| std::io::Error::other("missing ConPTY child handle"))?;
    // WinChild owns this process handle for the borrow. Duplicate it before
    // transferring the child to the waiter, never reopen a numeric PID.
    Ok(unsafe { std::os::windows::io::BorrowedHandle::borrow_raw(raw) })
}

#[cfg(windows)]
fn stop_terminal_process(process: std::os::windows::io::BorrowedHandle<'_>) -> std::io::Result<()> {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
    use windows::Win32::System::Threading::{TerminateProcess, WaitForSingleObject};
    // ConPTY can expose an exit code before the process object is signalled.
    // TerminateProcess is asynchronous, and a concurrent second request can
    // fail with access denied during this interval. Wait on our owned handle,
    // never a PID that could now identify a different process.
    let handle = HANDLE(process.as_raw_handle());
    if unsafe { WaitForSingleObject(handle, 0) } == WAIT_OBJECT_0 {
        return Ok(());
    }
    let sent = unsafe { TerminateProcess(handle, 1) };
    match unsafe { WaitForSingleObject(handle, 2_000) } {
        WAIT_OBJECT_0 => Ok(()),
        WAIT_TIMEOUT => match sent {
            Err(error) => Err(std::io::Error::other(error)),
            Ok(()) => Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "Terminal process has not exited yet",
            )),
        },
        _ => Err(std::io::Error::last_os_error()),
    }
}

fn retire_terminal_session(
    sessions: &Mutex<HashMap<String, TerminalSession>>,
    active_by_conversation: &Mutex<HashMap<String, String>>,
    session_id: &str,
) {
    // ConPTY can wait for the output pipe to drain. Release both registry
    // locks before dropping the final master and waking the command watcher.
    let retired = sessions
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(session_id);
    if let Some(conversation_id) = retired.as_ref().and_then(|s| s.workspace_owner.as_ref()) {
        let mut active = active_by_conversation
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if active
            .get(conversation_id)
            .is_some_and(|id| id == session_id)
        {
            active.remove(conversation_id);
        }
    }
}

fn spawn_terminal_waiter(
    exit: oneshot::Sender<TerminalEvent>,
    sessions: Arc<Mutex<HashMap<String, TerminalSession>>>,
    active_by_conversation: Arc<Mutex<HashMap<String, String>>>,
    session_id: String,
    mut pending: PendingTerminalChild,
    login: Option<nexa_core::external_agent::AcpSignIn>,
) -> Result<std::sync::mpsc::SyncSender<()>, String> {
    let (registered, accepted) = std::sync::mpsc::sync_channel(1);
    thread::Builder::new()
        .spawn(move || {
            // If startup loses a shutdown race the guard stops this child,
            // without blocking shutdown or ever publishing a live PTY.
            if accepted.recv().is_err() {
                return;
            }
            let mut child = pending.child.take().expect("terminal child");
            let result = child.wait();
            drop(login);
            let cleanup_error = pending
                .wsl
                .as_ref()
                .and_then(|lease| lease.wait_for_cleanup_blocking().err());
            retire_terminal_session(&sessions, &active_by_conversation, &session_id);
            let (exit_code, signal, data) = match result {
                Ok(status) => (
                    Some(status.exit_code()),
                    status.signal().map(ToString::to_string),
                    None,
                ),
                Err(err) => (None, None, Some(format!("terminal wait failed: {err}"))),
            };
            let data = cleanup_error.or(data);
            let _ = exit.send(TerminalEvent {
                session_id,
                kind: if data.is_some() {
                    TerminalEventKind::Error
                } else {
                    TerminalEventKind::Exit
                },
                output_start: None,
                output_end: None,
                data,
                exit_code,
                signal,
            });
        })
        .map_err(|err| format!("failed to start terminal waiter: {err}"))?;
    Ok(registered)
}

fn shell_integration_bootstrap(shell_kind: &str) -> Option<String> {
    if matches!(shell_kind, "powershell" | "pwsh") {
        return Some(
            nexa_core::shell_environment::POWERSHELL_UTF8_IO.to_owned()
                + "$global:NexaOriginalPrompt=${function:prompt}; function global:prompt { $nexaSucceeded=$?; $nexaExit=if ($nexaSucceeded) { 0 } elseif ($null -ne $global:LASTEXITCODE -and $global:LASTEXITCODE -ne 0) { $global:LASTEXITCODE } else { 1 }; $nexaEsc=[char]27; [Console]::Write(\"$nexaEsc]633;D;$nexaExit`a$nexaEsc]633;P;Cwd=$($PWD.Path)`a$nexaEsc]633;A`a\"); if ($global:NexaOriginalPrompt) { & $global:NexaOriginalPrompt } else { \"PS $($PWD.Path)> \" } }\r",
        );
    }
    let tools = nexa_core::shell_environment::bundled_tools::posix_bootstrap(shell_kind);
    if shell_kind == "zsh" {
        return Some(
            tools
                + r#"autoload -Uz add-zsh-hook
function __nexa_precmd { local __nexa_exit=$?; printf '\033]633;D;%s\007\033]633;P;Cwd=%s\007\033]633;A\007' "$__nexa_exit" "$PWD" }
add-zsh-hook precmd __nexa_precmd"#
                + "\n",
        );
    }
    if matches!(shell_kind, "bash" | "wsl") {
        return Some(
            tools
                + r#"function __nexa_precmd { local __nexa_exit=$?; printf '\033]633;D;%s\007\033]633;P;Cwd=%s\007\033]633;A\007' "$__nexa_exit" "$PWD"; }
if declare -p PROMPT_COMMAND 2>/dev/null | grep -q 'declare -a'; then
  PROMPT_COMMAND=(__nexa_precmd "${PROMPT_COMMAND[@]}")
elif [ -n "${PROMPT_COMMAND:-}" ]; then
  PROMPT_COMMAND="__nexa_precmd;${PROMPT_COMMAND}"
else
  PROMPT_COMMAND=__nexa_precmd
fi"# + "\n",
        );
    }
    (!tools.is_empty()).then_some(tools)
}

fn resolved_shell_label(label: &str, program: &str) -> String {
    if label != "Default Shell" {
        return label.to_string();
    }
    let program_name = std::path::Path::new(program)
        .file_stem()
        .and_then(|name| name.to_str())
        .unwrap_or(program)
        .to_ascii_lowercase();
    match program_name.as_str() {
        "zsh" => "Zsh".to_string(),
        "bash" => "Bash".to_string(),
        "sh" | "dash" => "sh".to_string(),
        "pwsh" | "powershell" => "PowerShell".to_string(),
        _ => program_name,
    }
}

fn resolve_terminal_cwd(input: Option<String>) -> Result<PathBuf, String> {
    let cwd = match input {
        Some(raw) if !raw.trim().is_empty() => PathBuf::from(raw.trim()),
        _ => std::env::current_dir()
            .map_err(|err| format!("failed to resolve current directory: {err}"))?,
    };
    let cwd = std::fs::canonicalize(&cwd).map_err(|err| {
        format!(
            "failed to resolve terminal directory '{}': {err}",
            cwd.display()
        )
    })?;
    if !cwd.is_dir() {
        return Err(format!(
            "terminal directory '{}' is not a folder",
            cwd.display()
        ));
    }
    Ok(normalize_terminal_cwd_for_interactive_shell(cwd))
}

#[cfg(windows)]
fn normalize_terminal_cwd_for_interactive_shell(cwd: PathBuf) -> PathBuf {
    let Some(normalized) = strip_windows_verbatim_prefix(&cwd) else {
        return cwd;
    };
    if normalized.is_dir() {
        normalized
    } else {
        cwd
    }
}

#[cfg(not(windows))]
fn normalize_terminal_cwd_for_interactive_shell(cwd: PathBuf) -> PathBuf {
    cwd
}

#[cfg(windows)]
fn strip_windows_verbatim_prefix(path: &std::path::Path) -> Option<PathBuf> {
    use std::path::{Component, Prefix};

    let mut components = path.components();
    let prefix = match components.next()? {
        Component::Prefix(prefix) => prefix,
        _ => return None,
    };

    let mut normalized = match prefix.kind() {
        Prefix::VerbatimDisk(drive) => PathBuf::from(format!("{}:\\", drive as char)),
        Prefix::VerbatimUNC(server, share) => PathBuf::from(format!(
            r"\\{}\{}",
            server.to_string_lossy(),
            share.to_string_lossy()
        )),
        _ => return None,
    };

    for component in components {
        match component {
            Component::RootDir | Component::CurDir => {}
            Component::Normal(part) => normalized.push(part),
            Component::ParentDir => normalized.push(".."),
            Component::Prefix(_) => {}
        }
    }

    Some(normalized)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_output_tail_preserves_utf8_boundaries() {
        assert_eq!(terminal_output_tail("abc终端", 4), "bc终端");
        assert_eq!(terminal_output_tail("abc", 20), "abc");
    }

    #[test]
    fn terminal_output_cursor_advances_when_the_ring_buffer_trims() {
        let mut output = TerminalOutputBuffer::default();
        let initial_bytes = MAX_TERMINAL_OUTPUT_CHARS + TERMINAL_COMPACTION_SLACK;
        append_terminal_output(&mut output, &"a".repeat(initial_bytes));
        append_terminal_output(&mut output, "终端");

        assert!(output.start_cursor > 0);
        assert!(output.text.is_char_boundary(0));
        assert_eq!(
            output.start_cursor + output.text.len() as u64,
            (initial_bytes + "终端".len()) as u64
        );
    }

    #[test]
    fn shell_integration_uses_native_hooks_and_current_command_status() {
        let zsh = shell_integration_bootstrap("zsh").unwrap();
        assert!(zsh.contains("add-zsh-hook precmd __nexa_precmd"));
        assert!(!zsh.contains("PROMPT_COMMAND"));

        let bash = shell_integration_bootstrap("bash").unwrap();
        assert!(bash.contains("PROMPT_COMMAND=(__nexa_precmd"));
        assert!(bash.contains("${PROMPT_COMMAND[@]}"));

        let powershell = shell_integration_bootstrap("pwsh").unwrap();
        assert!(powershell.contains("$nexaSucceeded=$?"));
        assert!(powershell.contains("$global:LASTEXITCODE"));

        assert_eq!(resolved_shell_label("Default Shell", "/bin/zsh"), "Zsh");
        assert_eq!(
            resolved_shell_label("Default Shell", "/usr/bin/fish"),
            "fish"
        );
    }

    #[cfg(windows)]
    #[test]
    fn strips_verbatim_disk_prefix_for_interactive_shells() {
        let input = PathBuf::from(r"\\?\D:\Apps\ask_myself\apps\desktop\src-tauri");
        let normalized = strip_windows_verbatim_prefix(&input)
            .expect("verbatim disk paths should be convertible to normal DOS paths");

        assert_eq!(
            normalized,
            PathBuf::from(r"D:\Apps\ask_myself\apps\desktop\src-tauri")
        );
    }

    #[cfg(windows)]
    #[test]
    fn resolved_terminal_cwd_is_powershell_friendly_when_possible() {
        let current = std::env::current_dir().expect("current directory should exist");
        let canonical =
            std::fs::canonicalize(&current).expect("current directory should be canonicalizable");

        let resolved = normalize_terminal_cwd_for_interactive_shell(canonical);

        assert!(resolved.is_dir());
        assert!(
            !resolved.display().to_string().starts_with(r"\\?\"),
            "interactive PowerShell sessions should not start in verbatim paths"
        );
    }
}
