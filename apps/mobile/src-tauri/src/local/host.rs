use super::*;
use nexa_core::connection_sync::SharedModelConnection;
use std::sync::RwLock;

// A JobService may initialize the executor before Android creates an Activity.
// Attach the UI later without replacing its live outbox or recovering it twice.
static UI: RwLock<Option<AppHandle>> = RwLock::new(None);

pub(crate) fn bind_ui(app: AppHandle) {
    *UI.write().unwrap_or_else(|e| e.into_inner()) = Some(app);
}

pub(super) fn ui() -> Option<AppHandle> {
    UI.read().unwrap_or_else(|e| e.into_inner()).clone()
}

pub(crate) enum RunHost {
    Foreground(AppHandle),
    #[cfg(target_os = "android")]
    Worker {
        connection: Option<Box<SharedModelConnection>>,
        web_keys: Arc<crate::job_bridge::WorkerAccounts>,
        cancel: CancellationToken,
        finished: oneshot::Sender<Value>,
    },
}

impl RunHost {
    pub(super) fn app(&self) -> Option<&AppHandle> {
        match self {
            Self::Foreground(app) => Some(app),
            #[cfg(target_os = "android")]
            Self::Worker { .. } => None,
        }
    }

    pub(super) async fn connection(
        &self,
        id: Option<&str>,
    ) -> Result<SharedModelConnection, String> {
        match self {
            Self::Foreground(app) => connections::get(app, id).await,
            #[cfg(target_os = "android")]
            Self::Worker {
                connection,
                web_keys,
                ..
            } => {
                if let Some(id) = id {
                    let accounts = web_keys.clone();
                    let id = id.to_owned();
                    return tokio::task::spawn_blocking(move || {
                        accounts.read_account(&id).filter(|record| record.id == id)
                    })
                    .await
                    .map_err(err)?
                    .ok_or_else(|| {
                        "The scheduled conversation's connection is unavailable.".into()
                    });
                }
                connection
                    .as_deref()
                    .cloned()
                    .ok_or_else(|| "Configure a model connection on this phone.".into())
            }
        }
    }

    pub(super) fn web_account_keys(
        &self,
    ) -> Arc<dyn nexa_core::web_search::providers::deepseek::AccountKeys> {
        match self {
            Self::Foreground(app) => Arc::new(crate::web_settings::PhoneAccounts(app.clone())),
            #[cfg(target_os = "android")]
            Self::Worker { web_keys, .. } => web_keys.clone(),
        }
    }

    pub(super) fn cancel_token(&self) -> CancellationToken {
        match self {
            Self::Foreground(_) => CancellationToken::new(),
            #[cfg(target_os = "android")]
            Self::Worker { cancel, .. } => cancel.clone(),
        }
    }

    pub(super) fn check_worker(&self) -> Result<(), String> {
        #[cfg(target_os = "android")]
        if let Self::Worker { cancel, .. } = self {
            if cancel.is_cancelled() {
                return Err("Phone job was stopped.".into());
            }
        }
        Ok(())
    }

    // Only interactive tasks own the Activity's notification and Stop channel.
    pub(super) async fn begin(
        &self,
        token: &CancellationToken,
        first_foreground: bool,
        control_session: &str,
    ) -> Result<Option<u32>, String> {
        if token.is_cancelled() {
            return Err("Phone job was stopped.".into());
        }
        let Some(app) = self.app() else {
            return Ok(None);
        };
        let stopped = token.clone();
        let control_session = control_session.to_owned();
        let channel = tauri::ipc::Channel::<Value>::new(move |input| {
            // An explicit Stop all has no scope. Dismissing the phone-control
            // notification only cancels the turn that owns the screen.
            if input.deserialize::<Value>().is_ok_and(|event| {
                event
                    .get("controlSession")
                    .is_none_or(|id| id == &control_session)
            }) {
                stopped.cancel();
            }
            Ok(())
        });
        platform::call(
            app,
            "registerListener",
            json!({"event":"taskStop","handler":channel}),
        )
        .await?;
        if !first_foreground {
            return Ok(Some(channel.id()));
        }
        if let Err(error) = platform::call(app, "taskService", json!({"active":true})).await {
            let _ = platform::call(
                app,
                "removeListener",
                json!({"event":"taskStop","channelId":channel.id()}),
            )
            .await;
            return Err(error);
        }
        Ok(Some(channel.id()))
    }

    pub(super) async fn end(&self, channel: Option<u32>, last_foreground: bool) {
        if let (Some(app), Some(id)) = (self.app(), channel) {
            if last_foreground {
                let _ = platform::call(app, "taskService", json!({"active":false})).await;
            }
            let _ = platform::call(
                app,
                "removeListener",
                json!({"event":"taskStop","channelId":id}),
            )
            .await;
        }
    }

    pub(super) async fn finish(self, result: Value) {
        match self {
            Self::Foreground(app) => {
                let _ = platform::call(&app, "taskResult", result).await;
            }
            #[cfg(target_os = "android")]
            Self::Worker { finished, .. } => {
                let _ = finished.send(result);
            }
        }
    }
}
