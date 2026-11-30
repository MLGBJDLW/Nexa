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
    ListPacks,
    PendingAssets,
    RemovePack {
        host: String,
        id: String,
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
async fn download_original(
    app: &AppHandle,
    host: &str,
    root: &Path,
    path: &str,
    hash: &str,
) -> Result<String, String> {
    let private = root.parent().ok_or("Private workspace unavailable.")?;
    let mut stage = portable::OriginalStage::new(private).map_err(|e| e.to_string())?;
    let mut total = None;
    loop {
        let offset = stage.bytes;
        let value = exchange(
            app,
            host,
            json!({"action":"readPart","path":path,"offset":offset,"expectedHash":hash}),
        )
        .await?;
        let size = value["size"].as_u64().ok_or("Missing document size.")?;
        if total.get_or_insert(size) != &size {
            return Err("Document changed during transfer.".into());
        }
        let bytes = STANDARD
            .decode(value["data"].as_str().ok_or("Missing document data.")?)
            .map_err(|e| e.to_string())?;
        if bytes.is_empty() && offset < size {
            return Err("Incomplete document transfer.".into());
        }
        stage = tokio::task::spawn_blocking(move || {
            stage.append(offset, &bytes)?;
            Ok::<_, nexa_core::error::CoreError>(stage)
        })
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
        if stage.bytes >= size {
            break;
        }
    }
    let path = path
        .rsplit(['/', '\\'])
        .next()
        .ok_or("Missing filename.")?
        .to_owned();
    let root = root.to_owned();
    let hash = hash.to_owned();
    tokio::task::spawn_blocking(move || stage.publish(&root, &path, &hash))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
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
                        let saved =
                            download_original(&app, &host_id, &root, &item.path, &hash).await?;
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
        Request::PendingAssets => {
            return db
                .read(portable::pending_assets)
                .await
                .map(|r| json!(r.value))
                .map_err(|e| e.to_string())
        }
        Request::ListPacks => {
            return db
                .read(portable::pocket_packs)
                .await
                .map(|r| r.value)
                .map_err(|e| e.to_string())
        }
        Request::RemovePack { host, id } => {
            db.write(move |db| portable::remove_pack(db, &host, &id))
                .await
                .map_err(|e| e.to_string())?;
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
            use tokio::io::AsyncReadExt;
            let directory = crate::workspace_files::open(
                root.parent().ok_or("Private workspace unavailable.")?,
            )
            .map_err(|e| e.to_string())?;
            let raw = crate::workspace_files::read(&directory, Path::new(&path))
                .map_err(|e| e.to_string())?;
            let size = raw.metadata().map_err(|e| e.to_string())?.len();
            let mut file = tokio::fs::File::from_std(raw);
            let name = Path::new(&path)
                .file_name()
                .and_then(|s| s.to_str())
                .ok_or("Invalid filename.")?;
            let id = Uuid::new_v4();
            let mut offset = 0;
            let mut hasher = blake3::Hasher::new();
            loop {
                let mut chunk = vec![
                    0;
                    portable::FILE_PART_BYTES
                        .min((size - offset).try_into().unwrap_or(usize::MAX))
                ];
                file.read_exact(&mut chunk)
                    .await
                    .map_err(|e| e.to_string())?;
                hasher.update(&chunk);
                let end = offset + chunk.len() as u64;
                let finish = (end == size).then(|| hasher.finalize().to_hex().to_string());
                let result=exchange(&app,&host_id,json!({"action":"uploadPart","projectId":project_id,"name":name,"transferId":id,"data":STANDARD.encode(chunk),"offset":offset,"finishHash":finish})).await?;
                if end == size {
                    return Ok(result);
                }
                offset = end;
            }
        }
        Request::SaveFile {
            host_id,
            path,
            expected_hash,
        } => {
            return download_original(&app, &host_id, &root, &path, &expected_hash)
                .await
                .map(|v| json!(v));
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
