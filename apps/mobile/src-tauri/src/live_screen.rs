//! The phone's projection is held exclusively by one local observation.
//! WebView suspension does not turn screen sharing into a backlog of IPC
//! messages. Neither unencoded pixels nor projection grants enter JavaScript.
use super::{Start, OWNER};
use nexa_core::live_analysis::{LivePhase, LiveSessionManager};
use serde_json::json;
use std::time::Duration;
use tauri::AppHandle;
use tokio::time::{sleep, timeout, Instant};

pub(super) fn interval(request: &Start) -> Result<Duration, String> {
    if !cfg!(target_os = "android")
        || !request.images
        || request.microphone
        || request.voice_conversation
        || request.conversation_id.is_some()
        || request.chat_tools
        || request.asr.is_some()
        || request.meeting.is_some()
        || !(1..=30).contains(&request.interval_seconds)
    {
        return Err(
            "Choose a phone screen observation without microphone, meeting or chat tools.".into(),
        );
    }
    Ok(Duration::from_secs(request.interval_seconds))
}

fn active(manager: &LiveSessionManager, id: &str) -> bool {
    matches!(
        manager.input_state(OWNER, id),
        Ok((_, LivePhase::Listening | LivePhase::Analyzing))
    )
}

async fn ended(manager: &LiveSessionManager, id: &str) {
    while active(manager, id) {
        sleep(Duration::from_millis(125)).await;
    }
}

async fn run(
    app: &AppHandle,
    manager: &LiveSessionManager,
    id: &str,
    interval: Duration,
) -> Result<(), String> {
    let invoke = |action: &str| {
        crate::platform::call(app, "liveScreen", json!({"token":id,"action":action}))
    };
    let permission = timeout(Duration::from_secs(60), invoke("open"))
        .await
        .map_err(|_| "Screen sharing approval expired.")??;
    if permission["ready"] != true {
        return Err("Screen sharing was not authorized.".into());
    }
    let mut next = Instant::now();
    while active(manager, id) {
        // Keep checking revocation even for long user-selected intervals.
        // Read serially and discard intermediate frames, never catch up.
        let read = timeout(Duration::from_secs(4), invoke("read"))
            .await
            .map_err(|_| "No response from the Android screen source.")??;
        if !active(manager, id) {
            break;
        }
        let data = read["jpeg"]
            .as_str()
            .ok_or("The Android screen source ended.")?;
        let now = Instant::now();
        if now >= next && !data.is_empty() {
            manager.frame(OWNER, id, "image/jpeg", data)?;
            next = now + interval;
        } else {
            manager.keep_alive(OWNER, id)?;
        }
        drop(read);
        let wait = next.saturating_duration_since(Instant::now());
        sleep(if wait.is_zero() {
            Duration::from_millis(250)
        } else {
            wait.min(Duration::from_secs(1))
        })
        .await;
    }
    Ok(())
}

pub(super) fn attach(app: AppHandle, manager: LiveSessionManager, id: String, interval: Duration) {
    tokio::spawn(async move {
        // A failed handshake never presents a system picker. A late grant
        // belongs to this one session, even if a new one has already opened.
        let deadline = Instant::now() + Duration::from_secs(26);
        while matches!(
            manager.input_state(OWNER, &id),
            Ok((_, LivePhase::Connecting))
        ) {
            if Instant::now() >= deadline {
                manager.fail(OWNER, &id, "Live connection timed out.");
                return;
            }
            sleep(Duration::from_millis(100)).await;
        }
        if !active(&manager, &id) {
            return;
        }
        let result = tokio::select! {
            biased;
            _=ended(&manager,&id)=>Ok(()),
            result=run(&app,&manager,&id,interval)=>result,
        };
        let _ = timeout(
            Duration::from_secs(2),
            crate::platform::call(&app, "liveScreen", json!({"token":id,"action":"stop"})),
        )
        .await;
        if let Err(reason) = result {
            if active(&manager, &id) {
                manager.fail(OWNER, &id, &reason);
            }
        }
    });
}
