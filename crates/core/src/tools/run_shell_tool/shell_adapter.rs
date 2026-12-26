use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::super::run_shell_contract::{
    invalid_shell_selector_type_message, unsupported_shell_selector_message, DEFAULT_TIMEOUT_SECS,
    MAX_OUTPUT_BYTES, MIN_TIMEOUT_SECS,
};

/// A descendant that inherited stdout or stdin must not hold a completed
/// command open. Allow readers to flush buffered output after tree teardown.
pub(super) const PIPE_FLUSH_GRACE: Duration = Duration::from_secs(2);

const ENV_STRIP_PATTERNS: &[&str] = &[
    "KEY",
    "SECRET",
    "TOKEN",
    "PASSWORD",
    "PASSWD",
    "CREDENTIAL",
    "AWS_",
    "AZURE_",
    "GCP_",
    "GITHUB_",
    "OPENAI_",
    "ANTHROPIC_",
];

/// Env-var names that should pass through even if matched by a strip pattern.
/// (Currently none of the preserve names would match strip patterns, but we
/// re-add them explicitly in case the user's environment overrides them.)
const ENV_PRESERVE: &[&str] = &[
    "PATH",
    "LANG",
    "LC_ALL",
    "LC_CTYPE",
    "TMPDIR",
    "TEMP",
    "TMP",
    "HOME",
    "USERPROFILE",
    "SYSTEMROOT",
    "PATHEXT",
    "WINDIR",
];

#[derive(serde::Serialize)]
pub(super) struct RunShellOutput {
    pub(super) exit_code: Option<i32>,
    pub(super) stdout: String,
    pub(super) stderr: String,
    pub(super) duration_ms: u128,
    pub(super) truncated_stdout: bool,
    pub(super) truncated_stderr: bool,
    pub(super) killed_by_timeout: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CommandShell {
    Default,
    PowerShell,
    Pwsh,
    Cmd,
    Bash,
    Sh,
}

impl CommandShell {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::PowerShell => "powershell",
            Self::Pwsh => "pwsh",
            Self::Cmd => "cmd",
            Self::Bash => "bash",
            Self::Sh => "sh",
        }
    }
}

pub(super) fn parse_shell_selector(value: Option<&Value>) -> Result<Option<CommandShell>, String> {
    let Some(value) = value else {
        return Ok(None);
    };
    match value {
        Value::Null => Ok(None),
        Value::Bool(false) => Ok(None),
        Value::Bool(true) => Ok(Some(CommandShell::Default)),
        Value::String(raw) => {
            let selector = raw.trim().to_ascii_lowercase();
            match selector.as_str() {
                "" | "none" | "argv" | "direct" | "false" => Ok(None),
                "true" | "default" | "system" | "shell" => Ok(Some(CommandShell::Default)),
                "powershell" | "windows_powershell" | "windows-powershell" => {
                    Ok(Some(CommandShell::PowerShell))
                }
                "pwsh" | "powershell7" | "powershell-core" | "powershell_core" => {
                    Ok(Some(CommandShell::Pwsh))
                }
                "cmd" | "cmd.exe" => Ok(Some(CommandShell::Cmd)),
                "bash" => Ok(Some(CommandShell::Bash)),
                "sh" => Ok(Some(CommandShell::Sh)),
                _ => Err(unsupported_shell_selector_message(raw)),
            }
        }
        _ => Err(invalid_shell_selector_type_message().to_string()),
    }
}

pub(super) fn shell_invocation(
    shell: CommandShell,
    command: &str,
) -> Result<(String, Vec<String>), String> {
    match shell {
        CommandShell::Default => default_shell_invocation(command),
        CommandShell::PowerShell => Ok((
            powershell_program().to_string(),
            powershell_args(command, false),
        )),
        CommandShell::Pwsh => Ok(("pwsh".to_string(), powershell_args(command, true))),
        CommandShell::Cmd => cmd_shell_invocation(command),
        CommandShell::Bash => Ok((
            "bash".to_string(),
            vec!["-lc".to_string(), command.to_string()],
        )),
        CommandShell::Sh => Ok((
            "sh".to_string(),
            vec!["-c".to_string(), command.to_string()],
        )),
    }
}

#[cfg(windows)]
fn default_shell_invocation(command: &str) -> Result<(String, Vec<String>), String> {
    Ok((
        powershell_program().to_string(),
        powershell_args(command, false),
    ))
}

#[cfg(not(windows))]
fn default_shell_invocation(command: &str) -> Result<(String, Vec<String>), String> {
    Ok((
        "sh".to_string(),
        vec!["-c".to_string(), command.to_string()],
    ))
}

#[cfg(windows)]
fn powershell_program() -> &'static str {
    "powershell.exe"
}

#[cfg(not(windows))]
fn powershell_program() -> &'static str {
    "pwsh"
}

fn powershell_args(command: &str, is_pwsh: bool) -> Vec<String> {
    let mut args = vec![
        "-NoLogo".to_string(),
        "-NoProfile".to_string(),
        "-NonInteractive".to_string(),
    ];
    if cfg!(windows) && !is_pwsh {
        args.push("-ExecutionPolicy".to_string());
        args.push("Bypass".to_string());
    }
    args.push("-Command".to_string());
    args.push(command.to_string());
    args
}

#[cfg(windows)]
fn cmd_shell_invocation(command: &str) -> Result<(String, Vec<String>), String> {
    Ok((
        "cmd.exe".to_string(),
        vec![
            "/D".to_string(),
            "/S".to_string(),
            "/C".to_string(),
            command.to_string(),
        ],
    ))
}

#[cfg(not(windows))]
fn cmd_shell_invocation(_command: &str) -> Result<(String, Vec<String>), String> {
    Err("cmd shell is only available on Windows".to_string())
}

pub(super) fn resolve_program(program: &str) -> String {
    #[cfg(unix)]
    {
        use std::process::Command as StdCommand;
        if program == "python" {
            if StdCommand::new("which")
                .arg("python")
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .map(|s| !s.success())
                .unwrap_or(true)
            {
                return "python3".to_string();
            }
        } else if program == "python3"
            && StdCommand::new("which")
                .arg("python3")
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .map(|s| !s.success())
                .unwrap_or(true)
        {
            return "python".to_string();
        }
    }
    program.to_string()
}

/// Return effective timeout in seconds. 0 means no per-command timeout.
pub(super) fn clamp_timeout(requested: Option<u64>) -> u64 {
    match requested {
        None => DEFAULT_TIMEOUT_SECS,
        Some(0) => 0,
        Some(v) if v < MIN_TIMEOUT_SECS => MIN_TIMEOUT_SECS,
        Some(v) => v,
    }
}

/// Build the child environment: start from the parent env, drop any key
/// matching a strip pattern (case-insensitive substring), then re-assert
/// preserve keys from the parent env.
pub(super) fn build_env() -> Vec<(OsString, OsString)> {
    build_env_from(std::env::vars_os())
}

/// Testable variant: build a child env from an arbitrary iterator over parent
/// env entries.
pub(super) fn build_env_from<I>(parent: I) -> Vec<(OsString, OsString)>
where
    I: IntoIterator<Item = (OsString, OsString)>,
{
    let parent: Vec<(OsString, OsString)> = parent.into_iter().collect();
    let mut out: Vec<(OsString, OsString)> = Vec::with_capacity(parent.len());

    for (k, v) in &parent {
        let key_str = k.to_string_lossy();
        let key_upper = key_str.to_uppercase();
        // Git rejects incomplete indexed configuration. The secret filter
        // removes GIT_CONFIG_KEY_n, so drop its count and paired values too.
        // Per-process overrides may contain authentication headers. Preserve
        // the user's system, global and repository configuration files.
        if key_upper == "GIT_CONFIG_COUNT" || key_upper.starts_with("GIT_CONFIG_VALUE_") {
            continue;
        }
        let is_preserve = ENV_PRESERVE.iter().any(|p| key_upper == p.to_uppercase());
        let is_stripped = ENV_STRIP_PATTERNS
            .iter()
            .any(|p| key_upper.contains(&p.to_uppercase()));
        if is_stripped && !is_preserve {
            continue;
        }
        out.push((k.clone(), v.clone()));
    }

    // Belt-and-braces: make sure preserve keys are present if they were
    // present in the parent env (they'd be added above, but this guards
    // against future strip-pattern expansions accidentally eating them).
    for preserve in ENV_PRESERVE {
        let already = out
            .iter()
            .any(|(k, _)| k.to_string_lossy().eq_ignore_ascii_case(preserve));
        if already {
            continue;
        }
        if let Some((k, v)) = parent
            .iter()
            .find(|(k, _)| k.to_string_lossy().eq_ignore_ascii_case(preserve))
        {
            out.push((k.clone(), v.clone()));
        }
    }

    prepend_path_from_parent_env(
        &mut out,
        &parent,
        crate::office_runtime::OFFICE_PYTHON_BIN_DIR_ENV,
    );

    // Force UTF-8 output from Python subprocesses regardless of system locale.
    out.push((OsString::from("PYTHONUTF8"), OsString::from("1")));
    out.push((OsString::from("PYTHONIOENCODING"), OsString::from("utf-8")));
    out.push((OsString::from("NO_COLOR"), OsString::from("1")));
    // wsl.exe emits its own diagnostics as UTF-16 by default, while Linux
    // children emit UTF-8. Request one encoding before either stream is read.
    #[cfg(windows)]
    out.push((OsString::from("WSL_UTF8"), OsString::from("1")));

    out
}

fn prepend_path_from_parent_env(
    env: &mut Vec<(OsString, OsString)>,
    parent: &[(OsString, OsString)],
    key: &str,
) {
    let Some((_, bin_dir)) = parent
        .iter()
        .find(|(k, _)| k.to_string_lossy().eq_ignore_ascii_case(key))
    else {
        return;
    };
    if bin_dir.is_empty() {
        return;
    }
    let bin = PathBuf::from(bin_dir);
    if !bin.exists() {
        return;
    }

    let mut paths = vec![bin];
    let existing_path = env
        .iter()
        .find(|(k, _)| k.to_string_lossy().eq_ignore_ascii_case("PATH"))
        .map(|(_, v)| v.clone());
    if let Some(existing) = existing_path {
        paths.extend(std::env::split_paths(&existing));
    }
    let Ok(joined) = std::env::join_paths(paths) else {
        return;
    };

    if let Some((_, value)) = env
        .iter_mut()
        .find(|(k, _)| k.to_string_lossy().eq_ignore_ascii_case("PATH"))
    {
        *value = joined;
    } else {
        env.push((OsString::from("PATH"), joined));
    }
}

// ---------------------------------------------------------------------------
// Output handling
// ---------------------------------------------------------------------------

/// Retain enough of both ends to render a complete diagnostic without keeping
/// an unbounded Vec for a verbose build. Compact in batches to avoid moving
/// the tail on every small write.
#[derive(Default)]
pub(super) struct OutputBuffer(String);

impl OutputBuffer {
    pub(super) fn append(&mut self, text: &str) {
        self.0.push_str(text);
        if self.0.len() > 2 * MAX_OUTPUT_BYTES {
            let head = self.0.floor_char_boundary(MAX_OUTPUT_BYTES / 2);
            let tail = self.0.ceil_char_boundary(self.0.len() - MAX_OUTPUT_BYTES);
            self.0.drain(head..tail);
        }
    }

    pub(super) fn snapshot(&self) -> (String, bool) {
        bytes_to_clamped_string(self.0.as_bytes(), MAX_OUTPUT_BYTES)
    }
}

/// Truncate a byte buffer to at most `max` bytes, decode as UTF-8 (lossy),
/// and report whether truncation occurred.
pub(super) fn bytes_to_clamped_string(bytes: &[u8], max: usize) -> (String, bool) {
    if bytes.len() <= max {
        (String::from_utf8_lossy(bytes).into_owned(), false)
    } else {
        const MARKER: &[u8] = b"\n[... output middle omitted ...]\n";
        if max <= MARKER.len() + 16 {
            let mut cut = max;
            while cut > 0 && (bytes[cut] & 0b1100_0000) == 0b1000_0000 {
                cut -= 1;
            }
            return (String::from_utf8_lossy(&bytes[..cut]).into_owned(), true);
        }

        let content_budget = max - MARKER.len();
        let mut head_end = content_budget / 2;
        while head_end > 0 && (bytes[head_end] & 0b1100_0000) == 0b1000_0000 {
            head_end -= 1;
        }
        let mut tail_start = bytes.len().saturating_sub(content_budget - head_end);
        while tail_start < bytes.len() && (bytes[tail_start] & 0b1100_0000) == 0b1000_0000 {
            tail_start += 1;
        }
        let mut clamped = Vec::with_capacity(max);
        clamped.extend_from_slice(&bytes[..head_end]);
        clamped.extend_from_slice(MARKER);
        clamped.extend_from_slice(&bytes[tail_start..]);
        (String::from_utf8_lossy(&clamped).into_owned(), true)
    }
}

// ---------------------------------------------------------------------------
// Execution
// ---------------------------------------------------------------------------

#[cfg(windows)]
fn apply_os_options(cmd: &mut tokio::process::Command) {
    crate::background_process::configure_tokio_background_process_group(cmd);
}

#[cfg(not(windows))]
fn apply_os_options(cmd: &mut tokio::process::Command) {
    // Give every launched command its own process group. The runtime can then
    // terminate descendants as a unit instead of orphaning grandchildren.
    cmd.process_group(0);
}

pub(super) struct ProcessTreeGuard {
    wsl: Option<super::wsl_process::WslProcessLease>,
    #[cfg(windows)]
    job: isize,
    #[cfg(unix)]
    process_group: i32,
}

impl ProcessTreeGuard {
    pub(super) async fn wait_for_cleanup(&self) -> Result<(), String> {
        if let Some(wsl) = &self.wsl {
            wsl.wait_for_cleanup().await?;
        }
        Ok(())
    }
    pub(super) fn terminate(&self) {
        if let Some(wsl) = &self.wsl {
            wsl.terminate();
        }
        #[cfg(windows)]
        unsafe {
            use windows::Win32::Foundation::HANDLE;
            use windows::Win32::System::JobObjects::TerminateJobObject;

            let _ = TerminateJobObject(HANDLE(self.job as *mut std::ffi::c_void), 1);
        }
        #[cfg(unix)]
        unsafe {
            let _ = libc::kill(-self.process_group, libc::SIGKILL);
        }
    }
}

#[cfg(windows)]
impl Drop for ProcessTreeGuard {
    fn drop(&mut self) {
        unsafe {
            use windows::Win32::Foundation::{CloseHandle, HANDLE};

            let _ = CloseHandle(HANDLE(self.job as *mut std::ffi::c_void));
        }
    }
}

#[cfg(unix)]
impl Drop for ProcessTreeGuard {
    fn drop(&mut self) {
        self.terminate();
    }
}

#[cfg(windows)]
fn attach_process_tree(child: &mut tokio::process::Child) -> Result<ProcessTreeGuard, String> {
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
        SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };

    let raw_process = child
        .raw_handle()
        .ok_or_else(|| "spawned process has no Windows handle".to_string())?;
    unsafe {
        let job = CreateJobObjectW(None, None)
            .map_err(|error| format!("failed to create process Job Object: {error}"))?;
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        if let Err(error) = SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            &info as *const _ as *const std::ffi::c_void,
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        ) {
            let _ = CloseHandle(job);
            return Err(format!("failed to configure process Job Object: {error}"));
        }
        if let Err(error) = AssignProcessToJobObject(job, HANDLE(raw_process as *mut _)) {
            let _ = CloseHandle(job);
            return Err(format!("failed to assign process to Job Object: {error}"));
        }
        Ok(ProcessTreeGuard {
            wsl: None,
            job: job.0 as isize,
        })
    }
}

#[cfg(unix)]
fn attach_process_tree(child: &mut tokio::process::Child) -> Result<ProcessTreeGuard, String> {
    let process_group = child
        .id()
        .ok_or_else(|| "spawned process has no process id".to_string())?
        as i32;
    Ok(ProcessTreeGuard {
        process_group,
        wsl: None,
    })
}

pub(super) fn spawn_process(
    program: &str,
    args: &[String],
    cwd: &Path,
    with_stdin: bool,
) -> Result<(tokio::process::Child, ProcessTreeGuard), String> {
    let (args, wsl) = super::wsl_process::prepare(program, args)?;
    let mut cmd = tokio::process::Command::new(program);
    cmd.args(args)
        .current_dir(cwd)
        .stdin(if with_stdin {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        // Until startup succeeds, the child is not yet reachable through the
        // managed-service registry. Cancellation must not orphan it.
        .kill_on_drop(true)
        .env_clear();
    for (key, value) in build_env() {
        cmd.env(key, value);
    }
    apply_os_options(&mut cmd);
    let mut child = cmd
        .spawn()
        .map_err(|error| spawn_error_message("spawn", program, &error))?;
    match attach_process_tree(&mut child) {
        Ok(mut process_tree) => {
            process_tree.wsl = wsl;
            Ok((child, process_tree))
        }
        Err(error) => {
            let _ = child.start_kill();
            Err(error)
        }
    }
}

pub(super) fn spawn_error_message(action: &str, program: &str, error: &std::io::Error) -> String {
    let message = format!("failed to {action} '{program}': {error}");
    if error.kind() == std::io::ErrorKind::ArgumentListTooLong
        || (cfg!(windows) && error.raw_os_error() == Some(206))
    {
        format!(
            "{message}. {}",
            super::super::run_shell_contract::os_command_line_limit_guidance()
        )
    } else {
        message
    }
}

pub(super) async fn execute_inner(
    program: &str,
    args: &[String],
    cwd: &Path,
    timeout_secs: u64,
    stdin: Option<&str>,
) -> Result<RunShellOutput, String> {
    let started = Instant::now();
    let (mut child, process_tree) = spawn_process(program, args, cwd, stdin.is_some())?;
    let stdin_task = write_stdin(&mut child, stdin.map(str::to_owned));

    // Read both pipes incrementally instead of `wait_with_output()`. A command
    // that hits the timeout is the case where its output matters most, and
    // `wait_with_output()` discards everything the process already printed.
    let stdout_sink = Arc::new(tokio::sync::Mutex::new(OutputBuffer::default()));
    let stderr_sink = Arc::new(tokio::sync::Mutex::new(OutputBuffer::default()));
    let stdout_task = child
        .stdout
        .take()
        .map(|pipe| tokio::spawn(drain_pipe(pipe, Arc::clone(&stdout_sink))));
    let stderr_task = child
        .stderr
        .take()
        .map(|pipe| tokio::spawn(drain_pipe(pipe, Arc::clone(&stderr_sink))));

    let wait = child.wait();
    let result = if timeout_secs == 0 {
        Ok(wait.await)
    } else {
        tokio::time::timeout(Duration::from_secs(timeout_secs), wait).await
    };

    let killed_by_timeout = result.is_err();
    process_tree.terminate();
    if killed_by_timeout {
        let _ = child.kill().await;
    }
    let (_, _, input) = tokio::join!(
        join_pipe_task(stdout_task, PIPE_FLUSH_GRACE),
        join_pipe_task(stderr_task, PIPE_FLUSH_GRACE),
        finish_stdin(stdin_task),
    );
    process_tree.wait_for_cleanup().await?;
    let (stdout, truncated_stdout) = stdout_sink.lock().await.snapshot();
    let (mut stderr, truncated_stderr) = stderr_sink.lock().await.snapshot();

    match result {
        Ok(Ok(status)) => {
            input?;
            Ok(RunShellOutput {
                exit_code: status.code(),
                stdout,
                stderr,
                duration_ms: started.elapsed().as_millis(),
                truncated_stdout,
                truncated_stderr,
                killed_by_timeout: false,
            })
        }
        Ok(Err(e)) => Err(format!("process wait failed: {e}")),
        Err(_) => {
            if !stderr.is_empty() && !stderr.ends_with('\n') {
                stderr.push('\n');
            }
            stderr.push_str(&format!("run_shell: killed after {timeout_secs}s timeout"));
            Ok(RunShellOutput {
                exit_code: None,
                stdout,
                stderr,
                duration_ms: started.elapsed().as_millis(),
                truncated_stdout,
                truncated_stderr,
                killed_by_timeout: true,
            })
        }
    }
}

pub(super) type StdinTask = tokio::task::JoinHandle<std::io::Result<()>>;

pub(super) fn write_stdin(
    child: &mut tokio::process::Child,
    input: Option<String>,
) -> Option<StdinTask> {
    let input = input?;
    let mut pipe = child.stdin.take().expect("spawned with piped stdin");
    Some(tokio::spawn(async move {
        pipe.write_all(input.as_bytes()).await?;
        pipe.shutdown().await
    }))
}

pub(super) async fn finish_stdin(task: Option<StdinTask>) -> Result<(), String> {
    let Some(mut task) = task else { return Ok(()) };
    match tokio::time::timeout(PIPE_FLUSH_GRACE, &mut task).await {
        Ok(Ok(Ok(()))) => Ok(()),
        Ok(Ok(Err(e))) if e.kind() == std::io::ErrorKind::BrokenPipe => Ok(()),
        Ok(Ok(Err(e))) => Err(format!("failed to write stdin: {e}")),
        Ok(Err(e)) => Err(format!("stdin writer task failed: {e}")),
        Err(_) => {
            task.abort();
            Err("stdin writer did not finish after process exit".into())
        }
    }
}

async fn drain_pipe<R>(mut reader: R, sink: Arc<tokio::sync::Mutex<OutputBuffer>>)
where
    R: tokio::io::AsyncRead + Unpin + Send + 'static,
{
    let mut buffer = [0_u8; 8 * 1024];
    let mut decoder = crate::shell_environment::output::ProcessDecoder::default();
    loop {
        let read = reader.read(&mut buffer).await.unwrap_or(0);
        let text = decoder.push(&buffer[..read]);
        sink.lock().await.append(&text);
        if read == 0 {
            break;
        }
    }
}

/// Wait for a pipe drain task. After a timeout kill the reader should reach EOF
/// almost immediately, but a grandchild that inherited the pipe can hold it
/// open, so the post-kill wait is bounded and the task is then aborted.
pub(super) async fn join_pipe_task(task: Option<tokio::task::JoinHandle<()>>, timeout: Duration) {
    let Some(mut task) = task else { return };
    if tokio::time::timeout(timeout, &mut task).await.is_err() {
        task.abort();
        let _ = task.await;
    }
}

// ---------------------------------------------------------------------------
// Confirmation / formatting helpers
// ---------------------------------------------------------------------------

pub(super) fn format_confirmation(
    program: &str,
    args: &[String],
    cwd: &str,
    timeout: u64,
    stdin_bytes: Option<usize>,
) -> String {
    let args_joined = args.join(" ");
    let timeout_label = if timeout == 0 {
        "no timeout".to_string()
    } else {
        format!("timeout {timeout}s")
    };
    let stdin_note = stdin_bytes
        .map(|bytes| format!(", stdin {bytes} bytes"))
        .unwrap_or_default();
    if args_joined.is_empty() {
        format!("Run: {program} in {cwd} ({timeout_label}{stdin_note})")
    } else {
        format!("Run: {program} {args_joined} in {cwd} ({timeout_label}{stdin_note})")
    }
}

pub(super) fn format_shell_confirmation(
    shell: CommandShell,
    command: &str,
    cwd: &str,
    timeout: u64,
    stdin_bytes: Option<usize>,
) -> String {
    let timeout_label = if timeout == 0 {
        "no timeout".to_string()
    } else {
        format!("timeout {timeout}s")
    };
    let stdin_note = stdin_bytes
        .map(|bytes| format!(", stdin {bytes} bytes"))
        .unwrap_or_default();
    format!(
        "Run in {} shell: {command} in {cwd} ({timeout_label}{stdin_note})",
        shell.label()
    )
}

pub(super) fn format_output(output: &RunShellOutput) -> String {
    let mut result = String::new();

    if output.killed_by_timeout {
        result.push_str("⏱ Process killed (timeout)\n");
        result.push_str(
            "Output produced before the kill is included below. If the command legitimately needs more time, re-run it with background: true and poll it with service_action=\"wait\" instead of blocking on a larger timeout.\n",
        );
    } else if let Some(code) = output.exit_code {
        if code == 0 {
            result.push_str(&format!("✓ Exit code: {}\n", code));
        } else {
            result.push_str(&format!("✗ Exit code: {}\n", code));
        }
    }

    result.push_str(&format!("Duration: {}ms\n", output.duration_ms));

    if !output.stdout.is_empty() {
        result.push_str("\n── stdout ──\n");
        result.push_str(&output.stdout);
        if output.truncated_stdout {
            result.push_str("\n[... truncated to 64KB; head and tail preserved]");
        }
        if !output.stdout.ends_with('\n') {
            result.push('\n');
        }
    }

    if !output.stderr.is_empty() {
        result.push_str("\n── stderr ──\n");
        result.push_str(&output.stderr);
        if output.truncated_stderr {
            result.push_str("\n[... truncated to 64KB; head and tail preserved]");
        }
        if !output.stderr.ends_with('\n') {
            result.push('\n');
        }
    }

    result
}
