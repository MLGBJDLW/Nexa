//! A phone meeting runs independently of the WebView, including during screen lock.
//! The notification, WebView and worker address the same capture by its opaque ID.
use crate::{
    live::{self, OWNER},
    meeting_asr::{self, MeetingAsr},
    meeting_audio::{self, Block, Store, Writer},
    platform, RuntimeSlot,
};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use nexa_core::live_analysis::{
    validate_pcm, LiveMode, LivePhase, LiveSessionManager, LiveSnapshot,
};
use serde::Serialize;
use serde_json::{json, Value};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};
use tauri::{AppHandle, Manager, State};
use tokio::sync::{mpsc, oneshot, watch, Mutex, OnceCell};

#[derive(Default)]
pub(crate) struct Captures {
    current: Mutex<Option<watch::Receiver<Progress>>>,
    // Independent of the current-session lock held during permission prompts.
    opening: Mutex<Option<(String, oneshot::Sender<bool>)>>,
    audio_key: OnceCell<[u8; 32]>,
    pub(crate) recovery: Mutex<()>,
}

#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct Progress {
    id: String,
    local_only: bool,
    keep_audio: bool,
    foreground_only: bool,
    muted: bool,
    stopping: bool,
    finished: bool,
    samples: u64,
    sample_rate: u32,
    gaps: u64,
    caption_gaps: u64,
    disconnected: bool,
    buffered_ms: u64,
    dropped_ms: u64,
    error: Option<String>,
}

impl Captures {
    pub(crate) fn ensure_idle(&self) -> Result<(), String> {
        // start holds current across the entire permission prompt and installs
        // its progress receiver before releasing it. Never wait on that prompt.
        let current = self
            .current
            .try_lock()
            .map_err(|_| "A recording is starting.")?;
        if current.as_ref().is_some_and(|rx| !rx.borrow().finished) {
            return Err("Stop the recording first.".into());
        }
        Ok(())
    }

    pub(crate) async fn check_inactive(&self, id: &str) -> Result<(), String> {
        if self.current.lock().await.as_ref().is_some_and(|rx| {
            let p = rx.borrow();
            !p.finished && p.id == id
        }) {
            return Err("Stop the recording first.".into());
        }
        Ok(())
    }

    pub(crate) async fn key(&self, app: &AppHandle) -> Result<[u8; 32], String> {
        self.audio_key
            .get_or_try_init(|| async {
                let name = "meeting-audio-key";
                if let Some(value) = platform::read_secret(app, name).await? {
                    return B64
                        .decode(value.as_str().unwrap_or_default())
                        .ok()
                        .and_then(|bytes| bytes.try_into().ok())
                        .ok_or_else(|| "Invalid audio key".to_string());
                }
                let key = meeting_audio::random()?;
                platform::save_secret(app, name, Some(&json!(B64.encode(key)))).await?;
                Ok(key)
            })
            .await
            .copied()
    }
}

pub(crate) fn audio_path(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(app
        .path()
        .app_data_dir()
        .map_err(|e| e.to_string())?
        .join("meeting-audio.sqlite3"))
}

pub(crate) async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|_| "Recording worker stopped")?
}

async fn device(app: &AppHandle, id: &str, action: &str, options: Value) -> Result<Value, String> {
    let mut args = options;
    args["id"] = json!(id);
    args["action"] = json!(action);
    let response = platform::call(app, "meetingCapture", args).await?;
    if response["id"] != id {
        return Err("The phone recording has changed.".into());
    }
    Ok(response)
}

enum Write {
    Audio(Block, u64),
    End(bool, u64),
}

struct Journal {
    tx: mpsc::Sender<Write>,
    task: tokio::task::JoinHandle<Result<(), String>>,
    block: Block,
}

impl Journal {
    fn new(mut writer: Writer) -> Self {
        // The dedicated writer keeps filesystem sync off the microphone thread.
        // Capacity is measured in one-second blocks on low-memory phones.
        let (tx, mut rx) = mpsc::channel(8);
        let task = tokio::task::spawn_blocking(move || {
            while let Some(action) = rx.blocking_recv() {
                match action {
                    Write::Audio(block, gaps) => writer.commit(block, gaps)?,
                    Write::End(complete, pending) => return writer.finish(complete, pending),
                }
            }
            writer.finish(false, 0)
        });
        Self {
            tx,
            task,
            block: Block::default(),
        }
    }

    async fn flush(&mut self, gaps: u64) -> Result<(), String> {
        if self.block.samples() == 0 {
            return Ok(());
        }
        // The native queue holds another eight seconds independently. Wait
        // for at most half of that, leaving headroom for the reader watchdog.
        // Reserve first so a timeout leaves the audio intact for the final flush.
        let permit = tokio::time::timeout(Duration::from_secs(4), self.tx.reserve())
            .await
            .map_err(|_| "The phone could not keep up with recording. Check available storage.")?
            .map_err(|_| "Recording worker stopped")?;
        permit.send(Write::Audio(std::mem::take(&mut self.block), gaps));
        Ok(())
    }

    async fn finish(self, complete: bool, pending: u64) -> Result<(), String> {
        let _ = self.tx.send(Write::End(complete, pending)).await;
        self.task.await.map_err(|_| "Recording worker stopped")?
    }
}

#[cfg(test)]
#[tokio::test]
async fn full_journal_preserves_audio_across_a_cancelled_flush() {
    let (tx, mut rx) = mpsc::channel(1);
    let mut journal = Journal {
        tx,
        task: tokio::spawn(async { Ok(()) }),
        block: Block::default(),
    };
    journal.block.push(0, &[1, 2], false);
    journal.flush(0).await.unwrap();
    journal.block.push(1000, &[3, 4, 5, 6], false);
    assert!(futures::poll!(Box::pin(journal.flush(1))).is_pending());
    assert_eq!(journal.block.samples(), 2);
    rx.recv().await.unwrap();
    journal.flush(1).await.unwrap();
    assert!(matches!(rx.recv().await, Some(Write::Audio(b, 1)) if b.samples() == 2));
}

struct Capture {
    speech: Option<nexa_core::app_settings::SpeechToTextConfig>,
    app: AppHandle,
    manager: LiveSessionManager,
    asr: MeetingAsr,
    incremental: bool,
    progress: Progress,
    journal: Option<Journal>,
    clock_offset: u64,
}

impl Capture {
    async fn setup(
        &mut self,
        captures: &Captures,
        started: String,
        activation: &mut oneshot::Receiver<bool>,
    ) -> Result<(), String> {
        let p = &self.progress;
        if p.keep_audio {
            let path = audio_path(&self.app)?;
            let id = p.id.clone();
            let rate = p.sample_rate;
            let key = captures.key(&self.app).await?;
            let writer =
                blocking(move || Writer::begin(Store::open(&path)?, &key, id, &started, rate))
                    .await?;
            self.journal = Some(Journal::new(writer));
        }
        if activation.try_recv().is_ok() {
            return Err("Meeting start cancelled".into());
        }
        if let Some(config) = self.speech.take() {
            self.asr.start(&self.manager, &p.id, config).await?;
        }
        if activation.try_recv().is_ok() {
            return Err("Meeting start cancelled".into());
        }
        let status = device(
            &self.app,
            &p.id,
            "start",
            json!({"sampleRate":p.sample_rate}),
        )
        .await?;
        self.progress.foreground_only = status["foregroundOnly"] == true;
        Ok(())
    }

    async fn pump(&mut self, tx: &watch::Sender<Progress>) -> Result<(), String> {
        let p = &mut self.progress;
        let mut last_packet = 0;
        let mut last_end = None;
        let mut missing = false;
        let mut last_touch = Instant::now();
        let mut last_update = Instant::now();
        loop {
            let packet = tokio::time::timeout(
                Duration::from_secs(5),
                device(&self.app, &p.id, "read", json!({})),
            )
            .await
            .map_err(|_| "The phone microphone is not responding.")??;
            let muted = packet["muted"] == true;
            let changed = p.muted != muted;
            p.muted = muted;
            p.foreground_only = packet["foregroundOnly"] == true;
            if !p.local_only && last_touch.elapsed() >= Duration::from_secs(5) {
                // Muted meetings also need a lease when WebView timers are suspended.
                self.manager.keep_alive(OWNER, &p.id)?;
                last_touch = Instant::now();
            }
            if self.incremental {
                if let Some(state) = self.asr.status(&p.id).await {
                    p.disconnected = !state.connected;
                    p.buffered_ms = state.buffered_ms;
                    p.dropped_ms = state.dropped_ms;
                    if state.failed {
                        p.error.get_or_insert_with(|| {
                            "Transcription stopped. Check the phone speech connection.".into()
                        });
                        if !p.keep_audio {
                            return Err(p.error.clone().unwrap_or_default());
                        }
                    }
                }
            }
            if changed || last_update.elapsed() >= Duration::from_millis(350) {
                tx.send_replace(p.clone());
                last_update = Instant::now();
            }
            let encoded = packet["pcm"].as_str().ok_or("Missing microphone packet")?;
            if encoded.is_empty() {
                if packet["stopped"] == true {
                    return match packet["error"].as_str() {
                        Some(e) => Err(e.into()),
                        None => Ok(()),
                    };
                }
                if muted {
                    if let Some(journal) = &mut self.journal {
                        journal.flush(p.gaps).await?
                    }
                }
                tokio::time::sleep(Duration::from_millis(if muted { 180 } else { 45 })).await;
                continue;
            }
            let seq = packet["sequence"]
                .as_u64()
                .ok_or("Missing microphone sequence")?;
            if seq != last_packet + 1 {
                return Err("Audio capture was interrupted.".into());
            }
            last_packet = seq;
            let at = self.clock_offset + packet["atMs"].as_u64().ok_or("Missing recording time")?;
            let mut pcm = B64.decode(encoded).map_err(|_| "Invalid phone audio")?;
            validate_pcm(&pcm)?;
            if last_end.is_some_and(|end| at > end + 150) {
                p.gaps += 1;
                if let Some(journal) = &mut self.journal {
                    journal.flush(p.gaps).await?
                }
            }
            let count = pcm.len() as u64 / 2;
            last_end = Some(at + count * 1000 / u64::from(p.sample_rate));
            p.samples += count;
            let bytes = pcm.len();
            let saved = self.journal.as_ref().map(|_| {
                if p.local_only {
                    std::mem::take(&mut pcm)
                } else {
                    pcm.clone()
                }
            });
            let sent = if p.local_only {
                true
            } else if self.incremental {
                let ok = self.asr.append_at(&p.id, pcm, at).await.is_ok();
                if ok {
                    self.manager.accept_transcribed_audio(OWNER, &p.id, bytes)?;
                }
                ok
            } else {
                let (_, phase) = self.manager.input_state(OWNER, &p.id)?;
                if phase.is_terminal() {
                    p.disconnected = true;
                    if p.error.is_none() {
                        p.error = Some(self.manager.snapshot(OWNER, &p.id)?.error.unwrap_or_else(
                            || "The live provider stopped receiving audio.".into(),
                        ));
                    }
                    if !p.keep_audio {
                        device(&self.app, &p.id, "stop", json!({})).await?;
                        break;
                    }
                }
                matches!(phase, LivePhase::Listening | LivePhase::Analyzing)
                    && self.manager.audio(OWNER, &p.id, pcm).is_ok()
            };
            if !sent && !missing {
                p.caption_gaps += 1;
            }
            missing = !sent;
            if let (Some(journal), Some(saved)) = (&mut self.journal, saved) {
                journal.block.push(at, &saved, missing);
                if journal.block.samples() >= u64::from(p.sample_rate) {
                    journal.flush(p.gaps).await?
                }
            }
        }
        Ok(())
    }

    async fn run(mut self, tx: watch::Sender<Progress>, activation: oneshot::Receiver<bool>) {
        // Until the initiating page accepts the handoff, no microphone packet
        // can enter storage or reach a provider. Abandon a lost start reply
        // before the bounded native microphone queue fills.
        let result = match tokio::time::timeout(Duration::from_secs(5), activation).await {
            Ok(Ok(true)) => self.pump(&tx).await,
            Ok(Ok(false)) => {
                let _ = device(&self.app, &self.progress.id, "stop", json!({})).await;
                Ok(())
            }
            _ => Err("Meeting startup was interrupted.".into()),
        };
        let p = &mut self.progress;
        p.stopping = true;
        tx.send_replace(p.clone());
        if let Err(e) = &result {
            p.error = Some(e.clone());
            let _ = tokio::time::timeout(
                Duration::from_secs(2),
                device(&self.app, &p.id, "stop", json!({})),
            )
            .await;
        }
        // Persist the tail before waiting for a slow or offline speech service.
        let mut complete = result.is_ok();
        if let Some(journal) = &mut self.journal {
            if let Err(e) = journal.flush(p.gaps).await {
                complete = false;
                p.error = Some(e);
            }
        }
        let pending = if self.incremental {
            // Replaying a backlog at a recognizer's real-time cadence can
            // exceed the ordinary session lease even without a single word.
            let finish = self.asr.finish(&p.id);
            tokio::pin!(finish);
            let mut heartbeat = tokio::time::interval(Duration::from_secs(5));
            loop {
                tokio::select! {
                    pending = &mut finish => break pending,
                    _ = heartbeat.tick() => {
                        let _ = self.manager.keep_alive(OWNER, &p.id);
                        if let Some(state) = self.asr.status(&p.id).await {
                            p.buffered_ms = state.buffered_ms;
                            p.dropped_ms = state.dropped_ms;
                            tx.send_replace(p.clone());
                        }
                    }
                }
            }
        } else {
            0
        };
        if pending > 0 {
            p.caption_gaps += 1;
        }
        if let Some(journal) = self.journal.take() {
            if let Err(e) = journal.finish(complete, pending).await {
                p.error = Some(e);
            }
        }
        if !p.local_only {
            match RuntimeSlot.get(&self.app).await {
                Ok(runtime) => match self
                    .manager
                    .stop_and_archive(&runtime.db_executor, OWNER, &p.id)
                    .await
                {
                    Ok(snapshot) => {
                        if p.error.is_none() {
                            p.error = snapshot.error;
                        }
                    }
                    Err(error) => p.error = Some(error),
                },
                Err(e) => p.error = Some(e),
            }
        }
        p.stopping = false;
        p.finished = true;
        tx.send_replace(p.clone());
    }
}

async fn start(
    app: &AppHandle,
    captures: &Captures,
    manager: &LiveSessionManager,
    asr: &MeetingAsr,
    input: Value,
) -> Result<Value, String> {
    let mut current = captures
        .current
        .try_lock()
        .map_err(|_| "A recording is starting.")?;
    if current.as_ref().is_some_and(|rx| !rx.borrow().finished) {
        return Err("A phone meeting is already running.".into());
    }
    let request_id = input["requestId"]
        .as_str()
        .ok_or("Missing meeting request")?;
    let (decision, mut activation) = oneshot::channel();
    *captures.opening.lock().await = Some((request_id.to_owned(), decision));
    let local = input["localOnly"] == true;
    // Do not open a billable stream or start its lease while the user is
    // deciding whether to grant the microphone permission.
    device(app, request_id, "prepare", json!({})).await?;
    if activation.try_recv().is_ok() {
        return Err("Meeting start cancelled".into());
    }
    let tick = Instant::now();
    let mut speech = None;
    let snapshot = if local {
        None
    } else {
        let runtime = RuntimeSlot.get(app).await?;
        let request: live::Start =
            serde_json::from_value(input["request"].clone()).map_err(|e| e.to_string())?;
        if request.protocol.is_none() {
            speech = Some(
                crate::connections::meeting_speech(app)
                    .await?
                    .resolve(request.asr.as_ref(), Some(16_000))?
                    .0,
            );
        }
        Some(live::start(app, runtime, manager, request, true).await?)
    };
    let (progress, started) = match &snapshot {
        Some(s) => (
            Progress {
                id: s.id.clone(),
                sample_rate: s.sample_rate,
                keep_audio: input["keepAudio"] == true,
                ..Default::default()
            },
            s.started_at.clone(),
        ),
        None => (
            Progress {
                id: format!("local:{}", uuid::Uuid::new_v4()),
                sample_rate: 16000,
                keep_audio: true,
                local_only: true,
                ..Default::default()
            },
            chrono::Utc::now().to_rfc3339(),
        ),
    };
    let mut capture = Capture {
        speech,
        app: app.clone(),
        manager: manager.clone(),
        asr: asr.clone(),
        incremental: snapshot
            .as_ref()
            .is_some_and(|s| s.mode == LiveMode::Incremental),
        progress,
        journal: None,
        clock_offset: 0,
    };
    if let Err(e) = capture.setup(captures, started, &mut activation).await {
        let id = &capture.progress.id;
        if capture.incremental {
            asr.cancel(id).await;
        }
        if !local {
            let _ = manager.stop(OWNER, id).await;
        }
        if let Some(journal) = capture.journal {
            let _ = journal.finish(false, 0).await;
        }
        return Err(e);
    }
    if !local {
        capture.clock_offset = tick.elapsed().as_millis() as u64;
    }
    let value = json!({"capture":capture.progress,"snapshot":snapshot});
    let (tx, rx) = watch::channel(capture.progress.clone());
    *current = Some(rx);
    tokio::spawn(capture.run(tx, activation));
    Ok(value)
}

#[tauri::command]
pub(crate) async fn mobile_meeting(
    app: AppHandle,
    captures: State<'_, Captures>,
    manager: State<'_, LiveSessionManager>,
    asr: State<'_, MeetingAsr>,
    action: String,
    input: Value,
) -> Result<Value, String> {
    if action == "start" {
        return start(&app, &captures, &manager, &asr, input).await;
    }
    if action == "activate" {
        let request_id = input["requestId"]
            .as_str()
            .ok_or("Missing meeting request")?;
        let accept = input["accept"] == true;
        let gate = captures
            .opening
            .lock()
            .await
            .take_if(|(id, _)| id == request_id);
        if let Some((_, sender)) = gate {
            let _ = sender.send(accept);
            if !accept {
                // A permission request can still be waiting for onResume.
                let _ = device(&app, request_id, "stop", json!({})).await;
            }
        }
        return Ok(Value::Null);
    }
    if action == "indicator" {
        let current = captures.current.lock().await;
        return Ok(json!(current.as_ref().map(|rx| {
            let p = rx.borrow();
            if !p.finished {
                "active"
            } else if p.error.is_some() {
                "error"
            } else {
                "stopped"
            }
        })));
    }
    if action == "speech" {
        return Ok(json!(meeting_asr::configured(&app).await?));
    }
    if action == "speechChoices" {
        return Ok(json!(crate::connections::meeting_speech(&app)
            .await?
            .choices(Some(16_000))));
    }
    let id = input["sessionId"].as_str().unwrap_or_default().to_string();
    if matches!(
        action.as_str(),
        "previewBegin" | "previewStop" | "previewPlay"
    ) {
        let token = input["token"].as_str().ok_or("Missing preview token")?;
        let mut args = json!({"id":id, "action":action, "token":token});
        if action == "previewPlay" {
            let at = input["atMs"].as_u64().ok_or("Missing timestamp")?;
            let path = audio_path(&app)?;
            let key = captures.key(&app).await?;
            args["audioBase64"] = blocking(move || {
                let (clip, rate) = Store::open(&path)?.preview(&id, at, &key)?;
                let wav = nexa_core::speech_to_text::phone_segment_wav(&clip, rate)
                    .map_err(|e| e.to_string())?;
                Ok(Value::String(B64.encode(wav)))
            })
            .await?;
        }
        return platform::call(&app, "meetingCapture", args).await;
    }
    if action == "recover" {
        return crate::meeting_recovery::recover(&app, &captures, id, input).await;
    }
    if action == "acknowledge" {
        // Keep a background stop or failure visible until the workspace
        // displays it. A delayed acknowledgment cannot dismiss a new meeting.
        let mut current = captures.current.lock().await;
        if current.as_ref().is_some_and(|rx| {
            let p = rx.borrow();
            p.finished && p.id == id
        }) {
            *current = None;
        }
        return Ok(Value::Null);
    }
    if matches!(action.as_str(), "status" | "mute" | "stop") {
        let Some(mut rx) = captures.current.lock().await.clone() else {
            return Ok(Value::Null);
        };
        let p = rx.borrow().clone();
        if (!id.is_empty() && id != p.id) || (id.is_empty() && action != "status") {
            return Ok(Value::Null);
        }
        if action == "status" {
            let snapshot: Option<LiveSnapshot> = if p.local_only || p.finished {
                None
            } else {
                let seen = input["sequence"].as_u64().zip(input["revision"].as_u64());
                manager.meeting_snapshot_since(OWNER, &p.id, seen)?
            };
            return Ok(json!({"capture":p,"snapshot":snapshot}));
        }
        if action == "mute" && !p.stopping && !p.finished {
            device(
                &app,
                &p.id,
                "mute",
                json!({"muted": input["muted"].as_bool().ok_or("Missing microphone state")?}),
            )
            .await?;
            return Ok(Value::Null);
        }
        if !p.finished && action == "stop" {
            if !p.stopping {
                device(&app, &p.id, "stop", json!({})).await?;
            }
            // Acknowledge microphone shutdown separately from speech replay
            // and disk I/O. Status polling owns the final archive barrier.
            rx.wait_for(|progress| progress.stopping || progress.finished)
                .await
                .map_err(|_| "Phone recording stopped unexpectedly")?;
        }
        return Ok(json!({"capture":rx.borrow().clone(),"snapshot":null}));
    }
    let path = audio_path(&app)?;
    if action == "list" && !path.exists() {
        return Ok(json!([]));
    }
    let key = if action == "read" {
        Some(captures.key(&app).await?)
    } else {
        None
    };
    let _deletion = if action == "delete" {
        captures.check_inactive(&id).await?;
        Some(
            captures
                .recovery
                .try_lock()
                .map_err(|_| "A transcription is still in progress.")?,
        )
    } else {
        None
    };
    blocking(move || {
        let store = Store::open(&path)?;
        match action.as_str() {
            "list" => store.list(),
            "delete" => store.delete(&id).map(|_| Value::Null),
            "seek" => store
                .seek(&id, input["atMs"].as_u64().ok_or("Missing timestamp")?)
                .map(Value::from),
            "read" => {
                let (offset, at, pcm) = store.read(
                    &id,
                    input["sample"].as_u64().ok_or("Missing sample")?,
                    &key.ok_or("Recording key unavailable")?,
                )?;
                Ok(json!({"offset":offset,"atMs":at,"pcm":B64.encode(pcm)}))
            }
            _ => Err("Unknown meeting request".into()),
        }
    })
    .await
}
