//! Dispatch interleaved JSON-RPC replies by ID and serialize complete pipe
//! frames. Dropping a waiter never leaves half a JSON line for the next call.
use super::*;
use std::sync::Mutex as StdMutex;

#[derive(Default)]
struct Pending {
    closed: bool,
    by_id: HashMap<i64, Reply>,
}

struct Reply {
    sender: oneshot::Sender<Value>,
    tool_started: bool,
}

#[derive(Clone)]
pub(super) struct StdioRpc {
    pending: Arc<StdMutex<Pending>>,
    writer: mpsc::Sender<Frame>,
}

struct Frame {
    bytes: Vec<u8>,
    deadline: tokio::time::Instant,
    flushed: Option<oneshot::Sender<()>>,
    tool_id: Option<i64>,
}

impl Frame {
    fn control(message: &Value, timeout: Duration) -> Self {
        let mut bytes = message.to_string().into_bytes();
        bytes.push(b'\n');
        Self {
            bytes,
            deadline: tokio::time::Instant::now() + timeout,
            flushed: None,
            tool_id: None,
        }
    }
}

struct Waiter<'a> {
    rpc: &'a StdioRpc,
    id: i64,
}

impl Drop for Waiter<'_> {
    fn drop(&mut self) {
        let reply = self
            .rpc
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .by_id
            .remove(&self.id);
        if reply.is_some_and(|reply| reply.tool_started) {
            self.rpc.cancel_tool(self.id);
        }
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
                if frame
                    .flushed
                    .as_ref()
                    .is_some_and(oneshot::Sender::is_closed)
                    || frame.deadline <= tokio::time::Instant::now()
                {
                    continue;
                }
                if let Some(id) = frame.tool_id {
                    let mut pending = pending.lock().unwrap_or_else(|e| e.into_inner());
                    let Some(reply) = pending.by_id.get_mut(&id) else {
                        continue;
                    };
                    reply.tool_started = true;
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
                if let Some(flushed) = frame.flushed {
                    let _ = flushed.send(());
                }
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
                let _ = waiter.sender.send(message);
            }
        }
    }

    pub(super) async fn write(&self, message: &Value, timeout: Duration) -> Result<(), CoreError> {
        self.write_frame(message, timeout, None).await
    }

    // The stdout pump must continue draining while the child is writing a
    // large result, even if an unrelated stdin frame is awaiting pipe space.
    pub(super) fn queue_control_reply(&self, message: &Value) -> bool {
        self.writer
            .try_send(Frame::control(message, DEFAULT_TIMEOUT))
            .is_ok()
    }

    fn cancel_tool(&self, id: i64) {
        let notification = serde_json::json!({"jsonrpc":JSONRPC_VERSION,"method":"notifications/cancelled",
            "params":{"requestId":id,"reason":"Request cancelled"}});
        let frame = Frame::control(&notification, Duration::from_millis(250));
        if let Err(mpsc::error::TrySendError::Full(frame)) = self.writer.try_send(frame) {
            if let Ok(runtime) = tokio::runtime::Handle::try_current() {
                let writer = self.writer.clone();
                runtime.spawn(async move {
                    let _ = tokio::time::timeout_at(frame.deadline, writer.send(frame)).await;
                });
            }
        }
    }

    async fn write_frame(
        &self,
        message: &Value,
        timeout: Duration,
        tool_id: Option<i64>,
    ) -> Result<(), CoreError> {
        let mut bytes = serde_json::to_vec(message)?;
        bytes.push(b'\n');
        let (flushed, done) = oneshot::channel();
        let deadline = tokio::time::Instant::now() + timeout;
        let write = async {
            self.writer
                .send(Frame {
                    bytes,
                    deadline,
                    flushed: Some(flushed),
                    tool_id,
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
            pending.by_id.insert(
                id,
                Reply {
                    sender: reply,
                    tool_started: false,
                },
            );
        }
        let _waiter = Waiter { rpc: self, id };
        let tool_id = (request["method"] == "tools/call").then_some(id);
        self.write_frame(&request, timeout, tool_id).await?;
        receive
            .await
            .map_err(|_| CoreError::McpTransport("MCP stdio closed before replying".into()))
    }
}
