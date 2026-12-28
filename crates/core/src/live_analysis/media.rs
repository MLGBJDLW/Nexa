//! Native Live timing and revocation. No PCM, frame contents, transcript,
//! window names or provider identifiers enter the transport metrics.
use super::{speech_gate::Detector, Frame, LiveEventKind, LiveMode, LivePhase, Session};
use futures::future::AbortHandle;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::VecDeque,
    sync::Mutex,
    time::{Duration, Instant},
};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TransportMetrics {
    pub setup_ms: Option<u64>,
    pub reconnects: u64,
    pub last_reconnect_ms: Option<u64>,
    pub last_frame_queue_ms: Option<u64>,
    pub last_frame_write_ms: Option<u64>,
    pub last_audio_queue_ms: Option<u64>,
    pub last_commit_ack_ms: Option<u64>,
    pub last_transcript_ms: Option<u64>,
    pub last_response_ack_ms: Option<u64>,
    pub duplicate_frames: u64,
    pub stale_frames: u64,
    pub controls_revoked: u64,
    pub audio_commits: u64,
    pub unexpected_commits: u64,
    pub response_requests: u64,
    pub response_starts: u64,
}

impl TransportMetrics {
    pub(super) fn empty(&self) -> bool {
        self == &Self::default()
    }
}

fn ms(duration: Duration) -> u64 {
    duration.as_millis().min(u128::from(u64::MAX)) as u64
}

impl Session {
    pub(super) fn transport(&self, observe: impl FnOnce(&mut TransportMetrics)) {
        self.update(|s| {
            observe(&mut s.metrics.transport);
            LiveEventKind::Metrics {
                metrics: s.metrics.clone(),
            }
        });
    }

    // Include handshake and reconnect backoff, even for the separate
    // phone translation and microphone-only protocol loops.
    pub(super) fn connection_edge(&self, s: &mut super::LiveSnapshot, phase: LivePhase) {
        if s.mode == LiveMode::Incremental {
            return;
        }
        if phase == LivePhase::Connecting {
            self.connecting
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get_or_insert_with(Instant::now);
        } else if phase == LivePhase::Listening && s.phase == LivePhase::Connecting {
            if let Some(at) = self
                .connecting
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take()
            {
                let t = &mut s.metrics.transport;
                if t.setup_ms.is_none() {
                    t.setup_ms = Some(ms(at.elapsed()));
                } else {
                    t.reconnects = t.reconnects.saturating_add(1);
                    t.last_reconnect_ms = Some(ms(at.elapsed()));
                }
            }
        }
    }
}

/// Only while a visual host call is in flight. This input-side detector
/// can revoke an action before a blocked socket polls its next PCM packet.
/// The normal Floor still owns all transcription, dispatch and turn state.
#[derive(Default)]
pub(super) struct ControlRevocation(Mutex<Option<Armed>>);
struct Armed {
    abort: AbortHandle,
    detector: Detector,
}

impl ControlRevocation {
    pub fn arm(&self, abort: AbortHandle) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = Some(Armed {
            abort,
            detector: Detector::default(),
        });
    }
    pub fn disarm(&self) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).take();
    }
    pub fn interrupt(&self) -> bool {
        self.revoke_if(|_| true)
    }
    pub fn speech(&self, pcm: &[u8], rate: u32) -> bool {
        self.revoke_if(|state| {
            pcm.as_chunks::<2>().0.iter().any(|word| {
                state.detector.push(i16::from_le_bytes(*word), rate, false) == Some(true)
            })
        })
    }
    fn revoke_if(&self, test: impl FnOnce(&mut Armed) -> bool) -> bool {
        let mut slot = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let Some(state) = slot.as_mut() else {
            return false;
        };
        if state.abort.is_aborted() || !test(state) {
            return false;
        }
        state.abort.abort();
        *slot = None;
        true
    }
}

#[derive(Clone, Copy)]
pub(super) struct FrameStamp {
    pub sequence: u64,
    pub number: Option<u64>,
    pub received: Instant,
}

impl Frame {
    pub fn stamp(&self) -> FrameStamp {
        FrameStamp {
            sequence: self.sequence,
            number: self.desktop_number,
            received: self.received,
        }
    }
    /// This age starts at host ingress. The desktop still separately
    /// verifies its capture time, physical input epoch, target and mapping.
    pub fn too_old_for_control(&self) -> bool {
        self.desktop_number.is_some() && self.received.elapsed() >= Duration::from_secs(6)
    }
}

/// A bounded record of what was actually written. A newer sample in the
/// watch slot cannot replace the timing of an older published FRAME.
#[derive(Default)]
pub(super) struct WireClock {
    frames: VecDeque<(FrameStamp, Instant)>,
    commit: Option<Instant>,
    response: Option<Instant>,
    pub last_image: Option<Instant>,
}

impl WireClock {
    pub fn camera_delay(
        &self,
        fast: bool,
        protocol: super::NativeLiveProtocol,
    ) -> Option<Duration> {
        if !fast || protocol != super::NativeLiveProtocol::OpenAiRealtime {
            return None;
        }
        // Match the fastest desktop sampling tick. A burst of host refresh
        // requests must not enqueue a list of still images behind the caller.
        let wait = Duration::from_millis(125).saturating_sub(self.last_image?.elapsed());
        (!wait.is_zero()).then_some(wait)
    }

    pub fn sent(&mut self, kind: Option<&str>) {
        match kind {
            Some("input_audio_buffer.commit") => self.commit = Some(Instant::now()),
            Some("response.create") => self.response = Some(Instant::now()),
            Some("response.cancel") => self.response = None,
            _ => {}
        }
    }
    pub fn acknowledged(&mut self, session: &Session, kind: Option<&str>) {
        let response = match kind {
            Some("input_audio_buffer.committed") => false,
            Some("response.created") => true,
            _ => return,
        };
        let start = if response {
            self.response.take()
        } else {
            self.commit.take()
        };
        if let Some(start) = start {
            session.transport(|t| {
                let slot = if response {
                    &mut t.last_response_ack_ms
                } else {
                    &mut t.last_commit_ack_ms
                };
                *slot = Some(ms(start.elapsed()));
            });
        }
    }
    pub fn published(
        &mut self,
        session: &Session,
        stamp: FrameStamp,
        writing: Instant,
        previous: &mut u64,
    ) {
        let now = Instant::now();
        self.last_image = Some(now);
        if stamp.number.is_some() {
            if self.frames.len() >= 4 {
                self.frames.pop_front();
            }
            self.frames.push_back((stamp, now));
        }
        session.frame_delivered(
            stamp.sequence,
            previous,
            Some((
                ms(writing.saturating_duration_since(stamp.received)),
                ms(now.saturating_duration_since(writing)),
            )),
        );
    }

    pub fn context(
        &self,
        session: &Session,
        frame: Option<u64>,
        turn_age: Option<Duration>,
    ) -> Value {
        let timing = self
            .frames
            .iter()
            .rev()
            .find(|(stamp, _)| stamp.number == frame);
        let snapshot = session.snapshot.lock().unwrap_or_else(|e| e.into_inner());
        let stats = &snapshot.metrics.transport;
        json!({
            "turnAgeMs":turn_age.map(ms),
            "sourceFrameIngressAgeMs":timing.map(|(stamp,_)|ms(stamp.received.elapsed())),
            "sourceFrameSentAgoMs":timing.map(|(_,when)|ms(when.elapsed())),
            "lastCommitAckMs":stats.last_commit_ack_ms,
            "lastResponseAckMs":stats.last_response_ack_ms,
        })
    }
}
