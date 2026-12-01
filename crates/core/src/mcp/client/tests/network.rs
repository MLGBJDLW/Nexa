use super::*;
use crate::db::Database;
use crate::mcp::{McpManager, McpServer, McpToolIdentity};
use crate::tools::{ToolExecutionContext, ToolRegistry};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Replies {
    Post,
    Accepted,
    Reopened,
    Legacy,
}

struct Call {
    id: i64,
    name: String,
    release: oneshot::Sender<()>,
}

#[tokio::test]
async fn network_tools_share_one_session_and_cancel_only_the_target_request() {
    for mode in [
        Replies::Post,
        Replies::Accepted,
        Replies::Reopened,
        Replies::Legacy,
    ] {
        tokio::time::timeout(Duration::from_secs(10), exercise(mode))
            .await
            .expect("same-session requests or cancellation stalled");
    }
}

async fn exercise(mode: Replies) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let (calls, mut received) = mpsc::unbounded_channel::<Call>();
    let (cancelled, mut cancellations) = mpsc::unbounded_channel::<i64>();
    let (events, reader) = mpsc::unbounded_channel::<Value>();
    let reader = Arc::new(Mutex::new(Some(reader)));
    let initializations = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let observed = initializations.clone();
    let first_get = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let accepted_calls = Arc::new(tokio::sync::Semaphore::new(0));
    let server = tokio::spawn(async move {
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            let (events, reader) = (events.clone(), reader.clone());
            let (calls, cancelled) = (calls.clone(), cancelled.clone());
            let observed = observed.clone();
            let first_get = first_get.clone();
            let accepted_calls = accepted_calls.clone();
            tokio::spawn(async move {
                let request = read_http_request(&mut socket).await.unwrap();
                let message: Value = if request.body.is_empty() {
                    Value::Null
                } else {
                    serde_json::from_slice(&request.body).unwrap()
                };
                let initializing = message["method"] == "initialize";
                assert_eq!(
                    request.headers.get("x-test-connector").map(String::as_str),
                    Some("parallel")
                );
                if mode != Replies::Legacy && !initializing {
                    assert_eq!(
                        request
                            .headers
                            .get(HEADER_MCP_SESSION_ID)
                            .map(String::as_str),
                        Some("shared")
                    );
                }
                if request.method == "GET" {
                    drop(events);
                    if mode == Replies::Reopened && first_get.swap(false, Ordering::SeqCst) {
                        accepted_calls.acquire_many(2).await.unwrap().forget();
                        write_empty_response(&mut socket, "405 Method Not Allowed", None)
                            .await
                            .unwrap();
                        return;
                    }
                    let mut messages = reader
                        .lock()
                        .await
                        .take()
                        .expect("one GET reader per session");
                    socket
                        .write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n")
                        .await
                        .unwrap();
                    if mode == Replies::Legacy {
                        socket
                            .write_all(b"event: endpoint\ndata: /messages?session=shared\n\n")
                            .await
                            .unwrap();
                    }
                    while let Some(message) = messages.recv().await {
                        if socket
                            .write_all(format!("data: {message}\n\n").as_bytes())
                            .await
                            .is_err()
                        {
                            break;
                        }
                    }
                    return;
                }
                if request.method == "DELETE" {
                    write_empty_response(&mut socket, "204 No Content", None)
                        .await
                        .unwrap();
                    return;
                }
                if mode == Replies::Legacy {
                    assert_eq!(request.path, "/messages?session=shared");
                }
                let result = match message["method"].as_str().unwrap() {
                    "initialize" => {
                        observed.fetch_add(1, Ordering::SeqCst);
                        json!({"protocolVersion":SUPPORTED_PROTOCOL_VERSIONS[0],"capabilities":{"tools":{}},"serverInfo":{"name":"test","version":"1"}})
                    }
                    "notifications/initialized" | "notifications/cancelled" => {
                        if message["method"] == "notifications/cancelled" {
                            cancelled
                                .send(message["params"]["requestId"].as_i64().unwrap())
                                .unwrap();
                        }
                        write_empty_response(&mut socket, "202 Accepted", None)
                            .await
                            .unwrap();
                        return;
                    }
                    "tools/list" => {
                        let tools = ["slow", "fast", "sibling"]
                            .map(|name| json!({"name":name,"inputSchema":{"type":"object"}}));
                        json!({"tools": tools})
                    }
                    "tools/call" => {
                        let name = message["params"]["name"].as_str().unwrap().to_string();
                        let id = message["id"].as_i64().unwrap();
                        let (release, wait) = oneshot::channel();
                        calls
                            .send(Call {
                                name: name.clone(),
                                id,
                                release,
                            })
                            .unwrap();
                        if mode != Replies::Post {
                            write_empty_response(&mut socket, "202 Accepted", None)
                                .await
                                .unwrap();
                            accepted_calls.add_permits(1);
                        }
                        let _ = wait.await;
                        let result =
                            json!({"content":[{"type":"text","text":format!("reply-{name}")}]});
                        let reply = json!({"jsonrpc":"2.0","id":id,"result":result});
                        if mode == Replies::Post {
                            let body = format!("data: {reply}\n\n");
                            let _ = write_response(
                                &mut socket,
                                "200 OK",
                                None,
                                CONTENT_TYPE_SSE,
                                body.as_bytes(),
                            )
                            .await;
                        } else {
                            let _ = events.send(reply);
                        }
                        return;
                    }
                    unexpected => panic!("unexpected method {unexpected}"),
                };
                let response = json!({"jsonrpc":"2.0","id":message["id"],"result":result});
                if mode == Replies::Legacy {
                    events.send(response).unwrap();
                    write_empty_response(&mut socket, "202 Accepted", None)
                        .await
                        .unwrap();
                } else {
                    write_json_response(
                        &mut socket,
                        "200 OK",
                        initializing.then_some("shared"),
                        &response,
                    )
                    .await
                    .unwrap();
                }
            });
        }
    });
    let manager = McpManager::new();
    let connector = McpServer {
        id: "parallel".into(),
        name: "Parallel".into(),
        transport: if mode == Replies::Legacy {
            "sse"
        } else {
            "streamable_http"
        }
        .into(),
        url: Some(format!("http://{address}/mcp")),
        command: None,
        args: None,
        env_json: None,
        headers_json: Some(r#"{"x-test-connector":"parallel"}"#.into()),
        enabled: true,
        created_at: String::new(),
        updated_at: String::new(),
        builtin_id: None,
        oauth_epoch: 0,
    };
    manager.connect_server(&connector, Some(3)).await.unwrap();
    let mut registry = ToolRegistry::new();
    manager.register_tools(&mut registry).unwrap();
    let tool = |name| {
        registry
            .get(&McpToolIdentity::new(&connector, name).id.model_alias())
            .unwrap()
    };
    let db = Database::open_memory().unwrap();
    let stop = CancellationToken::new();
    let mut slow_ctx = ToolExecutionContext::new("slow", "{}", &db, &[]);
    slow_ctx.cancel_token = Some(&stop);
    let drive = async {
        let slow = received.recv().await.unwrap();
        assert_eq!(slow.name, "slow");
        let fast = tool("fast").execute(ToolExecutionContext::new("fast", "{}", &db, &[]));
        let release_fast = async {
            let fast = received.recv().await.unwrap();
            assert_eq!(fast.name, "fast");
            assert_ne!(slow.id, fast.id);
            fast.release.send(()).unwrap();
        };
        let (result, ()) = tokio::join!(fast, release_fast);
        assert!(result.unwrap().content.contains("reply-fast"));
        let sibling = tool("sibling").execute(ToolExecutionContext::new("sibling", "{}", &db, &[]));
        let release_sibling = async {
            let sibling = received.recv().await.unwrap();
            assert_eq!(sibling.name, "sibling");
            stop.cancel();
            assert_eq!(cancellations.recv().await.unwrap(), slow.id);
            slow.release.send(()).unwrap(); // Late, already cancelled.
            sibling.release.send(()).unwrap();
        };
        let (result, ()) = tokio::join!(sibling, release_sibling);
        assert!(result.unwrap().content.contains("reply-sibling"));
    };
    let (result, ()) = tokio::join!(tool("slow").execute(slow_ctx), drive);
    assert!(result.unwrap().is_error);
    assert_eq!(initializations.load(Ordering::SeqCst), 1);
    manager.shutdown().await;
    server.abort();
}
