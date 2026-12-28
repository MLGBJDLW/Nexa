use futures::{SinkExt, StreamExt};
use nexa_remote::*;
use serde_json::{json, Value};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc, Mutex,
};
use tokio_tungstenite::{
    connect_async,
    tungstenite::{client::IntoClientRequest, Message},
};
#[derive(Default)]
struct Host {
    calls: AtomicUsize,
    disconnected: Mutex<Vec<String>>,
}

#[tokio::test]
async fn reverse_phone_control_requires_opt_in_and_authenticates_results() {
    let directory = tempfile::tempdir().unwrap();
    let host = Arc::new(Host::default());
    let server = RemoteServer::new(AuthStore::open(directory.path()).unwrap(), host.clone());
    let listener = server
        .listen(([127, 0, 0, 1], 0).into(), None)
        .await
        .unwrap();
    let origin = format!("http://{}", listener.address);
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(std::time::Duration::from_secs(5))
        .build()
        .unwrap();
    let paired: Value = client.post(format!("{origin}/api/pair")).header("Origin", &origin)
        .json(&json!({"code":server.pairing().code,"name":"Phone","clientNonce":uuid::Uuid::new_v4().to_string()}))
        .send().await.unwrap().json().await.unwrap();
    let owner = paired["device"]["id"].as_str().unwrap().to_owned();
    let token = paired["token"].as_str().unwrap();
    let mut request = format!("ws://{}/api/events", listener.address)
        .into_client_request()
        .unwrap();
    request
        .headers_mut()
        .insert("Origin", origin.parse().unwrap());
    let (mut socket, _) = connect_async(request).await.unwrap();
    socket
        .send(Message::Text(json!({"token":token}).to_string().into()))
        .await
        .unwrap();
    let ready: Value =
        serde_json::from_str(socket.next().await.unwrap().unwrap().to_text().unwrap()).unwrap();
    let session = ready["payload"]["controlSessionId"].as_str().unwrap();
    assert_eq!(ready["payload"]["phoneControlVersion"], 2);
    assert!(ready["payload"]["manifest"]["capabilities"]
        .as_array()
        .unwrap()
        .contains(&json!("phone-control-v1")));
    assert!(server
        .control_phone(
            &owner,
            json!({"action":"observe"}),
            tokio_util::sync::CancellationToken::new()
        )
        .await
        .is_err());
    socket
        .send(Message::Text(
            json!({"type":"phoneControl","version":1,"enabled":true})
                .to_string()
                .into(),
        ))
        .await
        .unwrap();
    loop {
        let event: Value =
            serde_json::from_str(socket.next().await.unwrap().unwrap().to_text().unwrap()).unwrap();
        if event["event"] == "connection:control" {
            assert_eq!(event["payload"]["enabled"], true);
            assert_eq!(event["payload"]["phoneControlVersion"], 1);
            break;
        }
    }
    let waiting = tokio::spawn({
        let server = server.clone();
        let owner = owner.clone();
        async move {
            server
                .control_phone(
                    &owner,
                    json!({"action":"observe"}),
                    tokio_util::sync::CancellationToken::new(),
                )
                .await
        }
    });
    let event = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            let event: Value =
                serde_json::from_str(socket.next().await.unwrap().unwrap().to_text().unwrap())
                    .unwrap();
            if event["event"] == "device:control" {
                break event;
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(event["payload"]["arguments"]["action"], "observe");
    let result = json!({"observationId":"native-result","nodes":[]});
    for (result_session, expected) in [
        (uuid::Uuid::new_v4().to_string(), 400),
        (session.to_owned(), 200),
    ] {
        let response = client.post(format!("{origin}/api/rpc")).header("Origin", &origin).bearer_auth(token)
            .json(&json!({"method":"device.control.result","params":{"requestId":event["payload"]["id"],"sessionId":result_session,"result":result}}))
            .send().await.unwrap();
        assert_eq!(response.status().as_u16(), expected);
    }
    assert_eq!(waiting.await.unwrap().unwrap(), result);
    let blocked = server
        .control_phone(
            &owner,
            json!({"action":"tap","tapCount":2,"x":70,"y":80}),
            tokio_util::sync::CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(blocked["actionPerformed"], false);
    assert_eq!(blocked["code"], "phone_gesture_unsupported");
    socket
        .send(Message::Text(
            json!({"type":"phoneControl","version":2,"enabled":true})
                .to_string()
                .into(),
        ))
        .await
        .unwrap();
    loop {
        let message = tokio::time::timeout(std::time::Duration::from_secs(5), socket.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        let event: Value = serde_json::from_str(message.to_text().unwrap()).unwrap();
        assert_ne!(event["event"], "device:control");
        if event["event"] == "connection:control" {
            assert_eq!(event["payload"]["phoneControlVersion"], 2);
            break;
        }
    }
    assert_eq!(
        server.phone_control_devices()["devices"][0]["phoneControlVersion"],
        2
    );
    assert_eq!(
        host.calls.load(Ordering::SeqCst),
        0,
        "control replies never enter the generic desktop command host"
    );
    server.revoke(&owner).await.unwrap();
    assert!(server
        .control_phone(
            &owner,
            json!({"action":"tap"}),
            tokio_util::sync::CancellationToken::new()
        )
        .await
        .is_err());
    server.stop().await;
}

#[tokio::test]
async fn previews_are_owner_scoped_and_revoked_with_the_paired_device() {
    let directory = tempfile::tempdir().unwrap();
    let server = RemoteServer::new(
        AuthStore::open(directory.path()).unwrap(),
        Arc::new(Host::default()),
    );
    let listener = server
        .listen(([127, 0, 0, 1], 0).into(), None)
        .await
        .unwrap();
    let origin = format!("http://{}", listener.address);
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let paired: Value = client.post(format!("{origin}/api/pair")).header("Origin", &origin)
        .json(&json!({"code":server.pairing().code,"name":"Phone","clientNonce":uuid::Uuid::new_v4().to_string()}))
        .send().await.unwrap().json().await.unwrap();
    let owner = paired["device"]["id"].as_str().unwrap();
    let path = server
        .create_html_preview(
            owner,
            "<button>Interactive</button><script>document.body.dataset.ready='yes'</script>".into(),
        )
        .unwrap();
    let response = client.get(format!("{origin}{path}")).send().await.unwrap();
    assert_eq!(response.status(), 200);
    assert!(response.headers().get("x-frame-options").is_none());
    let csp = response.headers()["content-security-policy"]
        .to_str()
        .unwrap();
    assert!(csp.contains("sandbox allow-scripts;"));
    assert!(!csp.contains("allow-same-origin"));
    assert!(csp.contains("connect-src 'none'"));
    assert_eq!(response.headers()["cache-control"], "no-store");
    assert!(csp.contains("frame-src 'self'"));
    assert!(response
        .text()
        .await
        .unwrap()
        .contains(&format!("src=\"{path}/document\"")));
    let document = client
        .get(format!("{origin}{path}/document"))
        .send()
        .await
        .unwrap();
    assert_eq!(document.status(), 200);
    let csp = document.headers()["content-security-policy"]
        .to_str()
        .unwrap();
    assert!(csp.contains("frame-src 'none'"));
    assert!(csp.contains("script-src 'unsafe-inline'"));
    assert!(!csp.contains("https:"));
    assert_eq!(
        document.headers()["permissions-policy"],
        html_preview::PERMISSIONS_POLICY
    );
    assert!(document.text().await.unwrap().contains("Interactive"));
    assert!(server
        .create_html_preview(owner, "x".repeat(512 * 1024 + 1))
        .is_err());
    let other: Value = client.post(format!("{origin}/api/pair")).header("Origin", &origin)
        .json(&json!({"code":server.pairing().code,"name":"Second phone","clientNonce":uuid::Uuid::new_v4().to_string()}))
        .send().await.unwrap().json().await.unwrap();
    let file_preview = |phone: &Value| {
        client
            .post(format!("{origin}/api/rpc"))
            .header("Origin", &origin)
            .bearer_auth(phone["token"].as_str().unwrap())
            .json(&json!({"method":"files.preview","params":{"path":"notes.docx"}}))
    };
    let authorized: Value = file_preview(&paired)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(authorized["result"]["owner"], owner);
    server.revoke(owner).await.unwrap();
    assert_eq!(file_preview(&paired).send().await.unwrap().status(), 401);
    let authorized: Value = file_preview(&other)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(authorized["result"]["owner"], other["device"]["id"]);
    assert_eq!(
        client
            .get(format!("{origin}{path}/document"))
            .send()
            .await
            .unwrap()
            .status(),
        404
    );
    assert_eq!(
        client
            .get(format!("{origin}{path}"))
            .send()
            .await
            .unwrap()
            .status(),
        404
    );
    server.stop().await;
}

#[tokio::test]
async fn incomplete_post_bodies_do_not_starve_health_or_pairing() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let directory = tempfile::tempdir().unwrap();
    let server = RemoteServer::new(
        AuthStore::open(directory.path()).unwrap(),
        Arc::new(Host::default()),
    );
    let listener = server
        .listen(([127, 0, 0, 1], 0).into(), None)
        .await
        .unwrap();
    let origin = format!("http://{}", listener.address);
    let mut stalled = Vec::new();
    for _ in 0..32 {
        let mut socket = tokio::net::TcpStream::connect(listener.address)
            .await
            .unwrap();
        socket.write_all(format!("POST /api/pair HTTP/1.1\r\nHost: {}\r\nOrigin: {origin}\r\nContent-Type: application/json\r\nContent-Length: 100\r\nConnection: close\r\n\r\n{{", listener.address).as_bytes()).await.unwrap();
        stalled.push(socket);
    }
    tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(std::time::Duration::from_secs(2))
        .build()
        .unwrap();
    assert_eq!(
        client
            .get(format!("{origin}/api/health"))
            .send()
            .await
            .unwrap()
            .status(),
        200,
        "partial bodies must not consume all request permits"
    );
    let paired = client.post(format!("{origin}/api/pair")).header("Origin", &origin)
        .json(&json!({"code":server.pairing().code,"name":"Phone","clientNonce":uuid::Uuid::new_v4().to_string()})).send().await.unwrap();
    assert_eq!(paired.status(), 200);
    let mut response = Vec::new();
    tokio::time::timeout(
        std::time::Duration::from_secs(12),
        stalled[0].read_to_end(&mut response),
    )
    .await
    .expect("incomplete body must expire")
    .unwrap();
    assert!(String::from_utf8_lossy(&response).starts_with("HTTP/1.1 408"));
    server.stop().await;
}

#[tokio::test]
async fn fixed_https_origins_accept_browser_normalization_for_pairing_and_websockets() {
    let directory = tempfile::tempdir().unwrap();
    let server = RemoteServer::new(
        AuthStore::open(directory.path()).unwrap(),
        Arc::new(Host::default()),
    );
    let listener = server
        .listen(([127, 0, 0, 1], 0).into(), None)
        .await
        .unwrap();
    server
        .add_endpoint(Endpoint {
            url: "https://ExAmPlE.test:443".into(),
            kind: EndpointKind::Tunnel,
        })
        .unwrap();
    let origin = "https://example.test";
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let paired = client.post(format!("http://{}/api/pair", listener.address))
        .header("Host", "example.test").header("Origin", origin)
        .json(&json!({"code":server.pairing().code,"name":"Phone","clientNonce":uuid::Uuid::new_v4().to_string()}))
        .send().await.unwrap();
    assert_eq!(
        paired.status(),
        200,
        "A browser-normalized Origin must match the configured HTTPS origin"
    );
    let paired: Value = paired.json().await.unwrap();
    let mut tickets = Vec::new();
    for _ in 0..2 {
        let value: Value = client
            .post(format!("http://{}/api/socket-ticket", listener.address))
            .header("Host", "example.test")
            .header("Origin", origin)
            .bearer_auth(paired["token"].as_str().unwrap())
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .json()
            .await
            .unwrap();
        tickets.push(value["ticket"].as_str().unwrap().to_owned());
    }
    assert_ne!(tickets[0], tickets[1]);
    let mut request = format!("ws://{}/api/events", listener.address)
        .into_client_request()
        .unwrap();
    request
        .headers_mut()
        .insert("Host", "example.test".parse().unwrap());
    request
        .headers_mut()
        .insert("Origin", origin.parse().unwrap());
    request.headers_mut().insert(
        "Sec-WebSocket-Protocol",
        format!("nexa.remote.v1, nexa-ticket.{}", tickets[0])
            .parse()
            .unwrap(),
    );
    let (mut socket, _) = connect_async(request).await.unwrap();
    socket
        .send(Message::Text(
            json!({"token":paired["token"]}).to_string().into(),
        ))
        .await
        .unwrap();
    let event: Value =
        serde_json::from_str(socket.next().await.unwrap().unwrap().to_text().unwrap()).unwrap();
    assert_eq!(event["event"], "connection:ready");
    server
        .add_endpoint(Endpoint {
            url: origin.into(),
            kind: EndpointKind::Tunnel,
        })
        .unwrap();
    let manifest = server.manifest();
    let public: Vec<_> = manifest
        .endpoints
        .iter()
        .filter(|endpoint| endpoint.kind == EndpointKind::Tunnel)
        .collect();
    assert_eq!(public.len(), 1);
    assert_eq!(public[0].url, origin);
    for wrong in ["https://example.test:444", "https://example.test.evil"] {
        assert_eq!(
            client
                .get(format!("http://{}/api/health", listener.address))
                .header("Host", "example.test")
                .header("Origin", wrong)
                .send()
                .await
                .unwrap()
                .status(),
            403
        );
    }
    socket.close(None).await.unwrap();
    server.stop().await;
}
#[async_trait::async_trait]
impl RemoteHost for Host {
    fn capabilities(&self) -> Vec<String> {
        vec![
            MODEL_CONNECTION_SYNC_CAPABILITY.into(),
            PHONE_CONTROL_CAPABILITY.into(),
            nexa_remote::WORKSPACE_CAPABILITY.into(),
        ]
    }
    async fn execute(&self, owner: &str, _command: RemoteCommand) -> Result<Value, String> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Ok(json!({"owner":owner}))
    }
    async fn disconnected(&self, owner: &str) {
        self.disconnected.lock().unwrap().push(owner.into());
    }
    fn asset(&self, path: &str) -> Option<WebAsset> {
        (path == "phone.html").then(|| WebAsset {
            bytes: b"phone application".to_vec(),
            mime_type: "text/html".into(),
        })
    }
}
#[tokio::test]
async fn model_connection_export_requires_an_explicit_pairing_grant() {
    let dir = tempfile::tempdir().unwrap();
    let host = Arc::new(Host::default());
    let server = RemoteServer::new(AuthStore::open(dir.path()).unwrap(), host.clone());
    let listener = server
        .listen(([127, 0, 0, 1], 0).into(), None)
        .await
        .unwrap();
    let origin = format!("http://{}", listener.address);
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let health: Value = client
        .get(format!("{origin}/api/health"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(
        health["capabilities"],
        json!([
            MODEL_CONNECTION_SYNC_CAPABILITY,
            PHONE_CONTROL_CAPABILITY,
            nexa_remote::WORKSPACE_CAPABILITY
        ])
    );
    let request = || {
        client
            .post(format!("{origin}/api/rpc"))
            .header("Origin", &origin)
            .json(&json!({"method":"sync.connections","params":{"input":{}}}))
    };
    assert_eq!(request().send().await.unwrap().status(), 401);
    let standalone =
        || {
            client.post(format!("{origin}/api/rpc")).header("Origin",&origin)
        .json(&json!({"method":"sync.serviceCredentials","params":{"request":{"action":"list"}}}))
        };
    assert_eq!(standalone().send().await.unwrap().status(), 401);
    for grant in [false, true] {
        let mut body = json!({"code":server.pairing().code,"name":"Phone","clientNonce":uuid::Uuid::new_v4().to_string()});
        if grant {
            body["capabilities"] = json!([MODEL_CONNECTION_SYNC_CAPABILITY]);
        }
        let paired: Value = client
            .post(format!("{origin}/api/pair"))
            .header("Origin", &origin)
            .json(&body)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        let token = paired["token"].as_str().unwrap();
        let reply = request().bearer_auth(token).send().await.unwrap();
        assert_eq!(reply.status(), if grant { 200 } else { 403 });
        assert_eq!(reply.headers()["cache-control"], "no-store");
        assert_eq!(host.calls.load(Ordering::SeqCst), usize::from(grant));
        let review = standalone().bearer_auth(token).send().await.unwrap();
        assert_eq!(review.status(), if grant { 200 } else { 403 });
        assert_eq!(review.headers()["cache-control"], "no-store");
        server
            .revoke(paired["device"]["id"].as_str().unwrap())
            .await
            .unwrap();
        assert_eq!(
            request().bearer_auth(token).send().await.unwrap().status(),
            401
        );
        assert_eq!(
            standalone()
                .bearer_auth(token)
                .send()
                .await
                .unwrap()
                .status(),
            401
        );
    }
    for workspace in [false, true] {
        let grant = if workspace {
            vec![nexa_remote::WORKSPACE_CAPABILITY]
        } else {
            vec![]
        };
        let paired:Value=client.post(format!("{origin}/api/pair")).header("Origin",&origin)
            .json(&json!({"code":server.pairing_with_workspace(workspace).code,"name":"Field phone","clientNonce":uuid::Uuid::new_v4().to_string(),"capabilities":grant})).send().await.unwrap().json().await.unwrap();
        let token = paired["token"].as_str().unwrap();
        let result = client
            .post(format!("{origin}/api/rpc"))
            .header("Origin", &origin)
            .bearer_auth(token)
            .json(&json!({"method":"workspace.exchange","params":{"request":{"action":"offers"}}}))
            .send()
            .await
            .unwrap();
        assert_eq!(result.status(), if workspace { 200 } else { 403 });
        if workspace {
            assert_eq!(
                result.json::<Value>().await.unwrap()["result"]["owner"],
                paired["device"]["id"]
            );
        }
    }
    server.stop().await;
}
#[tokio::test]
async fn paired_target_two_loopback_hosts_reject_misdirected_control_before_dispatch() {
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(std::time::Duration::from_secs(5))
        .build()
        .unwrap();
    let directory = tempfile::tempdir().unwrap();
    let mut hosts = Vec::new();
    for name in ["office", "studio"] {
        let root = directory.path().join(name);
        std::fs::create_dir(&root).unwrap();
        let host = Arc::new(Host::default());
        let server = RemoteServer::new(AuthStore::open(&root).unwrap(), host.clone());
        let listener = server
            .listen(([127, 0, 0, 1], 0).into(), None)
            .await
            .unwrap();
        let origin = format!("http://{}", listener.address);
        let paired:Value=client.post(format!("{origin}/api/pair")).header("Origin",&origin)
            .json(&json!({"code":server.pairing().code,"name":"Phone","clientNonce":uuid::Uuid::new_v4().to_string()}))
            .send().await.unwrap().error_for_status().unwrap().json().await.unwrap();
        hosts.push((server, host, listener, origin, paired));
    }
    for (i, (server, host, _listener, origin, paired)) in hosts.iter().enumerate() {
        let other = &hosts[1 - i].4;
        let start = |target: &Value, token: &Value| {
            client
                .post(format!("{origin}/api/rpc"))
                .header("Origin", origin)
                .bearer_auth(token.as_str().unwrap())
                .json(&json!({"method":"chat.fastStart","params":{
                    "targetId":target, "conversationId":"test","connectionId":"test",
                    "message":"fixture", "idempotencyKey":uuid::Uuid::new_v4().to_string()
                }}))
        };
        let own = &paired["manifest"]["serverId"];
        assert_ne!(*own, other["manifest"]["serverId"]);
        assert_eq!(
            start(own, &other["token"]).send().await.unwrap().status(),
            401
        );
        assert_eq!(
            start(&other["manifest"]["serverId"], &paired["token"])
                .send()
                .await
                .unwrap()
                .status(),
            403
        );
        assert_eq!(host.calls.load(Ordering::SeqCst), 0);
        assert_eq!(
            start(own, &paired["token"]).send().await.unwrap().status(),
            200
        );
        server
            .revoke(paired["device"]["id"].as_str().unwrap())
            .await
            .unwrap();
        assert_eq!(
            start(own, &paired["token"]).send().await.unwrap().status(),
            401
        );
        assert_eq!(host.calls.load(Ordering::SeqCst), 1);
        server.stop().await;
    }
}

#[tokio::test]
async fn authenticated_phone_routes_keep_origin_scope_and_revocation_on_real_sockets() {
    let dir = tempfile::tempdir().unwrap();
    let host = Arc::new(Host::default());
    let server = RemoteServer::new(AuthStore::open(dir.path()).unwrap(), host.clone());
    let listener = server
        .listen(([127, 0, 0, 1], 0).into(), None)
        .await
        .unwrap();
    let origin = format!("http://{}", listener.address);
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    assert_eq!(
        client
            .get(&origin)
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap(),
        "phone application"
    );
    assert_eq!(
        client
            .get(format!("{origin}/api/manifest"))
            .send()
            .await
            .unwrap()
            .status(),
        401
    );
    assert_eq!(
        client
            .get(format!("{origin}/api/health"))
            .header("Host", "attacker.test")
            .send()
            .await
            .unwrap()
            .status(),
        403
    );
    assert_eq!(
        client
            .get(format!("{origin}/api/health"))
            .header("Origin", "https://attacker.test")
            .send()
            .await
            .unwrap()
            .status(),
        403
    );
    let preference = json!({"method":"live.duplexPreference"});
    let unpaired = client
        .post(format!("{origin}/api/rpc"))
        .header("Origin", &origin)
        .json(&preference)
        .send()
        .await
        .unwrap();
    assert_eq!(unpaired.status(), 401);
    let code = server.pairing().code;
    let nonce = uuid::Uuid::new_v4().to_string();
    let paired: Value = client
        .post(format!("{origin}/api/pair"))
        .header("Origin", &origin)
        .json(&json!({"code":code,"name":"Phone","clientNonce":nonce}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let token = paired["token"].as_str().unwrap();
    let owner = paired["device"]["id"].as_str().unwrap();
    let rpc = |body: Value| {
        client
            .post(format!("{origin}/api/rpc"))
            .header("Origin", &origin)
            .bearer_auth(token)
            .json(&body)
    };
    assert_eq!(
        rpc(json!({"method":"invoke","params":{"command":"run_shell"}}))
            .send()
            .await
            .unwrap()
            .status(),
        422
    );
    assert_eq!(rpc(json!({"method":"chat.start","params":{"conversationId":"chat","connectionId":"model","message":"hello","idempotencyKey":"bad"}})).send().await.unwrap().status(),400);
    let invalid = json!({"method":"chat.fastStart","params":{"conversationId":"chat","connectionId":"model","message":"hello","idempotencyKey":"bad"}});
    assert_eq!(rpc(invalid).send().await.unwrap().status(), 400);
    let override_policy = json!({"method":"chat.fastStart","params":{"conversationId":"chat","connectionId":"model","message":"hello","idempotencyKey":uuid::Uuid::new_v4().to_string(),"toolApprovalMode":"allow_all"}});
    assert_eq!(rpc(override_policy).send().await.unwrap().status(), 422);
    assert_eq!(host.calls.load(Ordering::SeqCst), 0);
    let voice = rpc(preference.clone()).send().await.unwrap();
    assert_eq!(voice.status(), 200);
    assert_eq!(voice.headers()["cache-control"], "no-store");
    assert_eq!(
        voice.json::<Value>().await.unwrap()["result"]["owner"],
        owner
    );
    assert_eq!(
        rpc(json!({"method":"connections.list"}))
            .send()
            .await
            .unwrap()
            .status(),
        200
    );
    let mut request = format!("ws://{}/api/events", listener.address)
        .into_client_request()
        .unwrap();
    request
        .headers_mut()
        .insert("Origin", origin.parse().unwrap());
    let (mut socket, _) = connect_async(request).await.unwrap();
    socket
        .send(Message::Text(json!({"token":token}).to_string().into()))
        .await
        .unwrap();
    let ready: Value =
        serde_json::from_str(socket.next().await.unwrap().unwrap().to_text().unwrap()).unwrap();
    assert_eq!(ready["event"], "connection:ready");
    server.publish(Some("other-owner"), "secret", json!({"never":"sent"}));
    server.publish(Some(owner), "owned", json!({"ok":true}));
    loop {
        let event: Value =
            serde_json::from_str(socket.next().await.unwrap().unwrap().to_text().unwrap()).unwrap();
        assert_ne!(event["event"], "secret");
        if event["event"] == "owned" {
            break;
        }
    }
    socket
        .send(Message::Text(
            json!({"id":7,"method":"live.audio","params":{"sessionId":"session","data":"AA=="}})
                .to_string()
                .into(),
        ))
        .await
        .unwrap();
    loop {
        let event: Value =
            serde_json::from_str(socket.next().await.unwrap().unwrap().to_text().unwrap()).unwrap();
        if event["event"] == "connection:ack" {
            assert_eq!(event["payload"]["id"], 7);
            break;
        }
    }
    server.revoke(owner).await.unwrap();
    let closed = tokio::time::timeout(std::time::Duration::from_secs(3), async {
        loop {
            if let Some(Ok(Message::Close(frame))) = socket.next().await {
                return frame.unwrap().code;
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(u16::from(closed), 1008);
    assert_eq!(rpc(preference).send().await.unwrap().status(), 401);
    assert_eq!(
        rpc(json!({"method":"connections.list"}))
            .send()
            .await
            .unwrap()
            .status(),
        401
    );
    assert!(host
        .disconnected
        .lock()
        .unwrap()
        .iter()
        .any(|id| id == owner));
    server.stop().await;
    drop(listener);
}
#[tokio::test]
async fn lan_tls_validates_with_the_public_certificate_and_reuses_the_same_ca() {
    let dir = tempfile::tempdir().unwrap();
    let addresses = vec!["127.0.0.1".parse().unwrap()];
    let identity = tls::identity(dir.path(), &addresses).await.unwrap();
    let first = std::fs::read(&identity.certificate_path).unwrap();
    let second = tls::identity(dir.path(), &addresses).await.unwrap();
    assert_eq!(first, std::fs::read(second.certificate_path).unwrap());
    let server = RemoteServer::new(
        AuthStore::open(dir.path()).unwrap(),
        Arc::new(Host::default()),
    );
    let listener = server
        .listen(([127, 0, 0, 1], 0).into(), Some(identity.config))
        .await
        .unwrap();
    let client = reqwest::Client::builder()
        .no_proxy()
        .add_root_certificate(reqwest::Certificate::from_pem(&first).unwrap())
        .build()
        .unwrap();
    assert_eq!(
        client
            .get(format!("https://{}/api/health", listener.address))
            .send()
            .await
            .unwrap()
            .status(),
        200
    );
    // The policy error must take precedence even when the port is in use.
    for address in [
        ([0, 0, 0, 0], listener.address.port()).into(),
        ([0_u16; 8], listener.address.port()).into(),
    ] {
        assert_eq!(
            server.listen(address, None).await.err().as_deref(),
            Some("Plain HTTP remote access is restricted to loopback")
        );
    }
    server.stop().await;
}

#[tokio::test]
async fn lan_tls_recovers_each_incomplete_certificate_pair() {
    for missing in ["Nexa-LAN-CA.crt", "lan-ca-key.pem"] {
        let dir = tempfile::tempdir().unwrap();
        let addresses = vec!["127.0.0.1".parse().unwrap()];
        tls::identity(dir.path(), &addresses).await.unwrap();
        std::fs::write(
            dir.path().join("lan-ca-key.pem"),
            rcgen::KeyPair::generate().unwrap().serialize_pem(),
        )
        .unwrap();
        std::fs::remove_file(dir.path().join("lan-ca-identity.json")).unwrap();
        std::fs::remove_file(dir.path().join(missing)).unwrap();
        let recovered = tls::identity(dir.path(), &addresses).await.unwrap();
        assert!(recovered.certificate_path.is_file());
        let stable = std::fs::read(recovered.certificate_path).unwrap();
        let repeated = tls::identity(dir.path(), &addresses).await.unwrap();
        assert_eq!(stable, std::fs::read(repeated.certificate_path).unwrap());
        std::fs::remove_file(dir.path().join("Nexa-LAN-CA.crt")).unwrap();
        let exported = tls::identity(dir.path(), &addresses).await.unwrap();
        assert_eq!(stable, std::fs::read(exported.certificate_path).unwrap());
    }
}

#[tokio::test]
#[ignore = "creates a temporary public tunnel exposing only this synthetic test host"]
async fn verified_public_tunnel_serves_only_the_synthetic_host_and_stops_cleanly() {
    let directory = tempfile::tempdir().unwrap();
    let server = RemoteServer::new(
        AuthStore::open(directory.path()).unwrap(),
        Arc::new(Host::default()),
    );
    let listener = server
        .listen(([127, 0, 0, 1], 0).into(), None)
        .await
        .unwrap();
    let helper = std::env::var_os("NEXA_TEST_TUNNEL_CACHE")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| directory.path().join("helper"));
    let tunnel = tunnel::start(&helper, &format!("http://{}", listener.address))
        .await
        .unwrap();
    server
        .add_endpoint(Endpoint {
            url: tunnel.url.clone(),
            kind: EndpointKind::Tunnel,
        })
        .unwrap();
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .build()
        .unwrap();
    let mut verified = false;
    let mut last_error = String::new();
    for _ in 0..6 {
        match client
            .get(format!("{}/api/health", tunnel.url))
            .send()
            .await
        {
            Ok(response) => {
                let status = response.status();
                match response.json::<Value>().await {
                    Ok(payload) if payload["serverId"] == server.server_id() => {
                        verified = true;
                        break;
                    }
                    Ok(_) => last_error = format!("Unexpected health payload, HTTP {status}"),
                    Err(error) => last_error = format!("HTTP {status}: {error}"),
                }
            }
            Err(error) => last_error = format!("{error:?}"),
        }
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    }
    if verified {
        let paired: Value = client.post(format!("{}/api/pair", tunnel.url))
            .header("Origin", &tunnel.url)
            .json(&json!({"code":server.pairing().code,"name":"Synthetic phone","clientNonce":uuid::Uuid::new_v4().to_string()}))
            .send().await.unwrap().error_for_status().unwrap().json().await.unwrap();
        let token = paired["token"].as_str().unwrap();
        let owner = paired["device"]["id"].as_str().unwrap();
        let result: Value = client
            .post(format!("{}/api/rpc", tunnel.url))
            .header("Origin", &tunnel.url)
            .bearer_auth(token)
            .json(&json!({"method":"connections.list"}))
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(result["result"]["owner"], owner);
        let mut request = format!("{}/api/events", tunnel.url.replacen("https:", "wss:", 1))
            .into_client_request()
            .unwrap();
        request
            .headers_mut()
            .insert("Origin", tunnel.url.parse().unwrap());
        let (mut socket, _) =
            tokio::time::timeout(std::time::Duration::from_secs(15), connect_async(request))
                .await
                .unwrap()
                .unwrap();
        socket
            .send(Message::Text(json!({"token":token}).to_string().into()))
            .await
            .unwrap();
        let ready = tokio::time::timeout(std::time::Duration::from_secs(15), socket.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(ready.to_text().unwrap()).unwrap()["event"],
            "connection:ready"
        );
        socket.send(Message::Text(json!({"id":1,"method":"live.audio","params":{"sessionId":"fixture","data":"AAA="}}).to_string().into())).await.unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(15), async {
            loop {
                let message = socket.next().await.unwrap().unwrap();
                let event: Value = serde_json::from_str(message.to_text().unwrap()).unwrap();
                if event["event"] == "connection:ack" {
                    assert_eq!(event["payload"]["id"], 1);
                    break;
                }
                assert_eq!(event["event"], "connection:heartbeat");
            }
        })
        .await
        .unwrap();
        socket.close(None).await.unwrap();
    }
    assert!(
        tunnel.stop().await,
        "the helper must stop before this test returns"
    );
    server.stop().await;
    drop(listener);
    assert!(
        verified,
        "the temporary HTTPS route did not reach the synthetic host: {last_error}"
    );
}
