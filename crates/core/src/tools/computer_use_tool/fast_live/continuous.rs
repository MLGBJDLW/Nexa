//! One turn-local, unpublished candidate. A sampler has no access to the
//! actor's observation queue, sequence numbers, or input reservations.
use super::*;
use crate::{agent::CancellationToken, live_analysis::control_session::View};
use std::sync::Weak;

// A busy compositor can spend an entire queue lifetime doing the read,
// privacy checks and JPEG encoding. Limit BOTH total age and idle time.
// The original sample start remains the timestamp for input authorization.
const FRESH: Duration = Duration::from_millis(850);
const MAX_SAMPLE_AGE: Duration = Duration::from_millis(2200);
const PERIOD: Duration = Duration::from_millis(180);
// The first full view is already in the prompt. Give a short, single-step
// request time to finish before doing another native capture. After input
// resume at the motion cadence, independent of any previous idle backoff.
const INITIAL_DELAY: Duration = Duration::from_millis(360);

// A read-only question has already received one full screenshot. Avoid
// competing with its first inference for the native capture/encoding lane.
// For a costly compositor use its own measured work, never network latency.
fn initial_delay(read_only: bool, capture_ms: u64) -> Duration {
    let delay = if read_only {
        INITIAL_DELAY * 2
    } else {
        INITIAL_DELAY
    };
    delay
        .max(Duration::from_millis(capture_ms))
        .min(Duration::from_millis(900))
}

// Target a *start-to-start* interval during motion. Leave at least half
// of the compositor time idle on costly desktops. Unchanged samples back
// off to the original ceiling, never queue more work than one worker.
fn next_delay(previous: Duration, cost: Duration, changed: bool) -> Duration {
    if !changed {
        return (previous + Duration::from_millis(160)).min(Duration::from_millis(900));
    }
    PERIOD
        .saturating_sub(cost)
        .max(cost / 2)
        .clamp(Duration::from_millis(60), Duration::from_millis(900))
}

#[cfg(test)]
#[test]
fn adaptive_capture_does_not_queue_when_the_compositor_is_slow() {
    let ms = Duration::from_millis;
    assert_eq!(next_delay(ms(900), ms(30), true), ms(150));
    assert_eq!(next_delay(ms(180), ms(740), true), ms(370));
    assert_eq!(next_delay(ms(800), ms(20), false), ms(900));
    assert_eq!(initial_delay(false, 25), ms(360));
    assert_eq!(initial_delay(true, 25), ms(720));
    assert_eq!(initial_delay(false, 620), ms(620));
    assert_eq!(initial_delay(true, u64::MAX), ms(900));
}
pub(super) type Pending = Mutex<Weak<Lease>>;

struct Candidate {
    source: u64,
    generation: u64,
    frame: Evidence,
    ready: Instant,
}

impl Candidate {
    fn fresh_at(&self, now: Instant) -> bool {
        self.frame.started <= self.ready
            && self.ready <= now
            && now.duration_since(self.ready) < FRESH
            && now.duration_since(self.frame.started) < MAX_SAMPLE_AGE
    }
}

pub(super) struct Lease {
    turn: String,
    cancel: CancellationToken,
    session_stop: CancellationToken,
    done: CancellationToken,
    // Odd generations are paused. Never let a delayed sample survive a
    // pause/resume pair or become the first view of another turn.
    generation: AtomicU64,
    resumed: tokio::sync::Notify,
    recheck: tokio::sync::Notify,
    pending_read: Mutex<Option<PendingRead>>,
    sampled: tokio::sync::Notify,
    latest: Mutex<Option<Candidate>>,
}

struct PendingRead {
    source: u64,
    generation: u64,
    epoch: InputEpoch,
    deadline: Instant,
}

impl Lease {
    fn take_read(&self, turn: &str) -> Option<PendingRead> {
        if self.turn != turn {
            return None;
        }
        self.pending_read
            .lock()
            .ok()?
            .take()
            .filter(|read| self.valid(read.generation) && read.deadline > Instant::now())
    }

    async fn wait_for_readback(
        &self,
        generation: u64,
        remaining: Duration,
        ready: impl Fn() -> bool,
    ) {
        let deadline = tokio::time::Instant::now() + remaining;
        while self.valid(generation) && !ready() {
            tokio::select! {
                biased;
                _ = self.done.cancelled() => break,
                _ = self.cancel.cancelled() => break,
                _ = self.session_stop.cancelled() => break,
                _ = tokio::time::sleep_until(deadline) => break,
                _ = self.sampled.notified() => {}
            }
        }
    }

    async fn next_sample(&self, mut delay: Duration) -> Option<(u64, bool)> {
        loop {
            let generation = self.generation.load(AtomicOrdering::Acquire);
            tokio::select! {
                biased;
                _ = self.done.cancelled() => return None,
                _ = self.cancel.cancelled() => return None,
                _ = self.session_stop.cancelled() => return None,
                _ = self.resumed.notified() => delay = PERIOD,
                _ = self.recheck.notified(), if generation % 2 == 0 => {
                    if self.valid(generation) {
                        return Some((generation, true));
                    }
                }
                _ = tokio::time::sleep(delay), if generation % 2 == 0 => {
                    if self.valid(generation) {
                        return Some((generation, false));
                    }
                }
            }
        }
    }

    fn valid(&self, generation: u64) -> bool {
        generation % 2 == 0
            && self.generation.load(AtomicOrdering::Acquire) == generation
            && !self.cancel.is_cancelled()
            && !self.session_stop.is_cancelled()
            && !self.done.is_cancelled()
    }

    fn clear(&self) {
        self.pending_read.lock().unwrap().take();
        self.latest.lock().unwrap().take();
    }

    fn stop(&self) {
        self.done.cancel();
        self.clear();
    }

    fn candidate(&self, base: Option<u64>) -> Option<Candidate> {
        let mut slot = self.latest.lock().ok()?;
        let c = slot.as_ref()?;
        (self.valid(c.generation)
            && base.is_none_or(|n| n == c.source)
            && c.fresh_at(Instant::now()))
        .then(|| slot.take())
        .flatten()
    }
}

pub(crate) struct TextWatch {
    desktop: Arc<Desktop>,
    lease: Arc<Lease>,
}

impl Drop for TextWatch {
    fn drop(&mut self) {
        self.lease.stop();
    }
}

impl TextWatch {
    /// Start sampling while the controller prepares its next observation.
    /// Only that turn's authorized read can consume the one-shot deadline.
    pub(crate) fn schedule_recheck(&self, source: u64, budget: Duration) {
        let generation = self.lease.generation.load(AtomicOrdering::Acquire);
        let Some(base) = self.desktop.watch_source().filter(|f| f.number == source) else {
            return;
        };
        let remaining = budget.saturating_sub(base.started.elapsed());
        if remaining <= Duration::from_millis(base.capture_ms)
            || !self.lease.valid(generation)
            || self.changed_since(source)
        {
            return;
        }
        // The window might already have painted during encoding. Wake the
        // existing sampler now, without adding a second capture producer.
        *self.lease.pending_read.lock().unwrap() = Some(PendingRead {
            source,
            generation,
            epoch: base.epoch,
            deadline: base.started + budget,
        });
        self.lease.recheck.notify_one();
    }

    pub(crate) fn retire_if_changed(&self, source: u64, args: &Value) {
        if args["frame"].as_u64() != Some(source) {
            return;
        }
        let point = match args["action"].as_str() {
            Some("press" | "type") => None,
            Some("click" | "move" | "drag" | "scroll") => {
                let Some(p) = self.desktop.desktop_point(args) else {
                    return;
                };
                Some(p)
            }
            _ => return,
        };
        let Some(previous) = self.desktop.watch_source().filter(|v| v.number == source) else {
            return;
        };
        let Ok(latest) = self.lease.latest.try_lock() else {
            return;
        };
        if let Some(c) = latest.as_ref().filter(|c| {
            c.source == source
                && self.lease.valid(c.generation)
                && c.frame.started.elapsed() < FRESH
                && c.frame.started > previous.started
                && c.frame.number == self.desktop.next.load(AtomicOrdering::Acquire)
        }) {
            if effects::invalidates(&previous, &c.frame, point) {
                self.desktop
                    .invalid_through
                    .fetch_max(source, AtomicOrdering::AcqRel);
            }
        }
    }

    pub(crate) fn pause(&self) {
        self.lease.generation.fetch_or(1, AtomicOrdering::AcqRel);
        self.lease.clear();
        self.lease.sampled.notify_one();
    }

    pub(crate) fn resume(&self) {
        let paused = self.lease.generation.load(AtomicOrdering::Acquire);
        if paused % 2 == 1
            && self
                .lease
                .generation
                .compare_exchange(
                    paused,
                    paused.wrapping_add(1),
                    AtomicOrdering::AcqRel,
                    AtomicOrdering::Acquire,
                )
                .is_ok()
        {
            // Retain a wakeup even if the previous blocking capture has
            // not returned yet. There is exactly one consumer per lease.
            self.lease.resumed.notify_one();
        }
    }

    pub(crate) fn changed_since(&self, frame: u64) -> bool {
        self.desktop.ready_candidate(&self.lease, frame)
    }

    /// Only the controller may promote a candidate at a model boundary.
    /// A missed promotion keeps the previously published observation intact.
    pub(crate) async fn publish_if_changed(&self, frame: u64) -> Option<View> {
        let candidate = self.lease.candidate(Some(frame))?;
        let lease = self.lease.clone();
        let actor = self.desktop.clone();
        // Keep the blocking job read-only. Cancelling this future during
        // revalidation cannot publish a ghost frame or retire the old one.
        let candidate = tokio::task::spawn_blocking(move || {
            if actor.watch_source()?.number != frame {
                return None;
            }
            actor.revalidate(&lease, candidate)
        })
        .await
        .ok()??;
        let _gate = self.desktop.gate.try_lock().ok()?;
        let _sample = self.desktop.sampling.try_lock().ok()?;
        self.desktop.promote(&self.lease, candidate, false)
    }
}

impl Desktop {
    fn ready_candidate(&self, lease: &Lease, frame: u64) -> bool {
        lease.latest.lock().ok().is_some_and(|slot| {
            slot.as_ref().is_some_and(|candidate| {
                candidate.source == frame
                    && lease.valid(candidate.generation)
                    && candidate.fresh_at(Instant::now())
                    && self.next.load(AtomicOrdering::Acquire) == candidate.frame.number
                    && platform::foreground_matches(&candidate.frame.windows)
                    && self.watch_source().is_some_and(|base| {
                        base.number == frame && compatible_view(&base, &candidate.frame)
                    })
            })
        })
    }

    /// Called before acquiring the camera gate, so a late candidate can
    /// still arrive. Keep the same absolute deadline, never start a new one.
    pub(in crate::tools) async fn await_scheduled_read(&self, turn: &str) {
        let Some(lease) = self.text_watch.lock().ok().and_then(|w| w.upgrade()) else {
            return;
        };
        let Some(read) = lease.take_read(turn) else {
            return;
        };
        if self
            .watch_source()
            .is_none_or(|f| f.number != read.source || f.epoch != read.epoch)
        {
            return;
        }
        let remaining = read.deadline.saturating_duration_since(Instant::now());
        lease
            .wait_for_readback(read.generation, remaining, || {
                read.epoch != physical_epoch() || self.ready_candidate(&lease, read.source)
            })
            .await;
    }

    pub(crate) fn watch_text(
        self: &Arc<Self>,
        turn_id: &str,
        cancel: CancellationToken,
        session_stop: CancellationToken,
        read_only: bool,
        capture_ms: u64,
    ) -> TextWatch {
        let lease = Arc::new(Lease {
            turn: turn_id.to_owned(),
            cancel,
            session_stop,
            done: CancellationToken::new(),
            generation: AtomicU64::new(0),
            resumed: tokio::sync::Notify::new(),
            recheck: tokio::sync::Notify::new(),
            pending_read: Mutex::default(),
            sampled: tokio::sync::Notify::new(),
            latest: Mutex::default(),
        });
        if let Some(old) = std::mem::replace(
            &mut *self.text_watch.lock().unwrap(),
            Arc::downgrade(&lease),
        )
        .upgrade()
        {
            old.stop();
        }
        let watch = TextWatch {
            desktop: self.clone(),
            lease: lease.clone(),
        };
        if turn_id.is_empty() || self.max_age != TEXT_MAX_AGE || !lease.valid(0) {
            lease.stop();
            return watch;
        }
        let actor = self.clone();
        tokio::spawn(async move {
            let mut delay = initial_delay(read_only, capture_ms);
            while let Some((generation, recheck)) = lease.next_sample(delay).await {
                let worker = actor.clone();
                let bound = lease.clone();
                let began = Instant::now();
                let sample = tokio::task::spawn_blocking(move || worker.stage(&bound, generation));
                let result = tokio::select! {
                    biased;
                    _ = lease.done.cancelled() => break,
                    _ = lease.cancel.cancelled() => break,
                    _ = lease.session_stop.cancelled() => break,
                    result = sample => result.ok().flatten(),
                };
                let mut slot = lease.latest.lock().unwrap();
                let changed = result.as_ref().is_some_and(|c| {
                    slot.as_ref().is_none_or(|old| {
                        old.frame.fingerprint != c.frame.fingerprint
                            || old.source != c.source
                            || old.generation != c.generation
                    })
                });
                delay = next_delay(delay, began.elapsed(), changed || recheck);
                *slot = result.filter(|c| lease.valid(c.generation));
                drop(slot);
                lease.sampled.notify_one();
            }
            lease.clear();
            lease.done.cancel();
        });
        watch
    }

    fn watch_source(&self) -> Option<Evidence> {
        let _gate = self.gate.try_lock().ok()?;
        let frames = self.frames.try_lock().ok()?;
        let camera = self.camera.try_lock().ok()?;
        let frame = frames.back()?;
        if !frame.published
            || frame.reviewing
            || frame.number <= self.invalid_through.load(AtomicOrdering::Acquire)
            || frame.effective_start().elapsed() >= self.max_age
            || !matches!(frame.framing, Framing::Full)
            || camera.mode != frame.framing
            || camera.switching
            || camera.switched_to.is_some()
            || self.before_input.try_lock().ok()?.is_some()
            || !frame.epoch.is_monitored()
            || frame.epoch != physical_epoch()
        {
            return None;
        }
        // The last foreground may no longer own the desktop. It is the
        // baseline for a new observation, never the target of the new one.
        Some(frame.clone())
    }

    fn stage(&self, lease: &Lease, generation: u64) -> Option<Candidate> {
        // Never queue native work behind another turn or an unresponsive
        // provider. The entire provisional frame is discarded on a miss.
        static SLOT: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _permit = SLOT.try_lock().ok()?;
        let base = self.watch_source()?;
        let number = self.next.load(AtomicOrdering::Acquire);
        if !lease.valid(generation) {
            return None;
        }
        // A menu, transient popup, or foreground switch can have identical
        // colors to what it covers. A changed stack still needs a fresh view.
        // Unchanged desktops require no encoding or UIA scan. Raw motion
        // pixels never leave this probe and grant no input.
        let started = Instant::now();
        let mut windows = platform::fast_surfaces().ok()?;
        if !lease.valid(generation) || base.epoch != physical_epoch() {
            return None;
        }
        // Pin the approved projection. In particular an explicit one-screen
        // view must not jump to another monitor on a foreground change.
        let mapping = base.capture_mapping();
        let queue = readback::queue();
        let mut pixels = mapping.read().ok()?;
        let structural = stack_changed(&base, &windows);
        if !structural && !significant(&base, &pixels) {
            return None;
        }
        if !lease.valid(generation) || self.watch_source()?.number != base.number {
            return None;
        }
        let masks = masking::protect(&mut windows, mapping, &mut pixels, true).ok()?;
        if !lease.valid(generation)
            || base.epoch != physical_epoch()
            || !platform::foreground_matches(&windows)
            || (!structural && !significant(&base, &pixels))
        {
            return None;
        }
        let shell = super::shell_scene::Layer::detect(&windows);
        let label = if base.view == base.mapping {
            shell.map_or("FULL", super::shell_scene::Layer::header)
        } else {
            "ACTIVE"
        };
        let fingerprint = blake3::hash(pixels.as_raw());
        // Reuse encoded bytes only after a fresh, masked pixel read and
        // only at the identical mapping, generation and frame number.
        let reusable = lease
            .latest
            .lock()
            .ok()?
            .as_ref()
            .filter(|old| {
                old.source == base.number
                    && old.generation == generation
                    && old.frame.number == number
                    && old.frame.fingerprint == fingerprint
                    && old.frame.view == base.view
                    && old.frame.redacted == masks.any
                    && old.frame.shell == shell
                    && !stack_changed(&old.frame, &windows)
            })
            .map(|old| old.frame.jpeg.clone());
        let reused_encoding = reusable.is_some();
        let jpeg = match reusable {
            Some(encoded) => encoded,
            None => Arc::new(
                peek::encode_pixels(self, &base, &pixels, number, label, None)
                    .ok()?
                    .0,
            ),
        };
        let mut frame = Evidence {
            number,
            started,
            taskbar_hits: platform::taskbar::capture(&windows, mapping.view, &pixels, base.epoch),
            switch_target: None,
            windows,
            published: false,
            reviewing: false,
            review_credit: Duration::ZERO,
            capture_ms: started.elapsed().as_millis() as u64,
            inventory_retried: false,
            privacy_retried: false,
            reused_encoding,
            redacted: masks.any,
            foreground_recovered: masks.foreground_recovered,
            shell,
            comparison: None,
            foreground_verified: false,
            // Never inherit focus/selection from the old receiver.
            input_state: None,
            marker: None,
            guide_ink: None,
            fingerprint,
            pixels: Arc::new(pixels),
            jpeg,
            // Topology, mode and physical epoch are still the initial ones.
            ..base.clone()
        };
        // retire_if_changed compares the staged candidate *before*
        // revalidation. Missing state there would reject every gesture
        // whenever any other part of the screen had repainted.
        frame.input_state =
            readback::State::observe(queue, frame.visible_foreground(), &frame.windows, |w| {
                effects::visible(&frame.windows, frame.view, &frame.pixels, w)
            });
        if !lease.valid(generation)
            || self.watch_source()?.number != base.number
            || self.next.load(AtomicOrdering::Acquire) != number
            || frame.started.elapsed() >= MAX_SAMPLE_AGE
            || !compatible_view(&base, &frame)
        {
            return None;
        }
        Some(Candidate {
            source: base.number,
            generation,
            frame,
            ready: Instant::now(),
        })
    }

    pub(super) fn prepared_text_view(&self, turn: &str) -> Option<View> {
        let lease = self.text_watch.lock().ok()?.upgrade()?;
        if lease.turn != turn {
            return None;
        }
        let candidate = self.revalidate(&lease, lease.candidate(None)?)?;
        self.promote(&lease, candidate, true)
    }

    fn revalidate(&self, lease: &Lease, mut candidate: Candidate) -> Option<Candidate> {
        if !candidate.fresh_at(Instant::now()) {
            return None;
        }
        let frame = &mut candidate.frame;
        if !lease.valid(candidate.generation)
            || frame.epoch != physical_epoch()
            || self.next.load(AtomicOrdering::Acquire) != frame.number
            || !platform::foreground_matches(&frame.windows)
        {
            return None;
        }
        // Re-check the same input generation, window ownership, mapping,
        // privacy masks and pixels before publishing. Reuse only the JPEG.
        let started = Instant::now();
        let mut current = platform::fast_surfaces().ok()?;
        let mapping = frame.capture_mapping();
        let target = identity(frame.visible_foreground()?);
        if !lease.valid(candidate.generation) || frame.epoch != physical_epoch() {
            return None;
        }
        let queue = readback::queue();
        let mut pixels = mapping.read().ok()?;
        let masks = masking::protect(&mut current, mapping, &mut pixels, true).ok()?;
        if !lease.valid(candidate.generation)
            || frame.epoch != physical_epoch()
            || !platform::foreground_matches(&current)
            || !current
                .iter()
                .find(|w| w.focused && !w.observation_only && !w.minimized)
                .is_some_and(|w| identity(w) == target)
        {
            return None;
        }
        let previous = self.frames.lock().ok()?.back()?.clone();
        if previous.number != candidate.source
            || !(stack_changed(&previous, &current) || significant(&previous, &pixels))
        {
            return None;
        }
        frame.reused_encoding = masks.any == frame.redacted
            && masks.foreground_recovered == frame.foreground_recovered
            && pixels == *frame.pixels;
        if !frame.reused_encoding {
            // An animation or even the clock can change the fresh image.
            // Never pair the candidate's old JPEG with the new geometry.
            frame.redacted = masks.any;
            frame.foreground_recovered = masks.foreground_recovered;
            frame.fingerprint = blake3::hash(pixels.as_raw());
            let label = if frame.view == frame.mapping {
                "FULL"
            } else {
                "ACTIVE"
            };
            frame.jpeg = Arc::new(
                peek::encode_pixels(self, frame, &pixels, frame.number, label, None)
                    .ok()?
                    .0,
            );
            frame.pixels = Arc::new(pixels);
        }
        frame.taskbar_hits =
            platform::taskbar::capture(&current, frame.view, &frame.pixels, frame.epoch);
        frame.switch_target = None;
        frame.windows = current;
        frame.input_state =
            readback::State::observe(queue, frame.visible_foreground(), &frame.windows, |w| {
                effects::visible(&frame.windows, frame.view, &frame.pixels, w)
            });
        // This is a second independent read with new masks and input
        // state. Reset queue time only after it completed successfully.
        frame.started = started;
        candidate.ready = Instant::now();
        Some(candidate)
    }

    fn promote(&self, lease: &Lease, candidate: Candidate, explicit: bool) -> Option<View> {
        let mut frames = self.frames.lock().ok()?;
        let camera = self.camera.lock().ok()?;
        let mut pending = self.before_input.lock().ok()?;
        if !candidate.fresh_at(Instant::now()) {
            return None;
        }
        let Candidate {
            source,
            generation,
            mut frame,
            ..
        } = candidate;
        let last = frames.back()?;
        let baseline = if explicit {
            let old = pending.as_ref()?;
            if old.number != source || old.dispatch_epoch.is_some() {
                return None;
            }
            *old
        } else {
            if pending.is_some() || source <= self.invalid_through.load(AtomicOrdering::Acquire) {
                return None;
            }
            Baseline::from_frame(last)
        };
        if !lease.valid(generation)
            || frame.epoch != physical_epoch()
            || !platform::foreground_matches(&frame.windows)
            || !last.published
            || last.reviewing
            || last.number != source
            || !compatible_view(last, &frame)
            || last.effective_start().elapsed() >= self.max_age
            || camera.mode != frame.framing
            || camera.switching
            || camera.switched_to.is_some()
        {
            return None;
        }
        // A new foreground is a read, never a verified switch or a grant
        // for the old receiver. Keep the baseline's sameReceiver=false even
        // when both windows currently display identical pixels.
        let pixels_changed = baseline.compare(&mut frame, None).ok()?;
        if !pixels_changed && !stack_changed(last, &frame.windows) {
            return None;
        }
        self.next
            .compare_exchange(
                frame.number,
                frame.number + 1,
                AtomicOrdering::AcqRel,
                AtomicOrdering::Acquire,
            )
            .ok()?;
        self.invalid_through
            .store(frame.number - 1, AtomicOrdering::Release);
        pending.take();
        frame.published = true;
        frame.capture_ms = frame.started.elapsed().as_millis() as u64;
        let view = View {
            number: frame.number,
            changed: pixels_changed,
            jpeg: frame.jpeg.as_ref().clone(),
        };
        frames.back_mut()?.jpeg = Arc::default();
        frames.push_back(frame);
        while frames.len() > 4 {
            frames.pop_front();
        }
        Some(view)
    }
}

fn compatible_view(base: &Evidence, frame: &Evidence) -> bool {
    base.epoch == frame.epoch
        && base.capture_mapping() == frame.capture_mapping()
        && base.framing == frame.framing
        && matches!(frame.framing, Framing::Full)
        && frame.marker.is_none()
        && frame.visible_foreground().is_some()
}

fn stack_changed(base: &Evidence, current: &[WindowSnapshot]) -> bool {
    let view = base.view;
    let relevant = |w: &&WindowSnapshot| {
        !w.minimized
            && w.width > 0
            && w.height > 0
            && i64::from(w.x) < i64::from(view.x) + i64::from(view.width)
            && i64::from(w.y) < i64::from(view.y) + i64::from(view.height)
            && i64::from(w.x) + i64::from(w.width) > i64::from(view.x)
            && i64::from(w.y) + i64::from(w.height) > i64::from(view.y)
    };
    // Include ownership, focus, geometry and ordering. Titles may include a
    // clock or changing document names and are never used as a motion signal.
    let key = |w: &WindowSnapshot| (identity(w), w.focused, w.x, w.y, w.width, w.height);
    !base
        .windows
        .iter()
        .filter(relevant)
        .map(key)
        .eq(current.iter().filter(relevant).map(key))
}

// Probe the entire authorized image, including secondary displays and
// popups outside the active window. A thin progress bar or a small cursor
// alone cannot satisfy both the changed-row and per-row thresholds.
fn significant(base: &Evidence, pixels: &RgbaImage) -> bool {
    // Static workspaces dominate long model calls. Exact matches take a
    // single vectorised slice comparison, with no pixel conversion or hash.
    if base.pixels.dimensions() != pixels.dimensions() || base.pixels.as_raw() == pixels.as_raw() {
        return false;
    }
    changed_rows(&base.pixels, pixels)
}

fn changed_rows(previous: &RgbaImage, pixels: &RgbaImage) -> bool {
    let mut rows = 0;
    for y in (0..pixels.height()).step_by(4) {
        let mut count = 0;
        for x in (0..pixels.width()).step_by(4) {
            let a = previous.get_pixel(x, y);
            let b = pixels.get_pixel(x, y);
            if a[3] == 0 || b[3] == 0 || !(0..3).any(|i| a[i].abs_diff(b[i]) >= 28) {
                continue;
            }
            count += 1;
            if count >= 8 {
                rows += 1;
                if rows >= 4 {
                    return true;
                }
                break;
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::super::tests::desktop_frame;
    use super::*;

    #[test]
    #[ignore = "Synthetic pixel comparison timing, no display capture"]
    fn fast_continuous_still_frame_series() {
        let mut frame = desktop_frame();
        frame.pixels = Arc::new(RgbaImage::from_pixel(
            1280,
            720,
            image::Rgba([128, 36, 92, 255]),
        ));
        let pixels = (*frame.pixels).clone();
        let series = |fast: bool| {
            let mut times = Vec::new();
            for _ in 0..21 {
                let start = Instant::now();
                let pixels = std::hint::black_box(&pixels);
                let changed = if fast {
                    significant(&frame, pixels)
                } else {
                    changed_rows(&frame.pixels, pixels)
                };
                assert!(!std::hint::black_box(changed));
                times.push(start.elapsed().as_micros() as u64);
            }
            times.sort_unstable();
            [times[10], times[18]]
        };
        eprintln!(
            "STILL_FRAME_SERIES {}",
            serde_json::json!({
                "samples":21,"unit":"us","baselineP50P90":series(false),"currentP50P90":series(true)
            })
        );
    }

    #[test]
    fn fast_continuous_target_drift_retires_before_click_without_rebinding_the_image() {
        let mut base = desktop_frame();
        base.input_state = Some(readback::State {
            foreground: identity(&base.windows[0]),
            focus: Some(11),
            selection: None,
            caret: None,
            menu: readback::Menu::Closed,
        });
        let mut fresh = base.clone();
        let hit = (-500, 180);
        fresh.input_state = None;
        assert!(
            effects::invalidates(&base, &fresh, Some(hit)),
            "unknown menu state"
        );
        fresh.input_state = base.input_state;
        fresh.input_state.as_mut().unwrap().focus = Some(12);
        assert!(
            effects::invalidates(&base, &fresh, None),
            "new typing focus"
        );
        fresh.input_state = base.input_state;
        assert!(!effects::invalidates(&base, &fresh, Some(hit)));
        for y in 0..200 {
            for x in 600..850 {
                Arc::make_mut(&mut fresh.pixels).put_pixel(x, y, image::Rgba([60, 80, 80, 255]));
            }
        }
        assert!(
            !effects::invalidates(&base, &fresh, Some(hit)),
            "unrelated monitor"
        );
        for y in 65..155 {
            for x in 200..304 {
                Arc::make_mut(&mut fresh.pixels).put_pixel(x, y, image::Rgba([120, 60, 70, 255]));
            }
        }
        assert!(effects::invalidates(&base, &fresh, Some(hit)));
        fresh = base.clone();
        fresh.windows[0].focused = false;
        fresh.windows[1].focused = true;
        assert!(effects::invalidates(&base, &fresh, None));
        assert!(effects::invalidates(&base, &fresh, Some(hit)));
    }

    #[test]
    fn fast_continuous_ignores_overlay_clock_and_single_pointer_motion() {
        let mut frame = desktop_frame();
        frame.marker = Some((12, 15));
        let mut pixels = (*frame.pixels).clone();
        let mut draw = |left, top, width, height| {
            for y in top..top + height {
                for x in left..left + width {
                    pixels.put_pixel(x, y, image::Rgba([20, 225, 65, 255]));
                }
            }
            significant(&frame, &pixels)
        };
        assert!(!draw(25, 0, 140, 7), "clock");
        assert!(!draw(120, 120, 22, 24), "cursor");
        assert!(draw(520, 20, 120, 90), "outside receiver on second display");
    }

    #[test]
    fn fast_continuous_accepts_a_new_foreground_as_observation_only() {
        let base = desktop_frame();
        let mut next = base.clone();
        next.number += 1;
        next.windows[0].focused = false;
        next.windows[1].focused = true;
        assert!(compatible_view(&base, &next));
        assert!(stack_changed(&base, &next.windows));
        // Even a pixel-identical owner switch is a different observation.
        assert!(!Baseline::from_frame(&base)
            .compare(&mut next, None)
            .unwrap());
        assert_eq!(next.metadata()["sameReceiver"], false);
        assert_eq!(next.metadata()["foregroundVerified"], false);
        assert!(next.metadata()["inputEpochMatched"].is_null());
        next.windows[1].observation_only = true;
        assert!(!compatible_view(&base, &next));
        next.windows[1].observation_only = false;
        next.view.x += 1;
        assert!(!compatible_view(&base, &next));
    }

    #[test]
    fn fast_continuous_detects_popup_stack_but_respects_explicit_monitor_scope() {
        let mut base = desktop_frame();
        let mut windows = base.windows.clone();
        let mut popup = windows[1].clone();
        popup.id = 88;
        popup.window_class = "#32768".into();
        popup.width = 24;
        popup.height = 18;
        windows.insert(0, popup);
        assert!(stack_changed(&base, &windows));
        base.framing = Framing::Detail(0, 0);
        base.view.width = 1000;
        assert!(
            !stack_changed(&base, &windows),
            "second monitor is outside the explicit view"
        );
        windows[0].x = -240;
        assert!(stack_changed(&base, &windows));
        let mut wrong = base.clone();
        wrong.framing = Framing::Full;
        assert!(!compatible_view(&base, &wrong));
    }

    #[test]
    fn fast_continuous_slow_capture_does_not_consume_its_wait_budget() {
        let frame = desktop_frame();
        let start = frame.started;
        let mut c = Candidate {
            source: 399,
            generation: 0,
            frame,
            ready: start + Duration::from_millis(1021),
        };
        assert!(c.fresh_at(c.ready + Duration::from_millis(45)));
        assert!(!c.fresh_at(c.ready + FRESH));
        c.ready = start + MAX_SAMPLE_AGE - Duration::from_millis(1);
        assert!(c.fresh_at(c.ready));
        assert!(!c.fresh_at(start + MAX_SAMPLE_AGE));
        assert_eq!(c.frame.started, start);
    }

    #[tokio::test]
    async fn fast_continuous_expires_on_pause_stop_or_replacement_without_mutating_the_actor() {
        let desktop = Arc::new(Desktop {
            max_age: TEXT_MAX_AGE,
            ..Default::default()
        });
        let token = CancellationToken::new();
        let watch = desktop.watch_text("one", token.clone(), CancellationToken::new(), false, 0);
        let stage = || Candidate {
            source: 399,
            generation: 0,
            frame: desktop_frame(),
            ready: Instant::now(),
        };
        *watch.lease.latest.lock().unwrap() = Some(stage());
        assert!(watch.lease.candidate(Some(398)).is_none());
        watch.pause();
        assert!(watch.lease.candidate(None).is_none());
        watch.resume();
        assert!(!watch.lease.valid(0));
        assert!(watch.lease.valid(2));
        let stop = CancellationToken::new();
        let second = desktop.watch_text("two", token.clone(), stop.clone(), false, 0);
        assert!(!watch.lease.valid(2));
        *second.lease.latest.lock().unwrap() = Some(stage());
        assert!(desktop.prepared_text_view("one").is_none());
        stop.cancel();
        assert!(second.publish_if_changed(399).await.is_none());
        assert!(desktop.frames.lock().unwrap().is_empty());
        let third = desktop.watch_text("three", token.clone(), CancellationToken::new(), false, 0);
        token.cancel();
        assert!(!third.lease.valid(0));
        let done = third.lease.done.clone();
        drop(third);
        assert!(done.is_cancelled());
    }

    fn test_lease() -> Lease {
        Lease {
            turn: "synthetic".into(),
            cancel: CancellationToken::new(),
            session_stop: CancellationToken::new(),
            done: CancellationToken::new(),
            generation: AtomicU64::new(0),
            resumed: tokio::sync::Notify::new(),
            recheck: tokio::sync::Notify::new(),
            pending_read: Mutex::default(),
            sampled: tokio::sync::Notify::new(),
            latest: Mutex::default(),
        }
    }

    #[test]
    fn fast_continuous_recheck_deadline_is_turn_local_single_use_and_generation_bound() {
        let lease = test_lease();
        let ticket = || PendingRead {
            source: 42,
            generation: 0,
            epoch: InputEpoch::default(),
            deadline: Instant::now() + Duration::from_secs(1),
        };
        *lease.pending_read.lock().unwrap() = Some(ticket());
        assert!(lease.take_read("other-turn").is_none());
        assert_eq!(lease.take_read("synthetic").unwrap().source, 42);
        assert!(lease.take_read("synthetic").is_none());
        *lease.pending_read.lock().unwrap() = Some(PendingRead {
            deadline: Instant::now(),
            ..ticket()
        });
        assert!(lease.take_read("synthetic").is_none());
        *lease.pending_read.lock().unwrap() = Some(ticket());
        lease.generation.store(2, AtomicOrdering::Release);
        assert!(lease.take_read("synthetic").is_none());
        *lease.pending_read.lock().unwrap() = Some(PendingRead {
            generation: 2,
            ..ticket()
        });
        lease.stop();
        assert!(lease.take_read("synthetic").is_none());
    }

    #[tokio::test(start_paused = true)]
    async fn fast_continuous_recheck_overlaps_dispatch_without_extending_the_deadline() {
        for (ready_after, expected) in [(20, 65), (90, 90), (300, 180)] {
            let lease = test_lease();
            let ms = Duration::from_millis;
            let start = tokio::time::Instant::now();
            let ready = std::cell::Cell::new(false);
            let publish = async {
                tokio::time::sleep(ms(ready_after)).await;
                ready.set(true);
                lease.sampled.notify_one();
            };
            let read = async {
                tokio::time::sleep(ms(65)).await;
                lease
                    .wait_for_readback(0, ms(180).saturating_sub(start.elapsed()), || ready.get())
                    .await;
                let elapsed = start.elapsed().as_millis();
                assert!((expected..=expected + 2).contains(&elapsed));
            };
            tokio::join!(publish, read);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn fast_continuous_recheck_ends_on_candidate_stop_or_absolute_deadline() {
        let lease = test_lease();
        let mut sample = Box::pin(lease.next_sample(PERIOD));
        assert!(futures::poll!(&mut sample).is_pending());
        lease.recheck.notify_one();
        assert_eq!(sample.await, Some((0, true)));
        let limit = Duration::from_millis(280);
        let ready = std::cell::Cell::new(true);
        let mut current = Box::pin(lease.wait_for_readback(0, limit, || ready.get()));
        assert!(futures::poll!(&mut current).is_ready());
        ready.set(false);
        let mut changed = Box::pin(lease.wait_for_readback(0, limit, || ready.get()));
        assert!(futures::poll!(&mut changed).is_pending());
        tokio::time::advance(Duration::from_millis(70)).await;
        ready.set(true);
        lease.sampled.notify_one();
        assert!(futures::poll!(&mut changed).is_ready());
        let mut quiet = Box::pin(lease.wait_for_readback(0, limit, || false));
        assert!(futures::poll!(&mut quiet).is_pending());
        tokio::time::advance(Duration::from_millis(210)).await;
        lease.sampled.notify_one();
        assert!(futures::poll!(&mut quiet).is_pending());
        tokio::time::advance(Duration::from_millis(71)).await;
        assert!(futures::poll!(&mut quiet).is_ready());
        let mut stopped = Box::pin(lease.wait_for_readback(0, limit, || false));
        assert!(futures::poll!(&mut stopped).is_pending());
        lease.session_stop.cancel();
        assert!(futures::poll!(&mut stopped).is_ready());
    }

    #[tokio::test]
    #[ignore = "offline wall-time comparison using synthetic sampler events; no desktop or model"]
    async fn fast_continuous_recheck_wall_times() {
        for (delay, limit) in [(0, 240), (80, 240), (180, 240), (300, 360), (500, 240)] {
            let lease = test_lease();
            let ready = std::cell::Cell::new(delay == 0);
            let start = Instant::now();
            let immediate = ready.get();
            let publish = async {
                tokio::time::sleep(Duration::from_millis(delay)).await;
                ready.set(true);
                lease.sampled.notify_one();
            };
            let read = async {
                lease
                    .wait_for_readback(0, Duration::from_millis(limit), || ready.get())
                    .await;
                (ready.get(), start.elapsed())
            };
            let (_, (adaptive, elapsed)) = tokio::join!(publish, read);
            println!("candidate_ms={delay} cap_ms={limit} immediate_hit={immediate} adaptive_hit={adaptive} wait_ms={:.2}",
                elapsed.as_secs_f64() * 1000.);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn fast_continuous_sleeps_through_review_and_resets_idle_delay_after_input() {
        let watch = TextWatch {
            desktop: Arc::new(Desktop::default()),
            lease: Arc::new(test_lease()),
        };
        let mut next = Box::pin(watch.lease.next_sample(Duration::from_millis(900)));
        assert!(futures::poll!(&mut next).is_pending());
        watch.pause();
        tokio::time::advance(Duration::from_secs(10)).await;
        assert!(futures::poll!(&mut next).is_pending());
        watch.resume();
        assert!(futures::poll!(&mut next).is_pending());
        tokio::time::advance(PERIOD).await;
        assert_eq!(next.await, Some((2, false)));
        watch.pause();
        watch.lease.session_stop.cancel();
        assert_eq!(watch.lease.next_sample(PERIOD).await, None);
    }

    #[tokio::test]
    #[ignore = "Use scripts/test-nexa-desktop.ps1 with the disposable foreground reference. Captures the current display locally without sending input."]
    async fn fast_continuous_observes_private_fixture_change() {
        use std::{fs, path::PathBuf};
        let directory =
            PathBuf::from(std::env::var_os("NEXA_DESKTOP_FIXTURE").expect("No isolated fixture"));
        let pid = fs::read_to_string(directory.join("reference-pid"))
            .unwrap()
            .trim()
            .parse::<u32>()
            .unwrap();
        let active = || platform::foreground_receiver().is_some_and(|(_, p, _)| p == pid);
        assert!(
            pid != 0 && active(),
            "The disposable reference must be foreground before capture"
        );
        let desktop = Desktop::for_conversation("fixture-continuous-only");
        let token = CancellationToken::new();
        let stop = CancellationToken::new();
        let turn = "isolated-reference";
        let first = desktop
            .sample_text_view(Some(turn))
            .expect("initial capture");
        assert!(active() && physical_epoch().is_monitored());
        let target = fs::read_to_string(directory.join("change-target"))
            .expect("the second fixture must supply its marker center");
        let mut coords = target.split_whitespace().map(|n| n.parse::<i32>().unwrap());
        let point = (coords.next().unwrap(), coords.next().unwrap());
        let marker = |number: u64| {
            let frames = desktop.frames.lock().unwrap();
            let scene = frames.back().unwrap();
            assert_eq!(scene.number, number);
            assert!(
                scene.view == scene.mapping && scene.layered,
                "need a layered full desktop"
            );
            let reference = scene
                .visible_foreground()
                .expect("reference must be visible");
            assert_eq!(reference.pid, pid);
            assert!(
                point.0 < reference.x
                    || point.1 < reference.y
                    || point.0.abs_diff(reference.x) >= reference.width
                    || point.1.abs_diff(reference.y) >= reference.height,
                "marker must be outside the focused window"
            );
            let (x, y) = marker_pixel(scene.view, point).expect("marker is off the desktop");
            let color = *scene.pixels.get_pixel(x as u32, y as u32);
            assert_eq!(color[3], 255, "marker is masked");
            color
        };
        let before = marker(first.number);
        let watch = desktop.watch_text(turn, token.clone(), stop.clone(), false, 0);
        assert!(!watch.changed_since(first.number));
        let start = Instant::now();
        fs::write(directory.join("change"), "1").unwrap();
        let fresh = tokio::time::timeout(Duration::from_secs(8), async {
            loop {
                assert!(active(), "Reference lost foreground");
                if watch.changed_since(first.number) {
                    assert!(
                        desktop.frame_metadata(first.number).is_some(),
                        "background sampling displaced the published frame"
                    );
                    if let Some(view) = watch.publish_if_changed(first.number).await {
                        break view;
                    }
                }
                tokio::time::sleep(Duration::from_millis(30)).await;
            }
        })
        .await
        .expect("no verified desktop change outside the foreground");
        assert!(active() && fresh.changed && fresh.number > first.number);
        assert!(!fresh.jpeg.is_empty() && first.jpeg != fresh.jpeg);
        assert!(desktop.frame_metadata(first.number).is_none());
        let after = marker(fresh.number);
        assert!(
            (0..3).any(|i| before[i].abs_diff(after[i]) >= 48),
            "external marker did not change"
        );
        let metadata = desktop
            .frame_metadata(fresh.number)
            .expect("published fresh frame");
        assert_eq!(metadata["baselineFrame"], first.number);
        assert_eq!(metadata["sameReceiver"], true);
        println!(
            "continuous_change_ms={} reused_encoding={} verified_same_receiver=true outside_foreground=true",
            start.elapsed().as_millis(),
            metadata["reusedEncoding"]
        );
        stop.cancel();
        tokio::time::timeout(Duration::from_secs(1), watch.lease.done.cancelled())
            .await
            .expect("stop did not terminate sampling");
        assert!(watch.lease.latest.lock().unwrap().is_none());
        assert!(!watch.changed_since(fresh.number));
    }
}
