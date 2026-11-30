use std::{
    collections::HashMap,
    error::Error,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use nexa_agent_eval::{builtin_computer_use_tasks, ComputerUseTask as Task};
use nexa_core::{
    db::Database,
    tools::{
        browser_session_tool::BrowserSessionTool, ToolExecutionContext, ToolRegistry, ToolResult,
    },
};
use serde::Serialize;
use serde_json::{json, Value};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::TcpListener,
};

type EvalError = Box<dyn Error + Send + Sync>;
type Events = Arc<Mutex<HashMap<String, usize>>>;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Step {
    action: String,
    elapsed_ms: u128,
    accepted: bool,
}

struct Run<'a> {
    db: &'a Database,
    registry: ToolRegistry,
    scope: &'a str,
    steps: Vec<Step>,
    stale_rejections: usize,
}

impl Run<'_> {
    async fn call(&mut self, args: Value, expect_stale: bool) -> Result<ToolResult, EvalError> {
        let action = args["action"].as_str().ok_or("missing action")?;
        let call_id = format!("{}-{}", self.scope, self.steps.len());
        let encoded = args.to_string();
        let start = Instant::now();
        let call = self.registry.execute(
            "computer_use",
            ToolExecutionContext::new(&call_id, &encoded, self.db, &[])
                .with_conversation_id(Some(self.scope)),
        );
        let result = tokio::time::timeout(Duration::from_secs(35), call).await;
        self.steps.push(Step {
            action: action.into(),
            elapsed_ms: start.elapsed().as_millis(),
            accepted: false,
        });
        let result = result.map_err(|_| format!("{action} exceeded 35 seconds"))??;
        if expect_stale {
            let status = result.artifacts.as_ref().and_then(|v| v["status"].as_str());
            if !result.is_error || status != Some("not_dispatched") {
                return Err(
                    "a consumed observation failed to produce a non-dispatch receipt".into(),
                );
            }
            self.stale_rejections += 1;
        } else if result.is_error {
            return Err(format!("{action}: {}", result.llm_context_content()).into());
        }
        self.steps.last_mut().unwrap().accepted = !result.is_error;
        Ok(result)
    }
}

fn pixels(result: ToolResult) -> Result<Value, EvalError> {
    let output = result.output_channels();
    let data = output.data.ok_or("observation missing data")?;
    if output.attachments.is_empty() || data["screenshotHash"].as_str().is_none_or(str::is_empty) {
        return Err("observation missing screenshot evidence".into());
    }
    Ok(data)
}

async fn task(run: &mut Run<'_>, case: &Task, url: &str, events: &Events) -> Result<(), EvalError> {
    let browser = json!({"kind":"browser"});
    let created = pixels(
        run.call(
            json!({"action":"create_session","target":browser,"url":url}),
            false,
        )
        .await?,
    )?;
    let session = created["sessionId"].as_str().ok_or("missing session id")?;
    let tab = created["tabId"].as_str().ok_or("missing tab id")?;
    let target = json!({"kind":"browser","session_id":session,"tab_id":tab});
    let outcome = async {
        let observe = json!({"action":"observe","target":target});
        let initial = pixels(run.call(observe.clone(),false).await?)?;
        if !initial["text"].as_str().unwrap_or("").contains("Pending review") {
            return Err::<(),EvalError>("initial state did not contain the pending review".into());
        }
        let button = initial["elements"].as_array().ok_or("missing observed elements")?
            .iter().find(|el| el["name"] == case.button && el["visible"] == true && el["enabled"] == true)
            .and_then(|el| el["ref"].as_str()).ok_or("target button was absent from the observation")?;
        let click = json!({"action":"click","target":target,"observation_id":initial["observationId"],"target_ref":button});
        run.call(click.clone(),false).await?;
        if case.check_consumed_observation {
            run.call(click,true).await?;
        }
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let verified = pixels(run.call(observe.clone(),false).await?)?;
            if verified["text"].as_str().unwrap_or("").contains(&case.expected_text)
                && verified["screenshotHash"] != initial["screenshotHash"] { break; }
            if Instant::now() >= deadline { return Err("final screenshot and page status did not verify the task".into()); }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let receipts = events.lock().unwrap();
        if receipts.get(&case.event) != Some(&1) || receipts.values().sum::<usize>() != 1 {
            return Err(format!("independent HTTP oracle expected one {} event, observed {receipts:?}",case.event).into());
        }
        Ok(())
    }.await;
    let close = run
        .call(
            json!({"action":"close_session","target":{"kind":"browser","session_id":session}}),
            false,
        )
        .await;
    outcome?;
    close?;
    Ok(())
}

async fn serve(listener: TcpListener, events: Events) {
    while let Ok((socket, _)) = listener.accept().await {
        let events = events.clone();
        tokio::spawn(async move {
            let mut socket = BufReader::new(socket);
            let mut line = String::new();
            if socket.read_line(&mut line).await.is_err() {
                return;
            }
            let mut request = line.split_whitespace();
            let (status, body) = match (request.next(), request.next()) {
                (Some("GET"), Some("/review")) => ("200 OK", include_str!("computer-use.html")),
                (Some("POST"), Some(path @ ("/events/save" | "/events/count"))) => {
                    *events
                        .lock()
                        .unwrap()
                        .entry(path[8..].to_owned())
                        .or_default() += 1;
                    ("200 OK", "Recorded")
                }
                _ => ("404 Not Found", ""),
            };
            // Drain headers before sending the close-delimited response.
            loop {
                line.clear();
                match socket.read_line(&mut line).await {
                    Ok(0) | Err(_) => return,
                    Ok(_) if line == "\r\n" => break,
                    _ => (),
                }
            }
            let response = format!("HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{body}", body.len());
            let _ = socket.get_mut().write_all(response.as_bytes()).await;
            let _ = socket.get_mut().shutdown().await;
        });
    }
}

#[tokio::main]
async fn main() -> Result<(), EvalError> {
    let mut args = std::env::args().skip(1);
    let output = match (args.next().as_deref(), args.next(), args.next()) {
        (None, None, None) => PathBuf::from("docs/local/computer-use-eval.json"),
        (Some("--output"), Some(path), None) => PathBuf::from(path),
        _ => return Err("usage: computer-use [--output PATH]".into()),
    };
    let cases = builtin_computer_use_tasks()?;
    if cases.is_empty() {
        return Err("the Computer Use task corpus is empty".into());
    }
    let db = Database::open_memory()?;
    let mut reports = Vec::new();
    for case in cases {
        let events: Events = Default::default();
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let url = format!("http://{}/review", listener.local_addr()?);
        let server = tokio::spawn(serve(listener, events.clone()));
        let mut registry = ToolRegistry::new();
        registry.register(Box::new(BrowserSessionTool::default()));
        let mut run = Run {
            db: &db,
            registry,
            scope: &case.id,
            steps: Vec::new(),
            stale_rejections: 0,
        };
        let start = Instant::now();
        let error = task(&mut run, &case, &url, &events)
            .await
            .err()
            .map(|error| error.to_string());
        server.abort();
        println!("{}: {}", case.id, error.as_deref().unwrap_or("passed"));
        reports.push(
            json!({"id":case.id,"prompt":case.prompt,"passed":error.is_none(),"error":error,
            "elapsedMs":start.elapsed().as_millis(),"stepCount":run.steps.len(),"steps":run.steps,
            "staleRejections":run.stale_rejections,"oracleEvents":*events.lock().unwrap()}),
        );
    }
    let passed = reports
        .iter()
        .filter(|entry| entry["passed"] == true)
        .count();
    if let Some(dir) = output.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(
        &output,
        serde_json::to_vec_pretty(&json!({
            "scoreKind":"scripted_computer_use_runtime","tool":"computer_use","modelTokens":null,
            "passed":passed,"total":reports.len(),"cases":reports
        }))?,
    )?;
    if passed != reports.len() {
        return Err(format!("See {}", output.display()).into());
    }
    Ok(())
}
