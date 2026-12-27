//! The optional screen session does image encoding while the caller is
//! speaking. No observation is published here. Even an exact match only
//! reuses JPEG bytes, never a receiver, approval, frame grant or input.
use super::{
    Arc, AtomicOrdering, Desktop, Duration, Evidence, InputEpoch, Instant, Mutex, ScreenMapping,
};
use std::sync::Weak;

const EXPIRY: Duration = Duration::from_millis(1600);

struct Encoded {
    number: u64,
    started: Instant,
    topology: u64,
    view: ScreenMapping,
    epoch: InputEpoch,
    fingerprint: blake3::Hash,
    redacted: bool,
    layered: bool,
    jpeg: Arc<String>,
}
impl Encoded {
    fn staged(frame: Evidence) -> Option<Self> {
        if frame.published
            || frame.reviewing
            || frame.marker.is_some()
            || frame.jpeg.is_empty()
            || frame.started.elapsed() >= EXPIRY
        {
            return None;
        }
        Some(Self {
            number: frame.number,
            started: frame.started,
            topology: frame.topology,
            view: frame.view,
            epoch: frame.epoch,
            fingerprint: frame.fingerprint,
            redacted: frame.redacted,
            layered: frame.layered,
            jpeg: frame.jpeg,
        })
    }
}

#[derive(Default)]
struct Lease {
    generation: u64,
    bound: Option<String>,
    image: Option<Encoded>,
}

pub struct SpeechView {
    actor: Arc<Desktop>,
    lease: Mutex<Lease>,
}

pub(super) type Pending = Mutex<Weak<SpeechView>>;

impl SpeechView {
    /// The desktop host creates this only for a dedicated control workspace.
    /// Nothing is sampled before session consent and a new speech edge.
    pub fn open(scope: &str) -> Option<Arc<Self>> {
        if !scope.starts_with("fast-control-") {
            return None;
        }
        let actor = Desktop::for_conversation(scope);
        let stage = Arc::new(Self {
            actor: actor.clone(),
            lease: Mutex::default(),
        });
        *actor.speech_view.lock().ok()? = Arc::downgrade(&stage);
        Some(stage)
    }

    pub fn begin(&self, turn: u64) {
        let mut lease = self.lease.lock().unwrap_or_else(|e| e.into_inner());
        *lease = Lease {
            generation: turn,
            ..Default::default()
        };
    }

    pub fn clear(&self) {
        self.begin(0);
    }

    pub fn expire(&self) {
        let mut lease = self.lease.lock().unwrap_or_else(|e| e.into_inner());
        if lease
            .image
            .as_ref()
            .is_some_and(|f| f.started.elapsed() >= EXPIRY)
        {
            lease.image = None;
        }
    }

    /// Called only after a one-time, original-words voice ticket is claimed.
    pub fn bind(&self, turn: u64, actor_turn: &str) {
        let mut slot = self.lease.lock().unwrap_or_else(|e| e.into_inner());
        if turn != 0 && turn == slot.generation && !actor_turn.is_empty() && slot.bound.is_none() {
            slot.bound = Some(actor_turn.to_owned());
        }
    }

    pub fn prepare(&self, turn: u64) -> bool {
        if turn == 0 {
            return false;
        }
        let Ok(_idle) = self.actor.gate.try_lock() else {
            return false;
        };
        let number = self.actor.next.load(AtomicOrdering::Acquire);
        {
            let Ok(slot) = self.lease.lock() else {
                return false;
            };
            if slot.generation != turn || slot.bound.is_some() {
                return false;
            }
        }
        // An independent sampler has no references to published frames or
        // draft guards and cannot displace the actor's verification baseline.
        let provisional = Desktop::default();
        provisional.next.store(number, AtomicOrdering::Release);
        if provisional.sample().is_err() {
            return false;
        }
        let frame = provisional
            .frames
            .lock()
            .ok()
            .and_then(|mut frames| frames.pop_back());
        let Some(encoded) = frame.and_then(Encoded::staged) else {
            return false;
        };
        let Ok(mut slot) = self.lease.lock() else {
            return false;
        };
        if slot.generation != turn
            || slot.bound.is_some()
            || self.actor.next.load(AtomicOrdering::Acquire) != number
        {
            return false;
        }
        slot.image = Some(encoded);
        true
    }

    /// Take once, and only with current evidence sampled on the approved
    /// observe path. An unrelated read, changed pixels, stale speech, changed
    /// privacy mask or switch to another display always misses the cache.
    pub(super) fn take(&self, turn: &str, fresh: &Evidence) -> Option<Arc<String>> {
        let mut slot = self.lease.lock().ok()?;
        if slot.generation == 0 || slot.bound.as_deref() != Some(turn) {
            return None;
        }
        let cached = std::mem::take(&mut *slot).image?;
        (cached.number == fresh.number
            && cached.started.elapsed() < EXPIRY
            && fresh.layered == cached.layered
            && fresh.marker.is_none()
            && !fresh.published
            && !fresh.reviewing
            && cached.topology == fresh.topology
            && cached.view == fresh.view
            && cached.epoch == fresh.epoch
            && cached.redacted == fresh.redacted
            && cached.fingerprint == fresh.fingerprint)
            .then_some(cached.jpeg)
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::desktop_frame;
    use super::*;
    fn frame() -> Evidence {
        let mut f = desktop_frame();
        f.published = false;
        f.jpeg = Arc::new("fixture-encoding".to_owned());
        f
    }
    fn stage(view: &SpeechView, turn: u64) {
        view.begin(turn);
        view.lease.lock().unwrap().image = Some(Encoded::staged(frame()).unwrap());
        view.bind(turn, "actor");
    }
    #[test]
    fn fast_speech_preparation_reuses_only_an_identical_authorized_encoding_once() {
        assert!(SpeechView::open("regular-chat").is_none());
        let view = SpeechView::open("fast-control-preparation-test").unwrap();
        let current = frame();
        stage(&view, 1);
        assert!(view.take("other actor", &current).is_none());
        assert_eq!(
            view.take("actor", &current).unwrap().as_str(),
            "fixture-encoding"
        );
        assert!(view.take("actor", &current).is_none());
        stage(&view, 2);
        view.begin(3);
        assert!(view.take("actor", &current).is_none());
        stage(&view, 4);
        view.clear();
        assert!(view.take("actor", &current).is_none());
        assert!(view.actor.frames.lock().unwrap().is_empty());
        assert!(view.actor.before_input.lock().unwrap().is_none());
        for case in 0..8 {
            let mut changed = frame();
            match case {
                0 => changed.number += 1,
                1 => changed.topology += 1,
                2 => changed.view.x += 1,
                3 => changed.redacted = true,
                4 => changed.fingerprint = blake3::hash(&[1]),
                5 => changed.published = true,
                6 => changed.marker = Some((1, 1)),
                _ => changed.layered = true,
            }
            stage(&view, 5 + case);
            assert!(view.take("actor", &changed).is_none());
        }
        stage(&view, 14);
        view.lease.lock().unwrap().image.as_mut().unwrap().started = Instant::now() - EXPIRY;
        view.expire();
        assert!(view.lease.lock().unwrap().image.is_none());
        assert!(view.take("actor", &current).is_none());
    }
}
