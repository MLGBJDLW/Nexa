//! External ACP programs own native tools. Narrowing the MCP list alone
//! cannot confine those tools, so worker launches use an OS filesystem boundary.
use super::{error, transport::Wire, Result};
use nexa_core::external_agent::{launch::LaunchPlan, ExternalAgentLaunch};
use std::{
    path::{Path, PathBuf},
    process::Stdio,
};
use tokio::process::Command;

/// Keep the adapter, isolation boundary and host bridge on the same distro.
/// No shell, user override, distribution management or implicit command.
#[derive(Debug, PartialEq)]
pub(super) struct WslProfile<'a> {
    pub distribution: Option<&'a str>,
    command: &'a [String],
}

fn parse_wsl(args: &[String]) -> Option<WslProfile<'_>> {
    let (distribution, rest) = match args {
        [flag, name, rest @ ..] if matches!(flag.as_str(), "-d" | "--distribution") => {
            if name.is_empty()
                || name.len() > 256
                || name.starts_with('-')
                || name.trim() != name
                || name.chars().any(char::is_control)
            {
                return None;
            }
            (Some(name.as_str()), rest)
        }
        _ => (None, args),
    };
    let (exec, command) = rest.split_first()?;
    if !matches!(exec.as_str(), "--exec" | "-e")
        || command
            .first()
            .is_none_or(|name| name.trim().is_empty() || name.starts_with('-'))
    {
        return None;
    }
    Some(WslProfile {
        distribution,
        command,
    })
}

pub(super) fn wsl_profile(launch: &ExternalAgentLaunch) -> Option<WslProfile<'_>> {
    if !cfg!(windows)
        || !Path::new(launch.executable.as_deref()?)
            .file_name()?
            .eq_ignore_ascii_case("wsl.exe")
    {
        return None;
    }
    parse_wsl(launch.args.as_deref()?)
}

pub(super) fn protocol_cwd(launch: &ExternalAgentLaunch) -> Result<String> {
    if wsl_profile(launch).is_some() {
        session_cwd(&launch.working_directory)
    } else {
        Ok(launch.working_directory.clone())
    }
}

// Only per-profile variables can cross the WSL boundary. The transport
// for connection checks and the isolated worker use the same allowlist.
fn transferable(key: &str) -> bool {
    let name = key.to_ascii_uppercase();
    !name.starts_with("LD_")
        && !name.starts_with("DYLD_")
        && !matches!(
            name.as_str(),
            "PATH"
                | "ENV"
                | "BASH_ENV"
                | "WSLENV"
                | "WSL_INTEROP"
                | "GCONV_PATH"
                | "LOCPATH"
                | "GLIBC_TUNABLES"
                | "GIT_CONFIG_GLOBAL"
                | "HOME"
                | "TMPDIR"
                | "SYSTEMROOT"
        )
}

pub(super) fn wsl_environment(plan: &LaunchPlan) -> String {
    plan.env
        .keys()
        .filter(|key| {
            transferable(key) && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        })
        .cloned()
        .collect::<Vec<_>>()
        .join(":")
}

pub(crate) fn available(launch: &ExternalAgentLaunch) -> bool {
    if cfg!(target_os = "windows") {
        return wsl_profile(launch).is_some();
    }
    if cfg!(target_os = "linux") {
        return Path::new("/usr/bin/bwrap").is_file();
    }
    cfg!(target_os = "macos") && Path::new("/usr/bin/sandbox-exec").is_file()
}

/// Explicit selection in the worker picker checks the actual isolation
/// environment. Do not run the agent, forward account variables, attach
/// project files, or connect to a model. A directory listing never calls this.
#[cfg(windows)]
pub(crate) async fn check_wsl_worker(launch: &ExternalAgentLaunch) -> Result<bool> {
    let profile = wsl_profile(launch).ok_or_else(|| error("Expected a WSL worker profile"))?;
    let tmp = tempfile::tempdir().map_err(error)?;
    let mut args = Vec::new();
    if let Some(name) = profile.distribution {
        args.extend(["--distribution".into(), name.to_string()]);
    }
    // Fixed interpreter in a fresh, empty worker. The selected program
    // name is a literal argument to which(), never a command to execute.
    args.extend([
        "--exec".into(), "/usr/bin/python3".into(), "-I".into(), "-c".into(),
        r#"import json,shutil,sys
print(json.dumps({'jsonrpc':'2.0','method':'probe','params':{'found':shutil.which(sys.argv[1]) is not None}}),flush=True)"#.into(),
        profile.command[0].clone(),
    ]);
    let probe = ExternalAgentLaunch {
        executable: launch.executable.clone(),
        args: Some(args.clone()),
        working_directory: tmp.path().to_string_lossy().into_owned(),
        ..Default::default()
    };
    let plan = LaunchPlan {
        executable: "wsl.exe".into(),
        args,
        env: Default::default(),
        env_remove: Vec::new(),
        prepared: true,
    };
    let mut wire = spawn(&plan, &probe, None)?;
    let answer = tokio::time::timeout(super::transport::RPC_TIMEOUT, wire.receive())
        .await
        .map_err(|_| error("Worker isolation check timed out"))??;
    answer
        .pointer("/params/found")
        .and_then(serde_json::Value::as_bool)
        .ok_or_else(|| error("Invalid worker isolation check"))
}

pub(super) fn session_cwd(cwd: &str) -> Result<String> {
    if !cfg!(windows) {
        return Ok(cwd.into());
    }
    let cwd = cwd.strip_prefix(r"\\?\").unwrap_or(cwd);
    let bytes = cwd.as_bytes();
    if bytes.len() < 3
        || !bytes[0].is_ascii_alphabetic()
        || bytes[1] != b':'
        || !matches!(bytes[2], b'/' | b'\\')
    {
        return Err(error("Use a local drive for the WSL worker workspace"));
    }
    Ok(format!(
        "/mnt/{}/{}",
        char::from(bytes[0]).to_ascii_lowercase(),
        cwd[3..].replace('\\', "/")
    ))
}

pub(super) fn spawn(
    plan: &LaunchPlan,
    launch: &ExternalAgentLaunch,
    cache: Option<&Path>,
) -> Result<Wire> {
    if !available(launch) {
        return Err(error("This profile needs an OS-isolated worker runtime (Bubblewrap, Seatbelt, or an explicit WSL --exec profile)"));
    }
    let work = session_cwd(&launch.working_directory)?;
    let wsl = wsl_profile(launch);
    if cfg!(windows) && launch.args.as_deref() != Some(plan.args.as_slice()) {
        return Err(error("The checked WSL worker command changed"));
    }
    let tmp = tempfile::tempdir().map_err(error)?;
    let mut command = if cfg!(target_os = "macos") {
        let mut cmd = Command::new("/usr/bin/sandbox-exec");
        let executable = std::fs::canonicalize(&plan.executable).map_err(error)?;
        let cache = cache.unwrap_or(tmp.path());
        let profile = r#"(version 1) (deny default)
            (allow process-exec process-fork sysctl-read)
            (allow signal (target same-sandbox)) (allow process-info* (target same-sandbox))
            (allow file-read-metadata)
            (allow file-read* (subpath "/usr") (subpath "/bin") (subpath "/System") (subpath "/Library/Apple") (subpath "/private/etc") (literal "/dev/urandom") (literal (param "EXE")) (subpath (param "CACHE")))
            (allow file-read* file-write* (subpath (param "WORK")) (subpath (param "TMP")) (literal "/dev/null"))
            (allow network-outbound (remote ip))
            (allow system-socket (socket-domain AF_ROUTE))
            (allow mach-lookup (global-name "com.apple.system.logger") (global-name "com.apple.system.notification_center") (global-name "com.apple.trustd.agent") (global-name "com.apple.mDNSResponder.replier"))"#;
        for (key, path) in [
            ("WORK", Path::new(&work)),
            ("TMP", tmp.path()),
            ("EXE", executable.as_path()),
            ("CACHE", cache),
        ] {
            cmd.arg(format!(
                "-D{key}={}",
                path.canonicalize().map_err(error)?.display()
            ));
        }
        cmd.args(["-p", profile]).arg(executable).args(&plan.args);
        cmd
    } else {
        let mut cmd = if cfg!(windows) {
            let system = std::env::var_os("SystemRoot")
                .ok_or_else(|| error("Windows system root unavailable"))?;
            let mut cmd = Command::new(PathBuf::from(system).join("System32/wsl.exe"));
            if let Some(distro) = wsl.as_ref().and_then(|profile| profile.distribution) {
                cmd.args(["--distribution", distro]);
            }
            cmd.args(["--cd", "/", "--exec", "/usr/bin/bwrap"]);
            cmd
        } else {
            Command::new("/usr/bin/bwrap")
        };
        cmd.args([
            "--die-with-parent",
            "--new-session",
            "--unshare-all",
            "--share-net",
        ]);
        for dir in nexa_core::shell_environment::WORKER_SYSTEM_PATHS
            .iter()
            .copied()
            .chain([
                "/etc/ssl",
                "/etc/pki",
                "/etc/resolv.conf",
                "/etc/hosts",
                "/etc/nsswitch.conf",
            ])
        {
            cmd.args(["--ro-bind-try", dir, dir]);
        }
        cmd.args(["--dev", "/dev", "--proc", "/proc", "--tmpfs", "/tmp"]);
        if !cfg!(windows) {
            if let Some(cache) = cache.filter(|p| p.is_dir()) {
                cmd.arg("--ro-bind").arg(cache).arg(cache);
            }
            if plan.executable.is_absolute()
                && !plan.executable.starts_with("/usr")
                && !plan.executable.starts_with("/bin")
            {
                cmd.arg("--ro-bind")
                    .arg(&plan.executable)
                    .arg(&plan.executable);
            }
        }
        cmd.args([
            "--bind",
            &work,
            &work,
            "--chdir",
            &work,
            "--setenv",
            "HOME",
            "/tmp",
            "--setenv",
            "TMPDIR",
            "/tmp",
            "--setenv",
            "PATH",
            "/usr/local/bin:/usr/bin:/bin",
            "--",
        ]);
        if let Some(profile) = wsl {
            cmd.args(profile.command);
        } else {
            cmd.arg(&plan.executable).args(&plan.args);
        }
        cmd
    };
    // Keep the outer containment program independent of adapter preload,
    // loader, shell startup and runtime-bootstrap settings.
    command
        .env_clear()
        .envs(plan.env.iter().filter(|(key, _)| transferable(key)));
    if cfg!(windows) {
        command.env(
            "SystemRoot",
            std::env::var_os("SystemRoot").unwrap_or_default(),
        );
        command.env("WSLENV", wsl_environment(plan));
    } else {
        command
            .env("PATH", "/usr/local/bin:/usr/bin:/bin")
            .env("HOME", tmp.path())
            .env("TMPDIR", tmp.path());
    }
    command
        .current_dir(&launch.working_directory)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut wire = Wire::spawn(command)?;
    wire.worker_tmp = Some(tmp);
    Ok(wire)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[tokio::test]
    #[ignore = "requires WSL, Bubblewrap and Python in the explicitly selected distribution"]
    async fn named_wsl_agent_uses_the_same_guest_directory_for_discovery_and_isolated_sessions() {
        let distro = std::env::var("NEXA_TEST_WSL_DISTRIBUTION").unwrap();
        let temp = tempfile::tempdir().unwrap();
        let work = temp.path().join("Scoped workspace 目录");
        std::fs::create_dir(&work).unwrap();
        let script = r#"import json, os, sys
assert os.environ.get('NEXA_FIXTURE_PROFILE') == 'selected'
for line in sys.stdin:
    req = json.loads(line)
    method = req['method']
    if method == 'initialize':
        result = {'protocolVersion': 1, 'agentCapabilities': {'sessionCapabilities': {'options': {}}}}
    elif method in ('session/options', 'session/new'):
        assert os.path.samefile(req['params']['cwd'], os.getcwd())
        result = {'configOptions':[{'id':'model','type':'select','name':'Model','category':'model','currentValue':'guest:checked','options':[{'value':'guest:checked','name':'Guest'}]}]}
        if method == 'session/new': result['sessionId'] = 'local-worker'
    else: raise AssertionError(method)
    print(json.dumps({'jsonrpc':'2.0','id':req['id'],'result':result}), flush=True)
"#;
        let executable =
            PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32/wsl.exe");
        let launch = ExternalAgentLaunch {
            executable: Some(executable.to_string_lossy().into_owned()),
            args: Some(vec![
                "--distribution".into(),
                distro,
                "--exec".into(),
                "/usr/bin/python3".into(),
                "-I".into(),
                "-u".into(),
                "-c".into(),
                script.into(),
            ]),
            working_directory: work.to_string_lossy().into_owned(),
            env: [("NEXA_FIXTURE_PROFILE".into(), "selected".into())].into(),
            ..Default::default()
        };
        assert!(check_wsl_worker(&launch).await.unwrap());
        let mut missing = launch.clone();
        missing.args.as_mut().unwrap()[3] = "/usr/bin/nexa-fixture-missing".into();
        assert!(!check_wsl_worker(&missing).await.unwrap());
        let db = nexa_core::db::Database::open_memory().unwrap();
        let snapshot = super::super::list_models("hermes", &launch, &db, None)
            .await
            .unwrap();
        assert_eq!(snapshot[0].id, "guest:checked");
        let checked = super::super::probe("hermes", &launch, &db, None)
            .await
            .unwrap();
        assert_eq!(checked.models[0].id, "guest:checked");
        let plan = nexa_core::external_agent::launch::installed(
            &nexa_core::external_agent::preset("hermes").unwrap(),
            &launch,
        )
        .unwrap()
        .unwrap();
        let mut wire = spawn(&plan, &launch, None).unwrap();
        let session =
            super::super::catalog::Session::connect(&mut wire, &protocol_cwd(&launch).unwrap())
                .await
                .unwrap();
        assert_eq!(session.current_model(), Some("guest:checked"));
    }

    #[test]
    fn wsl_worker_preserves_distribution_and_literal_arguments() {
        for flag in ["-d", "--distribution"] {
            let args = [
                flag,
                "Ubuntu-24.04",
                "--exec",
                "/usr/bin/agent",
                "--label",
                "A B",
            ]
            .map(String::from);
            let parsed = parse_wsl(&args).unwrap();
            assert_eq!(parsed.distribution, Some("Ubuntu-24.04"));
            assert_eq!(parsed.command, ["/usr/bin/agent", "--label", "A B"]);
        }
        for args in [
            vec!["--exec"],
            vec!["--shell-type", "standard", "--exec", "agent"],
            vec!["-d", "--user", "--exec", "agent"],
            vec!["-d", "Ubuntu", "-u", "root", "--exec", "agent"],
            vec!["--exec", ""],
            vec!["--exec", "--help"],
        ] {
            assert!(parse_wsl(&args.into_iter().map(String::from).collect::<Vec<_>>()).is_none());
        }
        let args = ["-e", "/usr/bin/python3"].map(String::from);
        assert_eq!(parse_wsl(&args).unwrap().distribution, None);
    }

    #[tokio::test]
    #[ignore = "requires an installed process sandbox (WSL with Bubblewrap on Windows)"]
    async fn worker_stdio_peer_can_write_only_its_granted_checkout() {
        let root = tempfile::tempdir().unwrap();
        let work = root.path().join("worker");
        std::fs::create_dir(&work).unwrap();
        std::fs::write(root.path().join("parent.txt"), "parent").unwrap();
        let program = if cfg!(windows) { "wsl.exe" } else { "/bin/sh" };
        let mut args = if cfg!(windows) {
            vec!["--exec".into(), "/bin/sh".into()]
        } else {
            vec![]
        };
        args.extend(["-c".into(), r#"test ! -r ../parent.txt && echo candidate > result.txt && printf '%s\n' '{"jsonrpc":"2.0","method":"ready"}'"#.into()]);
        let launch = ExternalAgentLaunch {
            executable: Some(program.into()),
            args: Some(args.clone()),
            working_directory: work.to_str().unwrap().into(),
            ..Default::default()
        };
        let plan = LaunchPlan {
            executable: program.into(),
            args,
            env: Default::default(),
            env_remove: vec![],
            prepared: true,
        };
        let mut wire = spawn(&plan, &launch, None).unwrap();
        let ready = tokio::time::timeout(std::time::Duration::from_secs(15), wire.receive())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(ready["method"], "ready");
        assert_eq!(
            std::fs::read_to_string(work.join("result.txt"))
                .unwrap()
                .trim(),
            "candidate"
        );
    }
}
