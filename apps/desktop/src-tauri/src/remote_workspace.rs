use crate::commands::AppState;
use base64::{engine::general_purpose::STANDARD, Engine};
use nexa_core::{evidence::EvidenceRef, portable_workspace as portable};
use serde::Deserialize;
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager, State};
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(
    tag = "action",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum Request {
    ReadPart {
        path: String,
        offset: u64,
    },
    UploadPart {
        transfer_id: Uuid,
        project_id: String,
        name: String,
        offset: u64,
        data: String,
        finish_hash: Option<String>,
    },
    PreparePack {
        kind: String,
        id: String,
    },
    PackPage {
        id: String,
        after: i64,
    },
    Tree {
        source_id: String,
        relative_path: Option<String>,
    },
    Offers,
    Acknowledge {
        id: String,
    },
    Projects,
    Sources,
    Collections,
    Collection {
        id: String,
    },
    SaveEvidence {
        id: String,
        reference: EvidenceRef,
    },
    Search {
        query: String,
        #[serde(default)]
        source_ids: Vec<Uuid>,
        #[serde(default)]
        offset: u32,
    },
    ChatScope {
        conversation_id: String,
    },
    SetScope {
        conversation_id: String,
        source_ids: Vec<String>,
    },
    Move {
        conversation_id: String,
        project_id: Option<String>,
    },
    Pin {
        conversation_id: String,
        pinned: bool,
    },
    ExportChat {
        conversation_id: String,
    },
    ImportChat {
        transfer_id: Uuid,
        chat: portable::Transcript,
    },
    Assets,
    ExportAsset {
        kind: String,
        id: String,
    },
    OfferAsset {
        asset: portable::PortableAsset,
    },
}

pub(crate) struct Upload {
    transfer_id: Uuid,
    project_id: String,
    name: String,
    stage: portable::OriginalStage,
}

pub async fn execute(app: &AppHandle, owner: &str, request: Value) -> Result<Value, String> {
    let req: Request = serde_json::from_value(request).map_err(|e| e.to_string())?;
    let state = app.state::<AppState>();
    if let Request::UploadPart {
        transfer_id,
        project_id,
        name,
        offset,
        data,
        finish_hash,
    } = req
    {
        let owner = owner.to_owned();
        let remote = app.state::<crate::remote::RemoteState>();
        let transfers = remote.uploads.clone();
        let directory = app.path().app_cache_dir().map_err(|e| e.to_string())?;
        let db = state.db.clone();
        let scan = state.scan_lock.clone();
        return tokio::task::spawn_blocking(move || -> Result<Value, String> {
            let bytes = STANDARD
                .decode(data)
                .map_err(|_| "Invalid document data.")?;
            let finished = {
                let mut guard = transfers.lock().map_err(|e| e.to_string())?;
                if offset == 0 {
                    let project = db.get_project(&project_id).map_err(|e| e.to_string())?;
                    if project
                        .workspace_roots
                        .as_ref()
                        .and_then(|r| r.first())
                        .is_none()
                    {
                        return Err("Choose a project with a workspace folder.".into());
                    }
                    std::fs::create_dir_all(&directory).map_err(|e| e.to_string())?;
                    guard.insert(
                        owner.clone(),
                        Upload {
                            transfer_id,
                            project_id: project_id.clone(),
                            name: name.clone(),
                            stage: portable::OriginalStage::new(&directory)
                                .map_err(|e| e.to_string())?,
                        },
                    );
                }
                let upload = guard
                    .get_mut(&owner)
                    .filter(|u| {
                        u.transfer_id == transfer_id && u.project_id == project_id && u.name == name
                    })
                    .ok_or("Restart this file transfer.")?;
                upload
                    .stage
                    .append(offset, &bytes)
                    .map_err(|e| e.to_string())?;
                if finish_hash.is_some() {
                    guard.remove(&owner)
                } else {
                    None
                }
            };
            if let (Some(upload), Some(hash)) = (finished, finish_hash) {
                let _scan = scan.lock().unwrap_or_else(|e| e.into_inner());
                return portable::receive_project_stage(
                    &db,
                    &project_id,
                    &name,
                    upload.stage,
                    &hash,
                )
                .map(|p| json!(p))
                .map_err(|e| e.to_string());
            }
            Ok(Value::Null)
        })
        .await
        .map_err(|e| e.to_string())?;
    }
    let notify_pins = matches!(&req, Request::Pin { .. });
    let notify_assets = matches!(&req, Request::OfferAsset { .. });
    let read_only = matches!(
        &req,
        Request::ReadPart { .. }
            | Request::PackPage { .. }
            | Request::Tree { .. }
            | Request::Offers
            | Request::Projects
            | Request::Sources
            | Request::Collections
            | Request::Collection { .. }
            | Request::ExportChat { .. }
            | Request::Search { .. }
            | Request::ChatScope { .. }
            | Request::Assets
            | Request::ExportAsset { .. }
    );
    let owner = owner.to_owned();
    let store = asset_store(app)?;
    let operation = move |db: &nexa_core::db::Database| {
        use Request::*;
        Ok(match req {
            ReadPart { path, offset } => {
                let (file, _) = portable::open_paired_file(db, &path)?;
                portable::file_part(file, offset)?
            }
            PreparePack { kind, id } => json!(portable::offer_pack(db, &owner, &kind, &id)?),
            PackPage { id, after } => portable::pack_page(db, &owner, &id, after)?,
            Tree {
                source_id,
                relative_path,
            } => json!(nexa_core::source_tree::list_source_tree(
                db,
                &source_id,
                relative_path.as_deref(),
                Some(1),
                None
            )?),
            Offers => portable::offers(db, &owner)?,
            Acknowledge { id } => {
                portable::acknowledge_offer(db, &owner, &id)?;
                Value::Null
            }
            Projects => portable::projects(db)?,
            Sources => json!(db
                .list_sources()?
                .into_iter()
                .map(|s| json!({"id":s.id,"name":s.root_path}))
                .collect::<Vec<_>>()),
            Collections => json!(db.list_evidence_collections()?),
            Collection { id } => json!(db.get_evidence_collection(&id)?),
            SaveEvidence { id, reference } => {
                db.save_collection_evidence(&id, &reference)?;
                Value::Null
            }
            Search {
                query,
                source_ids,
                offset,
            } => {
                let filters = nexa_core::models::SearchFilters {
                    source_ids,
                    ..Default::default()
                };
                json!(nexa_core::search::search(
                    db,
                    &nexa_core::models::SearchQuery {
                        text: query,
                        filters,
                        offset,
                        limit: 20
                    }
                )?)
            }
            ChatScope { conversation_id } => {
                db.require_remote_conversation(&conversation_id)?;
                let pinned: bool = portable::is_pinned(db, &conversation_id)?;
                json!({"pinned":pinned,"linked":db.get_linked_sources(&conversation_id)?,"effective":db.get_effective_conversation_source_scope(&conversation_id)?,"projectId":db.get_conversation(&conversation_id)?.project_id})
            }
            SetScope {
                conversation_id,
                source_ids,
            } => {
                db.require_remote_conversation(&conversation_id)?;
                db.set_conversation_sources(&conversation_id, &source_ids)?;
                Value::Null
            }
            Move {
                conversation_id,
                project_id,
            } => {
                db.require_remote_conversation(&conversation_id)?;
                match project_id {
                    Some(id) => db.move_conversation_to_project(&conversation_id, &id)?,
                    None => db.remove_conversation_from_project(&conversation_id)?,
                }
                portable::projects(db)?
            }
            Pin {
                conversation_id,
                pinned,
            } => {
                db.require_remote_conversation(&conversation_id)?;
                json!(portable::pins(db, &[], Some((&conversation_id, pinned)))?)
            }
            ExportChat { conversation_id } => json!(portable::export_chat(db, &conversation_id)?),
            ImportChat { transfer_id, chat } => {
                let saved = db.get_default_agent_config()?.ok_or_else(|| {
                    portable::invalid("Configure a desktop model connection first.")
                })?;
                json!(portable::import_chat(
                    db,
                    transfer_id,
                    chat,
                    &saved.provider,
                    &saved.model,
                    &saved.id
                )?)
            }
            UploadPart { .. } => unreachable!("file transfer uses the ingestion worker"),
            Assets => json!(portable::assets(db)?),
            ExportAsset { kind, id } => json!(portable::export_asset(db, &kind, &id, &store)?),
            OfferAsset { asset } => json!(portable::offer_asset(db, &owner, asset)?),
        })
    };
    let result = if read_only {
        state.db_executor.read(operation).await
    } else {
        state.db_executor.write(operation).await
    }
    .map_err(|e| e.to_string())?;
    if notify_assets {
        let _ = app.emit("workspace:assets", ());
    }
    if notify_pins {
        let _ = app.emit("workspace:pins", ());
    }
    Ok(result.value)
}

fn asset_store(
    app: &AppHandle,
) -> Result<nexa_core::managed_assets::ManagedLocalAssetStore, String> {
    Ok(nexa_core::managed_assets::ManagedLocalAssetStore::new(
        app.path().app_cache_dir().map_err(|e| e.to_string())?,
        app.path().app_data_dir().map_err(|e| e.to_string())?,
    ))
}
#[tauri::command]
pub async fn workspace_send_pack(
    app: AppHandle,
    state: State<'_, AppState>,
    device_id: String,
    kind: String,
    id: String,
) -> Result<(), String> {
    let server = app.state::<crate::remote::RemoteState>().server()?;
    if !server.devices().iter().any(|d| {
        d.id == device_id
            && d.capabilities
                .iter()
                .any(|cap| cap == nexa_remote::WORKSPACE_CAPABILITY)
    }) {
        return Err("Choose a workspace-enabled paired device.".into());
    }
    let device = device_id.clone();
    state
        .db_executor
        .write(move |db| portable::offer_pack(db, &device, &kind, &id))
        .await
        .map_err(|e| e.to_string())?;
    server.publish(Some(&device_id), "workspace:offers", json!({}));
    Ok(())
}
#[tauri::command]
pub async fn workspace_pins(
    state: State<'_, AppState>,
    legacy: Option<Vec<String>>,
    id: Option<String>,
    pinned: Option<bool>,
) -> Result<Vec<String>, String> {
    state
        .db_executor
        .write(move |db| portable::pins(db, &legacy.unwrap_or_default(), id.as_deref().zip(pinned)))
        .await
        .map(|r| r.value)
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn workspace_asset_inbox(
    app: AppHandle,
    state: State<'_, AppState>,
    id: Option<String>,
    accept: Option<bool>,
) -> Result<Vec<Value>, String> {
    let layout = state.user_extensions.clone();
    let store = asset_store(&app)?;
    state
        .db_executor
        .write(move |db| {
            if let (Some(id), Some(accept)) = (id, accept) {
                portable::decide_asset(db, &id, accept, Some(&layout), &store)?;
            }
            portable::pending_assets(db)
        })
        .await
        .map(|r| r.value)
        .map_err(|e| e.to_string())
}
