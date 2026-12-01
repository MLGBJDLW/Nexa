//! Dispatch interleaved JSON-RPC replies by ID and serialize complete pipe
//! frames. Dropping a waiter never leaves half a JSON line for the next call.
use super::*;
use std::sync::Mutex as StdMutex;

#[derive(Default)]
struct Pending {
    closed: bool,
    by_id: HashMap<i64, oneshot::Sender<Value>>,
}

#[derive(Clone)]
pub(super) struct StdioRpc {
    pending: Arc<StdMutex<Pending>>,
    writer: mpsc::Sender<Frame>,
}

struct Frame {
    bytes: Vec<u8>,
    deadline: tokio::time::Instant,
    flushed: oneshot::Sender<()>,
}

struct Waiter<'a> {
    rpc: &'a StdioRpc,
    id: i64,
}

impl Drop for Waiter<'_> {
    fn drop(&mut self) {
        self.rpc
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .by_id
            .remove(&self.id);
    }
}

impl StdioRpc {
    pub(super) fn new(input: tokio::process::ChildStdin) -> (Self, tokio::task::JoinHandle<()>) {
        let (writer, mut frames) = mpsc::channel::<Frame>(64);
        let rpc = Self {
            writer,
            pending: Arc::default(),
        };
        let pending = rpc.pending.clone();
        let task = tokio::spawn(async move {
            let mut input = tokio::io::BufWriter::new(input);
            while let Some(frame) = frames.recv().await {
                if frame.flushed.is_closed() || frame.deadline <= tokio::time::Instant::now() {
                    continue;
                }
                let write = async {
                    input.write_all(&frame.bytes).await?;
                    input.flush().await
                };
                if !matches!(
                    tokio::time::timeout_at(frame.deadline, write).await,
                    Ok(Ok(()))
                ) {
                    break;
                }
                let _ = frame.flushed.send(());
            }
            Self::close_pending(&pending);
        });
        (rpc, task)
    }

    fn close_pending(pending: &StdMutex<Pending>) {
        let mut pending = pending.lock().unwrap_or_else(|e| e.into_inner());
        pending.closed = true;
        pending.by_id.clear();
    }

    pub(super) fn close(&self) {
        Self::close_pending(&self.pending);
    }

    pub(super) fn deliver(&self, message: Value) {
        let id = &message["id"];
        if let Some(id) = id
            .as_i64()
            .or_else(|| id.as_str().and_then(|s| s.parse().ok()))
        {
            if let Some(waiter) = self
                .pending
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .by_id
                .remove(&id)
            {
                let _ = waiter.send(message);
            }
        }
    }

    pub(super) async fn write(&self, message: &Value, timeout: Duration) -> Result<(), CoreError> {
        let mut bytes = serde_json::to_vec(message)?;
        bytes.push(b'\n');
        let (flushed, done) = oneshot::channel();
        let deadline = tokio::time::Instant::now() + timeout;
        let write = async {
            self.writer
                .send(Frame {
                    bytes,
                    deadline,
                    flushed,
                })
                .await
                .map_err(|_| CoreError::McpTransport("MCP stdin is closed".into()))?;
            done.await
                .map_err(|_| CoreError::McpTransport("MCP stdin frame did not finish".into()))
        };
        tokio::time::timeout_at(deadline, write)
            .await
            .map_err(|_| CoreError::McpTransport("Timed out writing to MCP stdin".into()))?
    }

    pub(super) async fn request(
        &self,
        id: i64,
        request: Value,
        timeout: Duration,
    ) -> Result<Value, CoreError> {
        let (reply, receive) = oneshot::channel();
        {
            let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
            if pending.closed {
                return Err(CoreError::McpTransport("MCP stdio is closed".into()));
            }
            pending.by_id.insert(id, reply);
        }
        let _waiter = Waiter { rpc: self, id };
        self.write(&request, timeout).await?;
        receive
            .await
            .map_err(|_| CoreError::McpTransport("MCP stdio closed before replying".into()))
    }
}
