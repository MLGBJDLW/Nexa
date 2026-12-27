//! One user-started Nexa Mode microphone lease. The Android service owns
//! recording. No call audio enters the meeting journal or a WebView timer.
use crate::{live, platform, remote, speech::SpeechRuntime};
use base64::{engine::general_purpose::STANDARD, Engine};
use nexa_core::live_analysis::{validate_pcm, LiveSessionManager, MAX_AUDIO_BYTES};
use serde_json::{json, Value};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::Duration,
};
use tauri::{
    ipc::{Channel, JavaScriptChannelId},
    AppHandle, Manager, Webview,
};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

static CALLS: Mutex<Calls> = Mutex::new(Calls {
    current: None,
    opening: None,
});
const INTERRUPTED: &str = "speech_interrupted";

struct Calls {
    current: Option<Arc<Call>>,
    opening: Option<Arc<Call>>,
}

impl Calls {
    fn reserve(&mut self, call: &Arc<Call>) -> Result<Option<CancellationToken>, String> {
        if self.opening.is_some() {
            return Err("speech_busy".into());
        }
        if let Some(old) = &self.current {
            if !old.stop.is_cancelled()
                || old.id == call.id
                || (call.realtime.is_some() && old.realtime == call.realtime)
            {
                return Err("speech_busy".into());
            }
            // The replacement is cancellable even while waiting for the
            // previous Android recorder and realtime connection to close.
            self.opening = Some(call.clone());
            return Ok(Some(old.closed.clone()));
        }
        self.current = Some(call.clone());
        Ok(None)
    }

    fn remove(&mut self, call: &Arc<Call>) {
        for slot in [&mut self.current, &mut self.opening] {
            if slot.as_ref().is_some_and(|owner| Arc::ptr_eq(call, owner)) {
                *slot = None;
            }
        }
    }
}

#[derive(Default)]
struct Call {
    id: Uuid,
    realtime: Option<String>,
    ready: AtomicBool,
    muted: AtomicBool,
    stop: CancellationToken,
    closed: CancellationToken,
    // Serialize delivery and mute so a previously drained packet cannot
    // cross the acknowledgement of either mute or resume.
    audio: tokio::sync::Mutex<()>,
}

fn current(id: Uuid) -> Option<Arc<Call>> {
    let slots = CALLS.lock().unwrap_or_else(|p| p.into_inner());
    slots
        .current
        .iter()
        .chain(&slots.opening)
        .find(|call| call.id == id)
        .cloned()
}

pub(crate) fn owns_realtime(session: &str) -> bool {
    let slots = CALLS.lock().unwrap_or_else(|p| p.into_inner());
    slots
        .current
        .iter()
        .chain(&slots.opening)
        .any(|call| call.realtime.as_deref() == Some(session))
}

pub(crate) fn speech_token(id: Uuid, input: bool) -> Result<CancellationToken, String> {
    current(id)
        .filter(|call| {
            call.active()
                && (!input || (call.realtime.is_none() && !call.muted.load(Ordering::Acquire)))
        })
        .map(|call| call.stop.child_token())
        .ok_or_else(|| INTERRUPTED.to_owned())
}

impl Call {
    async fn after_close(self: &Arc<Self>, closed: CancellationToken) -> Result<(), String> {
        tokio::select! {
            _ = self.stop.cancelled() => return Err(INTERRUPTED.into()),
            result = tokio::time::timeout(Duration::from_secs(12),closed.cancelled()) =>
                result.map_err(|_| "speech_busy")?,
        }
        let mut slots = CALLS.lock().unwrap_or_else(|p| p.into_inner());
        if self.stop.is_cancelled()
            || slots.current.is_some()
            || !slots
                .opening
                .as_ref()
                .is_some_and(|call| Arc::ptr_eq(call, self))
        {
            return Err(INTERRUPTED.into());
        }
        slots.current = slots.opening.take();
        Ok(())
    }
    fn active(&self) -> bool {
        self.ready.load(Ordering::Acquire) && !self.stop.is_cancelled()
    }

    fn status(&self) -> Value {
        json!({"id": self.id, "active":self.active(), "muted": self.muted.load(Ordering::Acquire)})
    }

    async fn native(
        &self,
        app: &AppHandle,
        action: &str,
        mut args: Value,
    ) -> Result<Value, String> {
        args["id"] = json!(self.id);
        args["action"] = json!(action);
        let reply = tokio::time::timeout(
            Duration::from_secs(8),
            platform::call(app, "voiceCall", args),
        )
        .await
        .map_err(|_| "speech_timeout")??;
        if reply["id"] != self.id.to_string() {
            return Err(INTERRUPTED.into());
        }
        if matches!(action, "status" | "read")
            && reply["stopped"] == true
            && reply["error"].is_null()
        {
            // Stop in the Android notification can arrive between samples.
            // Revoke this owner before acknowledging any final transcript.
            self.stop.cancel();
        } else if action != "stop" && reply["stopped"] != false {
            return Err(reply["error"].as_str().unwrap_or(INTERRUPTED).to_owned());
        }
        Ok(reply)
    }

    async fn verify(&self, app: &AppHandle) -> Value {
        let _guard = self.audio.lock().await;
        if self.active()
            && !self
                .native(app, "status", json!({}))
                .await
                .is_ok_and(|reply| {
                    reply["stopped"] == false
                        && reply["muted"] == self.muted.load(Ordering::Acquire)
                })
        {
            self.stop.cancel();
        }
        self.status()
    }

    async fn mute(&self, app: &AppHandle, muted: bool) -> Result<Value, String> {
        let _guard = self.audio.lock().await;
        if !self.active() {
            return Err(INTERRUPTED.into());
        }
        if let Some(session) = &self.realtime {
            app.state::<LiveSessionManager>()
                .interrupt_voice_input(live::OWNER, session)?;
        }
        let reply = self.native(app, "mute", json!({"muted":muted})).await?;
        if reply["muted"] != muted || !self.active() {
            return Err(INTERRUPTED.into());
        }
        self.muted.store(muted, Ordering::Release);
        Ok(self.status())
    }

    async fn pump(&self, app: &AppHandle) -> Result<(), String> {
        let manager = app.state::<LiveSessionManager>();
        loop {
            let pause = {
                let _guard = self.audio.lock().await;
                let packet = self.native(app, "read", json!({})).await?;
                if !self.active() {
                    return Ok(());
                }
                if let Some(session) = &self.realtime {
                    live::voice_call_rate(&manager, session)?;
                    let data = packet["pcm"].as_str().unwrap_or_default();
                    if self.muted.load(Ordering::Acquire) || packet["muted"] == true {
                        manager.keep_alive(live::OWNER, session)?;
                        200
                    } else if data.is_empty() {
                        40
                    } else {
                        if data.len() > MAX_AUDIO_BYTES.div_ceil(3) * 4 {
                            return Err(INTERRUPTED.into());
                        }
                        let pcm = STANDARD.decode(data).map_err(|_| INTERRUPTED)?;
                        validate_pcm(&pcm)?;
                        manager.audio(live::OWNER, session, pcm)?;
                        0
                    }
                } else {
                    // System recognition or cloud dictation owns AudioRecord.
                    // Keep the native lease alive without opening a second mic.
                    300
                }
            };
            if pause > 0 {
                tokio::time::sleep(Duration::from_millis(pause)).await;
            }
        }
    }

    async fn run(
        &self,
        app: &AppHandle,
        rate: u32,
        lease: Option<remote::VoiceLease>,
        ready: tokio::sync::oneshot::Sender<Value>,
    ) -> Result<(), String> {
        let disconnected = async {
            match &lease {
                Some(owner) => owner.cancelled().await,
                None => std::future::pending::<()>().await,
            }
        };
        tokio::select! {
            biased;
            _ = self.stop.cancelled() => Ok(()),
            _ = disconnected => Err(INTERRUPTED.into()),
            result = async {
                let status = self.native(app,"start",json!({"sampleRate":rate,"nativePcm":self.realtime.is_some()})).await?;
                if status["foregroundOnly"] != false || status["sampleRate"] != rate || self.stop.is_cancelled() {
                    return Err(INTERRUPTED.into());
                }
                self.ready.store(true,Ordering::Release);
                ready.send(self.status()).map_err(|_| INTERRUPTED)?;
                self.pump(app).await
            } => result,
        }
    }
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub(crate) async fn mobile_voice_call(
    app: AppHandle,
    webview: Webview,
    action: String,
    id: Uuid,
    session_id: Option<String>,
    host_id: Option<String>,
    connection_id: Option<String>,
    updates: Option<JavaScriptChannelId>,
    muted: Option<bool>,
) -> Result<Value, String> {
    if action != "start" {
        let Some(call) = current(id) else {
            return Ok(json!({"id":id, "active":false}));
        };
        return match action.as_str() {
            "stop" => {
                call.stop.cancel();
                let _ = tokio::time::timeout(Duration::from_secs(4), call.closed.cancelled()).await;
                Ok(call.status())
            }
            "mute" => {
                let result = call.mute(&app, muted.ok_or(INTERRUPTED)?).await;
                if result.is_err() {
                    call.stop.cancel();
                }
                result
            }
            "status" => Ok(call.verify(&app).await),
            _ => Err(INTERRUPTED.into()),
        };
    }
    let updates: Channel<Value> = updates.ok_or(INTERRUPTED)?.channel_on(webview);
    let rate = if let Some(session) = &session_id {
        live::voice_call_rate(&app.state::<LiveSessionManager>(), session)?
    } else {
        16_000
    };
    let call = Arc::new(Call {
        id,
        realtime: session_id,
        ..Default::default()
    });
    let closing = CALLS
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .reserve(&call)?;
    let (send, rx) = tokio::sync::oneshot::channel();
    let (failed, failure) = tokio::sync::oneshot::channel();
    tokio::spawn(async move {
        let result = async {
            if let Some(closed) = closing {
                call.after_close(closed).await?;
            }
            let lease = app
                .state::<Arc<remote::RemoteHosts>>()
                .voice_lease(host_id.as_deref(), connection_id.as_deref())
                .await?;
            call.run(&app, rate, lease, send).await
        }
        .await;
        call.stop.cancel();
        if let Some(session) = &call.realtime {
            let _ = app
                .state::<LiveSessionManager>()
                .interrupt_voice_input(live::OWNER, session);
        }
        let _ = call.native(&app, "stop", json!({})).await;
        if call.ready.load(Ordering::Acquire) {
            let _ = app.state::<SpeechRuntime>().stop_output(&app).await;
        }
        let mut status = call.status();
        if let Err(error) = result {
            status["error"] = json!(&error);
            let _ = failed.send(error);
        }
        if call.ready.load(Ordering::Acquire) {
            let _ = updates.send(status);
        }
        if let Some(session) = &call.realtime {
            let _ = app
                .state::<LiveSessionManager>()
                .stop(live::OWNER, session)
                .await;
        }
        CALLS
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(&call);
        call.closed.cancel();
    });
    match rx.await {
        Ok(status) => Ok(status),
        Err(_) => Err(failure.await.unwrap_or_else(|_| INTERRUPTED.to_owned())),
    }
}

#[test]
fn restarting_waits_for_the_stopped_call_and_cannot_displace_another_owner() {
    let call = || {
        Arc::new(Call {
            id: Uuid::new_v4(),
            ..Default::default()
        })
    };
    let (first, next, other) = (call(), call(), call());
    let mut slots = Calls {
        current: None,
        opening: None,
    };
    assert!(slots.reserve(&first).unwrap().is_none());
    assert!(slots.reserve(&next).is_err());
    first.stop.cancel();
    let closing = slots.reserve(&next).unwrap().unwrap();
    assert!(!closing.is_cancelled());
    assert!(slots.reserve(&other).is_err());
    slots.remove(&first);
    first.closed.cancel();
    assert!(closing.is_cancelled());
    assert!(slots.reserve(&other).is_err());
    next.stop.cancel();
    slots.remove(&next);
    assert!(slots.reserve(&other).unwrap().is_none());
}
