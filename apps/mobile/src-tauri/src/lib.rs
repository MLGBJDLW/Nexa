mod chat_ui_preview;
mod connections;
mod file_preview;
mod inbox;
#[cfg(target_os = "android")]
mod job_bridge;
mod live;
mod local;
mod meeting_asr;
mod meeting_audio;
mod meeting_capture;
mod meeting_recovery;
mod overlay;
mod phone_host;
mod platform;
mod portable;
mod remote;
mod service_accounts;
mod speech;
mod speech_connections;
mod voice_call;
mod web_settings;
mod workspace_files;

use local::{LocalRuntime, LocalSettings};

#[derive(Default)]
struct RuntimeSlot;
// Serialize app-config read/modify/write operations across the speech and web editors.
static CONFIG_WRITE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
static PHONE_RUNTIME: tokio::sync::OnceCell<Arc<LocalRuntime>> = tokio::sync::OnceCell::const_new();
impl RuntimeSlot {
    async fn get(&self, app: &AppHandle) -> Result<&Arc<LocalRuntime>, String> {
        PHONE_RUNTIME
            .get_or_try_init(|| async {
                let key = match platform::read_secret(app, "settings-key").await? {
                    Some(value) => value.as_str().ok_or("Invalid settings key")?.to_string(),
                    None => {
                        let key = nexa_core::crypto::generate_host_key();
                        platform::save_secret(app, "settings-key", Some(&json!(key))).await?;
                        key
                    }
                };
                nexa_core::crypto::install_host_key(&key).map_err(|e| e.to_string())?;
                LocalRuntime::open(app.path().app_data_dir().map_err(|e| e.to_string())?).await
            })
            .await
    }
}
use serde_json::{json, Value};
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager, State};

#[tauri::command]
async fn mobile_state(app: AppHandle, runtime: State<'_, RuntimeSlot>) -> Result<Value, String> {
    overlay::bind(&app).await?;
    let phone = runtime.get(&app).await?;
    phone.arm_schedule(&app).await;
    let mut state = connections::public_state(&app).await?;
    let config = phone.db.load_app_config().map_err(|e| e.to_string())?;
    state["experimentalCodeMode"] = json!(config.experimental_code_mode);
    state["computerUseMode"] = json!(config.computer_use_mode);
    state["appearance"] = json!(phone
        .db
        .load_appearance_registry()
        .map_err(|err| err.to_string())?);
    state["version"] = json!(env!("CARGO_PKG_VERSION"));
    state["hosts"] = json!(remote::hosts(&app).await?);
    state["capabilities"] = platform::call(&app, "capabilities", json!({})).await?;
    Ok(state)
}

#[tauri::command]
async fn mobile_set_computer_use_mode(
    app: AppHandle,
    runtime: State<'_, RuntimeSlot>,
    mode: nexa_core::app_settings::ComputerUseMode,
) -> Result<(), String> {
    let db = runtime.get(&app).await?.db.clone();
    let _writer = CONFIG_WRITE.lock().await;
    db.save_computer_use_mode(mode).map_err(|e| e.to_string())
}

#[tauri::command]
async fn mobile_set_code_mode(
    app: AppHandle,
    runtime: State<'_, RuntimeSlot>,
    enabled: bool,
) -> Result<(), String> {
    let db = runtime.get(&app).await?.db.clone();
    let _writer = CONFIG_WRITE.lock().await;
    let mut config = db.load_app_config().map_err(|e| e.to_string())?;
    config.experimental_code_mode = enabled;
    db.save_app_config(&config).map_err(|e| e.to_string())
}

#[tauri::command]
async fn mobile_save_settings(
    app: AppHandle,
    settings: LocalSettings,
    api_key: String,
    name: Option<String>,
    create_new: Option<bool>,
) -> Result<String, String> {
    connections::save_settings(&app, settings, api_key, name, create_new.unwrap_or(false)).await
}

#[tauri::command]
async fn mobile_connection(
    app: AppHandle,
    runtime: State<'_, RuntimeSlot>,
    action: String,
    id: String,
    preference: Option<connections::PhoneDefault>,
) -> Result<Value, String> {
    match action.as_str() {
        "test" => {
            let account = connections::get(&app, Some(&id)).await?;
            let config = connections::provider_config(&account)?;
            let request = nexa_core::model_choices::connection_probe_request(
                &account.model,
                config.provider_type,
            );
            nexa_core::llm::create_provider(config)
                .map_err(|err| err.to_string())?
                .complete(&request)
                .await
                .map_err(|err| err.to_string())?;
            Ok(Value::Null)
        }
        "select" => connections::select(&app, &id, preference)
            .await
            .map(|()| Value::Null),
        "remove" => connections::remove(&app, &id).await.map(|()| Value::Null),
        "capabilities" => {
            let account = connections::get(&app, Some(&id)).await?;
            let mut config = runtime
                .get(&app)
                .await?
                .db
                .load_app_config()
                .map_err(|e| e.to_string())?;
            let speech =
                speech_connections::resolve(&mut Default::default(), &[&account], true).pop();
            let native = if speech.is_some() {
                platform::call(&app, "speech", json!({"action":"status"})).await?
            } else {
                Value::Null
            };
            let plan = web_settings::native_search_plan(&account, &config.web_search)?;
            let deepseek = config.web_search.custom_providers.iter().find(|p| {
                p.preset == nexa_core::app_settings::WebSearchCustomProviderPreset::Deepseek
            });
            let supports_web = nexa_core::web_search::providers::deepseek::supports_connection(
                &account.provider,
                account.base_url.as_deref(),
            );
            // Render explicit setup state only. Keys are materialized when a tool runs.
            config.speech_to_text.api_key = if config.speech_to_text.api_key.is_empty() {
                ""
            } else {
                speech::SAVED_KEY
            }
            .into();
            config.text_to_speech.api_key = if config.text_to_speech.api_key.is_empty() {
                ""
            } else {
                speech::SAVED_KEY
            }
            .into();
            Ok(
                json!({"id":account.id, "name":account.name, "provider":account.provider, "model":account.model, "baseUrl":account.base_url,
                "speech":speech, "speechToText":config.speech_to_text, "textToSpeech":config.text_to_speech,
                "mode":native["mode"], "outputMode":native["outputMode"], "deepseek":supports_web,
                "webConnectionId":deepseek.and_then(|p| p.connection_id.as_ref()), "webConfigured":deepseek.is_some_and(|p| p.enabled && (p.connection_id.is_some() || p.is_configured())),
                "webMode":config.web_search.execution_mode, "webProviderMode":config.web_search.provider_mode,
                "nativeSearch":plan.dialect.is_some(), "nativeSearchActive":plan.uses_provider_native()}),
            )
        }
        _ => Err("Unsupported model connection operation.".into()),
    }
}

#[tauri::command]
async fn mobile_sync_connections(
    app: AppHandle,
    host_id: String,
) -> Result<connections::SyncSummary, String> {
    connections::synchronize(&app, &host_id).await
}

// Keep message/image projection and SQLite waits on the existing bounded
// database lanes. A large history read must not occupy a phone agent worker.
async fn chat_read(
    state: &LocalRuntime,
    read: impl FnOnce(&nexa_core::db::Database) -> Result<Value, nexa_core::error::CoreError>
        + Send
        + 'static,
) -> Result<Value, String> {
    state
        .db_executor
        .read(read)
        .await
        .map(|result| result.value)
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn mobile_local(
    app: AppHandle,
    runtime: State<'_, RuntimeSlot>,
    action: String,
    input: Value,
) -> Result<Value, String> {
    let state = runtime.get(&app).await?;
    let turn_options = || {
        serde_json::from_value::<local::TurnOptions>(
            input.get("options").cloned().unwrap_or_else(|| json!({})),
        )
        .map_err(|error| error.to_string())
    };
    let string = |key: &str| {
        input[key]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| format!("Missing {key}."))
    };
    match action.as_str() {
        "overlayTheme" => platform::call(&app, "overlayTheme", input).await,
        "appearanceBackground" => {
            let id = string("assetId")?;
            let directory = app.path().app_data_dir().map_err(|err| err.to_string())?;
            tokio::task::spawn_blocking(move || {
                let store =
                    nexa_core::managed_assets::ManagedLocalAssetStore::new(&directory, &directory);
                let asset = store
                    .resolve_theme_background(&id)
                    .map_err(|err| err.to_string())?;
                Ok(json!({"path": asset.path, "mediaType": asset.media_type}))
            })
            .await
            .map_err(|err| err.to_string())?
        }
        "replyRead" => {
            platform::call(
                &app,
                "replyRead",
                json!({"conversationId":string("conversationId")?, "runId":string("runId")?}),
            )
            .await
        }
        "connections" => {
            let library = connections::public_state(&app).await?;
            let mut records = library["connections"]
                .as_array()
                .cloned()
                .unwrap_or_default();
            for record in &mut records {
                record["isDefault"] = json!(record["id"] == library["activeConnectionId"]);
                // Chat shows the effective phone model. The connection editor
                // reads the original shared model from mobile_state instead.
                record["model"] = record["defaultSelection"]["model"].clone();
            }
            Ok(json!(records))
        }
        "models" => {
            let id = string("connectionId")?;
            let saved = connections::get(&app, Some(&id)).await?;
            serde_json::to_value(
                nexa_core::model_choices::cloud_model_choices(
                    id,
                    &saved.provider,
                    input["model"].as_str().unwrap_or(&saved.model),
                    connections::provider_config(&saved)?,
                )
                .await
                .map_err(|e| e.to_string())?,
            )
            .map_err(|e| e.to_string())
        }
        "modelContextPolicy" => {
            use nexa_core::context_policy::{project_route_policy, ModelContextPolicy};
            let id = string("connectionId")?;
            let account = connections::get(&app, Some(&id)).await?;
            let model = string("model")?;
            let url = account.base_url.as_deref();
            let provider = nexa_core::llm::create_provider(connections::provider_config(&account)?)
                .map_err(|error| error.to_string())?;
            let live = provider.model_limits(&model, false).await.ok().flatten();
            let policy = if let Some(value) = input.get("policy") {
                let policy: ModelContextPolicy =
                    serde_json::from_value(value.clone()).map_err(|error| error.to_string())?;
                policy
                    .validate(
                        live.as_ref()
                            .and_then(|limits| limits.context_window(None))
                            .and_then(|r| r.capacity_tokens),
                    )
                    .map_err(|error| error.to_string())?;
                state
                    .db
                    .save_model_context_policy(&account.provider, url, &model, &policy)
                    .map_err(|error| error.to_string())?;
                policy
            } else {
                state
                    .db
                    .load_model_context_policy(&account.provider, url, &model)
                    .map_err(|error| error.to_string())?
                    .unwrap_or_else(|| ModelContextPolicy {
                        context_window: account
                            .context_window
                            .and_then(|window| window.try_into().ok()),
                        ..Default::default()
                    })
            };
            let snapshot = project_route_policy(&account.provider, url, &model, policy, live)
                .with_mode(nexa_core::context_history::ContextManagementMode::Seamless);
            serde_json::to_value(snapshot).map_err(|error| error.to_string())
        }
        "schedules" => {
            let conversation_id = string("conversationId")?;
            let args = input["input"].clone();
            let db = state.db.clone();
            let update_wake = matches!(
                args["action"].as_str(),
                Some("create" | "update" | "delete" | "resume" | "pause")
            );
            let result = tauri::async_runtime::spawn_blocking(move || {
                nexa_core::tools::automation_tool::conversation_schedule_action(
                    &db,
                    &conversation_id,
                    args,
                )
            })
            .await
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?;
            if update_wake {
                state.arm_schedule(&app).await;
            }
            Ok(result)
        }
        "scheduleDecision" => {
            let result = state
                .decide_schedule(
                    app.clone(),
                    &string("conversationId")?,
                    &string("runId")?,
                    input["allow"]
                        .as_bool()
                        .ok_or("Choose an approval decision.")?,
                )
                .await;
            state.arm_schedule(&app).await;
            result
        }
        "scheduleTick" => {
            let result = state
                .tick_schedules(local::host::RunHost::Foreground(app.clone()))
                .await;
            state.arm_schedule(&app).await;
            result
        }
        "list" | "archived" => {
            let archived = action == "archived";
            let before = input["before"].as_str().map(str::to_owned);
            chat_read(state, move |db| {
                if archived {
                    db.remote_archived_conversations(before.as_deref())
                } else {
                    db.remote_conversations(before.as_deref())
                }
            })
            .await
        }
        "refineDraft" => {
            let mut config = connections::get(&app, Some(&string("connectionId")?)).await?;
            if let Some(selection) = serde_json::from_value::<
                Option<nexa_core::conversation::TurnModelSelection>,
            >(input["modelSelection"].clone())
            .map_err(|e| e.to_string())?
            {
                selection
                    .apply_to_shared(&mut config)
                    .map_err(|e| e.to_string())?;
            }
            nexa_core::conversation::refine_draft(
                &state.db,
                connections::provider_config(&config)?,
                &config.model,
                &string("draft")?,
            )
            .await
            .map(Value::String)
            .map_err(|e| e.to_string())
        }
        "fleet" => {
            let id = string("conversationId")?;
            chat_read(state, move |db| db.remote_fleet(&id, true)).await
        }
        "tasks" => {
            let today = input["scheduledToday"].as_bool().unwrap_or(false);
            let before =
                serde_json::from_value(input["before"].clone()).map_err(|e| e.to_string())?;
            chat_read(state, move |db| db.remote_task_page(before, today)).await
        }
        "search" => {
            let query = string("query")?;
            let archived = input["archived"].as_bool().unwrap_or(false);
            let before: Option<[String; 2]> =
                serde_json::from_value(input["before"].clone()).map_err(|e| e.to_string())?;
            state
                .db_executor
                .read(move |db| db.search_chat_history(&query, archived, before.as_ref()))
                .await
                .map(|read| json!(read.value))
                .map_err(|e| e.to_string())
        }
        "messages" => {
            let id = string("conversationId")?;
            let before = input["beforeOrder"].as_i64();
            chat_read(state, move |db| db.remote_messages(&id, before)).await
        }
        "attachment" => {
            let id = string("conversationId")?;
            let message_id = string("messageId")?;
            let index = input["index"]
                .as_u64()
                .and_then(|value| u32::try_from(value).ok())
                .ok_or("Invalid attachment index.")?;
            chat_read(state, move |db| {
                db.remote_message_attachment(&id, &message_id, index)
            })
            .await
        }
        "thinking" | "message" => {
            let id = string("conversationId")?;
            let message_id = string("messageId")?;
            let offset = input["offset"]
                .as_u64()
                .unwrap_or(0)
                .try_into()
                .map_err(|_| "Invalid message offset.")?;
            let thinking = action == "thinking";
            chat_read(state, move |db| {
                if thinking {
                    db.remote_message_thinking(&id, &message_id, offset)
                } else {
                    db.remote_message_text(&id, &message_id, offset)
                }
            })
            .await
        }
        "currentRun" => {
            let id = string("conversationId")?;
            chat_read(state, move |db| db.remote_current_run(&id)).await
        }
        "approvals" => state.approvals(&string("conversationId")?).await,
        "archive" | "restore" | "delete" | "deleteArchived" => {
            let id = string("conversationId")?;
            let operation = action.clone();
            let result = state
                .db_executor
                .write(move |db| {
                    // Archived deletion already fences parent ownership, restore
                    // races and idempotent retries inside its transaction.
                    if operation != "deleteArchived" {
                        db.require_remote_conversation(&id)?;
                    }
                    let ids = std::slice::from_ref(&id);
                    match operation.as_str() {
                        "archive" => db.archive_conversations_batch(ids).map(|n| json!(n)),
                        "restore" => db.unarchive_conversation(&id).map(|_| Value::Null),
                        "deleteArchived" => db
                            .delete_archived_conversations_batch(ids)
                            .map(|n| json!(n)),
                        "delete" => db.delete_conversations_batch(ids).map(|n| json!(n)),
                        _ => unreachable!(),
                    }
                })
                .await
                .map_err(|e| e.to_string())?;
            if action != "deleteArchived" {
                state.arm_schedule(&app).await;
            }
            Ok(result.value)
        }
        "discardEmpty" => state
            .db
            .discard_empty_duplex_conversation(live::OWNER, &string("conversationId")?)
            .map(|removed| json!(removed))
            .map_err(|error| error.to_string()),
        "create" => {
            let mut saved = connections::get(&app, input["connectionId"].as_str()).await?;
            if !input["modelSelection"].is_null() {
                let selection: nexa_core::conversation::TurnModelSelection =
                    serde_json::from_value(input["modelSelection"].clone())
                        .map_err(|e| e.to_string())?;
                selection
                    .apply_to_shared(&mut saved)
                    .map_err(|e| e.to_string())?;
            }
            state.create(
                &saved,
                input["forDuplex"]
                    .as_bool()
                    .unwrap_or_default()
                    .then_some(live::OWNER),
            )
        }
        "goal" => {
            let id = string("conversationId")?;
            let action = string("action")?;
            let goal_id = input["goalId"].as_str().map(str::to_owned);
            state
                .db_executor
                .write(move |db| db.control_conversation_goal(&id, &action, goal_id.as_deref()))
                .await
                .map(|result| json!({ "goal": result.value }))
                .map_err(|error| error.to_string())
        }
        "start" => {
            state
                .start(
                    local::host::RunHost::Foreground(app),
                    input["conversationId"].as_str().map(str::to_owned),
                    string("message")?,
                    string("requestId")?,
                    input["checkpointId"]
                        .as_str()
                        .map(|id| local::Continuation::Checkpoint(id.into())),
                    turn_options()?,
                    None,
                )
                .await
        }
        "retry" => {
            let run_id = string("runId")?;
            state
                .start(
                    local::host::RunHost::Foreground(app),
                    Some(string("conversationId")?),
                    String::new(),
                    run_id.clone(),
                    Some(local::Continuation::Retry {
                        run_id,
                        revision: string("retryRevision")?,
                    }),
                    turn_options()?,
                    None,
                )
                .await
        }
        "stop" => {
            state
                .stop(&string("conversationId")?, input["runId"].as_str())
                .await?;
            Ok(Value::Null)
        }
        "steer" => {
            state
                .steer(
                    &string("conversationId")?,
                    &string("runId")?,
                    &string("message")?,
                )
                .await?;
            Ok(Value::Null)
        }
        "events" => {
            let id = string("conversationId")?;
            let run = input["runId"].as_str().map(str::to_owned);
            let after = input["afterSequence"].as_u64().unwrap_or(0);
            let high_water = input["durableHighWater"].as_u64();
            chat_read(state, move |db| {
                db.remote_run_page(&id, run.as_deref(), after, high_water)
            })
            .await
        }
        "interactions" => state
            .db_executor
            .remote_pending_interactions(input["conversationId"].as_str().map(str::to_owned))
            .await
            .map_err(|error| error.to_string())
            .and_then(|items| serde_json::to_value(items).map_err(|error| error.to_string())),
        "respondInteraction" => {
            let options = turn_options()?;
            let mut input = input;
            if let Some(record) = input.as_object_mut() {
                record.remove("options");
            }
            let response = state
                .db
                .resolve_phone_answer(input)
                .map_err(|e| e.to_string())?;
            if let Some(receipt) = state
                .db
                .phone_answer_receipt(&response)
                .map_err(|e| e.to_string())?
            {
                return serde_json::to_value(receipt).map_err(|e| e.to_string());
            }
            let request = state
                .db
                .get_interaction_request(&response.interaction_id)
                .map_err(|e| e.to_string())?;
            state
                .start(
                    local::host::RunHost::Foreground(app),
                    Some(request.conversation_id),
                    String::new(),
                    response.interaction_id.clone(),
                    Some(local::Continuation::Answer(response)),
                    options,
                    None,
                )
                .await
        }
        "approve" => {
            state
                .respond(
                    &string("requestId")?,
                    nexa_core::approval::ApprovalDecision::parse(
                        input["decision"].as_str().unwrap_or_else(|| {
                            if input["allow"] == true {
                                "allow_once"
                            } else {
                                "deny"
                            }
                        }),
                    )
                    .ok_or("Choose an available approval decision.")?,
                )
                .await?;
            Ok(Value::Null)
        }
        _ => Err("Unsupported phone task operation.".into()),
    }
}

fn validate_provider_url(input: &str) -> Result<(), String> {
    let url = reqwest::Url::parse(input).map_err(|_| "Enter a valid provider URL.")?;
    let loopback = url
        .host_str()
        .is_some_and(|host| host == "localhost" || host == "127.0.0.1" || host == "[::1]");
    if (url.scheme() != "https" && !(url.scheme() == "http" && loopback))
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || url.host_str().is_none()
    {
        return Err("Use HTTPS for cloud providers. HTTP is allowed only for a model server on this phone's loopback address.".into());
    }
    Ok(())
}

#[tauri::command]
async fn mobile_permission(app: AppHandle, permission: String) -> Result<Value, String> {
    if permission == "microphone" {
        // Resolve permission before opening either capture transport. Android
        // temporarily hides the webview while its permission sheet is up.
        return platform::call(&app, "microphoneAccess", json!({})).await;
    }
    if !matches!(
        permission.as_str(),
        "notifications" | "accessibility" | "app_info" | "battery"
    ) {
        return Err("Unsupported permission.".into());
    }
    platform::call(&app, "requestPermission", json!({"permission":permission})).await
}

#[tauri::command]
async fn mobile_overlay(app: AppHandle, enabled: bool) -> Result<Value, String> {
    platform::call(&app, "assistantOverlay", json!({"enabled":enabled})).await
}

#[tauri::command]
async fn mobile_phone_control(
    app: AppHandle,
    host_id: String,
    enabled: bool,
) -> Result<(), String> {
    remote::configure_phone_control(&app, &host_id, enabled).await
}

#[tauri::command]
async fn mobile_web_settings(
    app: AppHandle,
    runtime: State<'_, RuntimeSlot>,
    action: String,
    web_search: Option<nexa_core::app_settings::WebSearchConfig>,
    connection_id: Option<String>,
) -> Result<Value, String> {
    let db = runtime.get(&app).await?.db.clone();
    let _writer = if matches!(action.as_str(), "use_deepseek" | "use_native" | "save") {
        Some(CONFIG_WRITE.lock().await)
    } else {
        None
    };
    let connection = if matches!(action.as_str(), "use_deepseek" | "use_native") {
        let id = connection_id
            .as_deref()
            .ok_or("Choose a saved model connection.")?;
        Some(connections::get(&app, Some(id)).await?)
    } else {
        None
    };
    let operation = action.clone();
    let database = db.clone();
    let mut config = tokio::task::spawn_blocking(move || {
        let mut saved = database.load_app_config().map_err(|e| e.to_string())?;
        let mut config = web_search.unwrap_or_else(|| saved.web_search.clone());
        if let Some(connection) = connection {
            if operation == "use_native" {
                let plan = web_settings::native_search_plan(&connection, &config)?;
                if plan.dialect.is_none() {
                    return Err("Native search is unavailable for this connection.".to_string());
                }
                config.execution_mode = nexa_core::llm::native_search::SearchExecutionMode::Auto;
            } else {
                web_settings::use_deepseek_connection(&mut config, &connection)?;
            }
        }
        for provider in &mut config.custom_providers {
            if provider.connection_id.is_some() {
                provider.api_key.clear();
            }
            if provider.api_key == speech::SAVED_KEY {
                provider.api_key = saved
                    .web_search
                    .custom_providers
                    .iter()
                    .find(|old| {
                        old.id == provider.id
                            && old.preset == provider.preset
                            && old.base_url == provider.base_url
                    })
                    .map(|old| old.api_key.clone())
                    .unwrap_or_default();
            }
            if let Some(url) = provider
                .base_url
                .as_deref()
                .filter(|url| !url.trim().is_empty())
            {
                validate_provider_url(url)?;
            }
        }
        match operation.as_str() {
            "save" | "use_deepseek" | "use_native" => {
                saved.web_search = config.clone();
                database
                    .save_app_config(&saved)
                    .map_err(|e| e.to_string())?;
            }
            "read" | "status" => {}
            _ => return Err("Unsupported web settings operation".into()),
        }
        Ok(config)
    })
    .await
    .map_err(|e| e.to_string())??;
    if action == "status" {
        nexa_core::web_search::providers::deepseek::resolve_bound_keys(
            &mut config,
            &db,
            Some(&web_settings::PhoneAccounts(app)),
        )
        .await;
        return Ok(json!(
            nexa_core::tools::web_search_tool::provider_status_snapshot(&config)
        ));
    }
    for provider in &mut config.custom_providers {
        if !provider.api_key.is_empty() {
            provider.api_key = speech::SAVED_KEY.into();
        }
    }
    Ok(json!(nexa_core::app_settings::AppConfig {
        web_search: config,
        ..Default::default()
    }))
}

#[tauri::command]
async fn mobile_chat_projects(
    app: AppHandle,
    runtime: State<'_, RuntimeSlot>,
    host_id: Option<String>,
    action: nexa_core::phone_chat_projects::PhoneProjectAction,
    project_id: Option<String>,
    name: Option<String>,
    conversation_id: Option<String>,
) -> Result<nexa_core::phone_chat_projects::PhoneChatProjects, String> {
    let db = runtime.get(&app).await?.db.clone();
    let _guard = match &host_id {
        Some(id) => Some(remote::paired_guard(&app, id).await?),
        None => None,
    };
    tokio::task::spawn_blocking(move || {
        db.phone_chat_projects(
            host_id.as_deref(),
            action,
            project_id.as_deref(),
            name.as_deref(),
            conversation_id.as_deref(),
        )
        .map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
async fn mobile_project_chats(
    app: AppHandle,
    runtime: State<'_, RuntimeSlot>,
    project_id: String,
) -> Result<Vec<nexa_core::phone_chat_projects::PhoneProjectChat>, String> {
    let db = runtime.get(&app).await?.db.clone();
    tokio::task::spawn_blocking(move || {
        db.local_phone_project_chats(&project_id)
            .map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
async fn mobile_storage(
    app: AppHandle,
    runtime: State<'_, RuntimeSlot>,
    action: String,
    allowed: Option<bool>,
    scope: Option<String>,
    cursor: Option<nexa_core::conversation::ConversationStorageCursor>,
    ids: Option<Vec<String>>,
) -> Result<Value, String> {
    let local = runtime.get(&app).await?.clone();
    let db = local.db.clone();
    let maintenance_app = app.clone();
    let directory = app
        .path()
        .app_data_dir()
        .map_err(|error| error.to_string())?;
    let cache = app
        .path()
        .app_cache_dir()
        .map_err(|error| error.to_string())?;
    let changed_ids = ids.clone().unwrap_or_default();
    let operation = action.clone();
    let result = tokio::task::spawn_blocking(move || match action.as_str() {
        "protect" => {
            db.schedule_database_protection(allowed.ok_or("Missing database protection choice.")?)
                .map_err(|e| e.to_string())?;
            Ok(Value::Null)
        }
        "access" => {
            db.set_storage_report_access(allowed.ok_or("Missing storage access choice.")?);
            Ok(Value::Null)
        }
        "locations" => Ok(json!({ "data": directory, "cache": cache })),
        "optimize" => db
            .optimize_local_storage(move || {
                local.turns_idle()
                    && maintenance_app
                        .state::<meeting_capture::Captures>()
                        .ensure_idle()
                        .is_ok()
                    && maintenance_app
                        .state::<nexa_core::live_analysis::LiveSessionManager>()
                        .is_idle()
            })
            .map(|result| json!(result))
            .map_err(|err| err.to_string()),
        "usage" => {
            let mut usage = db.storage_usage().map_err(|error| error.to_string())?;
            nexa_core::storage_usage::add_files(
                &mut usage,
                &[(directory, "files"), (cache, "cache")],
                db.db_path(),
            );
            Ok(json!(db.remember_storage_report(usage)))
        }
        "page" => db
            .conversation_storage_page(scope.as_deref().unwrap_or("active"), cursor.as_ref())
            .map(|page| json!(page))
            .map_err(|error| error.to_string()),
        "archive" => db
            .archive_conversations_batch(&ids.unwrap_or_default())
            .map(|count| json!(count))
            .map_err(|error| error.to_string()),
        "remove" => db
            .delete_conversations_batch(&ids.unwrap_or_default())
            .map(|count| json!(count))
            .map_err(|error| error.to_string()),
        _ => Err("Unsupported storage operation".into()),
    })
    .await
    .map_err(|error| error.to_string())??;
    if matches!(operation.as_str(), "archive" | "remove") {
        runtime.get(&app).await?.arm_schedule(&app).await;
        let _ = app.emit(
            "mobile:conversations",
            json!({"ids":changed_ids,"action":operation}),
        );
    }
    Ok(result)
}

#[tauri::command]
// Keep the existing flat IPC arguments compatible with native chat clients.
#[allow(clippy::too_many_arguments)]
async fn mobile_speech(
    app: AppHandle,
    runtime: State<'_, RuntimeSlot>,
    speech_runtime: State<'_, speech::SpeechRuntime>,
    action: String,
    request_id: Option<uuid::Uuid>,
    voice_call_id: Option<uuid::Uuid>,
    control: Option<bool>,
    text: Option<String>,
    language: Option<String>,
    mode: Option<String>,
    output_mode: Option<String>,
    speech_to_text: Option<nexa_core::app_settings::SpeechToTextConfig>,
    text_to_speech: Option<nexa_core::app_settings::TextToSpeechConfig>,
) -> Result<Value, String> {
    if action == "publicVoiceCatalog" {
        use nexa_core::tts_provider_catalog::{
            build_tts_voice_catalog, discover_tts_voices, is_openrouter_speech_endpoint,
        };
        let config = text_to_speech.as_ref().ok_or("speech_configuration")?;
        if !is_openrouter_speech_endpoint(config) {
            return Err("speech_configuration".into());
        }
        let voices = discover_tts_voices(config)
            .await
            .map_err(|error| error.to_string())?;
        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        return Ok(json!(build_tts_voice_catalog(config, Some(voices), now)));
    }
    if !matches!(
        action.as_str(),
        "prepare"
            | "listen"
            | "finish"
            | "cancel"
            | "speak"
            | "stop"
            | "status"
            | "configure"
            | "settings"
    ) {
        return Err("Unsupported speech action.".into());
    }
    if text.as_ref().is_some_and(|text| text.len() > 512_000) {
        return Err("Load and read a smaller message section.".into());
    }
    let mut args = json!({"action":action,"text":text.unwrap_or_default()});
    if let Some(id) = voice_call_id {
        if matches!(action.as_str(), "prepare" | "listen" | "speak") {
            voice_call::speech_token(id, action != "speak")?;
            args["voiceCallId"] = json!(id);
        }
    }
    if action == "listen" && control == Some(true) {
        args["control"] = json!(true);
    }
    if let Some(id) = request_id {
        args["requestId"] = json!(id);
    }
    if let Some(language) = language {
        args["language"] = json!(language);
    }
    if let Some(mode) = mode {
        args["mode"] = json!(mode);
    }
    if let Some(mode) = output_mode {
        args["outputMode"] = json!(mode);
    }
    if action == "cancel" {
        speech_runtime.cancel_input(request_id).await;
    }
    if action == "stop" {
        return speech_runtime.stop_output(&app).await;
    }
    if matches!(
        action.as_str(),
        "prepare" | "cancel" | "finish" | "settings"
    ) {
        return platform::call(&app, "speech", args).await;
    }
    let output_epoch = speech_runtime.output_epoch();
    let db = runtime.get(&app).await?.db.clone();
    let _writer = if action == "configure" {
        Some(CONFIG_WRITE.lock().await)
    } else {
        None
    };
    let mut config = db.load_app_config().map_err(|_| "speech_configuration")?;
    let mut native = platform::call(&app, "speech", json!({"action":"status"})).await?;
    // A capability link changes only the chosen direction. Preserve native
    // preferences even when the other direction was reconfigured meanwhile.
    let check_input = !args["mode"].is_null() || speech_to_text.is_some();
    let check_output = !args["outputMode"].is_null() || text_to_speech.is_some();
    for key in ["mode", "outputMode", "language"] {
        if action == "configure" && args[key].is_null() {
            args[key] = native[key].clone();
        }
    }
    let input_mode = args["mode"].as_str().unwrap_or("system");
    let output_mode = args["outputMode"].as_str().unwrap_or("system");
    if action == "configure" {
        if speech_runtime.busy().await {
            return Err("speech_busy".into());
        }
        if let Some(mut input) = speech_to_text {
            if input.connection_id.is_some() && !input.api_key.is_empty() {
                return Err("speech_configuration".into());
            }
            if input.api_key == speech::SAVED_KEY {
                if (
                    input.provider.as_str(),
                    input.api_style.as_str(),
                    &input.base_url,
                ) != (
                    config.speech_to_text.provider.as_str(),
                    config.speech_to_text.api_style.as_str(),
                    &config.speech_to_text.base_url,
                ) {
                    return Err("speech_configuration".into());
                }
                input.api_key = config.speech_to_text.api_key.clone();
            }
            config.speech_to_text = input;
        }
        if let Some(mut output) = text_to_speech {
            if output.connection_id.is_some() && !output.api_key.is_empty() {
                return Err("speech_configuration".into());
            }
            if output.api_key == speech::SAVED_KEY {
                if (
                    output.provider.as_str(),
                    output.api_style.as_str(),
                    &output.base_url,
                ) != (
                    config.text_to_speech.provider.as_str(),
                    config.text_to_speech.api_style.as_str(),
                    &config.text_to_speech.base_url,
                ) {
                    return Err("speech_configuration".into());
                }
                output.api_key = config.text_to_speech.api_key.clone();
            }
            config.text_to_speech = output;
        }
        if !matches!(input_mode, "system" | "on_device" | "cloud")
            || !matches!(output_mode, "system" | "cloud")
        {
            return Err("speech_configuration".into());
        }
    }
    let editing = matches!(action.as_str(), "status" | "configure");
    let mut resolved = config.clone();
    let speech_connections = connections::resolve_speech_credentials(&app, &mut resolved, editing)
        .await
        .map_err(|_| "speech_configuration")?;
    if action == "configure" {
        if check_input && input_mode == "cloud" {
            speech::validate_input(&resolved.speech_to_text)?;
        }
        if check_output && output_mode == "cloud" {
            speech::validate_output(&resolved.text_to_speech)?;
        }
        db.save_app_config(&config)
            .map_err(|_| "speech_configuration")?;
        native = platform::call(&app, "speech", args.clone()).await?;
    }
    if editing {
        if !config.speech_to_text.api_key.is_empty() {
            config.speech_to_text.api_key = speech::SAVED_KEY.into();
        }
        if !config.text_to_speech.api_key.is_empty() {
            config.text_to_speech.api_key = speech::SAVED_KEY.into();
        }
        native["speechToText"] = json!(config.speech_to_text);
        native["textToSpeech"] = json!(config.text_to_speech);
        native["speechConnections"] = json!(speech_connections);
        return Ok(native);
    }
    let mut config = resolved;
    if action == "listen" {
        speech_runtime.stop_output(&app).await?;
        let input = if native["mode"] == "cloud" {
            speech::validate_input(&config.speech_to_text)?;
            speech::apply_input_language(
                &mut config.speech_to_text,
                native["language"].as_str(),
                args["language"].as_str(),
            );
            Some(config.speech_to_text)
        } else {
            None
        };
        return speech_runtime.listen(&app, args, input, request_id).await;
    }
    let output = if native["outputMode"] == "cloud" {
        speech::validate_output(&config.text_to_speech)?;
        Some(config.text_to_speech)
    } else {
        None
    };
    speech_runtime.cancel_input(None).await;
    speech_runtime.speak(&app, args, output, output_epoch).await
}

#[tauri::command]
async fn mobile_scan_pairing(app: AppHandle) -> Result<Value, String> {
    platform::call(&app, "scanPairing", json!({})).await
}

#[tauri::command]
async fn mobile_pair(
    app: AppHandle,
    url: String,
    name: String,
    request_id: String,
    share_workspace: Option<bool>,
) -> Result<Value, String> {
    remote::pair(
        &app,
        url,
        name,
        request_id,
        share_workspace.unwrap_or(false),
    )
    .await
}

#[tauri::command]
async fn mobile_notification_target(app: AppHandle) -> Result<Value, String> {
    platform::call(&app, "notificationTarget", json!({})).await
}

#[allow(clippy::too_many_arguments)]
#[tauri::command]
async fn mobile_files(
    app: AppHandle,
    runtime: State<'_, RuntimeSlot>,
    action: String,
    relative_path: Option<String>,
    content: Option<String>,
    verify_content_hash: Option<bool>,
    start_line: Option<u32>,
    focus_slide: Option<u32>,
    sheet_window: Option<[u32; 3]>,
    expected_hash: Option<String>,
) -> Result<Value, String> {
    let state = runtime.get(&app).await?;
    if relative_path
        .as_deref()
        .is_some_and(|path| path.starts_with("pocket://"))
        && !matches!(action.as_str(), "preview" | "data")
    {
        return Err(
            "Offline evidence originals are only available in the protected preview.".into(),
        );
    }
    match action.as_str() {
        "saveNote" | "savePhoto" => {
            let name = relative_path.ok_or("Missing capture name.")?;
            let data = content.ok_or("Missing capture content.")?;
            let photo = action == "savePhoto";
            let root = state.workspace_dir();
            let path = tokio::task::spawn_blocking(move || {
                if data.len() > 11_200_000 {
                    return Err("This capture exceeds the 8 MiB limit.".into());
                }
                let bytes = if photo {
                    use base64::Engine;
                    let bytes = base64::engine::general_purpose::STANDARD
                        .decode(data)
                        .map_err(|error| error.to_string())?;
                    let supported = (name.ends_with(".jpg")
                        && bytes.starts_with(&[0xff, 0xd8, 0xff]))
                        || (name.ends_with(".png") && bytes.starts_with(b"\x89PNG\r\n\x1a\n"))
                        || (name.ends_with(".webp")
                            && bytes.starts_with(b"RIFF")
                            && bytes.get(8..12) == Some(b"WEBP"));
                    if !supported {
                        return Err("Choose a JPEG, PNG or WebP photo.".into());
                    }
                    bytes
                } else {
                    if !name.ends_with(".md") {
                        return Err("Choose a Markdown note.".into());
                    }
                    data.into_bytes()
                };
                if bytes.len() > 8 * 1024 * 1024 {
                    return Err("This capture exceeds the 8 MiB limit.".into());
                }
                inbox::save(&root, &name, &bytes)
            })
            .await
            .map_err(|e| e.to_string())??;
            if !photo {
                inbox::index(state.clone(), vec![path.clone()]).await?;
            }
            Ok(json!(path))
        }
        "import" | "receive" => {
            let cache = app.path().app_cache_dir().map_err(|e| e.to_string())?;
            std::fs::create_dir_all(&cache).map_err(|e| e.to_string())?;
            let staging = tempfile::tempdir_in(cache).map_err(|e| e.to_string())?;
            let reply = platform::call(
                &app,
                "importFiles",
                json!({"staging": staging.path(), "shared": action == "receive"}),
            )
            .await?;
            let documents =
                serde_json::from_value(reply["documents"].clone()).map_err(|e| e.to_string())?;
            inbox::import_documents(state.clone(), staging, documents)
                .await
                .map(|paths| json!(paths))
        }
        "preview" | "data" => {
            let path = relative_path.as_deref().ok_or("Choose a file")?;
            let options = file_preview::ReadOptions {
                data: action == "data",
                verify_hash: verify_content_hash.unwrap_or(false),
                start_line,
                focus_slide,
                sheet_window,
                expected_hash: expected_hash.as_deref(),
            };
            if path.starts_with("pocket://") {
                let private = app.path().app_data_dir().map_err(|e| e.to_string())?;
                return portable::preview_original(state, &private, path, options).await;
            }
            file_preview::read(&state.workspace_dir(), path, options).await
        }
        "entries" | "list" | "delete" => {
            let db = state.db.clone();
            let data = app.path().app_data_dir().map_err(|e| e.to_string())?;
            tokio::task::spawn_blocking(move || {
                let root = workspace_files::open(&data).map_err(|e| e.to_string())?;
                if action == "entries" {
                    return workspace_files::entries(&root)
                        .map(|rows| json!(rows))
                        .map_err(|e| e.to_string());
                }
                if action == "list" {
                    return workspace_files::list(&root)
                        .map(|paths| json!(paths))
                        .map_err(|e| e.to_string());
                }
                let path = relative_path.as_deref().ok_or("Choose a phone file.")?;
                workspace_files::delete(&root, path.as_ref()).map_err(|e| e.to_string())?;
                let file = data.join(workspace_files::DIRECTORY).join(path);
                db.delete_document_by_path(&file.to_string_lossy())
                    .map_err(|err| err.to_string())?;
                Ok(Value::Null)
            })
            .await
            .map_err(|e| e.to_string())?
        }
        "share" => {
            let root = state
                .workspace_dir()
                .canonicalize()
                .map_err(|e| e.to_string())?;
            let requested = relative_path.ok_or("Choose a phone file.")?;
            let source = root
                .join(requested)
                .canonicalize()
                .map_err(|e| e.to_string())?;
            if !source.starts_with(&root) || !source.is_file() {
                return Err("Choose a file in the phone workspace.".into());
            }
            let share = app
                .path()
                .app_cache_dir()
                .map_err(|e| e.to_string())?
                .join("shared");
            tokio::fs::create_dir_all(&share)
                .await
                .map_err(|e| e.to_string())?;
            let destination = share.join(source.file_name().ok_or("Invalid file name.")?);
            tokio::fs::copy(&source, &destination)
                .await
                .map_err(|e| e.to_string())?;
            platform::call(&app, "shareFile", json!({"path":destination})).await
        }
        _ => Err("Unsupported file operation.".into()),
    }
}
#[tauri::command]
async fn mobile_remote(
    app: AppHandle,
    state: State<'_, Arc<remote::RemoteHosts>>,
    host_id: String,
    action: String,
    connection_id: Option<String>,
    method: Option<String>,
    params: Option<Value>,
) -> Result<Value, String> {
    match action.as_str() {
        "audio" => {
            let input = params.ok_or("Missing audio frame.")?;
            state
                .audio(
                    &host_id,
                    connection_id
                        .as_deref()
                        .ok_or("Missing connection owner.")?,
                    input["sessionId"]
                        .as_str()
                        .ok_or("Missing live session.")?
                        .to_owned(),
                    input["data"]
                        .as_str()
                        .ok_or("Missing audio data.")?
                        .to_owned(),
                )
                .await?;
            Ok(Value::Null)
        }
        "recoverAudio" => {
            state
                .reconnect(
                    &host_id,
                    connection_id
                        .as_deref()
                        .ok_or("Missing connection owner.")?,
                )
                .await;
            Ok(Value::Null)
        }
        "visibility" => {
            state.background.send_replace(
                params
                    .as_ref()
                    .and_then(|input| input["hidden"].as_bool())
                    .unwrap_or(false),
            );
            Ok(Value::Null)
        }
        "connect" => {
            state
                .connect(
                    app,
                    host_id,
                    connection_id.ok_or("Missing connection owner.")?,
                    params
                        .as_ref()
                        .and_then(|v| v["deviceId"].as_str())
                        .ok_or("Missing pairing identity.")?,
                )
                .await?;
            Ok(Value::Null)
        }
        "close" => {
            state
                .close(
                    &host_id,
                    Some(
                        connection_id
                            .as_deref()
                            .ok_or("Missing connection owner.")?,
                    ),
                )
                .await;
            Ok(Value::Null)
        }
        "forget" => {
            state.close(&host_id, None).await;
            remote::forget(&app, &host_id).await?;
            connections::forget_host(&app, &host_id).await?;
            Ok(Value::Null)
        }
        "rpc" => {
            let method = method.ok_or("A method is required.")?;
            if method.starts_with("sync.") {
                return Err("Credential synchronization is available only through the native connection manager.".into());
            }
            let deleting = matches!(method.as_str(), "chat.delete" | "chat.deleteArchived");
            let deleted_chat = params
                .as_ref()
                .filter(|_| deleting)
                .and_then(|args| args["conversationId"].as_str())
                .map(str::to_owned);
            let result = if matches!(method.as_str(), "chat.fastStart" | "chat.fastTarget") {
                state
                    .control_rpc(&app, &host_id, connection_id.as_deref(), method, params)
                    .await?
            } else if remote::route_scoped_request(&method, params.as_ref()) {
                let mut route = state
                    .watch_route(&host_id, connection_id.as_deref())
                    .await?;
                tokio::select! {
                    result = remote::rpc(&app, &host_id, method, params) => result?,
                    _ = route.changed() => return Err("The remote route changed. Reconnect and try again.".into()),
                }
            } else {
                remote::rpc(&app, &host_id, method, params).await?
            };
            if let Some(chat) = deleted_chat.filter(|_| result.as_u64().is_some_and(|n| n > 0)) {
                // The host has already deleted this chat. A cleanup failure
                // must not prompt the user to retry the remote operation.
                if let Some(runtime) = PHONE_RUNTIME.get() {
                    if let Err(error) = runtime
                        .db
                        .clear_deleted_paired_chat_membership(&host_id, &chat)
                    {
                        eprintln!("Failed to clean a deleted chat's project membership: {error}");
                    }
                }
            }
            Ok(result)
        }
        _ => Err("Unsupported remote operation.".into()),
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .invoke_system(
            include_str!("../../../desktop/src-tauri/src/main_frame_ipc.js")
                .replace("__NEXA_OS__", &format!("{:?}", std::env::consts::OS)),
        )
        .manage(chat_ui_preview::ChatUiPreviewState::default())
        .on_window_event(chat_ui_preview::on_window_event)
        .register_uri_scheme_protocol("nexa-ui", |context, request| {
            chat_ui_preview::respond(context.app_handle(), request)
        })
        .setup(|app| {
            local::host::bind_ui(app.handle().clone());
            Ok(())
        })
        .manage(RuntimeSlot)
        .manage(nexa_core::live_analysis::LiveSessionManager::default())
        .manage(meeting_asr::MeetingAsr::default())
        .manage(meeting_capture::Captures::default())
        .manage(speech::SpeechRuntime::default())
        .manage(Arc::new(remote::RemoteHosts::default()))
        .plugin(platform::plugin())
        .invoke_handler(tauri::generate_handler![
            chat_ui_preview::create_chat_ui_preview_cmd,
            chat_ui_preview::release_chat_ui_preview_cmd,
            mobile_state,
            mobile_set_code_mode,
            mobile_set_computer_use_mode,
            mobile_save_settings,
            mobile_connection,
            mobile_sync_connections,
            service_accounts::mobile_service_accounts,
            mobile_local,
            live::mobile_live,
            live::mobile_live_audio,
            live::mobile_control_listen,
            voice_call::mobile_voice_call,
            meeting_asr::mobile_meeting_asr,
            meeting_capture::mobile_meeting,
            mobile_permission,
            mobile_scan_pairing,
            mobile_notification_target,
            mobile_speech,
            mobile_overlay,
            mobile_phone_control,
            mobile_storage,
            mobile_chat_projects,
            mobile_project_chats,
            mobile_web_settings,
            mobile_pair,
            mobile_remote,
            portable::mobile_workspace,
            mobile_files
        ])
        .run(tauri::generate_context!())
        .expect("Nexa Mobile host failed");
}
