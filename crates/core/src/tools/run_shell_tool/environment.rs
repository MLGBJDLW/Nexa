use std::path::{Path, PathBuf};

use async_trait::async_trait;

use crate::error::CoreError;
#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
use crate::execution_environment::ExecutionBackendKind;
use crate::execution_environment::{
    review_execution_policy, ExecutionArtifact, ExecutionDecision, ExecutionDecisionKind,
    ExecutionEnvironment, ExecutionRequest,
};

use super::native_fs::{execute_native_filesystem, is_native_filesystem_program};
use super::shell_adapter::{execute_inner, resolve_program, RunShellOutput};

#[cfg(any(target_os = "windows", target_os = "linux"))]
const BUBBLEWRAP_WORKSPACE: &str = "/tmp/workspace";

#[derive(Debug, Default, Clone, Copy)]
pub(super) struct LocalRunShellExecutionEnvironment;

#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
pub(super) fn apply_isolated_process_sandbox(
    request: &mut ExecutionRequest,
    requested_worktree_root: &Path,
    cwd: &Path,
    worker_root: Option<&Path>,
) -> Result<(), CoreError> {
    let worktree_root = std::fs::canonicalize(requested_worktree_root)?;
    if let Some(grant) = worker_root {
        if std::fs::canonicalize(grant)? != worktree_root {
            return Err(CoreError::InvalidInput(
                "Shell checkout differs from its worker lease".into(),
            ));
        }
    } else {
        let managed_base = std::fs::canonicalize(std::env::temp_dir().join("nexa-code-ultra"))?;
        let managed_relative = worktree_root.strip_prefix(&managed_base).map_err(|_| {
            CoreError::InvalidInput(
                "Code Ultra refused a process sandbox outside its managed worktree root."
                    .to_string(),
            )
        })?;
        if managed_relative.components().count() != 1 {
            return Err(CoreError::InvalidInput(
                "Code Ultra process sandbox root must be one direct managed worktree.".to_string(),
            ));
        }
    }
    let canonical_cwd = std::fs::canonicalize(cwd)?;
    let relative_cwd = canonical_cwd.strip_prefix(&worktree_root).map_err(|_| {
        CoreError::InvalidInput(
            "Code Ultra process cwd is outside the isolated worktree.".to_string(),
        )
    })?;

    #[cfg(any(target_os = "windows", target_os = "linux"))]
    apply_bubblewrap_sandbox(
        request,
        requested_worktree_root,
        &worktree_root,
        relative_cwd,
        worker_root.is_some(),
    )?;
    #[cfg(target_os = "macos")]
    apply_macos_sandbox(request, &worktree_root, worker_root.is_some())?;
    request.sandbox.backend = ExecutionBackendKind::Container;
    request.sandbox.network_allowed = false;
    request.sandbox.allowed_programs.clear();
    request.sandbox.denied_programs.clear();
    Ok(())
}

#[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
pub(super) fn apply_isolated_process_sandbox(
    _request: &mut ExecutionRequest,
    _requested_worktree_root: &Path,
    _cwd: &Path,
    _worker_root: Option<&Path>,
) -> Result<(), CoreError> {
    Err(CoreError::InvalidInput(
        "Code Ultra process sandbox is unavailable on this operating system.".into(),
    ))
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
fn apply_bubblewrap_sandbox(
    request: &mut ExecutionRequest,
    requested_worktree_root: &Path,
    canonical_worktree_root: &Path,
    relative_cwd: &Path,
    delegated: bool,
) -> Result<(), CoreError> {
    let host_root = host_path_for_bubblewrap(canonical_worktree_root)?;
    // DrvFS exposes NTFS junctions as absolute /mnt/<drive>/... links.
    // Preserve the path of this private checkout. Bubblewrap creates empty
    // ancestors for the mount and never binds its parent or siblings.
    let sandbox_root = if cfg!(windows) && delegated {
        host_root.as_str()
    } else {
        BUBBLEWRAP_WORKSPACE
    };
    let sandbox_cwd = sandbox_path(sandbox_root, relative_cwd);
    let sandbox_program = rewrite_path_into_sandbox(
        &request.program,
        sandbox_root,
        requested_worktree_root,
        canonical_worktree_root,
    )?;
    let sandbox_args = request
        .args
        .iter()
        .map(|argument| {
            rewrite_argument_into_sandbox(
                argument,
                sandbox_root,
                requested_worktree_root,
                canonical_worktree_root,
            )
        })
        .collect::<Result<Vec<_>, _>>()?;

    let mut wrapper_args = vec!["--die-with-parent".to_string(), "--unshare-all".to_string()];
    if delegated {
        wrapper_args.extend(["--new-session", "--clearenv"].map(str::to_owned));
        for &path in crate::shell_environment::WORKER_SYSTEM_PATHS {
            wrapper_args.extend(["--ro-bind-try", path, path].map(str::to_owned));
        }
        wrapper_args.extend(
            [
                "--setenv",
                "PATH",
                "/usr/local/bin:/usr/bin:/bin",
                "--setenv",
                "TMPDIR",
                "/tmp",
            ]
            .map(str::to_owned),
        );
    } else {
        wrapper_args.extend(["--ro-bind", "/", "/"].map(str::to_owned));
    }
    wrapper_args.extend([
        "--dev".to_string(),
        "/dev".to_string(),
        "--proc".to_string(),
        "/proc".to_string(),
        "--tmpfs".to_string(),
        "/tmp".to_string(),
        "--bind".to_string(),
        host_root.to_owned(),
        sandbox_root.to_string(),
        "--chdir".to_string(),
        sandbox_cwd,
        "--setenv".to_string(),
        "HOME".to_string(),
        "/tmp".to_string(),
        "--".to_string(),
        sandbox_program,
    ]);
    wrapper_args.extend(sandbox_args);

    let bwrap = if delegated { "/usr/bin/bwrap" } else { "bwrap" };
    #[cfg(target_os = "windows")]
    {
        request.program = std::env::var_os("SystemRoot")
            .map(std::path::PathBuf::from)
            .ok_or_else(|| {
                CoreError::InvalidInput("Windows system directory is unavailable".into())
            })?
            .join("System32/wsl.exe")
            .to_string_lossy()
            .into_owned();
        request.args = std::iter::once("--exec".to_string())
            .chain(std::iter::once(bwrap.to_string()))
            .chain(wrapper_args)
            .collect();
    }
    #[cfg(target_os = "linux")]
    {
        request.program = bwrap.to_string();
        request.args = wrapper_args;
    }
    request.cwd = Some(canonical_worktree_root.display().to_string());
    Ok(())
}

#[cfg(target_os = "windows")]
fn host_path_for_bubblewrap(path: &Path) -> Result<String, CoreError> {
    windows_path_to_wsl(path)
}

#[cfg(target_os = "linux")]
fn host_path_for_bubblewrap(path: &Path) -> Result<String, CoreError> {
    Ok(path.display().to_string())
}

#[cfg(target_os = "windows")]
fn windows_path_to_wsl(path: &Path) -> Result<String, CoreError> {
    let raw = path.to_string_lossy();
    let raw = raw.strip_prefix(r"\\?\").unwrap_or(raw.as_ref());
    let bytes = raw.as_bytes();
    if bytes.len() < 3
        || !bytes[0].is_ascii_alphabetic()
        || bytes[1] != b':'
        || !matches!(bytes[2], b'\\' | b'/')
    {
        return Err(CoreError::InvalidInput(format!(
            "Code Ultra cannot map Windows sandbox path '{raw}' into WSL."
        )));
    }
    let drive = char::from(bytes[0]).to_ascii_lowercase();
    let suffix = raw[2..].replace('\\', "/");
    Ok(format!("/mnt/{drive}{suffix}"))
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
fn sandbox_path(sandbox_root: &str, relative: &Path) -> String {
    let suffix = relative
        .components()
        .filter_map(|component| match component {
            std::path::Component::Normal(part) => Some(part.to_string_lossy()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/");
    if suffix.is_empty() {
        sandbox_root.to_string()
    } else {
        format!("{sandbox_root}/{suffix}")
    }
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
fn rewrite_path_into_sandbox(
    value: &str,
    sandbox_root: &str,
    requested_worktree_root: &Path,
    canonical_worktree_root: &Path,
) -> Result<String, CoreError> {
    let path = Path::new(value);
    if !path.is_absolute() {
        return Ok(value.to_string());
    }
    let relative = path
        .strip_prefix(requested_worktree_root)
        .or_else(|_| path.strip_prefix(canonical_worktree_root))
        .map_err(|_| {
            CoreError::InvalidInput(format!(
                "Code Ultra rejected absolute process path '{value}' outside the isolated worktree."
            ))
        })?;
    Ok(sandbox_path(sandbox_root, relative))
}

#[cfg(any(target_os = "windows", target_os = "linux"))]
fn rewrite_argument_into_sandbox(
    argument: &str,
    sandbox_root: &str,
    requested_worktree_root: &Path,
    canonical_worktree_root: &Path,
) -> Result<String, CoreError> {
    if let Some((flag, value)) = argument.split_once('=') {
        let rewritten = rewrite_path_into_sandbox(
            value,
            sandbox_root,
            requested_worktree_root,
            canonical_worktree_root,
        )?;
        return Ok(format!("{flag}={rewritten}"));
    }
    rewrite_path_into_sandbox(
        argument,
        sandbox_root,
        requested_worktree_root,
        canonical_worktree_root,
    )
}

#[cfg(target_os = "macos")]
fn apply_macos_sandbox(
    request: &mut ExecutionRequest,
    worktree_root: &Path,
    delegated: bool,
) -> Result<(), CoreError> {
    if delegated {
        let tmp = worktree_root
            .parent()
            .ok_or_else(|| {
                CoreError::InvalidInput("Worker checkout has no lease directory".into())
            })?
            .join("shell-tmp");
        std::fs::create_dir_all(&tmp)?;
        let tmp = std::fs::canonicalize(tmp)?;
        let profile = r#"(version 1) (deny default)
            (allow process-exec process-fork sysctl-read)
            (allow signal (target same-sandbox)) (allow process-info* (target same-sandbox))
            (allow file-read-metadata)
            (allow file-read* (subpath "/usr") (subpath "/bin") (subpath "/System")
                (subpath "/Library/Apple") (subpath "/Library/Developer") (subpath "/Applications/Xcode.app/Contents/Developer")
                (subpath "/opt/homebrew") (literal "/dev/urandom") (literal "/dev/random"))
            (allow file-read* file-write* (subpath (param "WORK")) (subpath (param "TMP")) (literal "/dev/null"))"#;
        let original = std::mem::replace(&mut request.program, "/usr/bin/sandbox-exec".into());
        let args = std::mem::take(&mut request.args);
        request.args = vec![
            format!("-DWORK={}", worktree_root.display()),
            format!("-DTMP={}", tmp.display()),
            "-p".into(),
            profile.into(),
            "/usr/bin/env".into(),
            "-i".into(),
            format!("HOME={}", tmp.display()),
            format!("TMPDIR={}", tmp.display()),
            "PATH=/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin".into(),
            original,
        ];
        request.args.extend(args);
        return Ok(());
    }
    let escaped_root = worktree_root
        .to_string_lossy()
        .replace('\\', "\\\\")
        .replace('"', "\\\"");
    let profile = format!(
        "(version 1) (allow default) (deny file-write*) (allow file-write* (subpath \"{escaped_root}\") (subpath \"/tmp\") (subpath \"/private/tmp\"))"
    );
    let program = std::mem::take(&mut request.program);
    let args = std::mem::take(&mut request.args);
    request.program = "sandbox-exec".to_string();
    request.args = vec!["-p".to_string(), profile, program];
    request.args.extend(args);
    Ok(())
}

#[async_trait]
impl ExecutionEnvironment for LocalRunShellExecutionEnvironment {
    fn id(&self) -> &str {
        "local_run_shell"
    }

    async fn review(&self, request: &ExecutionRequest) -> Result<ExecutionDecision, CoreError> {
        Ok(review_execution_policy(request))
    }

    async fn execute(&self, request: ExecutionRequest) -> Result<ExecutionArtifact, CoreError> {
        let decision = self.review(&request).await?;
        if decision.kind == ExecutionDecisionKind::Denied {
            return Err(CoreError::InvalidInput(decision.reason.clone()));
        }

        let cwd =
            request.cwd.as_deref().map(PathBuf::from).ok_or_else(|| {
                CoreError::InvalidInput("execution request requires cwd".to_string())
            })?;
        let output = execute_run_shell_request(&request, &cwd).await?;
        Ok(artifact_from_output(decision, output))
    }
}

async fn execute_run_shell_request(
    request: &ExecutionRequest,
    cwd: &Path,
) -> Result<RunShellOutput, CoreError> {
    if is_native_filesystem_program(&request.program) {
        if request.stdin.is_some() {
            return Err(CoreError::InvalidInput(
                "stdin is only supported for external programs, not native filesystem commands"
                    .to_string(),
            ));
        }
        return execute_native_filesystem(&request.program, &request.args, cwd)
            .await
            .map_err(CoreError::InvalidInput);
    }

    let resolved_program = resolve_program(&request.program);
    execute_inner(
        &resolved_program,
        &request.args,
        cwd,
        timeout_secs(request),
        request.stdin.as_deref(),
    )
    .await
    .map_err(CoreError::InvalidInput)
}

fn timeout_secs(request: &ExecutionRequest) -> u64 {
    match request.sandbox.timeout_ms {
        Some(0) => 0,
        Some(ms) => ms.saturating_add(999) / 1000,
        None => crate::tools::run_shell_contract::DEFAULT_TIMEOUT_SECS,
    }
}

fn artifact_from_output(decision: ExecutionDecision, output: RunShellOutput) -> ExecutionArtifact {
    ExecutionArtifact {
        decision,
        stdout: output.stdout,
        stderr: output.stderr,
        exit_status: output.exit_code,
        process_id: None,
        duration_ms: u64::try_from(output.duration_ms).unwrap_or(u64::MAX),
        timed_out: output.killed_by_timeout,
        changed_files: Vec::new(),
        stdout_truncated: output.truncated_stdout,
        stderr_truncated: output.truncated_stderr,
    }
}

#[cfg(all(
    test,
    any(target_os = "windows", target_os = "linux", target_os = "macos")
))]
#[tokio::test]
#[ignore = "requires an installed OS sandbox and Python 3"]
async fn worker_shell_can_build_in_its_checkout_without_reading_a_sibling() {
    use crate::{
        db::Database,
        tools::{default_tool_registry, ToolExecutionContext},
        workspace::Workspace,
    };
    let fixture = tempfile::tempdir().unwrap();
    let checkout = fixture.path().join("checkout");
    std::fs::create_dir(&checkout).unwrap();
    let sibling = fixture.path().join("parent.txt");
    std::fs::write(&sibling, "parent fixture").unwrap();
    #[cfg(windows)]
    let foreign = windows_path_to_wsl(&sibling).unwrap();
    #[cfg(not(windows))]
    let foreign = sibling.display().to_string();
    let code = format!(
        "from pathlib import Path\ntry:\n Path({}).read_bytes()\nexcept OSError:\n Path('result.txt').write_text('verified')\nelse:\n raise RuntimeError('unexpected sibling access')\n",
        serde_json::to_string(&foreign).unwrap()
    );
    std::fs::write(checkout.join("check.py"), code).unwrap();
    let db = Database::open_memory().unwrap();
    let mut config = db.load_app_config().unwrap();
    config.shell_access_mode = crate::app_settings::ShellAccessMode::Open;
    db.save_app_config(&config).unwrap();
    let registry = default_tool_registry()
        .with_worker_workspace(Workspace::validate(&[checkout.display().to_string()]).unwrap());
    let args = serde_json::json!({"program":"python3","args":["check.py"]}).to_string();
    let result = registry
        .execute(
            "run_shell",
            ToolExecutionContext::new("check", &args, &db, &[]),
        )
        .await
        .unwrap();
    assert!(!result.is_error, "{}", result.content);
    assert_eq!(
        std::fs::read_to_string(checkout.join("result.txt")).unwrap(),
        "verified"
    );
    assert_eq!(std::fs::read_to_string(sibling).unwrap(), "parent fixture");
}
