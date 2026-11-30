use crate::{connections, remote, RuntimeSlot};
use base64::{engine::general_purpose::STANDARD, Engine};
use nexa_core::{evidence_collections::EvidenceCollection, portable_workspace as portable};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{collections::HashMap, path::Path};
use tauri::{AppHandle, State};
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(
    tag = "action",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub(crate) enum Request {
    SavePack {
        host_id: String,
        offer_id: Option<String>,
        collection_id: Option<String>,
    },
    Offline {
        query: String,
        #[serde(default)]
        offset: u32,
    },
    PullChat {
        host_id: String,
        conversation_id: String,
        transfer_id: Uuid,
    },
    PushChat {
        host_id: String,
        conversation_id: String,
        transfer_id: Uuid,
    },
    SendFile {
        host_id: String,
        project_id: String,
        path: String,
    },
    SaveFile {
        host_id: String,
        path: String,
        expected_hash: String,
    },
    DecideAsset {
        id: String,
        accept: bool,
    },
    Assets,
    PullAsset {
        host_id: String,
        kind: String,
        id: String,
    },
    PushAsset {
        host_id: String,
        kind: String,
        id: String,
    },
}
async fn exchange(app: &AppHandle, id: &str, input: Value) -> Result<Value, String> {
    remote::rpc(
        app,
        id,
        "workspace.exchange".into(),
        Some(json!({"request":input})),
    )
    .await
}
fn transfer_bytes(data: Value) -> Result<Vec<u8>, String> {
    let data = data
        .as_str()
        .and_then(|d| d.strip_prefix("data:"))
        .and_then(|d| d.split_once(";base64,"))
        .ok_or("Invalid file transfer.")?
        .1;
    STANDARD
        .decode(data)
        .map_err(|_| "Invalid file data.".into())
}
#[tauri::command]
pub(crate) async fn mobile_workspace(
    app: AppHandle,
    runtime: State<'_, RuntimeSlot>,
    request: Request,
) -> Result<Value, String> {
    let runtime = runtime.get(&app).await?;
    let db = runtime.db_executor.clone();
    let root = runtime.workspace_dir();
    use tauri::Manager;
    let directory = app.path().app_data_dir().map_err(|e| e.to_string())?;
    let store = nexa_core::managed_assets::ManagedLocalAssetStore::new(&directory, &directory);
    match request {
        Request::SavePack {
            host_id,
            offer_id,
            collection_id,
        } => {
            let offer = match offer_id {
                Some(id) => id,
                None => {
                    let id = collection_id.ok_or("Choose a pack.")?;
                    serde_json::from_value::<String>(
                        exchange(
                            &app,
                            &host_id,
                            json!({"action":"preparePack","kind":"collection","id":id}),
                        )
                        .await?,
                    )
                    .map_err(|e| e.to_string())?
                }
            };
            let mut cursor = 0;
            let mut originals = HashMap::new();
            let mut stage =
                portable::PackStage::new(root.parent().ok_or("Private workspace unavailable.")?)
                    .map_err(|e| e.to_string())?;
            let summary = loop {
                let page = exchange(
                    &app,
                    &host_id,
                    json!({"action":"packPage","id":offer,"after":cursor}),
                )
                .await?;
                let next = page.get("next").and_then(Value::as_i64);
                let collection: EvidenceCollection =
                    serde_json::from_value(page).map_err(|e| e.to_string())?;
                for item in collection.items {
                    let hash = item.reference.document_hash.clone();
                    let original = if let Some(original) = originals.get(&hash) {
                        String::clone(original)
                    } else {
                        let value = remote::rpc(
                            &app,
                            &host_id,
                            "files.data".into(),
                            Some(json!({"path":item.path,"expectedHash":hash})),
                        )
                        .await?;
                        let bytes = transfer_bytes(value)?;
                        let name = item
                            .path
                            .rsplit(['/', '\\'])
                            .next()
                            .ok_or("Missing original filename.")?
                            .to_owned();
                        let dest = root.clone();
                        let expected = hash.clone();
                        let saved = tokio::task::spawn_blocking(move || {
                            if blake3::hash(&bytes).to_hex().as_str() != expected {
                                return Err("Original document hash mismatch.".to_string());
                            }
                            portable::receive_file(&dest, &name, &bytes).map_err(|e| e.to_string())
                        })
                        .await
                        .map_err(|e| e.to_string())??;
                        originals.insert(hash, saved.clone());
                        saved
                    };
                    stage.push(&item, &original).map_err(|e| e.to_string())?;
                }
                match next {
                    None => break collection.summary,
                    Some(id) if id > cursor => cursor = id,
                    _ => return Err("Invalid evidence page cursor.".into()),
                }
            };
            let host = host_id.clone();
            db.write(move |db| stage.install(db, &host, &summary))
                .await
                .map_err(|e| e.to_string())?;
            exchange(&app, &host_id, json!({"action":"acknowledge","id":offer})).await?;
        }
        Request::Offline { query, offset } => {
            return db
                .read(move |db| portable::pocket_search(db, &query, offset))
                .await
                .map(|r| json!(r.value))
                .map_err(|e| e.to_string())
        }
        Request::PushChat {
            host_id,
            conversation_id,
            transfer_id,
        } => {
            let chat = db
                .read(move |db| portable::export_chat(db, &conversation_id))
                .await
                .map_err(|e| e.to_string())?
                .value;
            return exchange(
                &app,
                &host_id,
                json!({"action":"importChat","chat":chat,"transferId":transfer_id}),
            )
            .await;
        }
        Request::PullChat {
            host_id,
            conversation_id,
            transfer_id,
        } => {
            let saved = connections::get(&app, None).await?;
            let chat = serde_json::from_value(
                exchange(
                    &app,
                    &host_id,
                    json!({"action":"exportChat","conversationId":conversation_id}),
                )
                .await?,
            )
            .map_err(|e| e.to_string())?;
            return db
                .write(move |db| {
                    portable::import_chat(
                        db,
                        transfer_id,
                        chat,
                        &saved.provider,
                        &saved.model,
                        &saved.id,
                    )
                })
                .await
                .map(|r| json!(r.value))
                .map_err(|e| e.to_string());
        }
        Request::SendFile {
            host_id,
            project_id,
            path,
        } => {
            let data = crate::file_preview::read(
                &root,
                &path,
                crate::file_preview::ReadOptions {
                    data: true,
                    verify_hash: false,
                    start_line: None,
                    focus_slide: None,
                    expected_hash: None,
                },
            )
            .await?;
            let encoded = data
                .as_str()
                .and_then(|d| d.split_once(";base64,"))
                .ok_or("File data unavailable.")?
                .1;
            let name = Path::new(&path)
                .file_name()
                .and_then(|v| v.to_str())
                .ok_or("Missing filename.")?;
            return exchange(
                &app,
                &host_id,
                json!({"action":"receiveFile","projectId":project_id,"name":name,"data":encoded}),
            )
            .await;
        }
        Request::SaveFile {
            host_id,
            path,
            expected_hash,
        } => {
            let value = remote::rpc(
                &app,
                &host_id,
                "files.data".into(),
                Some(json!({"path":path,"expectedHash":expected_hash})),
            )
            .await?;
            let bytes = transfer_bytes(value)?;
            return tokio::task::spawn_blocking(move || {
                if blake3::hash(&bytes).to_hex().as_str() != expected_hash {
                    return Err("Original document hash mismatch.".into());
                }
                let name = path
                    .rsplit(['/', '\\'])
                    .next()
                    .ok_or("Invalid file name.")?;
                portable::receive_file(&root, name, &bytes)
                    .map(|v| json!(v))
                    .map_err(|e| e.to_string())
            })
            .await
            .map_err(|e| e.to_string())?;
        }
        Request::DecideAsset { id, accept } => {
            db.write(move |db| portable::decide_asset(db, &id, accept, None, &store))
                .await
                .map_err(|e| e.to_string())?;
        }
        Request::Assets => {
            return db
                .read(portable::assets)
                .await
                .map(|r| json!(r.value))
                .map_err(|e| e.to_string())
        }
        Request::PullAsset { host_id, kind, id } => {
            let asset = serde_json::from_value(
                exchange(
                    &app,
                    &host_id,
                    json!({"action":"exportAsset","kind":kind,"id":id}),
                )
                .await?,
            )
            .map_err(|e| e.to_string())?;
            return db
                .write(move |db| {
                    let id = portable::offer_asset(db, &host_id, asset)?;
                    portable::pending_assets(db)?
                        .into_iter()
                        .find(|a| a["id"] == id)
                        .ok_or_else(|| portable::invalid("Review unavailable."))
                })
                .await
                .map(|r| r.value)
                .map_err(|e| e.to_string());
        }
        Request::PushAsset { host_id, kind, id } => {
            let asset = db
                .read(move |db| portable::export_asset(db, &kind, &id, &store))
                .await
                .map_err(|e| e.to_string())?
                .value;
            return exchange(&app, &host_id, json!({"action":"offerAsset","asset":asset})).await;
        }
    }
    Ok(Value::Null)
}
