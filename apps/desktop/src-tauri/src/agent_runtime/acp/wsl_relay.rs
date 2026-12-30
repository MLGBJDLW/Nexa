use super::*;
use futures::{stream::FuturesUnordered, StreamExt};
use std::{path::PathBuf, process::Stdio, time::Duration};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{ChildStdout, Command};

pub(super) struct WslRelay {
    pub(super) port: u16,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for WslRelay {
    fn drop(&mut self) {
        self.task.abort();
    }
}

// The envelope adds a short request identity to the existing 8 MiB MCP body.
const FRAME_LIMIT: usize = 8 * 1024 * 1024 + 1024;

async fn frame(
    reader: &mut BufReader<ChildStdout>,
    buffer: &mut Vec<u8>,
) -> std::io::Result<usize> {
    reader
        .take((FRAME_LIMIT - buffer.len()) as u64)
        .read_until(b'\n', buffer)
        .await
}

impl WslRelay {
    pub(super) async fn start(state: BridgeState, distribution: Option<&str>) -> Result<Self> {
        let system = std::env::var_os("SystemRoot")
            .ok_or_else(|| error("Windows system root unavailable"))?;
        let mut cmd = Command::new(PathBuf::from(&system).join("System32/wsl.exe"));
        if let Some(name) = distribution {
            cmd.args(["--distribution", name]);
        }
        let mut child = cmd
            .args([
                "--cd",
                "/",
                "--exec",
                "/usr/bin/python3",
                "-I",
                "-u",
                "-c",
                include_str!("wsl_relay.py"),
            ])
            .env_clear()
            .env("SystemRoot", system)
            .creation_flags(0x08000000)
            .kill_on_drop(true)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(error)?;
        let mut input = child
            .stdin
            .take()
            .ok_or_else(|| error("WSL host input unavailable"))?;
        let mut reader = BufReader::new(
            child
                .stdout
                .take()
                .ok_or_else(|| error("WSL host output unavailable"))?,
        );
        input
            .write_all(format!("{}\n", state.token).as_bytes())
            .await
            .map_err(error)?;
        let mut port = String::new();
        tokio::time::timeout(
            Duration::from_secs(60),
            (&mut reader).take(7).read_line(&mut port),
        )
        .await
        .map_err(|_| error("WSL host transport did not start"))?
        .map_err(error)?;
        let port = port
            .trim()
            .parse::<u16>()
            .ok()
            .filter(|port| *port != 0)
            .ok_or_else(|| {
                error("The WSL worker needs /usr/bin/python3 to connect to Nexa host tools")
            })?;
        let mut headers = HeaderMap::new();
        headers.insert(
            "authorization",
            format!("Bearer {}", state.token).parse().map_err(error)?,
        );
        let task = tokio::spawn(async move {
            let _process = child;
            let mut pending = FuturesUnordered::new();
            let mut buffer = Vec::new();
            loop {
                tokio::select! {
                    _ = state.cancellation.cancelled() => break,
                    received = frame(&mut reader, &mut buffer), if pending.len() < 16 => {
                        if !matches!(received, Ok(n) if n > 0) || !buffer.ends_with(b"\n") {break;}
                        let Some((key, body)) = buffer.split_at_checked(32) else {break;};
                        if !key.iter().all(u8::is_ascii_hexdigit) || body.first() != Some(&b' ') {break;}
                        let key = String::from_utf8_lossy(key).into_owned();
                        let request = serde_json::from_slice::<Value>(&body[1..]);
                        buffer.clear();
                        let state = state.clone();
                        let headers = headers.clone();
                        pending.push(async move {
                            let Ok(request) = request else {return json!({"id":key,"status":400,"body":null});};
                            let reply = handle(State(state), headers, Json(request)).await;
                            let status = reply.status().as_u16();
                            let body = axum::body::to_bytes(reply.into_body(),usize::MAX).await.ok()
                                .and_then(|bytes|serde_json::from_slice::<Value>(&bytes).ok());
                            json!({"id":key,"status":status,"body":body})
                        });
                    }
                    Some(reply) = pending.next(), if !pending.is_empty() => {
                        let mut bytes = reply.to_string().into_bytes();
                        bytes.push(b'\n');
                        if input.write_all(&bytes).await.is_err() {break;}
                    }
                }
            }
        });
        Ok(Self { port, task })
    }
}
