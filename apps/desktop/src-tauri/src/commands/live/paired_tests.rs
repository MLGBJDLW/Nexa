use super::*;
use nexa_core::db::Database;
use nexa_remote::{AuthStore, RemoteCommand, RemoteHost, RemoteServer, WebAsset};
use serde_json::{json, Value};

struct SourceHost(Database);

fn fixture_message(chat: &str, content: &str) -> nexa_core::conversation::ConversationMessage {
    serde_json::from_value(json!({
        "id":uuid::Uuid::new_v4(), "conversationId":chat, "role":"user", "content":content,
        "toolCalls":[], "tokenCount":1, "createdAt":"", "sortOrder":0
    }))
    .unwrap()
}

#[async_trait::async_trait]
impl RemoteHost for SourceHost {
    fn capabilities(&self) -> Vec<String> {
        crate::remote::desktop_pairing_capabilities()
    }
    async fn execute(&self, _: &str, command: RemoteCommand) -> Result<Value, String> {
        match command {
            RemoteCommand::LiveConnections => {
                Ok(json!(saved_connections(&self.0).map_err(|e| e.to_string())?))
            }
            RemoteCommand::LiveDuplexPreference => Ok(json!(self
                .0
                .load_duplex_preference()
                .map_err(|e| e.to_string())?)),
            RemoteCommand::CanContinue {
                conversation_id,
                run_id,
            } => self
                .0
                .paired_task_continuation(&conversation_id, &run_id, false)
                .map(|request| json!(request.is_some()))
                .map_err(|e| e.to_string()),
            RemoteCommand::ContinueTurn {
                conversation_id,
                run_id,
            } => {
                // Stop at the durable launch boundary instead of calling a paid model.
                let request = self
                    .0
                    .paired_task_continuation(&conversation_id, &run_id, true)
                    .map_err(|e| e.to_string())?
                    .ok_or("No current checkpoint")?;
                let record = self
                    .0
                    .resume_agent_turn_from_checkpoint(
                        &fixture_message(&conversation_id, &request.message),
                        None,
                        None,
                        &request.idempotency_key,
                        request.resume_checkpoint_id.as_deref().unwrap(),
                    )
                    .map_err(|e| e.to_string())?;
                Ok(json!({"runId":record.run_id,"turnId":record.turn_id}))
            }
            RemoteCommand::RetryTurn {
                conversation_id,
                run_id,
                retry_revision,
                plan_only,
            } => {
                let request = self
                    .0
                    .paired_reply_retry(&conversation_id, &run_id, &retry_revision, plan_only)
                    .map_err(|e| e.to_string())?;
                Ok(json!({
                    "mode":request.execution_mode.as_str(),
                    "revision":request.retry_expected_tail.unwrap().detail_revision,
                    "source":request.agent_config_id,
                }))
            }
            _ => Err("Unsupported fixture operation".into()),
        }
    }
    async fn disconnected(&self, _: &str) {}
    fn asset(&self, _: &str) -> Option<WebAsset> {
        None
    }
}

#[tokio::test]
async fn paired_phone_reads_source_model_choices_without_transferring_credentials() {
    let store = tempfile::tempdir().unwrap();
    let db = Database::open_memory().unwrap();
    let save = |id: &str, provider: &str, key: &str| {
        let input = serde_json::from_value(json!({"id":id,"name":id,"provider":provider,"model":"configured-text","apiKey":key,"isDefault":id=="source"})).unwrap();
        db.save_agent_config(&input).unwrap();
    };
    save("source", "open_ai", "sk-source-fixture-secret");
    save("no-key", "open_ai", "");
    save("subscription", "openai_codex", "");
    let voice = db
        .save_voice_account(
            NativeLiveProtocol::GeminiLive,
            None,
            "dedicated-fixture-secret",
        )
        .unwrap();
    let selection = DuplexPreference {
        voice: Some("Kore".into()),
        connection_id: voice.clone(),
        protocol: NativeLiveProtocol::GeminiLive,
        model: NativeLiveProtocol::GeminiLive.default_model().into(),
    };
    db.save_duplex_preference(&selection).unwrap();
    let saved = db.get_agent_config("source").unwrap();
    let chat = db
        .create_routed_conversation(&saved.provider, &saved.id, &(&saved).into())
        .unwrap();
    let other = db
        .create_routed_conversation(&saved.provider, &saved.id, &(&saved).into())
        .unwrap();
    let message = fixture_message(&chat.id, "Original task");
    db.add_message(&message).unwrap();
    let turn = db
        .create_conversation_turn(&chat.id, &message.id, None)
        .unwrap();
    let run = db
        .create_agent_task_run(
            &chat.id,
            &turn.id,
            &message.id,
            "Original task",
            Some(&saved.provider),
            Some(&saved.model),
        )
        .unwrap();
    db.update_agent_task_run_progress(&run.id,Some("paused"),Some("paused"),None,None,None,Some(&json!({
        "runtimeSession":{"config":{"conversationId":chat.id,"taskRunId":run.id,"provider":saved.provider,
        "model":saved.model,"metadata":{"agentConfigId":saved.id}}}
    }))).unwrap();
    db.create_task_resume_checkpoint(&run.id, "user_pause")
        .unwrap();
    let server = RemoteServer::new(
        AuthStore::open(store.path()).unwrap(),
        Arc::new(SourceHost(db)),
    );
    let listener = server
        .listen(([127, 0, 0, 1], 0).into(), None)
        .await
        .unwrap();
    let origin = format!("http://{}", listener.address);
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(5))
        .build()
        .unwrap();
    let rpc = |method: &str| {
        client
            .post(format!("{origin}/api/rpc"))
            .header("Origin", &origin)
            .json(&json!({"method":method}))
    };
    assert_eq!(rpc("live.connections").send().await.unwrap().status(), 401);
    let health: Value = client
        .get(format!("{origin}/api/health"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let capabilities = health["capabilities"].as_array().unwrap();
    for expected in [
        "chat-duplex-v1",
        "chat-duplex-default-v1",
        "chat-continue-v1",
        "chat-retry-v1",
        "live-text-input-v1",
    ] {
        assert!(capabilities.contains(&json!(expected)));
    }
    let device: Value=client.post(format!("{origin}/api/pair")).header("Origin",&origin).json(&json!({"code":server.pairing().code,"name":"Phone","clientNonce":uuid::Uuid::new_v4()})).send().await.unwrap().json().await.unwrap();
    let token = device["token"].as_str().unwrap();
    let action = |method: &str, chat_id: &str| {
        rpc(method).json(&json!({
            "method":method, "params":{"conversationId":chat_id,"runId":run.id}
        }))
    };
    assert_eq!(
        action("chat.continue", &chat.id)
            .send()
            .await
            .unwrap()
            .status(),
        401
    );
    let available: Value = action("chat.canContinue", &chat.id)
        .bearer_auth(token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(available["result"], true);
    assert_eq!(
        action("chat.continue", &other.id)
            .bearer_auth(token)
            .send()
            .await
            .unwrap()
            .status(),
        400
    );
    let retry_params = json!({"conversationId":chat.id, "runId":run.id,
        "retryRevision":"shown-version","planOnly":true});
    let preview: Value = rpc("chat.retry")
        .json(&json!({"method":"chat.retry","params":retry_params}))
        .bearer_auth(token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(
        preview["result"],
        json!({"mode":"plan","revision":"shown-version","source":"source"})
    );
    for method in ["chat.continue", "chat.retry"] {
        let mut params = if method == "chat.retry" {
            retry_params.clone()
        } else {
            json!({"conversationId":chat.id, "runId":run.id})
        };
        params["connectionId"] = json!("alternate-account");
        assert!(!rpc(method)
            .json(&json!({"method":method,"params":params}))
            .bearer_auth(token)
            .send()
            .await
            .unwrap()
            .status()
            .is_success());
    }
    for _ in 0..2 {
        let launched: Value = action("chat.continue", &chat.id)
            .bearer_auth(token)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(launched["result"], json!({"runId":run.id,"turnId":turn.id}));
    }
    let available: Value = action("chat.canContinue", &chat.id)
        .bearer_auth(token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(available["result"], false);
    let response = rpc("live.connections")
        .bearer_auth(token)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    assert_eq!(response.headers()["cache-control"], "no-store");
    let raw = response.text().await.unwrap();
    for secret in [
        "sk-source-fixture-secret",
        "dedicated-fixture-secret",
        "apiKey",
        "baseUrl",
        "encryptedKey",
    ] {
        assert!(!raw.contains(secret));
    }
    let body: Value = serde_json::from_str(&raw).unwrap();
    let rows = body["result"].as_array().unwrap();
    let source = rows.iter().find(|row| row["id"] == "source").unwrap();
    assert_eq!(
        source["sessionDelegationModels"],
        json!(["gpt-live-1.1", "gpt-live-1", "gpt-live-1.2"])
    );
    assert_eq!(source["sessionDelegationHandler"], "host");
    assert!(source["toolModels"]
        .as_array()
        .unwrap()
        .iter()
        .all(|model| !source["sessionDelegationModels"]
            .as_array()
            .unwrap()
            .contains(model)));
    assert!(source["duplexModels"]["openAiRealtime"]
        .as_array()
        .unwrap()
        .contains(&json!(NativeLiveProtocol::OpenAiRealtime.default_model())));
    assert!(rows
        .iter()
        .any(|row| row["id"] == voice && row["duplexOnly"] == true));
    assert!(rows
        .iter()
        .any(|row| row["id"] == "no-key" && row["voiceConversation"] == false));
    assert!(!rows.iter().any(|row| row["id"] == "subscription"));
    let choice: Value = rpc("live.duplexPreference")
        .bearer_auth(token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(choice["result"], json!(selection));
    server
        .revoke(device["device"]["id"].as_str().unwrap())
        .await
        .unwrap();
    assert_eq!(
        rpc("live.connections")
            .bearer_auth(token)
            .send()
            .await
            .unwrap()
            .status(),
        401
    );
}
