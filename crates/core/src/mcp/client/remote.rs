use super::*;
use std::sync::Mutex as StdMutex;

/// Only the owner of the connection can negotiate or terminate a session.
/// This request keeps the same headers and authentication for its cancellation,
/// including when an outer deadline drops the caller's future.
pub(in crate::mcp) struct NetworkToolCall {
    client: Option<Box<McpClient>>,
    lifetime: CancellationToken,
    id: i64,
}

impl NetworkToolCall {
    pub(super) fn new(client: McpClient, lifetime: CancellationToken) -> Self {
        Self {
            id: client.next_request_id(),
            client: Some(Box::new(client)),
            lifetime,
        }
    }

    pub(in crate::mcp) fn session_ended(&self) -> bool {
        self.lifetime.is_cancelled()
    }

    pub(in crate::mcp) async fn execute(
        &mut self,
        name: &str,
        arguments: Value,
    ) -> Result<crate::mcp::result::McpCallOutcome, CoreError> {
        let client = self.client.as_mut().expect("admitted MCP request");
        let result = tokio::select! {
            biased;
            _ = self.lifetime.cancelled() => return Err(CoreError::McpTransport(
                "MCP session ended during execution; this call was not replayed".into()
            )),
            result = client.call_tool(name, arguments) => result,
        };
        self.client.take();
        result
    }

    pub(in crate::mcp) async fn cancel(&mut self) {
        if let Some(mut client) = self.client.take() {
            client.cancel_started_request(self.id).await;
        }
    }
}

impl Drop for NetworkToolCall {
    fn drop(&mut self) {
        if let (Some(mut client), Ok(runtime)) =
            (self.client.take(), tokio::runtime::Handle::try_current())
        {
            let id = self.id;
            if client.next_request_id() != id {
                runtime.spawn(async move {
                    client.cancel_started_request(id).await;
                });
            }
        }
    }
}

/// Legacy SSE and peers acknowledging a POST with 202 can deliver replies for
/// many requests on a single GET. Register before POSTing: an acknowledgment
/// can arrive after the result has already been received.
#[derive(Clone)]
pub(super) struct RemoteInbox {
    stream: Arc<Mutex<Incoming>>,
    reopen: Arc<Mutex<u64>>,
    pending: Arc<StdMutex<HashMap<i64, oneshot::Sender<Value>>>>,
}

struct Incoming {
    generation: u64,
    messages: mpsc::Receiver<Value>,
}

impl RemoteInbox {
    pub(super) fn new(stream: mpsc::Receiver<Value>) -> Self {
        Self {
            stream: Arc::new(Mutex::new(Incoming {
                generation: 0,
                messages: stream,
            })),
            reopen: Arc::default(),
            pending: Arc::default(),
        }
    }

    pub(super) fn subscribe(&self, id: i64) -> RemoteReply {
        let (send, receive) = oneshot::channel();
        self.pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(id, send);
        RemoteReply {
            id,
            receive,
            inbox: self.clone(),
            closed_generation: 0,
        }
    }

    async fn dispatch(&self) -> StreamEvent {
        let mut stream = self.stream.lock().await;
        let Some(message) = stream.messages.recv().await else {
            return StreamEvent::Closed(stream.generation);
        };
        if !message.is_object() || message.get("method").is_some() {
            return StreamEvent::Control(message);
        }
        let id = &message["id"];
        if let Some(id) = id.as_i64().or_else(|| id.as_str()?.parse().ok()) {
            if let Some(waiter) = self
                .pending
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&id)
            {
                let _ = waiter.send(message);
            }
        }
        // Deliver before unlocking so EOF cannot race a sibling's final reply.
        StreamEvent::Delivered
    }
}

enum StreamEvent {
    Delivered,
    Control(Value),
    Closed(u64),
}

pub(super) struct RemoteReply {
    id: i64,
    receive: oneshot::Receiver<Value>,
    inbox: RemoteInbox,
    closed_generation: u64,
}

impl RemoteReply {
    /// A 202-only peer may open its GET stream only after receiving a request.
    /// All pending calls must share the replacement reader and its ID map.
    pub(super) async fn reopen_get(
        &self,
        client: &mut McpClient,
        method: &str,
    ) -> Result<(), CoreError> {
        let mut generation = self.inbox.reopen.lock().await;
        if *generation != self.closed_generation {
            return Ok(());
        }
        let response = client
            .open_streamable_http_get()
            .await
            .map_err(|error| streamable_post_error_into_core(error, &client.server_name, method))?;
        let Transport::StreamableHttp(transport) = &client.transport else {
            unreachable!()
        };
        let lifetime = transport.lifetime.clone();
        let events = transport.events.clone();
        let (send, receive) = mpsc::channel(64);
        // Only the closed generation is replaced. A second opener can observe
        // the generation change without waiting behind an idle GET reader.
        let mut previous = self.inbox.stream.lock().await;
        *generation += 1;
        *previous = Incoming {
            generation: *generation,
            messages: receive,
        };
        tokio::spawn(async move {
            tokio::select! {
                biased;
                _ = lifetime.cancelled() => {},
                _ = read_streamable_notifications(response, send, events) => {},
            }
        });
        Ok(())
    }

    pub(super) async fn next(&mut self) -> Option<Value> {
        loop {
            tokio::select! {
                biased;
                own = &mut self.receive => return own.ok(),
                event = self.inbox.dispatch() => match event {
                    StreamEvent::Delivered => continue,
                    StreamEvent::Control(message) => return Some(message),
                    StreamEvent::Closed(generation) => {
                        self.closed_generation = generation;
                        return self.receive.try_recv().ok();
                    },
                },
            }
        }
    }
}

impl Drop for RemoteReply {
    fn drop(&mut self) {
        self.inbox
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.id);
    }
}
