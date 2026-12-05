use std::sync::{Arc, Mutex};
use std::time::Duration;

use nexa_agent_eval::{run_suite, EvalConfig, EvalMode};
use nexa_core::llm::ProviderType;
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// Local HTTP peer proves that --live uses the real wire adapter and executor.
/// It is not an external-model quality measurement and writes no baseline file.
#[tokio::test]
async fn live_mode_crosses_provider_wire_and_real_file_execution() {
    verify_file_task(ProviderType::OpenAi).await;
}

#[tokio::test]
async fn live_self_hosted_tools_use_the_served_context_window() {
    verify_file_task(ProviderType::Strata).await;
}

async fn verify_file_task(provider: ProviderType) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let requests = Arc::new(Mutex::new(Vec::<Value>::new()));
    let captured = requests.clone();
    let server = tokio::spawn(async move {
        let mut index = 0;
        while index < 3 {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut bytes = Vec::new();
            let (header_end, content_length, request_line) = loop {
                let mut chunk = [0_u8; 4096];
                let read = socket.read(&mut chunk).await.unwrap();
                assert!(read > 0);
                bytes.extend_from_slice(&chunk[..read]);
                if let Some(end) = bytes.windows(4).position(|value| value == b"\r\n\r\n") {
                    let headers = String::from_utf8_lossy(&bytes[..end]);
                    let length: usize = headers
                        .lines()
                        .find_map(|line| {
                            line.split_once(':')
                                .filter(|(key, _)| key.eq_ignore_ascii_case("content-length"))
                                .map(|(_, value)| value.trim().parse().unwrap())
                        })
                        .unwrap_or(0);
                    break (end + 4, length, headers.lines().next().unwrap().to_owned());
                }
            };
            if request_line.starts_with("GET ") {
                let body = match request_line.split_whitespace().nth(1) {
                    Some("/v1/models") => json!({"data":[{"id":"wire-fixture","meta":{"n_ctx_train":131072}}]}),
                    Some("/health") => json!({"status":"ok"}),
                    Some("/props") => json!({
                        "model_alias":"wire-fixture",
                        "default_generation_settings":{"n_ctx":32768},
                        "chat_template_caps":{"supports_reasoning_effort":true,"reasoning_effort_levels":["low","high","xhigh"]}
                    }),
                    other => panic!("unexpected metadata request {other:?}"),
                }
                .to_string();
                socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).as_bytes()).await.unwrap();
                continue;
            }
            while bytes.len() < header_end + content_length {
                let mut chunk = [0_u8; 4096];
                let read = socket.read(&mut chunk).await.unwrap();
                assert!(read > 0);
                bytes.extend_from_slice(&chunk[..read]);
            }
            captured.lock().unwrap().push(
                serde_json::from_slice(&bytes[header_end..header_end + content_length]).unwrap(),
            );
            let delta = match index {
                0 => {
                    json!({"tool_calls":[{"index":0,"id":"read","type":"function","function":{"name":"read_file","arguments":"{\"path\":\"src/module.mjs\"}"}}]})
                }
                1 => {
                    json!({"tool_calls":[{"index":0,"id":"edit","type":"function","function":{"name":"edit_file","arguments":json!({"path":"src/module.mjs","old_str":"return a-b;","new_str":"return a+b;"}).to_string()}}]})
                }
                _ => json!({"content":"Implemented the requested addition fix."}),
            };
            let chunk = json!({"id":format!("response-{index}"),"choices":[{"index":0,"delta":delta,"finish_reason":if index < 2 { "tool_calls" } else { "stop" }}],"usage":{"prompt_tokens":50,"completion_tokens":10,"total_tokens":60}});
            let body = format!("data: {chunk}\n\ndata: [DONE]\n\n");
            socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).as_bytes()).await.unwrap();
            index += 1;
        }
    });
    let config = EvalConfig {
        model: "wire-fixture".into(),
        provider,
        base_url: Some(format!("http://{address}/v1")),
        timeout_seconds: 15,
        reasoning_enabled: Some(false),
        ..Default::default()
    };
    let result = tokio::time::timeout(
        Duration::from_secs(20),
        run_suite(
            EvalMode::Live,
            &config,
            Some("fixture-key"),
            Some("addition-keeps-api"),
        ),
    )
    .await;
    server.abort();
    let report = result.unwrap().unwrap();
    assert_eq!((report.passed, report.total), (1, 1), "{:#?}", report.cases);
    assert_eq!(report.cases[0].tool_calls, 2);
    let case = &report.cases[0];
    assert!(case.elapsed_ms >= case.preparation_ms + case.executor_elapsed_ms + case.oracle_ms);
    assert_eq!(report.cases[0].provider_invocations.len(), 3);
    assert_eq!(
        report.cases[0]
            .provider_invocations
            .iter()
            .map(|call| call.prompt_tokens)
            .sum::<u32>(),
        150
    );
    assert_eq!(
        report.cases[0].reported_usage_cost, None,
        "missing pricing is not zero cost"
    );
    let requests = requests.lock().unwrap();
    let schema = &requests[0]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|tool| tool["function"]["name"] == "edit_file")
        .unwrap()["function"]["parameters"];
    assert_eq!(schema.get("anyOf").is_none(), provider.is_local_runtime());
    assert_eq!(schema["properties"]["old_str"]["type"], "string");
    assert!(requests[1]["messages"]
        .as_array()
        .unwrap()
        .iter()
        .any(|message| message["role"] == "tool"
            && message["content"]
                .as_str()
                .is_some_and(|text| text.contains("return a-b"))));
}
