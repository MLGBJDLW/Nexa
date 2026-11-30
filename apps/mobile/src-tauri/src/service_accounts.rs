use crate::{remote, RuntimeSlot, CONFIG_WRITE};
use nexa_core::service_credentials::{
    self as accounts, CredentialRequest, Offers, Review, ServiceAccount,
};
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, State};

async fn exchange(
    app: &AppHandle,
    host: &str,
    request: CredentialRequest,
) -> Result<Value, String> {
    remote::rpc(
        app,
        host,
        "sync.serviceCredentials".into(),
        Some(json!({"request":request})),
    )
    .await
}
#[tauri::command]
pub(crate) async fn mobile_service_accounts(
    app: AppHandle,
    runtime: State<'_, RuntimeSlot>,
    host_id: String,
    action: String,
    ids: Vec<String>,
) -> Result<Review, String> {
    if !remote::supports_model_sync(&app, &host_id).await? {
        return Err("Pair this device with connection sharing enabled".into());
    }
    let db = &runtime.get(&app).await?.db;
    let err = |e: nexa_core::error::CoreError| e.to_string();
    match action.as_str() {
        "list" => {}
        "offer" => {
            let selected =
                accounts::selected(&db.load_app_config().map_err(err)?, &ids).map_err(err)?;
            exchange(
                &app,
                &host_id,
                CredentialRequest::Offer { accounts: selected },
            )
            .await?;
        }
        "accept" => {
            let reply =
                exchange(&app, &host_id, CredentialRequest::Read { ids: ids.clone() }).await?;
            let records: Vec<ServiceAccount> =
                serde_json::from_value(reply).map_err(|_| "Invalid service account response")?;
            accounts::verify_received(&ids, &records).map_err(err)?;
            {
                let _writer = CONFIG_WRITE.lock().await;
                let _paired = remote::paired_guard(&app, &host_id).await?;
                db.import_service_accounts(&host_id, &ids, &records)
                    .map_err(err)?;
            }
            let slots: Vec<_> = records.iter().map(ServiceAccount::slot).collect();
            let _ = app.emit(
                "mobile:connections",
                json!({"changed":false,"serviceAccounts":slots}),
            );
            exchange(&app, &host_id, CredentialRequest::Dismiss { ids }).await?;
        }
        "dismiss" => {
            exchange(&app, &host_id, CredentialRequest::Dismiss { ids }).await?;
        }
        _ => return Err("Unknown credential review action".into()),
    }
    let offers: Offers =
        serde_json::from_value(exchange(&app, &host_id, CredentialRequest::List).await?)
            .map_err(|_| "Invalid service account response")?;
    Ok(Review {
        local: accounts::available(&db.load_app_config().map_err(err)?),
        offers,
    })
}
