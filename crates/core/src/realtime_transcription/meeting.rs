//! Live microphone capture must continue even when ASR is offline. The limit
//! applies to outstanding audio, never to the duration of a meeting.
use super::{
    drain_live_audio, session, LiveTranscriptCallback, RealtimeCommand, RealtimeDialect,
    RealtimeEventSink,
};
use crate::app_settings::SpeechToTextConfig;
use serde::Serialize;
use std::{
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};
use tokio::sync::mpsc;

const BYTES_PER_MS: u64 = 32;
const MAX_PENDING: u64 = 120_000 * BYTES_PER_MS;

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MeetingStreamStatus {
    pub connected: bool,
    pub buffered_ms: u64,
    pub dropped_ms: u64,
    pub failed: bool,
}

#[derive(Default)]
struct Progress {
    connected: AtomicBool,
    failed: AtomicBool,
    dropped: AtomicU64,
    pending: Arc<AtomicU64>,
}

impl Progress {
    fn status(&self) -> MeetingStreamStatus {
        let failed = self.failed.load(Ordering::Acquire);
        let pending = self.pending.load(Ordering::Relaxed);
        let dropped = self.dropped.load(Ordering::Relaxed);
        MeetingStreamStatus {
            connected: !failed && self.connected.load(Ordering::Relaxed),
            buffered_ms: if failed { 0 } else { pending / BYTES_PER_MS },
            dropped_ms: (dropped + if failed { pending } else { 0 }) / BYTES_PER_MS,
            failed,
        }
    }

    fn enqueue(&self, tx: &mpsc::Sender<RealtimeCommand>, pcm: Vec<u8>, received: Instant) -> bool {
        let bytes = pcm.len() as u64;
        // Reserve before enqueueing. The same bytes stay charged during all
        // replays until the provider confirms their absolute PCM position.
        if !self.failed.load(Ordering::Acquire) {
            let reserved = self.pending.fetch_add(bytes, Ordering::Relaxed);
            if reserved + bytes <= MAX_PENDING
                && tx.try_send(RealtimeCommand::Append(pcm, received)).is_ok()
            {
                return true;
            }
            self.pending.fetch_sub(bytes, Ordering::Relaxed);
        }
        self.dropped.fetch_add(bytes, Ordering::Relaxed);
        false
    }
}

pub struct MeetingStream {
    tx: mpsc::Sender<RealtimeCommand>,
    started: Instant,
    progress: Arc<Progress>,
    worker: tokio::sync::Mutex<Option<tokio::task::JoinHandle<()>>>,
}

impl MeetingStream {
    /// Validate the provider handshake without opening the microphone.
    pub async fn check(config: &SpeechToTextConfig) -> Result<(), String> {
        let dialect = Self::dialect(config)?;
        let task_id = uuid::Uuid::new_v4().simple().to_string();
        let mut socket = session::connect(config, dialect, &task_id, true)
            .await
            .map_err(|_| "speech_cloud_failed")?;
        let _ = tokio::time::timeout(Duration::from_secs(1), socket.close(None)).await;
        Ok(())
    }

    fn dialect(config: &SpeechToTextConfig) -> Result<RealtimeDialect, String> {
        let dialect = RealtimeDialect::from_config(config)?;
        if dialect.sample_rate() == 16_000 {
            Ok(dialect)
        } else {
            Err("Phone meetings require 16 kHz streaming transcription.".into())
        }
    }

    /// Keep the same PCM clock for native capture, replay and speech results.
    pub fn start(
        config: SpeechToTextConfig,
        callback: LiveTranscriptCallback,
    ) -> Result<Self, String> {
        let dialect = Self::dialect(&config)?;
        let started = Instant::now();
        let progress = Arc::new(Progress::default());
        let monitor = progress.clone();
        let listener = callback.clone();
        let events = RealtimeEventSink {
            frontend: Arc::new(|_| {}),
            live: Some((
                started,
                Arc::new(move |kind, text, update, id, timing| {
                    match kind {
                        "connected" => monitor.connected.store(true, Ordering::Relaxed),
                        "reconnecting" => monitor.connected.store(false, Ordering::Relaxed),
                        // Report errors once, without provider-supplied diagnostics.
                        "error" => return,
                        _ => {}
                    }
                    listener(kind, text, update, id, timing);
                }),
            )),
        };
        let (tx, rx) = mpsc::channel(2048);
        let worker_progress = progress.clone();
        let worker = tokio::spawn(async move {
            let result =
                session::run_buffered(config, dialect, rx, events, worker_progress.pending.clone())
                    .await;
            worker_progress.connected.store(false, Ordering::Relaxed);
            if result.is_err() {
                worker_progress.failed.store(true, Ordering::Release);
                callback("error", None, None, None, None);
            }
        });
        Ok(Self {
            tx,
            started,
            progress,
            worker: tokio::sync::Mutex::new(Some(worker)),
        })
    }

    /// at_ms is the first sample on the native meeting clock. Time spent in
    /// the Android service queue must not shift a speaker's playback position.
    pub fn append_at(&self, pcm: Vec<u8>, at_ms: u64) -> Result<bool, String> {
        crate::live_analysis::validate_pcm(&pcm)?;
        let end_ms = at_ms.saturating_add(pcm.len() as u64 / BYTES_PER_MS);
        let received = self
            .started
            .checked_add(Duration::from_millis(end_ms))
            .ok_or("Invalid meeting audio timestamp")?;
        Ok(self.progress.enqueue(&self.tx, pcm, received))
    }

    pub fn status(&self) -> MeetingStreamStatus {
        self.progress.status()
    }

    /// Only accepted PCM without an acknowledgment. Rejected frames are
    /// already marked as gaps at capture time and must never be counted twice.
    pub fn unconfirmed_ms(&self) -> u64 {
        self.progress.pending.load(Ordering::Relaxed) / BYTES_PER_MS
    }

    pub async fn finish(&self) -> Result<(), String> {
        let status = self.status();
        let result = if status.failed {
            Err("Speech recognition ended before the meeting stopped".into())
        } else if !status.connected && self.progress.pending.load(Ordering::Relaxed) == 0 {
            Ok(())
        } else {
            drain_live_audio(&self.tx, status.buffered_ms).await
        };
        // Freeze the acknowledgment cursor before the host marks its last
        // untranscribed range. No late callback can race the archive barrier.
        if let Some(worker) = self.worker.lock().await.take() {
            worker.abort();
            let _ = worker.await;
        }
        result
    }
}

impl Drop for MeetingStream {
    fn drop(&mut self) {
        if let Some(worker) = self.worker.get_mut().take() {
            worker.abort();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_asr_buffer_never_blocks_the_recorder_and_accounts_for_gaps() {
        let (tx, mut rx) = mpsc::channel(1);
        let progress = Progress::default();
        let append = || progress.enqueue(&tx, vec![0; 3200], Instant::now());
        assert!(append());
        assert!(!append());
        assert_eq!(progress.status().buffered_ms, 100);
        assert_eq!(progress.status().dropped_ms, 100);
        rx.try_recv().unwrap();
        progress.pending.store(MAX_PENDING, Ordering::Relaxed);
        assert!(!append());
        progress.pending.fetch_sub(3200, Ordering::Relaxed);
        assert!(append());
        assert_eq!(progress.status().dropped_ms, 200);
        progress.failed.store(true, Ordering::Release);
        assert_eq!(progress.status().dropped_ms, 120_200);
        assert_eq!(progress.status().buffered_ms, 0);
    }
}
