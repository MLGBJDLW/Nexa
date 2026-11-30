use crate::{connections, remote, RuntimeSlot};
use base64::{engine::general_purpose::STANDARD, Engine};
use nexa_core::{evidence_collections::EvidenceCollection, portable_workspace as portable};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{collections::HashSet, path::Path};
use tauri::{AppHandle, Emitter, State};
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
async fn fetch_payload(
    app: &AppHandle,
    host: &str,
    private: &Path,
    selection: portable::Selection,
) -> Result<(portable::OriginalStage, String), String> {
    #[derive(Deserialize)]
    struct Offer {
        ticket: Uuid,
        hash: String,
    }
    let offer: Offer = serde_json::from_value(
        exchange(
            app,
            host,
            json!({"action":"exportPayload","selection":selection}),
        )
        .await?,
    )
    .map_err(|e| e.to_string())?;
    let ticket = offer.ticket;
    let result = fetch_parts(app, host, private, ticket).await;
    let _ = exchange(
        app,
        host,
        json!({"action":"releasePayload","ticket":ticket}),
    )
    .await;
    Ok((result?, offer.hash))
}
async fn fetch_parts(
    app: &AppHandle,
    host: &str,
    private: &Path,
    ticket: Uuid,
) -> Result<portable::OriginalStage, String> {
    let mut stage = portable::OriginalStage::new(private).map_err(|e| e.to_string())?;
    let mut total = None;
    loop {
        let offset = stage.bytes;
        let value = exchange(
            app,
            host,
            json!({"action":"readPart","ticket":ticket,"offset":offset}),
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
    Ok(stage)
}
async fn fetch_original(
    app: &AppHandle,
    host: &str,
    private: &Path,
    path: &str,
    hash: &str,
) -> Result<portable::OriginalStage, String> {
    let (stage, received) = fetch_payload(
        app,
        host,
        private,
        portable::Selection::Original {
            path: path.into(),
            expected_hash: hash.into(),
        },
    )
    .await?;
    if received != hash {
        return Err("Original document hash mismatch.".into());
    }
    Ok(stage)
}
async fn download_original(
    app: &AppHandle,
    host: &str,
    root: &Path,
    path: &str,
    hash: &str,
) -> Result<String, String> {
    let private = root.parent().ok_or("Private workspace unavailable.")?;
    let stage = fetch_original(app, host, private, path, hash).await?;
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

pub(crate) async fn preview_original(
    runtime: &crate::LocalRuntime,
    private: &Path,
    address: &str,
    options: crate::file_preview::ReadOptions<'_>,
) -> Result<Value, String> {
    let leaf = address
        .rsplit('/')
        .next()
        .ok_or("Invalid evidence original.")?;
    let target = address.to_owned();
    let directory = private.to_owned();
    let (file, revision) = runtime
        .db_executor
        .read(move |db| {
            Ok((
                portable::open_pocket_original(db, &target, &directory)?,
                db.privacy_revision()?,
            ))
        })
        .await
        .map_err(|error| error.to_string())?
        .value;
    let preview = crate::file_preview::read_open(
        tokio::fs::File::from_std(file),
        Path::new(leaf),
        address,
        options,
    )
    .await?;
    // A large document can finish parsing after a pack removal or privacy edit.
    let target = address.to_owned();
    let allowed = runtime
        .db_executor
        .read(move |db| {
            Ok(db.privacy_revision()? == revision
                && portable::pocket_original_available(db, &target)?)
        })
        .await
        .map_err(|error| error.to_string())?
        .value;
    if !allowed {
        return Err("The offline original was revoked.".into());
    }
    Ok(preview)
}
async fn upload_file(
    app: &AppHandle,
    host: &str,
    id: Uuid,
    file: std::fs::File,
    destination: portable::Destination,
) -> Result<Value, String> {
    use tokio::io::AsyncReadExt;
    let size = file.metadata().map_err(|e| e.to_string())?.len();
    let mut file = tokio::fs::File::from_std(file);
    let mut offset = 0;
    let mut hasher = blake3::Hasher::new();
    loop {
        let mut bytes = vec![
            0;
            portable::FILE_PART_BYTES
                .min((size - offset).try_into().unwrap_or(usize::MAX))
        ];
        file.read_exact(&mut bytes)
            .await
            .map_err(|e| e.to_string())?;
        hasher.update(&bytes);
        let next = offset + bytes.len() as u64;
        let hash = (next == size).then(|| hasher.finalize().to_hex().to_string());
        let result=exchange(app,host,json!({"action":"uploadPart","destination":destination,"transferId":id,"offset":offset,"data":STANDARD.encode(bytes),"finishHash":hash})).await?;
        if next == size {
            return Ok(result);
        }
        offset = next;
    }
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
            let mut originals = HashSet::new();
            let mut stage = portable::PackStage::new(&directory).map_err(|e| e.to_string())?;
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
                    if originals.insert(hash.clone()) {
                        let original =
                            fetch_original(&app, &host_id, &directory, &item.path, &hash).await?;
                        stage = tokio::task::spawn_blocking(move || {
                            stage.add_original(&hash, original.seal(&hash)?)?;
                            Ok::<_, nexa_core::error::CoreError>(stage)
                        })
                        .await
                        .map_err(|e| e.to_string())?
                        .map_err(|e| e.to_string())?;
                    }
                    stage.push(&item).map_err(|e| e.to_string())?;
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
            let _ = app.emit("mobile:pocket-changed", ());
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
            let _ = app.emit("mobile:pocket-changed", ());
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
            let payload = db
                .read(move |db| {
                    portable::export_payload(
                        db,
                        portable::Selection::Chat {
                            id: conversation_id,
                        },
                        &store,
                        &directory,
                    )
                })
                .await
                .map_err(|e| e.to_string())?
                .value;
            return upload_file(
                &app,
                &host_id,
                transfer_id,
                payload.file,
                portable::Destination::Chat,
            )
            .await;
        }
        Request::PullChat {
            host_id,
            conversation_id,
            transfer_id,
        } => {
            let saved = connections::get(&app, None).await?;
            let (stage, hash) = fetch_payload(
                &app,
                &host_id,
                &directory,
                portable::Selection::Chat {
                    id: conversation_id,
                },
            )
            .await?;
            return db
                .write(move |db| {
                    portable::import_chat_file(
                        db,
                        transfer_id,
                        stage.seal(&hash)?,
                        &hash,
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
            let folder = crate::workspace_files::open(
                root.parent().ok_or("Private workspace unavailable.")?,
            )
            .map_err(|e| e.to_string())?;
            let file = crate::workspace_files::read(&folder, Path::new(&path))
                .map_err(|e| e.to_string())?;
            let name = Path::new(&path)
                .file_name()
                .and_then(|p| p.to_str())
                .ok_or("Invalid file name.")?
                .to_owned();
            return upload_file(
                &app,
                &host_id,
                Uuid::new_v4(),
                file,
                portable::Destination::File { project_id, name },
            )
            .await;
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
            let (decision, privacy_change) = db
                .write(move |db| {
                    let previous = db.privacy_revision()?;
                    let decision = portable::decide_asset(db, &id, accept, None, &store);
                    let revision = db.privacy_revision()?;
                    Ok((decision, (revision != previous).then_some(revision)))
                })
                .await
                .map_err(|e| e.to_string())?
                .value;
            if let Some(revision) = privacy_change {
                let _ = app.emit("privacy:revoked", json!({"revision":revision}));
            }
            decision.map_err(|e| e.to_string())?;
            if accept {
                let appearance = db
                    .read(|db| db.load_appearance_registry())
                    .await
                    .map_err(|e| e.to_string())?
                    .value;
                let _ = app.emit("appearance://changed", appearance);
            }
        }
        Request::Assets => {
            return db
                .read(portable::assets)
                .await
                .map(|r| json!(r.value))
                .map_err(|e| e.to_string())
        }
        Request::PullAsset { host_id, kind, id } => {
            let (stage, hash) = fetch_payload(
                &app,
                &host_id,
                &directory,
                portable::Selection::Asset {
                    asset_kind: kind,
                    id,
                },
            )
            .await?;
            return db
                .write(move |db| {
                    let asset =
                        serde_json::from_reader(std::io::BufReader::new(stage.seal(&hash)?))?;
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
            let payload = db
                .read(move |db| {
                    portable::export_payload(
                        db,
                        portable::Selection::Asset {
                            asset_kind: kind,
                            id,
                        },
                        &store,
                        &directory,
                    )
                })
                .await
                .map_err(|e| e.to_string())?
                .value;
            return upload_file(
                &app,
                &host_id,
                Uuid::new_v4(),
                payload.file,
                portable::Destination::Asset,
            )
            .await;
        }
    }
    Ok(Value::Null)
}
