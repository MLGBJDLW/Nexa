//! External ACP programs own native tools. Narrowing the MCP list alone
//! cannot confine those tools, so worker launches use an OS filesystem boundary.
use super::{error, transport::Wire, Result};
use nexa_core::external_agent::{launch::LaunchPlan, ExternalAgentLaunch};
use std::{
    path::{Path, PathBuf},
    process::Stdio,
};
use tokio::process::Command;

pub(crate) fn available(launch: &ExternalAgentLaunch) -> bool {
    if cfg!(target_os = "windows") {
        return launch
            .executable
            .as_deref()
            .and_then(|p| Path::new(p).file_name())
            .is_some_and(|name| name.eq_ignore_ascii_case("wsl.exe"))
            && launch
                .args
                .as_deref()
                .is_some_and(|args| args.len() >= 2 && args[0] == "--exec");
    }
    if cfg!(target_os = "linux") {
        return Path::new("/usr/bin/bwrap").is_file();
    }
    cfg!(target_os = "macos") && Path::new("/usr/bin/sandbox-exec").is_file()
}

pub(super) fn session_cwd(cwd: &str) -> Result<String> {
    if !cfg!(windows) {
        return Ok(cwd.into());
    }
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
        for dir in [
            "/usr",
            "/bin",
            "/sbin",
            "/lib",
            "/lib64",
            "/etc/ssl",
            "/etc/pki",
            "/etc/alternatives",
            "/etc/ld.so.cache",
            "/etc/resolv.conf",
            "/etc/hosts",
            "/etc/nsswitch.conf",
        ] {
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
        if cfg!(windows) {
            cmd.args(&plan.args[1..]);
        } else {
            cmd.arg(&plan.executable).args(&plan.args);
        }
        cmd
    };
    // Keep the outer containment program independent of adapter preload,
    // loader, shell startup and runtime-bootstrap settings.
    let env = plan.env.iter().filter(|(key, _)| {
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
            )
    });
    command.env_clear().envs(env.clone());
    if cfg!(windows) {
        command.env(
            "SystemRoot",
            std::env::var_os("SystemRoot").unwrap_or_default(),
        );
        command.env(
            "WSLENV",
            env.map(|(key, _)| key)
                .filter(|key| key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
                .cloned()
                .collect::<Vec<_>>()
                .join(":"),
        );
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
