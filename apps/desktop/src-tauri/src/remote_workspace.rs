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
    FleetCandidates {
        conversation_id: String,
    },
    FleetRuns {
        conversation_id: String,
    },
    FleetWorktrees {
        conversation_id: String,
    },
    FleetDiff {
        conversation_id: String,
        id: Uuid,
    },
    ExportPayload {
        selection: portable::Selection,
    },
    ReadPart {
        ticket: Uuid,
        offset: u64,
    },
    ReleasePayload {
        ticket: Uuid,
    },
    UploadPart {
        transfer_id: Uuid,
        destination: portable::Destination,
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
    FieldOrders,
    FieldPacket {
        id: Uuid,
    },
    FieldAnswer {
        id: Uuid,
        answer: nexa_core::field_orders::Answer,
    },
    Acknowledge {
        id: String,
    },
    Projects,
    Sources,
    Collections,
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
    Assets,
}

pub(crate) struct Upload {
    transfer_id: Uuid,
    destination: portable::Destination,
    stage: portable::OriginalStage,
}
pub(crate) struct Download {
    ticket: Uuid,
    payload: portable::ExportedPayload,
}

pub async fn execute(app: &AppHandle, owner: &str, request: Value) -> Result<Value, String> {
    let req: Request = serde_json::from_value(request).map_err(|e| e.to_string())?;
    let state = app.state::<AppState>();
    let transfers = app.state::<crate::remote::RemoteState>();
    let downloads = transfers.downloads.clone();
    let owner = owner.to_owned();
    match req {
        Request::ExportPayload { selection } => {
            let directory = app.path().app_cache_dir().map_err(|e| e.to_string())?;
            let store = asset_store(app)?;
            let payload = state
                .db_executor
                .read(move |db| {
                    std::fs::create_dir_all(&directory)?;
                    portable::export_payload(db, selection, &store, &directory)
                })
                .await
                .map_err(|e| e.to_string())?
                .value;
            let ticket = Uuid::new_v4();
            let reply = json!({"ticket":ticket,"hash":payload.hash});
            downloads
                .lock()
                .map_err(|e| e.to_string())?
                .insert(owner, Download { ticket, payload });
            return Ok(reply);
        }
        Request::ReadPart { ticket, offset } => {
            return tokio::task::spawn_blocking(move || {
                let downloads = downloads.lock().map_err(|e| e.to_string())?;
                let selected = downloads
                    .get(&owner)
                    .filter(|d| d.ticket == ticket)
                    .ok_or("Transfer is no longer available.")?;
                let file = selected
                    .payload
                    .file
                    .try_clone()
                    .map_err(|e| e.to_string())?;
                portable::file_part(file, offset).map_err(|e| e.to_string())
            })
            .await
            .map_err(|e| e.to_string())?
        }
        Request::ReleasePayload { ticket } => {
            let mut downloads = downloads.lock().map_err(|e| e.to_string())?;
            if downloads.get(&owner).is_some_and(|d| d.ticket == ticket) {
                downloads.remove(&owner);
            }
            return Ok(Value::Null);
        }
        Request::UploadPart {
            transfer_id,
            destination,
            offset,
            data,
            finish_hash,
        } => {
            let uploads = transfers.uploads.clone();
            let directory = app.path().app_cache_dir().map_err(|e| e.to_string())?;
            let db = state.db.clone();
            let scan = state.scan_lock.clone();
            let notify =
                matches!(destination, portable::Destination::Asset) && finish_hash.is_some();
            let result = tokio::task::spawn_blocking(move || -> Result<Value, String> {
                let bytes = STANDARD
                    .decode(data)
                    .map_err(|_| "Invalid transfer data.")?;
                let finished = {
                    let mut uploads = uploads.lock().map_err(|e| e.to_string())?;
                    if offset == 0 {
                        std::fs::create_dir_all(&directory).map_err(|e| e.to_string())?;
                        if let portable::Destination::File { project_id, .. } = &destination {
                            if db
                                .get_project(project_id)
                                .map_err(|e| e.to_string())?
                                .workspace_roots
                                .as_ref()
                                .and_then(|r| r.first())
                                .is_none()
                            {
                                return Err("Choose a project with a workspace folder.".into());
                            }
                        }
                        uploads.insert(
                            owner.clone(),
                            Upload {
                                transfer_id,
                                destination,
                                stage: portable::OriginalStage::new(&directory)
                                    .map_err(|e| e.to_string())?,
                            },
                        );
                    } else if !uploads.get(&owner).is_some_and(|u| {
                        u.transfer_id == transfer_id && u.destination == destination
                    }) {
                        return Err("Restart this transfer.".into());
                    }
                    let upload = uploads.get_mut(&owner).ok_or("Restart this transfer.")?;
                    upload
                        .stage
                        .append(offset, &bytes)
                        .map_err(|e| e.to_string())?;
                    if finish_hash.is_some() {
                        uploads.remove(&owner)
                    } else {
                        None
                    }
                };
                let (Some(upload), Some(hash)) = (finished, finish_hash) else {
                    return Ok(Value::Null);
                };
                match upload.destination {
                    portable::Destination::File { project_id, name } => {
                        let _scan = scan.lock().unwrap_or_else(|e| e.into_inner());
                        portable::receive_project_stage(
                            &db,
                            &project_id,
                            &name,
                            upload.stage,
                            &hash,
                        )
                        .map(|p| json!(p))
                        .map_err(|e| e.to_string())
                    }
                    portable::Destination::Chat => {
                        let saved = db
                            .get_default_agent_config()
                            .map_err(|e| e.to_string())?
                            .ok_or("Configure a desktop model connection first.")?;
                        let file = upload.stage.seal(&hash).map_err(|e| e.to_string())?;
                        portable::import_chat_file(
                            &db,
                            transfer_id,
                            file,
                            &hash,
                            &saved.provider,
                            &saved.model,
                            &saved.id,
                        )
                        .map(|id| json!(id))
                        .map_err(|e| e.to_string())
                    }
                    portable::Destination::Asset => {
                        let file = upload.stage.seal(&hash).map_err(|e| e.to_string())?;
                        let asset = serde_json::from_reader(std::io::BufReader::new(file))
                            .map_err(|e| e.to_string())?;
                        portable::offer_asset(&db, &owner, asset)
                            .map(|id| json!(id))
                            .map_err(|e| e.to_string())
                    }
                }
            })
            .await
            .map_err(|e| e.to_string())??;
            if notify {
                let _ = app.emit("workspace:assets", ());
            }
            return Ok(result);
        }
        _ => (),
    }
    let notify_pins = matches!(&req, Request::Pin { .. });
    let read_only = matches!(
        &req,
        Request::PackPage { .. }
            | Request::Tree { .. }
            | Request::Offers
            | Request::FieldOrders
            | Request::FieldPacket { .. }
            | Request::Projects
            | Request::Sources
            | Request::Collections
            | Request::Search { .. }
            | Request::ChatScope { .. }
            | Request::FleetCandidates { .. }
            | Request::FleetRuns { .. }
            | Request::FleetWorktrees { .. }
            | Request::FleetDiff { .. }
            | Request::Assets
    );
    let operation = move |db: &nexa_core::db::Database| {
        use Request::*;
        Ok(match req {
            FleetCandidates { conversation_id } => {
                nexa_core::workspace::worker::paired::list(db, &conversation_id)?
            }
            FleetRuns { conversation_id } => db.remote_fleet(&conversation_id, true)?,
            FleetWorktrees { conversation_id } => {
                nexa_core::workspace::worker::paired::worktrees(db, &conversation_id)?
            }
            FleetDiff {
                conversation_id,
                id,
            } => nexa_core::workspace::worker::paired::preview(db, &conversation_id, id)?,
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
            FieldOrders => json!(nexa_core::field_orders::list(db, &owner, true)?),
            FieldPacket { id } => nexa_core::field_orders::packet(db, &owner, id)?,
            FieldAnswer { id, answer } => {
                nexa_core::field_orders::respond(db, &owner, id, &answer)?
            }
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
                portable::search_workspace(
                    db,
                    nexa_core::models::SearchQuery {
                        text: query,
                        filters,
                        offset,
                        limit: 20,
                    },
                )?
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
            ExportPayload { .. } | ReadPart { .. } | ReleasePayload { .. } | UploadPart { .. } => {
                unreachable!("handled transfer")
            }
            Assets => json!(portable::assets(db)?),
        })
    };
    let result = if read_only {
        state.db_executor.read(operation).await
    } else {
        state.db_executor.write(operation).await
    }
    .map_err(|e| e.to_string())?;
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
    let (pending, appearance) = state
        .db_executor
        .write(move |db| {
            if let (Some(id), Some(accept)) = (id, accept) {
                portable::decide_asset(db, &id, accept, Some(&layout), &store)?;
            }
            let appearance = if accept == Some(true) {
                Some(db.load_appearance_registry()?)
            } else {
                None
            };
            Ok((portable::pending_assets(db)?, appearance))
        })
        .await
        .map(|r| r.value)
        .map_err(|e| e.to_string())?;
    if let Some(appearance) = appearance {
        let _ = app.emit("appearance://changed", appearance);
    }
    Ok(pending)
}
