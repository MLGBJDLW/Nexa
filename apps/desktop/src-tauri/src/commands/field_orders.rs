use super::*;
use nexa_core::field_orders::{self as orders, Packet};
use serde::Deserialize;
use serde_json::{json, Value};
use tauri_plugin_dialog::DialogExt;
use uuid::Uuid;

#[tauri::command]
pub async fn save_handoff_lesson_cmd(app: AppHandle, content: String) -> Result<(), String> {
    use std::io::Write;
    if content.len() > 128 * 1024
        || !matches!(
            serde_json::from_str::<Value>(&content)
                .ok()
                .and_then(|v| v.get("version")?.as_u64()),
            Some(1 | 2)
        )
    {
        return Err("Invalid practice file.".into());
    }
    tokio::task::spawn_blocking(move || {
        let Some(file) = app
            .dialog()
            .file()
            .add_filter("JSON", &["json"])
            .set_file_name("Handoff.nexa-practice.json")
            .blocking_save_file()
        else {
            return Ok(());
        };
        let path = file.into_path().map_err(|e| e.to_string())?;
        if !path
            .extension()
            .is_some_and(|x| x.eq_ignore_ascii_case("json"))
        {
            return Err("Choose a JSON file.".into());
        }
        let mut temp = tempfile::NamedTempFile::new_in(path.parent().ok_or("Invalid directory.")?)
            .map_err(|e| e.to_string())?;
        temp.write_all(content.as_bytes())
            .map_err(|e| e.to_string())?;
        temp.persist(path).map_err(|e| e.to_string())?;
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[derive(Deserialize)]
#[serde(
    tag = "action",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum FieldRequest {
    Inspect {
        sheet: Option<String>,
    },
    Gaps {
        sheet: String,
        key_column: String,
        field_column: String,
    },
    Send {
        id: Uuid,
        sheet: String,
        key_column: String,
        field_column: String,
        device_id: String,
        #[serde(default)]
        require_photo: bool,
        keys: Vec<String>,
    },
    List,
    Photo {
        id: Uuid,
        key: String,
    },
    Review {
        id: Uuid,
    },
    Export {
        id: Uuid,
        keys: Vec<String>,
        workbook_hash: String,
    },
}

#[tauri::command]
pub async fn field_workbook_cmd(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    path: String,
    request: FieldRequest,
) -> Result<Value, String> {
    let db = state.db.clone();
    let source = tokio::task::spawn_blocking(move || {
        super::preview::resolve_local_file(&db, &path).map(|f| f.canonical)
    })
    .await
    .map_err(|e| e.to_string())??;
    if !source
        .extension()
        .is_some_and(|x| x.eq_ignore_ascii_case("xlsx"))
    {
        return Err("Choose an XLSX workbook.".into());
    }
    let source = source.to_string_lossy().to_string();
    let data = app.path().app_data_dir().map_err(|e| e.to_string())?;
    let run = |mut input: Value| {
        input["source"] = json!(source);
        nexa_core::office_runtime::field_workbook(&data, input)
    };
    match request {
        FieldRequest::Photo { id, key } => orders::photo(&state.db, &source, id, &key)
            .map(|photo| json!(photo))
            .map_err(|e| e.to_string()),
        FieldRequest::List => orders::list(&state.db, &source, false)
            .map(|items| json!(items))
            .map_err(|e| e.to_string()),
        FieldRequest::Inspect { sheet } => run(json!({"action":"inspect","sheet":sheet}))
            .await
            .map_err(|e| e.to_string()),
        FieldRequest::Gaps {
            sheet,
            key_column,
            field_column,
        } => {
            let request = json!({"action":"gaps", "sheet":sheet,
                "keyColumn":key_column, "fieldColumn":field_column});
            run(request).await.map_err(|e| e.to_string())
        }
        FieldRequest::Send {
            id,
            sheet,
            key_column,
            field_column,
            device_id,
            require_photo,
            keys,
        } => {
            let server = app.state::<crate::remote::RemoteState>().server()?;
            let paired = server.devices().iter().any(|device| {
                device.id == device_id
                    && device
                        .capabilities
                        .iter()
                        .any(|capability| capability == nexa_remote::WORKSPACE_CAPABILITY)
            });
            if !paired {
                return Err("Choose a workspace-enabled paired phone.".into());
            }
            let request = json!({"action":"gaps","sheet":sheet,
                "keyColumn":key_column,"fieldColumn":field_column});
            let gaps = run(request).await.map_err(|e| e.to_string())?;
            let current: Vec<String> =
                serde_json::from_value(gaps["keys"].clone()).map_err(|e| e.to_string())?;
            if keys.is_empty()
                || keys.len() != keys.iter().collect::<HashSet<_>>().len()
                || keys.iter().any(|k| !current.contains(k))
            {
                return Err("Worksheet records changed. Preview the work order again.".into());
            }
            let title = Path::new(&source)
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            let packet = Packet {
                id,
                title,
                sheet,
                key_column,
                field_column,
                keys,
                require_photo,
            };
            orders::offer(&state.db, &device_id, &source, &packet).map_err(|e| e.to_string())?;
            server.publish(Some(&device_id), "workspace:offers", json!({}));
            Ok(json!(packet.id))
        }
        FieldRequest::Review { id } => {
            let (packet, answers) =
                orders::answers(&state.db, &source, id).map_err(|e| e.to_string())?;
            let cells: Vec<_> = answers
                .iter()
                .map(|answer| json!({"key":answer.key,"value":answer.value}))
                .collect();
            let request = json!({"action":"review","sheet":packet.sheet,
                "keyColumn":packet.key_column,"fieldColumn":packet.field_column,"answers":cells});
            let checked = run(request).await.map_err(|e| e.to_string())?;
            Ok(
                json!({"answers":answers,"rows":checked["review"],"workbookHash":checked["workbookHash"]}),
            )
        }
        FieldRequest::Export {
            id,
            keys,
            workbook_hash,
        } => {
            if workbook_hash.len() != 64 || !workbook_hash.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err("FIELD_WORKBOOK_CHANGED".into());
            }
            let (packet, answers) =
                orders::answers(&state.db, &source, id).map_err(|e| e.to_string())?;
            let selected: Vec<_> = answers
                .iter()
                .filter(|answer| !answer.unresolved && keys.contains(&answer.key))
                .map(|answer| json!({"key":answer.key,"value":answer.value}))
                .collect();
            if selected.is_empty() || selected.len() != keys.len() {
                return Err("Review the selected answers again.".into());
            }
            let destination = tokio::task::spawn_blocking(move || {
                app.dialog()
                    .file()
                    .add_filter("Excel", &["xlsx"])
                    .set_file_name("Field-review-draft.xlsx")
                    .blocking_save_file()
            })
            .await
            .map_err(|e| e.to_string())?;
            let Some(destination) = destination else {
                return Ok(Value::Null);
            };
            let path = destination.into_path().map_err(|e| e.to_string())?;
            if path.exists()
                || !path
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("xlsx"))
            {
                return Err("Choose a new .xlsx filename for the reviewed draft.".into());
            }
            let directory = path.parent().ok_or("Invalid draft directory.")?;
            let temp = tempfile::NamedTempFile::new_in(directory)
                .map_err(|e| e.to_string())?
                .into_temp_path();
            let request = json!({"action":"export","sheet":packet.sheet,
                "keyColumn":packet.key_column,"fieldColumn":packet.field_column,
                "answers":selected,"workbookHash":workbook_hash,"output":temp.to_path_buf()});
            run(request).await.map_err(|e| e.to_string())?;
            temp.persist_noclobber(&path).map_err(|e| e.to_string())?;
            Ok(json!(path))
        }
    }
}
