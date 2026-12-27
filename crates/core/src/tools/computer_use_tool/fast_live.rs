//! A Fast session observes the composed Windows desktop. Only a single
//! action binds a window, using the frame the caller actually saw.
use super::fast_frame::{adapt, encode_marked};
mod label;
mod speech_view;
use super::*;
use crate::agent::fast_window_action::{bind, PointUnits};
use crate::tools::computer_input::{physical_epoch, InputEpoch};
use image::{buffer::ConvertBuffer, RgbaImage};
use serde_json::{json, Value};
pub use speech_view::SpeechView;

const MAX_AGE: Duration = Duration::from_secs(6);
const TEXT_MAX_AGE: Duration = Duration::from_secs(24);
const MENU_VISIBILITY: Duration = Duration::from_millis(900);
type DisplayRects = Arc<Vec<[i32; 4]>>;
type ResolvedTarget<'a> = (&'a WindowSnapshot, Vec<(i32, i32)>);
const STALE: &str = "The desktop changed. Wait for a fresh frame before acting.";

#[derive(Clone)]
struct Evidence {
    published: bool,
    reviewing: bool,
    number: u64,
    started: Instant,
    review_credit: Duration,
    capture_ms: u64,
    reused_encoding: bool,
    epoch: InputEpoch,
    redacted: bool,
    displays: DisplayRects,
    topology: u64,
    comparison: Option<Comparison>,
    foreground_verified: bool,
    fingerprint: blake3::Hash,
    marker: Option<(i32, i32)>,
    guide_ink: Option<[u8; 3]>,
    layered: bool,
    // Actions retain a bounded sample after releasing the frame lock. Never
    // copy a whole desktop bitmap or its encoded image for a keyboard chord.
    jpeg: Arc<String>,
    mapping: ScreenMapping,
    pixels: Arc<RgbaImage>,
    windows: Vec<WindowSnapshot>,
    view: ScreenMapping,
}

// Keep the decision frame separate from the delivery fence. A changed
// fingerprint can describe a cursor animation or a different viewport.
#[derive(Clone, Copy)]
struct Baseline {
    number: u64,
    fingerprint: blake3::Hash,
    view: ScreenMapping,
    target: Option<(u64, u32, u64)>,
    point: Option<(i32, i32)>,
    dispatch_epoch: Option<InputEpoch>,
}

#[derive(Clone, Copy)]
struct Comparison {
    baseline: u64,
    same_view: bool,
    same_receiver: Option<bool>,
    input_epoch_matched: Option<bool>,
}

fn identity(w: &WindowSnapshot) -> (u64, u32, u64) {
    (w.id, w.pid, w.process_started_at_100ns)
}

impl Baseline {
    fn from_frame(f: &Evidence) -> Self {
        Self {
            number: f.number,
            fingerprint: f.fingerprint,
            view: f.view,
            target: f
                .windows
                .iter()
                .find(|w| w.focused && !w.observation_only)
                .map(identity),
            point: None,
            dispatch_epoch: None,
        }
    }

    fn compare(
        self,
        frame: &mut Evidence,
        current: Option<InputEpoch>,
    ) -> Result<bool, &'static str> {
        if frame.number <= self.number
            || self
                .dispatch_epoch
                .is_some_and(|epoch| epoch != frame.epoch || current != Some(epoch))
        {
            return Err("Input changed before readback. The earlier action must not be replayed.");
        }
        let same_receiver = self.target.map(|id| {
            let current = match self.point {
                Some(point) => frame.at(point),
                None => frame
                    .windows
                    .iter()
                    .find(|w| w.focused && !w.observation_only),
            };
            current.map(identity) == Some(id)
        });
        let same_view = self.view == frame.view;
        frame.comparison = Some(Comparison {
            baseline: self.number,
            same_view,
            same_receiver,
            input_epoch_matched: self
                .dispatch_epoch
                .filter(|e| e.is_monitored())
                .map(|_| true),
        });
        Ok(same_view && frame.fingerprint != self.fingerprint)
    }
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Framing {
    #[default]
    Active,
    Full,
    App((u64, u32, u64)),
    Detail(i32, i32),
    Aim(i32, i32),
    Pointer(i32, i32),
}

/// Inverse of Evidence::point, inclusive of both edge pixels. The frame
/// encoder adds the header exactly once, after projecting this position.
fn marker_pixel(view: ScreenMapping, (x, y): (i32, i32)) -> Option<(i32, i32)> {
    let axis = |p: i32, start: i32, len: i32, pixels: i32| {
        let delta = i64::from(p) - i64::from(start);
        let span = i64::from(len) - 1;
        if span < 1 || pixels < 2 || !(0..=span).contains(&delta) {
            return None;
        }
        Some(((delta * i64::from(pixels - 1) + span / 2) / span) as i32)
    };
    Some((
        axis(x, view.x, view.width, view.image_width)?,
        axis(y, view.y, view.height, view.image_height)?,
    ))
}

#[derive(Default)]
struct Camera {
    mode: Framing,
    cross: Option<(i32, i32)>,
    layered_until: Option<Instant>,
    switching: bool,
    switched_to: Option<SwitchTarget>,
}

#[derive(Clone, Copy)]
struct SwitchTarget {
    receiver: (u64, u32, u64),
    physical: InputEpoch,
    settled: Instant,
}

impl SwitchTarget {
    fn matches(self, frame: &Evidence) -> bool {
        // Never fall back to the bar's remembered recipient for an Alt+Tab.
        let mut focused = frame.windows.iter().filter(|w| w.focused);
        focused.next().is_some_and(|w| {
            !w.observation_only
                && !w.minimized
                && (w.id, w.pid, w.process_started_at_100ns) == self.receiver
        }) && focused.next().is_none()
    }

    fn verified(self, frame: &Evidence) -> bool {
        self.matches(frame)
            && platform::foreground_receiver() == Some(self.receiver)
            && physical_epoch() == self.physical
    }
}

/// Continue local sampling while the Windows switcher is visible, but
/// publish no intermediate image. Drop also covers cancellation and errors.
pub(in crate::tools) struct WindowSwitch<'a> {
    desktop: &'a Desktop,
    target: Option<SwitchTarget>,
}

impl WindowSwitch<'_> {
    pub(in crate::tools) fn finish(self, handle: u64, physical: InputEpoch) -> bool {
        let Some(receiver) = platform::foreground_receiver().filter(|r| r.0 == handle) else {
            return false;
        };
        self.commit(receiver, physical)
    }

    pub(in crate::tools) fn commit(
        mut self,
        receiver: (u64, u32, u64),
        physical: InputEpoch,
    ) -> bool {
        if physical_epoch() != physical {
            return false;
        }
        self.target = Some(SwitchTarget {
            receiver,
            physical,
            settled: Instant::now(),
        });
        true
    }

    // A tab shortcut is allowed to change the document but must not hand
    // subsequent inputs to another app when the last tab closes.
    pub(in crate::tools) fn finish_tab(
        self,
        receiver: (u64, u32, u64),
        physical: InputEpoch,
    ) -> bool {
        platform::foreground_receiver() == Some(receiver) && self.commit(receiver, physical)
    }
}

impl Drop for WindowSwitch<'_> {
    fn drop(&mut self) {
        let _frames = self.desktop.frames.lock().unwrap();
        let mut camera = self.desktop.camera.lock().unwrap();
        // Invalidate even a capture still encoding on the sampler thread.
        // Keep before_input for the live action's own change comparison.
        self.desktop.discard_previous();
        *camera = Camera {
            switched_to: self.target,
            ..Camera::default()
        };
    }
}

/// The uploader and the live tool read the same sampler independently.
/// Cancellation can drop the tool future at any await. Keep the uploader
/// blocked until a verified view or discard the interrupted sample first.
struct Readback<'a> {
    desktop: &'a Desktop,
    accepted: bool,
}

impl Drop for Readback<'_> {
    fn drop(&mut self) {
        let _frames = self.desktop.frames.lock().unwrap();
        if !self.accepted {
            self.desktop.discard_previous();
        }
        self.desktop.camera.lock().unwrap().switching = false;
    }
}

impl Camera {
    fn layered(&self) -> bool {
        self.layered_until
            .is_some_and(|until| Instant::now() < until)
    }
}

pub struct Desktop {
    pub(in crate::tools) drafts:
        Arc<tokio::sync::Mutex<crate::tools::nexa_desktop::draft::DraftGuard>>,
    max_age: Duration,
    pub(in crate::tools) gate: tokio::sync::Mutex<()>,
    pub(crate) session_id: uuid::Uuid,
    camera: Mutex<Camera>,
    frames: Mutex<VecDeque<Evidence>>,
    next: AtomicU64,
    invalid_through: AtomicU64,
    sampled: tokio::sync::watch::Sender<()>,
    before_input: Mutex<Option<Baseline>>,
    sampling: Mutex<()>,
    speech_view: speech_view::Pending,
    layout: Mutex<Option<(u64, DisplayRects)>>,
}

/// A pending dialog reserves one published image. Never hold a mutex while
/// waiting for a person. Dropping the request cancels the reservation.
pub struct FrameReview {
    desktop: Arc<Desktop>,
    number: u64,
    began: Instant,
}

impl FrameReview {
    pub fn approved(self) {
        let mut frames = self.desktop.frames.lock().unwrap();
        let waited = self.began.elapsed();
        if waited <= crate::approval::TOOL_APPROVAL_TIMEOUT {
            if let Some(frame) = frames.iter_mut().find(|f| f.number == self.number) {
                // Charge model time as before. The target, pixels, user-input
                // epoch and invalidation watermark are deliberately unchanged.
                frame.review_credit += waited;
            }
        }
    }
}

impl Drop for FrameReview {
    fn drop(&mut self) {
        let mut frames = self.desktop.frames.lock().unwrap();
        if let Some(frame) = frames.iter_mut().find(|f| f.number == self.number) {
            frame.reviewing = false;
        }
    }
}

// Match the original desktop sampling grid exactly, including when part of
// a window is off screen. Padding keeps guard coordinates window-relative.
pub(super) fn window_pixels(
    view: ScreenMapping,
    image: &RgbaImage,
    window: &WindowSnapshot,
) -> Result<RgbaImage, String> {
    let axis = |origin: i32, length: u32, start: i32, span: i32, samples: i32| {
        let ratio = f64::from(samples) / f64::from(span);
        let offset = ((f64::from(origin) - f64::from(start)) * ratio).round() as i64;
        let size = (f64::from(length) * ratio).round() as i64;
        if size <= 0 || size > 4096 || offset >= i64::from(samples) || offset + size <= 0 {
            return Err(STALE);
        }
        Ok((offset, size as u32))
    };
    let (x, w) = axis(window.x, window.width, view.x, view.width, view.image_width)?;
    let (y, h) = axis(
        window.y,
        window.height,
        view.y,
        view.height,
        view.image_height,
    )?;
    if x >= 0
        && y >= 0
        && x + i64::from(w) <= i64::from(image.width())
        && y + i64::from(h) <= i64::from(image.height())
    {
        return Ok(image::imageops::crop_imm(image, x as u32, y as u32, w, h).to_image());
    }
    let mut crop = RgbaImage::new(w, h);
    image::imageops::replace(&mut crop, image, -x, -y);
    Ok(crop)
}

impl Evidence {
    fn effective_start(&self) -> Instant {
        self.started + self.review_credit
    }

    fn metadata(&self) -> Value {
        let v = self.view;
        let d = self.mapping;
        let band = super::fast_frame::BAND as i32;
        let comparison = self.comparison;
        json!({
            "backend":"desktop_gdi", "frame":self.number, "captureMs":self.capture_ms,
            "reusedEncoding": self.reused_encoding,
            "ageMs":self.started.elapsed().as_millis() as u64,
            "image":{"width":v.image_width,"height":v.image_height+band,"band":band},
            "view":{"x":v.x,"y":v.y,"width":v.width,"height":v.height},
            "desktop":{"x":d.x,"y":d.y,"width":d.width,"height":d.height},
            "displays":self.displays.iter().enumerate().map(|(i,r)|json!({"index":i,
                "x":r[0],"y":r[1],"width":r[2],"height":r[3]})).collect::<Vec<_>>(),
            "redacted":self.redacted,"foregroundVerified":self.foreground_verified, "baselineFrame":comparison.map(|c|c.baseline),
            "sameView":comparison.map(|c|c.same_view),
            "sameReceiver":comparison.and_then(|c|c.same_receiver),
            // A verified switch already compared the exact receiver and
            // physical input epoch even if the old view was never captured.
            "inputEpochMatched":if self.foreground_verified {Some(true)} else {comparison.and_then(|c|c.input_epoch_matched)}
        })
    }
    fn browser_receiver(&self, class: &str, path_hash: &str) -> Option<&WindowSnapshot> {
        // Do not use the panel's remembered focus here. A local proposal
        // needs a published image of the actual foreground browser.
        let mut focused = self.windows.iter().filter(|w| w.focused);
        let w = focused.next()?;
        if focused.next().is_some()
            || w.observation_only
            || w.minimized
            || w.modal_owner.is_some()
            || w.window_class != class
            || w.executable_path_hash != path_hash
        {
            return None;
        }
        let overlaps = |start: i32, width: u32, view: i32, extent: i32| {
            i64::from(start) < i64::from(view) + i64::from(extent)
                && i64::from(start) + i64::from(width) > i64::from(view)
        };
        (overlaps(w.x, w.width, self.view.x, self.view.width)
            && overlaps(w.y, w.height, self.view.y, self.view.height))
        .then_some(w)
    }

    fn at(&self, (x, y): (i32, i32)) -> Option<&WindowSnapshot> {
        // Do not search through the first covering window for a more
        // convenient receiver. Windows must independently confirm the hit.
        self.windows
            .iter()
            .find(|w| {
                x >= w.x && y >= w.y && x.abs_diff(w.x) < w.width && y.abs_diff(w.y) < w.height
            })
            .filter(|w| !w.observation_only)
    }

    fn focused(&self) -> Option<&WindowSnapshot> {
        let mut focused = self.windows.iter().filter(|w| w.focused);
        let receiver = focused.next();
        if focused.next().is_some() {
            return None;
        }
        if let Some(w) = receiver.filter(|w| !w.observation_only) {
            return Some(w);
        }
        // Only a verified focus hint owned by the interactive bar can
        // replace an absent or host-owned foreground. Never guess by z-order.
        let id = platform::focused_control_target(&self.windows)?;
        self.windows
            .iter()
            .find(|w| w.id == id && !w.observation_only && !w.minimized)
    }

    fn point(&self, args: &Value, x: &str, y: &str) -> Result<(i32, i32), String> {
        let axis = |key: &str, offset: i32, extent: i32| {
            let n = args[key]
                .as_f64()
                .filter(|v| (0.0..=1000.).contains(v))
                .ok_or("Invalid desktop point")?;
            offset
                .checked_add((n * f64::from(extent - 1) / 1000.).round() as i32)
                .ok_or(STALE)
        };
        let m = self.view;
        Ok((axis(x, m.x, m.width)?, axis(y, m.y, m.height)?))
    }

    fn resolve(&self, args: &mut Value) -> Result<ResolvedTarget<'_>, String> {
        if matches!(args["action"].as_str(), Some("press" | "type")) {
            return Ok((self.focused().ok_or(STALE)?, Vec::new()));
        }
        let first = self.point(args, "x", "y")?;
        let window = self.at(first).ok_or(STALE)?;
        let mut points = vec![first];
        if args["action"] == "drag" {
            let end = self.point(args, "to_x", "to_y")?;
            if self.at(end) != Some(window) {
                return Err("Both drag endpoints must belong to one visible window.".into());
            }
            points.push(end);
        }
        let local = |v: i32, origin: i32, length: u32| {
            1000. * f64::from(v.abs_diff(origin)) / f64::from(length.saturating_sub(1).max(1))
        };
        for (&(x, y), (kx, ky)) in points.iter().zip([("x", "y"), ("to_x", "to_y")]) {
            args[kx] = json!(local(x, window.x, window.width));
            args[ky] = json!(local(y, window.y, window.height));
        }
        Ok((window, points))
    }

    fn capture_mapping(&self) -> monitors::DesktopMapping {
        monitors::DesktopMapping {
            full: self.mapping,
            view: self.view,
            layered: self.layered,
            topology: self.topology,
        }
    }

    // Extending a text turn's inference budget requires live evidence.
    // The old image is never rebound to a changed surface.
    fn verify_slow_sample(&self, target: Option<&WindowSnapshot>) -> Result<(), String> {
        if self.started.elapsed() < MAX_AGE {
            return Ok(());
        }
        let mut windows = platform::fast_surfaces().map_err(|_| STALE)?;
        let mut pixels = self.capture_mapping().read()?;
        redact_private(
            &mut windows,
            self.view,
            &mut pixels,
            platform::fast_private_window,
        );
        if !platform::foreground_matches(&windows)
            || !self.same_slow_view(&windows, &pixels, target)?
        {
            return Err(STALE.into());
        }
        Ok(())
    }

    fn same_slow_view(
        &self,
        windows: &[WindowSnapshot],
        pixels: &RgbaImage,
        target: Option<&WindowSnapshot>,
    ) -> Result<bool, String> {
        let Some(target) = target else {
            return Ok(windows == self.windows && blake3::hash(pixels.as_raw()) == self.fingerprint);
        };
        // An unrelated taskbar clock or video on another monitor must not
        // invalidate approval. Require identical pixels over the entire
        // receiver and identical ownership, focus, geometry and occluders.
        let relevant = |w: &&WindowSnapshot| {
            let overlaps = |x: i32, width: u32, y: i32, span: u32| {
                i64::from(x) < i64::from(y) + i64::from(span)
                    && i64::from(y) < i64::from(x) + i64::from(width)
            };
            w.focused
                || w.id == target.id
                || (overlaps(w.x, w.width, target.x, target.width)
                    && overlaps(w.y, w.height, target.y, target.height))
        };
        if !self
            .windows
            .iter()
            .filter(relevant)
            .eq(windows.iter().filter(relevant))
        {
            return Ok(false);
        }
        Ok(window_pixels(self.view, &self.pixels, target)?
            == window_pixels(self.view, pixels, target)?)
    }

    fn observation(&self, target: &WindowSnapshot) -> Result<ObservedWindow, String> {
        let pixels = window_pixels(self.view, &self.pixels, target)?;
        let mut observed = ObservedWindow::from_inventory(target.clone());
        observed.image_width = Some(pixels.width());
        observed.image_height = Some(pixels.height());
        observed.native_image_width = Some(target.width);
        observed.native_image_height = Some(target.height);
        observed.screenshot_signature = Some(frame_signature(&pixels));
        let mut guard = frame_guard(&pixels);
        guard.desktop = Some(self.capture_mapping());
        observed.screenshot_guard = Some(guard);
        Ok(observed)
    }
}

impl Default for Desktop {
    fn default() -> Self {
        Self {
            session_id: uuid::Uuid::new_v4(),
            drafts: Default::default(),
            max_age: MAX_AGE,
            gate: Default::default(),
            camera: Mutex::default(),
            frames: Mutex::default(),
            before_input: Mutex::default(),
            sampling: Mutex::default(),
            speech_view: Mutex::default(),
            layout: Mutex::default(),
            next: AtomicU64::new(100 + (uuid::Uuid::new_v4().as_u128() % 800) as u64),
            invalid_through: AtomicU64::new(0),
            sampled: tokio::sync::watch::channel(()).0,
        }
    }
}

// Keep known password-manager and Windows credential surfaces out of the
// provider image. Mark the entire covered region unavailable for input.
fn redact_private(
    windows: &mut [WindowSnapshot],
    mapping: ScreenMapping,
    pixels: &mut RgbaImage,
    sensitive: impl Fn(&WindowSnapshot) -> bool,
) -> bool {
    let mut redacted = false;
    for w in windows {
        let name = w.app_name.to_lowercase();
        if !matches!(
            name.trim_end_matches(".exe"),
            "1password"
                | "bitwarden"
                | "keepass"
                | "keepassxc"
                | "dashlane"
                | "credentialuibroker"
                | "logonui"
                | "lockapp"
                | "consent"
                | "winlogon"
        ) && !sensitive(w)
        {
            continue;
        }
        w.observation_only = true;
        redacted = true;
        let axis = |v: i64, start: i32, len: i32, size: u32, round: bool| {
            let pos = (v - i64::from(start)) as f64 * f64::from(size) / f64::from(len);
            (if round { pos.ceil() } else { pos.floor() }).clamp(0., f64::from(size)) as u32
        };
        let left = axis(w.x.into(), mapping.x, mapping.width, pixels.width(), false);
        let right = axis(
            i64::from(w.x) + i64::from(w.width),
            mapping.x,
            mapping.width,
            pixels.width(),
            true,
        );
        let top = axis(
            w.y.into(),
            mapping.y,
            mapping.height,
            pixels.height(),
            false,
        );
        let bottom = axis(
            i64::from(w.y) + i64::from(w.height),
            mapping.y,
            mapping.height,
            pixels.height(),
            true,
        );
        for row in pixels
            .as_flat_samples_mut()
            .samples
            .chunks_exact_mut(mapping.image_width as usize * 4)
            .skip(top as usize)
            .take((bottom - top) as usize)
        {
            row[left as usize * 4..right as usize * 4].fill(0);
        }
    }
    redacted
}

impl Desktop {
    /// Only text-bar turns share a camera. A voice session supplies its own
    /// camera and cannot inherit an earlier screen or desktop grant.
    pub(in crate::tools) fn for_conversation(scope: &str) -> Arc<Self> {
        type Cameras = VecDeque<(String, Instant, Arc<Desktop>)>;
        static CAMERAS: OnceLock<Mutex<Cameras>> = OnceLock::new();
        let mut cache = CAMERAS.get_or_init(Default::default).lock().unwrap();
        let idle = |camera: &Arc<Desktop>| Arc::strong_count(camera) == 1;
        cache.retain(|(_, at, camera)| !idle(camera) || at.elapsed() < Duration::from_secs(600));
        let camera = if let Some(i) = cache.iter().position(|(s, ..)| s == scope) {
            cache.remove(i).unwrap().2
        } else {
            while cache.len() >= 4 {
                let Some(i) = cache.iter().position(|(_, _, c)| idle(c)) else {
                    break;
                };
                cache.remove(i);
            }
            let camera = Arc::new(Self {
                max_age: TEXT_MAX_AGE,
                ..Self::default()
            });
            // Expire screen pixels even if this conversation goes idle.
            if let Ok(runtime) = tokio::runtime::Handle::try_current() {
                let weak = Arc::downgrade(&camera);
                runtime.spawn(async move {
                    loop {
                        tokio::time::sleep(MAX_AGE).await;
                        let Some(camera) = weak.upgrade() else { break };
                        camera.frames.lock().unwrap().retain(|f| {
                            f.reviewing || f.effective_start().elapsed() < camera.max_age
                        });
                    }
                });
            }
            camera
        };
        cache.push_back((scope.to_owned(), Instant::now(), camera.clone()));
        camera
    }

    pub fn review(self: &Arc<Self>, args: &Value) -> Result<Option<FrameReview>, String> {
        if matches!(
            args["action"].as_str(),
            Some("open_app" | "open_url" | "observe" | "list_windows")
        ) || crate::live_analysis::fast_control::absolute_look(args)
        {
            return Ok(None);
        }
        let number = args["frame"].as_u64().ok_or(STALE)?;
        let mut frames = self.frames.lock().unwrap();
        let began = Instant::now();
        if number <= self.invalid_through.load(AtomicOrdering::Acquire)
            || frames.iter().any(|f| f.reviewing)
        {
            return Err(STALE.into());
        }
        let frame = frames
            .iter_mut()
            .find(|f| {
                f.number == number
                    && f.published
                    && began.duration_since(f.effective_start()) < self.max_age
            })
            .ok_or(STALE)?;
        frame.reviewing = true;
        Ok(Some(FrameReview {
            desktop: self.clone(),
            number,
            began,
        }))
    }

    /// Every image is a single sample of the virtual desktop. Missing
    /// hit-test metadata only prevents input on that frame.
    pub fn sample(&self) -> Result<(String, bool), String> {
        let _single = self
            .sampling
            .try_lock()
            .map_err(|_| "Desktop sampler is busy")?;
        self.sample_locked(None)
    }

    /// Text requests own the sampler through publication. A later request
    /// cannot pair its number with JPEG bytes from an earlier capture.
    pub(in crate::tools) fn sample_text_view(
        &self,
        turn: Option<&str>,
    ) -> Result<crate::live_analysis::control_session::View, String> {
        let _single = self
            .sampling
            .try_lock()
            .map_err(|_| "Desktop sampler is busy")?;
        let (jpeg, _) = self.sample_locked(turn)?;
        let (number, changed) = self.publish_text_view().ok_or(STALE)?;
        Ok(crate::live_analysis::control_session::View {
            number,
            jpeg,
            changed: changed.unwrap_or(false),
        })
    }

    pub fn frame_metadata(&self, number: u64) -> Option<Value> {
        let frames = self.frames.lock().ok()?;
        let f = frames.iter().find(|frame| {
            frame.number == number
                && frame.published
                && frame.number > self.invalid_through.load(AtomicOrdering::Acquire)
                && frame.effective_start().elapsed() < self.max_age
        })?;
        Some(f.metadata())
    }

    /// A fresh intermediate image cannot renew the source authorization.
    /// Take this deadline before the first gesture consumes its frame.
    pub(in crate::tools) fn published_deadline(&self, number: u64) -> Option<Instant> {
        let frames = self.frames.lock().ok()?;
        let frame = frames.iter().find(|f| {
            f.number == number
                && f.published
                && !f.reviewing
                && number > self.invalid_through.load(AtomicOrdering::Acquire)
        })?;
        frame
            .effective_start()
            .checked_add(self.max_age)
            .filter(|deadline| *deadline > Instant::now())
    }

    fn displays(&self, topology: u64) -> DisplayRects {
        let mut cache = self.layout.lock().unwrap();
        if let Some((current, layouts)) = cache.as_ref() {
            if *current == topology {
                return layouts.clone();
            }
        }
        // Device IDs, names and interface paths never enter model context.
        let mut layouts: Vec<_> = monitors::monitors()
            .unwrap_or_default()
            .into_iter()
            .map(|m| [m.x, m.y, m.width, m.height])
            .collect();
        layouts.sort_unstable();
        let layouts = Arc::new(layouts);
        if !layouts.is_empty() {
            *cache = Some((topology, layouts.clone()));
        }
        layouts
    }

    fn sample_locked(&self, turn: Option<&str>) -> Result<(String, bool), String> {
        // Reserve before reading any window state. A transition can invalidate
        // this frame while the compositor or encoder is still working.
        let number = self.next.fetch_add(1, AtomicOrdering::Relaxed);
        let started = Instant::now();
        let epoch = physical_epoch();
        let mut windows =
            platform::fast_surfaces().map_err(|_| "Desktop visibility information unavailable")?;
        let (mode, cross, layered) = {
            let c = self.camera.lock().unwrap();
            (c.mode, c.cross, c.layered())
        };
        let center = match mode {
            Framing::Full => None,
            Framing::App(owner) => {
                let w = windows
                    .iter()
                    .find(|w| identity(w) == owner && !w.minimized && !w.observation_only)
                    .ok_or(STALE)?;
                Some((w.x + w.width as i32 / 2, w.y + w.height as i32 / 2))
            }
            Framing::Detail(x, y) | Framing::Aim(x, y) | Framing::Pointer(x, y) => Some((x, y)),
            Framing::Active => cross
                .or_else(|| {
                    windows
                        .iter()
                        .find(|w| w.focused && !w.observation_only)
                        .map(|w| (w.x + w.width as i32 / 2, w.y + w.height as i32 / 2))
                })
                .or_else(|| platform::cursor_position().ok()),
        };
        let detail = matches!(
            mode,
            Framing::Detail(..) | Framing::Aim(..) | Framing::Pointer(..)
        );
        let capture = monitors::desktop_mapping(center, detail, layered)?;
        let (mapping, view) = (capture.full, capture.view);
        let mut pixels = capture.read()?;
        let redacted = redact_private(
            &mut windows,
            view,
            &mut pixels,
            platform::fast_private_window,
        );
        if let Framing::App(owner) = mode {
            if !windows
                .iter()
                .any(|w| identity(w) == owner && !w.observation_only && !w.minimized)
            {
                return Err("The selected app is no longer available for observation.".into());
            }
        }
        if !platform::foreground_matches(&windows) {
            // Never pair a newly focused application's pixels with the
            // previous owner's privacy masks or published input grants.
            let _frames = self.frames.lock().unwrap();
            self.discard_previous();
            return Err(STALE.into());
        }
        let fingerprint = blake3::hash(pixels.as_raw());
        let marker = match mode {
            Framing::Aim(x, y) | Framing::Pointer(x, y) => marker_pixel(view, (x, y)),
            _ => cross.and_then(|point| marker_pixel(view, point)),
        };
        {
            let mut frames = self.frames.lock().unwrap();
            if frames
                .back()
                .is_some_and(|f| f.mapping != mapping || f.topology != capture.topology)
            {
                frames.clear();
            }
            let pending = self.camera.lock().unwrap().switching;
            if let Some(last) = frames.back().filter(|last| {
                marker == last.marker
                    && !pending
                    && last.epoch == epoch
                    && last.started.elapsed() < MAX_AGE / 2
                    && !last.reviewing
                    && last.layered == layered
                    && last.view == view
                    && last.fingerprint == fingerprint
                    && last.windows == windows
                    && last.number > self.invalid_through.load(AtomicOrdering::Acquire)
            }) {
                self.sampled.send_replace(());
                return Ok((last.jpeg.as_ref().clone(), false));
            }
        }
        let label = match mode {
            Framing::Aim(..) => "AIM 2X",
            Framing::Pointer(..) => "TIP 2X",
            Framing::Detail(..) => "2X",
            _ if view == mapping => "FULL",
            _ => "ACTIVE",
        };
        let displays = self.displays(capture.topology);
        let mut frame = Evidence {
            published: false,
            reviewing: false,
            number,
            started,
            review_credit: Duration::ZERO,
            capture_ms: 0,
            reused_encoding: false,
            redacted,
            displays,
            topology: capture.topology,
            epoch,
            comparison: None,
            foreground_verified: false,
            fingerprint,
            marker,
            guide_ink: None,
            layered,
            mapping,
            pixels: Arc::new(pixels),
            windows,
            jpeg: Arc::default(),
            view,
        };
        let warmed = turn.filter(|_| mode == Framing::Active).and_then(|turn| {
            let stage = self.speech_view.lock().ok()?.upgrade()?;
            stage.take(turn, &frame)
        });
        frame.reused_encoding = warmed.is_some();
        frame.jpeg = if let Some(data) = warmed {
            data
        } else {
            Arc::new(encode_marked(&frame.pixels.as_ref().convert(), number, label, marker)?.0)
        };
        frame.capture_ms = started.elapsed().as_millis() as u64;
        let data = frame.jpeg.as_ref().clone();
        let mut frames = self.frames.lock().unwrap();
        // Intermediate local samples must not evict frames the model is
        // still using. Retain the latest plus bounded published history.
        frames.retain(|f| {
            f.reviewing || (f.published && f.effective_start().elapsed() < self.max_age)
        });
        if let Some(last) = frames.back_mut() {
            last.jpeg = Arc::default();
        }
        frames.push_back(frame);
        while frames.len() > 4 {
            let i = usize::from(frames[0].reviewing);
            frames.remove(i);
        }
        self.sampled.send_replace(());
        Ok((data, true))
    }

    pub fn publish_latest(&self) -> Option<u64> {
        self.publish(false).map(|(number, _)| number)
    }

    // A skipped capture must still notice a physical handoff, a foreground
    // switch or a pending readback. Never wait for the compositor lock here.
    pub fn refresh_due(&self) -> bool {
        self.frames.try_lock().is_ok_and(|frames| {
            frames.back().is_none_or(|last| {
                last.number <= self.invalid_through.load(AtomicOrdering::Acquire)
                    || last.epoch != physical_epoch()
                    || !platform::foreground_matches(&last.windows)
            })
        })
    }

    pub(in crate::tools) fn publish_text_view(&self) -> Option<(u64, Option<bool>)> {
        self.publish(true)
    }

    /// In-memory loop detection only. A new label or crosshair cannot make
    /// unchanged desktop pixels new evidence. Never use this to grant input.
    pub(crate) fn published_fingerprint(&self, source: Option<u64>) -> Option<blake3::Hash> {
        let frames = self.frames.lock().ok()?;
        let frame = frames.iter().rev().find(|f| {
            f.published
                && !f.reviewing
                && source.is_none_or(|n| n == f.number)
                && f.number > self.invalid_through.load(AtomicOrdering::Acquire)
                && f.effective_start().elapsed() < self.max_age
        })?;
        let mut hash = blake3::Hasher::new();
        hash.update(frame.fingerprint.as_bytes());
        let v = frame.view;
        for coordinate in [v.x, v.y, v.width, v.height, v.image_width, v.image_height] {
            hash.update(&coordinate.to_le_bytes());
        }
        if let Some(w) = frame.windows.iter().find(|w| w.focused) {
            hash.update(&w.id.to_le_bytes());
            hash.update(&w.process_started_at_100ns.to_le_bytes());
        }
        Some(hash.finalize())
    }

    fn publish(&self, text: bool) -> Option<(u64, Option<bool>)> {
        let mut frames = self.frames.lock().ok()?;
        let last = frames.back_mut()?;
        if last.number <= self.invalid_through.load(AtomicOrdering::Acquire)
            || last.effective_start().elapsed() >= self.max_age
            || last.reviewing
        {
            return None;
        }
        let mut camera = self.camera.lock().ok()?;
        if camera.switching {
            return None;
        }
        if let Some(target) = camera.switched_to.filter(|_| !text) {
            // A cancelled socket may never enter readback. Release the
            // orphaned reservation once its input evidence has expired.
            if target.settled.elapsed() < MAX_AGE {
                return None;
            }
            camera.switched_to = None;
            self.discard_previous();
            return None;
        }
        if text {
            if let Some(to) = camera.switched_to.take() {
                if !to.verified(last) {
                    self.discard_previous();
                    return None;
                }
                last.foreground_verified = true;
            }
        }
        let mut pending = self.before_input.lock().ok()?;
        if text || pending.is_none() {
            camera.cross = None;
        }
        // sample() reports a cache miss for every invalidated input frame.
        // Compare the actual pixels here just as the live readback does.
        // The uploader must leave the live command's comparison intact.
        let changed = if text {
            match pending.take() {
                Some(before) => {
                    match before.compare(last, before.dispatch_epoch.map(|_| physical_epoch())) {
                        Ok(changed) => Some(changed),
                        Err(_) => {
                            self.discard_previous();
                            return None;
                        }
                    }
                }
                None => None,
            }
        } else {
            None
        };
        last.published = true;
        Some((last.number, changed))
    }

    /// A look changes only the camera. Its next frame has its own mapping.
    pub(in crate::tools) fn select_app(
        &self,
        scope: &str,
        token: &str,
        id: u64,
    ) -> Result<(), CoreError> {
        let window = observed_window(Some(scope), token, id)?;
        if window.screenshot_guard.is_some()
            || window.snapshot.observation_only
            || window.snapshot.minimized
        {
            return Err(CoreError::InvalidInput(STALE.into()));
        }
        let frames = self.frames.lock().unwrap();
        let mut camera = self.camera.lock().unwrap();
        camera.mode = Framing::App(identity(&window.snapshot));
        camera.cross = None;
        self.invalidate(&frames);
        Ok(())
    }

    pub fn look(&self, args: &Value) -> Result<(), String> {
        let frames = self.frames.lock().unwrap();
        let mode = match args["view"].as_str().unwrap_or("detail") {
            "desktop" => Framing::Full,
            "active" => Framing::Active,
            "pointer" => {
                let _dpi = platform::PhysicalPixels::enter().map_err(|_| STALE)?;
                let (x, y) = platform::cursor_position().map_err(|_| STALE)?;
                Framing::Pointer(x, y)
            }
            "aim" | "detail" => {
                let n = args["frame"].as_u64().ok_or(STALE)?;
                let frame = frames
                    .iter()
                    .find(|f| {
                        f.published
                            && !f.reviewing
                            && f.number == n
                            && f.effective_start().elapsed() < self.max_age
                            && n > self.invalid_through.load(AtomicOrdering::Acquire)
                    })
                    .ok_or(STALE)?;
                let mut point = json!({"action":"move","frame":n,"x":args["x"],"y":args["y"]});
                adapt(&mut point, frame.view.image_height as u32)?;
                let (x, y) = frame.point(&point, "x", "y")?;
                if args["view"] == "aim" {
                    Framing::Aim(x, y)
                } else {
                    Framing::Detail(x, y)
                }
            }
            _ => return Err("Invalid camera view".into()),
        };
        let mut camera = self.camera.lock().unwrap();
        camera.mode = mode;
        camera.cross = None;
        self.invalidate(&frames);
        Ok(())
    }

    fn invalidate(&self, frames: &VecDeque<Evidence>) {
        *self.before_input.lock().unwrap() = frames.back().map(Baseline::from_frame);
        self.discard_previous();
    }

    fn discard_previous(&self) {
        self.invalid_through.store(
            self.next.load(AtomicOrdering::Acquire).saturating_sub(1),
            AtomicOrdering::Release,
        );
    }

    pub(in crate::tools) fn begin_switch(&self) -> WindowSwitch<'_> {
        self.camera.lock().unwrap().switching = true;
        WindowSwitch {
            desktop: self,
            target: None,
        }
    }

    pub fn delivered(&self, gesture: &str, layered: bool) {
        let point = if matches!(gesture, "click" | "drag" | "move") {
            platform::PhysicalPixels::enter()
                .ok()
                .and_then(|_dpi| platform::cursor_position().ok())
        } else {
            None
        };
        let _frames = self.frames.lock().unwrap();
        let mut cam = self.camera.lock().unwrap();
        // Do not let a sample begun during the gesture become its result.
        self.discard_previous();
        cam.mode = Framing::Active;
        cam.cross = point;
        if layered {
            cam.layered_until = Some(Instant::now() + MENU_VISIBILITY);
        }
    }

    /// Subscribe to the continuous sampler. Never stop it, re-enter capture
    /// from a tool task, or accept a sample that started before delivery.
    pub async fn readback(&self) -> Result<crate::live_analysis::control_session::View, String> {
        let mut updates = self.sampled.subscribe();
        let (settle_menu, switched_to, before, after, fence) = {
            let _frames = self.frames.lock().unwrap();
            let mut camera = self.camera.lock().unwrap();
            if camera.switching {
                return Err(STALE.into());
            }
            camera.switching = true;
            self.discard_previous();
            (
                camera.layered(),
                camera.switched_to.take(),
                self.before_input.lock().unwrap().take(),
                Instant::now(),
                self.invalid_through.load(AtomicOrdering::Acquire),
            )
        };
        let mut read = Readback {
            desktop: self,
            accepted: false,
        };
        // An absolute budget also covers continuous but ineligible samples.
        // An expired readback cannot be classified as pre-dispatch staleness.
        let deadline =
            tokio::time::Instant::now() + crate::live_analysis::control_session::READBACK_BUDGET;
        loop {
            if tokio::time::Instant::now() >= deadline
                || !matches!(
                    tokio::time::timeout_at(deadline, updates.changed()).await,
                    Ok(Ok(()))
                )
            {
                return Err("No fresh post-action evidence. Do not replay input.".into());
            }
            let mut frames = self.frames.lock().unwrap();
            if self.invalid_through.load(AtomicOrdering::Acquire) != fence {
                return Err("Readback superseded. Do not replay input.".into());
            }
            let Some(frame) = frames
                .back_mut()
                .filter(|f| f.started >= after && f.number > fence && !f.reviewing)
            else {
                continue;
            };
            if settle_menu && frame.started.duration_since(after) < Duration::from_millis(240) {
                continue;
            }
            let changed = match before {
                Some(b) => b.compare(frame, b.dispatch_epoch.map(|_| physical_epoch()))?,
                None => false,
            };
            if !changed
                && before.is_some()
                && frame.started.duration_since(after) < Duration::from_millis(150)
            {
                continue;
            }
            if switched_to.is_some_and(|to| !to.verified(frame)) {
                return Err("Foreground changed during switch verification.".into());
            }
            frame.foreground_verified = switched_to.is_some();
            read.accepted = true;
            frame.published = true;
            self.camera.lock().unwrap().cross = None;
            return Ok(crate::live_analysis::control_session::View {
                number: frame.number,
                jpeg: frame.jpeg.as_ref().clone(),
                changed,
            });
        }
    }

    /// Resolve a proposal without consuming it. The same receiver must
    /// still own the foreground after a focus handoff or a compound input.
    pub fn field_key(&self, args: &Value) -> Option<blake3::Hash> {
        if !args["text"].is_string() {
            return None;
        }
        let point = if args["action"] == "click" {
            Some(self.desktop_point(args)?)
        } else {
            None
        };
        super::editor_identity(self.receiver(args)?, point)
    }

    pub fn receiver(&self, args: &Value) -> Option<(u64, u32, u64)> {
        self.with_receiver(args, |w| (w.id, w.pid, w.process_started_at_100ns))
    }

    pub(in crate::tools) fn desktop_point(&self, args: &Value) -> Option<(i32, i32)> {
        let n = args["frame"].as_u64()?;
        let frames = self.frames.lock().ok()?;
        let frame = frames.iter().find(|f| {
            f.number == n && f.published && n > self.invalid_through.load(AtomicOrdering::Acquire)
        })?;
        let mut point = json!({"action":"move","frame":n,"x":args["x"],"y":args["y"]});
        adapt(&mut point, frame.view.image_height as u32).ok()?;
        frame.point(&point, "x", "y").ok()
    }

    /// Evidence for a single explicit browser command. This never captures
    /// pixels, reads a browser API, launches a program or grants input.
    pub fn foreground_browser_frame(&self) -> Option<u64> {
        // Registration lookup may need a cold index. Do it before taking
        // frame locks, then verify identity and the physical input epoch.
        let browser = super::foreground_browser()?;
        let class = browser.browser_class()?;
        let path_hash = browser.path_hash();
        let frames = self.frames.lock().ok()?;
        let camera = self.camera.lock().ok()?;
        if camera.switching
            || camera.switched_to.is_some()
            || !matches!(camera.mode, Framing::Active | Framing::Full)
        {
            return None;
        }
        let evidence = frames.iter().rev().find(|frame| frame.published)?;
        if evidence.reviewing
            || evidence.effective_start().elapsed() >= MAX_AGE
            || evidence.number <= self.invalid_through.load(AtomicOrdering::Acquire)
        {
            return None;
        }
        let receiver = evidence.browser_receiver(class, &path_hash)?;
        platform::check_fast_surface(receiver, &[], false).ok()?;
        Some(evidence.number)
    }

    pub(in crate::tools) fn receiver_epoch(&self, args: &Value) -> Option<InputEpoch> {
        self.with_receiver(args, |w| w.input_epoch)
    }

    /// Transient approval preview only. Never include a document or tab title.
    pub(in crate::tools) fn receiver_label(&self, args: &Value) -> Option<String> {
        self.with_receiver(args, |w| {
            let app: String = w
                .app_name
                .chars()
                .filter(|c| !c.is_control())
                .take(80)
                .collect();
            format!("{app} (window {})", w.id)
        })
    }

    fn with_receiver<T>(
        &self,
        args: &Value,
        project: impl FnOnce(&WindowSnapshot) -> T,
    ) -> Option<T> {
        let n = args["frame"].as_u64()?;
        let frames = self.frames.lock().ok()?;
        let frame = frames.iter().find(|f| {
            f.published
                && f.number == n
                && f.effective_start().elapsed() < self.max_age
                && n > self.invalid_through.load(AtomicOrdering::Acquire)
        })?;
        let mut point = args.clone();
        for key in [
            "intent",
            "submit",
            "more",
            "hover_ms",
            "wait_ms",
            "wait_for",
            "hold_ms",
            "waypoints",
            "points",
            "guide_label",
            "confirm_ms",
        ] {
            point.as_object_mut()?.remove(key);
        }
        adapt(&mut point, frame.view.image_height as u32).ok()?;
        let (w, _) = frame.resolve(&mut point).ok()?;
        Some(project(w))
    }

    pub fn begin_external(&self) {
        let frames = self.frames.lock().unwrap();
        self.invalidate(&frames);
        if let Some(before) = self.before_input.lock().unwrap().as_mut() {
            before.dispatch_epoch = Some(physical_epoch());
        }
        let mut camera = self.camera.lock().unwrap();
        camera.mode = Framing::Active;
        camera.cross = None;
    }

    pub fn global_key_if_unfocused(&self, args: &Value) -> Result<bool, String> {
        let Some(sequence) = shell_chord(args) else {
            return Ok(false);
        };
        let physical = physical_epoch();
        let frames = self.frames.lock().unwrap();
        let n = args["frame"].as_u64().ok_or(STALE)?;
        let frame = frames
            .iter()
            .find(|f| {
                f.published
                    && !f.reviewing
                    && f.number == n
                    && f.effective_start().elapsed() < self.max_age
                    && n > self.invalid_through.load(AtomicOrdering::Acquire)
            })
            .ok_or(STALE)?;
        if frame.focused().is_some() {
            return Ok(false);
        }
        frame.verify_slow_sample(None)?;
        if frame
            .windows
            .iter()
            .any(|w| w.focused && w.observation_only)
        {
            return Err(STALE.into());
        }
        *self.before_input.lock().unwrap() = Some(Baseline {
            dispatch_epoch: Some(physical),
            ..Baseline::from_frame(frame)
        });
        self.discard_previous();
        drop(frames);
        if !physical.is_monitored() || physical != physical_epoch() {
            return Err("User input took over before the system shortcut.".into());
        }
        platform::shell_shortcut(&sequence).map_err(|e| e.to_string())?;
        Ok(true)
    }

    pub(in crate::tools) fn pointer_drifted(&self, origin: (i32, i32)) -> bool {
        let Ok(_physical) = platform::PhysicalPixels::enter() else {
            return false;
        };
        platform::cursor_position()
            .is_ok_and(|(x, y)| x.abs_diff(origin.0) <= 2 && y.abs_diff(origin.1) <= 2)
    }

    /// Only a bounded patch around the last authorized wheel point.
    /// Local hashes never grant input and never enter the conversation.
    pub(in crate::tools) fn motion_probe(
        &self,
    ) -> Option<impl Fn() -> Option<blake3::Hash> + Send + 'static> {
        let frames = self.frames.lock().ok()?;
        let base = (*self.before_input.lock().ok()?)?;
        let (x, y) = base.point?;
        let frame = frames.iter().find(|f| f.number == base.number)?;
        let w = frame.at((x, y))?;
        let mut mapping = frame.capture_mapping();
        let v = &mut mapping.view;
        let left = (x.saturating_sub(88)).max(w.x).max(v.x);
        let top = (y.saturating_sub(88)).max(w.y).max(v.y);
        let right = (x.saturating_add(88))
            .min(w.x.saturating_add(w.width as i32))
            .min(v.x.saturating_add(v.width));
        let bottom = (y.saturating_add(88))
            .min(w.y.saturating_add(w.height as i32))
            .min(v.y.saturating_add(v.height));
        if right - left < 12 || bottom - top < 12 {
            return None;
        }
        v.x = left;
        v.y = top;
        v.width = right - left;
        v.height = bottom - top;
        v.image_width = v.width.min(88);
        v.image_height = v.height.min(88);
        let input = base.dispatch_epoch?;
        let foreground = platform::foreground_receiver()?;
        Some(move || {
            if input != physical_epoch() || platform::foreground_receiver() != Some(foreground) {
                return None;
            }
            Some(blake3::hash(mapping.read().ok()?.as_raw()))
        })
    }

    pub(in crate::tools) fn pixels_changed_since_delivery(&self) -> bool {
        let frames = self.frames.lock().unwrap();
        let Some(frame) = frames
            .back()
            .filter(|f| f.number > self.invalid_through.load(AtomicOrdering::Acquire))
        else {
            return false;
        };
        self.before_input.lock().unwrap().as_ref().is_some_and(|b| {
            frame.number > b.number && b.view == frame.view && b.fingerprint != frame.fingerprint
        })
    }

    pub fn action(&self, scope: &str, mut args: Value) -> Result<Value, String> {
        // Only one gesture owns this camera's gate. An abandoned dispatch
        // must not supply the baseline for a later guide or rejected action.
        self.before_input.lock().unwrap().take();
        let physical = physical_epoch();
        let number = args
            .get("frame")
            .and_then(Value::as_u64)
            .ok_or("Missing visual frame")?;
        let frame = {
            let frames = self.frames.lock().unwrap();
            if number <= self.invalid_through.load(AtomicOrdering::Acquire) {
                return Err(STALE.into());
            }
            let index = frames
                .iter()
                .position(|f| {
                    f.published
                        && !f.reviewing
                        && f.number == number
                        && f.effective_start().elapsed() < self.max_age
                })
                .ok_or("Expired or unknown visual frame")?;
            let frame = frames[index].clone();
            if args["action"] != "highlight" {
                self.discard_previous();
            }
            frame
        };
        let mut guide_points = Vec::new();
        let mut guide_label = None;
        if args["action"] == "highlight" {
            if !crate::live_analysis::fast_control::valid_proposal(&args) {
                return Err("Invalid visual guide".into());
            }
            if let Some(extra) = args["points"].as_array() {
                for pt in extra {
                    let mut marker =
                        json!({"action":"highlight","frame":number,"x":pt[0],"y":pt[1]});
                    adapt(&mut marker, frame.view.image_height as u32)?;
                    guide_points.push(frame.point(&marker, "x", "y")?);
                }
            }
            let o = args.as_object_mut().ok_or(STALE)?;
            o.remove("points");
            guide_label = o.remove("guide_label");
            o.entry("highlight_style").or_insert_with(|| json!("arrow"));
        }
        let mut route = Vec::new();
        let hold = args["hold_ms"].as_u64().unwrap_or(0);
        if args.get("waypoints").is_some() || args.get("hold_ms").is_some() {
            if args["action"] != "drag"
                || !crate::live_analysis::fast_control::valid_proposal(&args)
            {
                return Err("Invalid drag path".into());
            }
            if let Some(points) = args["waypoints"].as_array() {
                for p in points {
                    let mut step = json!({"action":"move","frame":number,"x":p[0],"y":p[1]});
                    adapt(&mut step, frame.view.image_height as u32)?;
                    route.push(frame.point(&step, "x", "y")?);
                }
            }
            let o = args.as_object_mut().ok_or(STALE)?;
            o.remove("waypoints");
            o.remove("hold_ms");
        }
        adapt(&mut args, frame.view.image_height as u32)?;
        let (window, mut points) = frame.resolve(&mut args)?;
        if let Some(label) = guide_label {
            args["guide_label"] = label;
        }
        for &point in &guide_points {
            if frame.at(point) != Some(window) || points.contains(&point) {
                return Err("Guide points must be distinct and in one visible window.".into());
            }
            points.push(point);
        }
        if route.iter().any(|p| frame.at(*p) != Some(window)) {
            return Err("Drag path left the approved receiver.".into());
        }
        // Resolve the single receiver entirely inside the published frame
        // before touching native state. Recheck topology before sampling.
        let _physical = platform::PhysicalPixels::enter().map_err(|e| e.to_string())?;
        if !frame.capture_mapping().current() {
            return Err(STALE.into());
        }
        frame.verify_slow_sample(Some(window))?;
        let target = json!({"kind":"window","window_id":window.id});
        let mut action: Value = serde_json::from_str(
            &bind(
                &args.to_string(),
                &number.to_string(),
                &target,
                "",
                PointUnits::Normalized1000,
            )
            .ok_or("Invalid visual action")?,
        )
        .map_err(|e| e.to_string())?;
        let navigation = action["action"] == "press"
            && action["key_sequence"]
                .as_str()
                .is_some_and(|k| platform::navigation_chord(k) || k.eq_ignore_ascii_case("ctrl+v"));
        platform::check_fast_surface(window, &points, navigation).map_err(|e| e.to_string())?;
        let mut observed = frame.observation(window)?;
        if let Some(guard) = observed.screenshot_guard.as_mut() {
            guard.guide_points = guide_points;
            guard.guide_ink = frame.guide_ink;
            guard.route = route;
            guard.hold_ms = hold;
        }
        let token = store_observation(Some(scope), vec![observed], Some(frame.effective_start()))
            .map_err(|e| e.to_string())?;
        if action["action"] != "highlight" {
            if physical_epoch() != physical {
                return Err("User input changed during preparation.".into());
            }
            *self.before_input.lock().unwrap() = Some(Baseline {
                target: Some(identity(window)),
                point: points.last().copied(),
                dispatch_epoch: Some(physical),
                ..Baseline::from_frame(&frame)
            });
        }
        action["observation_id"] = json!(token);
        action["include_elements"] = json!(false);
        Ok(action)
    }
}

/// Common Windows tab controls, independent of the model's casing and
/// whether it uses Ctrl or Control. Never classify a multi-key macro here.
pub(in crate::tools) fn tab_chord(sequence: &str) -> bool {
    let lower = sequence.to_ascii_lowercase();
    let mut parts = lower.split('+').map(|key| match key.trim() {
        "control" => "ctrl",
        name => name,
    });
    matches!(
        (parts.next(), parts.next(), parts.next()),
        (
            Some("ctrl"),
            Some(
                "t" | "w"
                    | "tab"
                    | "pageup"
                    | "pagedown"
                    | "1"
                    | "2"
                    | "3"
                    | "4"
                    | "5"
                    | "6"
                    | "7"
                    | "8"
                    | "9"
            ),
            None
        ) | (Some("ctrl"), Some("shift"), Some("t" | "tab"))
            | (Some("shift"), Some("ctrl"), Some("t" | "tab"))
    ) && parts.next().is_none()
}

fn shell_chord(args: &Value) -> Option<String> {
    if args["action"] != "press" {
        return None;
    }
    let key = args["key_sequence"].as_str()?.to_ascii_lowercase();
    let key = key.split('+').map(str::trim).collect::<Vec<_>>().join("+");
    matches!(
        key.as_str(),
        "win" | "alt+tab" | "media_play_pause" | "volume_mute" | "volume_up" | "volume_down"
    )
    .then_some(key)
}

#[cfg(test)]
mod tests {
    use super::super::fast_frame::{browser_y, encode, BAND};
    use super::*;

    #[test]
    fn fast_guide_points_reject_app_crossing_before_any_screen_read() {
        let camera = Desktop::default();
        camera.frames.lock().unwrap().push_back(desktop_frame());
        let args = json!({"action":"highlight","x":95,"y":430,"frame":400,"points":[[710,600]]});
        let error = camera.action("fixture", args).unwrap_err();
        assert!(error.contains("one visible window"), "{error}");
        assert!(camera.published_fingerprint(Some(400)).is_some());
        assert!(camera.before_input.lock().unwrap().is_none());
    }

    pub(super) fn desktop_frame() -> Evidence {
        let window = |id: u64, x: i32| {
            serde_json::from_value(json!({
            "id":id,"pid":7,"processStartedAt100ns":123,"executablePathHash":"fixture",
            "windowClass":"Editor","sessionId":1,"appName":"Editor","title":"Document",
            "x":x,"y":-50,"width":1000,"height":500,"minimized":false,"maximized":false,"focused":id==1
        })).unwrap()
        };
        Evidence {
            published: true,
            reviewing: false,
            number: 400,
            started: Instant::now(),
            review_credit: Duration::ZERO,
            capture_ms: 21,
            reused_encoding: false,
            epoch: InputEpoch::default(),
            redacted: false,
            displays: Arc::new(vec![[-1000, -50, 1000, 500], [0, -50, 1000, 500]]),
            topology: 0,
            comparison: None,
            foreground_verified: false,
            fingerprint: blake3::hash(&[]),
            marker: None,
            guide_ink: None,
            layered: false,
            jpeg: Arc::default(),
            mapping: ScreenMapping {
                x: -1000,
                y: -50,
                width: 2000,
                height: 500,
                image_width: 1000,
                image_height: 250,
            },
            windows: vec![window(1, -1000), window(2, 0)],
            pixels: Arc::new(RgbaImage::from_fn(1000, 250, |x, _| {
                image::Rgba([if x < 500 { 5 } else { 240 }, 0, 0, 255])
            })),
            view: ScreenMapping {
                x: -1000,
                y: -50,
                width: 2000,
                height: 500,
                image_width: 1000,
                image_height: 250,
            },
        }
    }

    #[test]
    fn fast_desktop_dispatch_shares_immutable_pixels_and_encoded_data() {
        let mut frame = desktop_frame();
        frame.jpeg = Arc::new("encoded".into());
        let action = frame.clone();
        assert!(Arc::ptr_eq(&action.pixels, &frame.pixels));
        assert!(Arc::ptr_eq(&action.jpeg, &frame.jpeg));
        frame.jpeg = Arc::default();
        assert_eq!(action.jpeg.as_str(), "encoded");
        assert!(frame.jpeg.is_empty());
    }

    #[test]
    fn fast_desktop_hover_deadline_credits_only_the_approved_pause() {
        let desktop = Arc::new(Desktop::default());
        desktop.next.store(401, AtomicOrdering::Release);
        let mut source = desktop_frame();
        source.started -= MAX_AGE - Duration::from_millis(500);
        let expected = source.started + MAX_AGE;
        desktop.frames.lock().unwrap().push_back(source);
        let args = json!({"action":"click","frame":400,"x":250,"y":500,"hover_ms":600});
        assert_eq!(desktop.published_deadline(400), Some(expected));
        let mut review = desktop.review(&args).unwrap().unwrap();
        assert!(desktop.published_deadline(400).is_none());
        let pause = Duration::from_secs(9);
        review.began -= pause;
        desktop.frames.lock().unwrap()[0].started -= pause;
        review.approved();
        let deadline = desktop.published_deadline(400).unwrap();
        assert!(deadline >= expected);
        assert!(deadline < Instant::now() + Duration::from_millis(600));
        desktop.frames.lock().unwrap()[0].started -= Duration::from_secs(1);
        assert!(desktop.published_deadline(400).is_none());
        assert!(desktop.publish_latest().is_none());
        let mut fresh = desktop_frame();
        fresh.number = 401;
        desktop.frames.lock().unwrap().push_back(fresh);
        assert!(desktop.published_deadline(401).is_some());
        assert!(desktop.published_deadline(400).is_none());
    }

    #[test]
    fn fast_desktop_frame_metadata_preserves_mapping_but_not_window_or_device_identity() {
        let desktop = Desktop::default();
        let mut f = desktop_frame();
        f.published = false;
        f.started -= Duration::from_millis(100);
        f.windows[0].title = "PRIVATE TITLE".into();
        desktop.frames.lock().unwrap().push_back(f);
        assert!(desktop.frame_metadata(400).is_none());
        assert_eq!(desktop.publish_latest(), Some(400));
        let info = desktop.frame_metadata(400).unwrap();
        assert_eq!(info["frame"], 400);
        assert_eq!(
            info["image"],
            json!({"width":1000,"height":250+BAND,"band":BAND})
        );
        assert_eq!(info["view"]["x"], -1000);
        assert_eq!(info["displays"][1]["width"], 1000);
        assert_eq!(info["captureMs"], 21);
        assert!(info["ageMs"].as_u64().unwrap() >= 100);
        assert!(info["baselineFrame"].is_null());
        let encoded = info.to_string();
        for private in [
            "PRIVATE TITLE",
            "fixture",
            "Editor",
            "pid",
            "processStartedAt100ns",
            "jpeg",
        ] {
            assert!(!encoded.contains(private));
        }
        desktop.invalid_through.store(400, AtomicOrdering::Release);
        assert!(desktop.frame_metadata(400).is_none());
        assert!(desktop.publish_latest().is_none());
    }

    #[test]
    fn fast_desktop_readback_separates_view_changes_target_identity_and_input_epoch() {
        let mut f = desktop_frame();
        let b = Baseline {
            point: Some((-800, 12)),
            ..Baseline::from_frame(&f)
        };
        assert!(
            b.compare(&mut f, None).is_err(),
            "a baseline cannot confirm itself"
        );
        f.number += 1;
        f.fingerprint = blake3::hash(b"animation");
        assert!(b.compare(&mut f, None).unwrap());
        let metadata = f.metadata();
        assert_eq!(metadata["baselineFrame"], 400);
        assert_eq!(metadata["sameReceiver"], true);
        assert!(metadata["inputEpochMatched"].is_null());
        f.windows[0].process_started_at_100ns += 1;
        assert!(b.compare(&mut f, None).unwrap());
        assert_eq!(f.metadata()["sameReceiver"], false);
        f.view.width /= 2;
        assert!(
            !b.compare(&mut f, None).unwrap(),
            "a crop is not a pixel effect"
        );
        assert_eq!(f.metadata()["sameView"], false);
        f.comparison = None;
        let input = Baseline {
            dispatch_epoch: Some(f.epoch),
            ..b
        };
        assert!(input.compare(&mut f, None).is_err());
        assert!(f.comparison.is_none());
    }

    #[tokio::test]
    async fn fast_desktop_cancelled_readback_cannot_become_the_uploaders_next_frame() {
        let desktop = Desktop::default();
        desktop.next.store(401, AtomicOrdering::Release);
        {
            let mut read = Box::pin(desktop.readback());
            assert!(tokio::time::timeout(Duration::from_millis(4), &mut read)
                .await
                .is_err());
            let mut f = desktop_frame();
            f.number = desktop.next.fetch_add(1, AtomicOrdering::Relaxed);
            f.published = false;
            desktop.frames.lock().unwrap().push_back(f);
            assert!(desktop.publish_latest().is_none());
        }
        assert!(desktop.publish_latest().is_none());
        assert!(desktop.frame_metadata(401).is_none());
    }

    #[test]
    fn fast_desktop_redacts_renamed_sensitive_surfaces_and_forbids_input() {
        let mut f = desktop_frame();
        f.windows[0].app_name = "UnfamiliarApp.exe".into();
        let map = f.mapping;
        f.redacted = redact_private(&mut f.windows, map, Arc::make_mut(&mut f.pixels), |w| {
            w.id == 1
        });
        assert_eq!(f.metadata()["redacted"], true);
        assert!(f.at((-800, 12)).is_none());
        assert_eq!(f.at((500, 12)).unwrap().id, 2);
        assert_eq!(f.pixels.get_pixel(45, 32)[0], 0);
        assert_eq!(f.pixels.get_pixel(535, 32)[0], 240);
    }

    #[test]
    fn tab_navigation_requires_an_exact_chord_and_a_real_browser_in_the_published_view() {
        for key in [
            "Ctrl + W",
            "control+t",
            "Ctrl+Tab",
            "control + shift + tab",
            "shift+ctrl+t",
            "ctrl+9",
            "CTRL+PageDown",
        ] {
            assert!(tab_chord(key), "{key}");
            assert!(platform::navigation_chord(key), "{key}");
        }
        for key in [
            "ctrl+shift+w",
            "ctrl+w+enter",
            "ctrl+alt+tab",
            "ctrl+tab+",
            "ctrl+0",
            "alt+tab",
            "control+v",
            "ctrl+w,ctrl+w",
            "ctrl++w",
        ] {
            assert!(!tab_chord(key), "{key}");
        }
        let mut frame = desktop_frame();
        let class = "Chrome_WidgetWin_1";
        let matched = |frame: &Evidence| frame.browser_receiver(class, "verified").is_some();
        assert!(!matched(&frame));
        frame.windows[0].window_class = class.into();
        assert!(
            !matched(&frame),
            "Electron-like class without the registered path"
        );
        frame.windows[0].executable_path_hash = "verified".into();
        assert!(matched(&frame));
        frame.windows[1].focused = true;
        assert!(!matched(&frame));
        frame.windows[1].focused = false;
        frame.windows[0].observation_only = true;
        assert!(!matched(&frame));
        frame.windows[0].observation_only = false;
        frame.view.x = 0;
        assert!(!matched(&frame), "the foreground is on another display");
    }

    #[test]
    fn fast_desktop_fingerprint_excludes_labels_and_markers_but_binds_view_and_foreground() {
        let desktop = Desktop::default();
        let mut frame = desktop_frame();
        desktop.frames.lock().unwrap().push_back(frame.clone());
        let original = desktop.published_fingerprint(Some(400)).unwrap();
        frame.marker = Some((12, 13));
        frame.number = 401;
        desktop.frames.lock().unwrap().push_back(frame.clone());
        assert_eq!(desktop.published_fingerprint(None), Some(original));
        assert_eq!(desktop.published_fingerprint(Some(402)), None);
        frame.number = 402;
        frame.view.x += 1;
        desktop.frames.lock().unwrap().push_back(frame.clone());
        assert_ne!(desktop.published_fingerprint(None), Some(original));
        frame.number = 403;
        frame.view.x -= 1;
        frame.windows[0].id += 10;
        desktop.frames.lock().unwrap().push_back(frame);
        assert_ne!(desktop.published_fingerprint(None), Some(original));
    }

    #[test]
    fn text_readback_compares_pixels_even_when_the_frame_number_was_invalidated() {
        let desktop = Desktop::default();
        desktop.next.store(401, AtomicOrdering::Release);
        let mut frame = desktop_frame();
        desktop.frames.lock().unwrap().push_back(frame.clone());
        desktop.invalidate(&desktop.frames.lock().unwrap());
        frame.number = 401;
        desktop.frames.lock().unwrap().push_back(frame.clone());
        assert_eq!(desktop.publish_latest(), Some(401));
        assert_eq!(desktop.publish_text_view(), Some((401, Some(false))));
        assert_eq!(desktop.publish_text_view(), Some((401, None)));
        desktop.invalidate(&desktop.frames.lock().unwrap());
        frame.number = 402;
        frame.fingerprint = blake3::hash(b"new tab");
        desktop.frames.lock().unwrap().push_back(frame);
        assert_eq!(desktop.publish_text_view(), Some((402, Some(true))));
    }

    #[test]
    fn alt_tab_shell_accepts_spacing_but_never_an_arbitrary_chord() {
        let press = |key| shell_chord(&json!({"action":"press","key_sequence":key}));
        assert_eq!(press(" Alt + Tab ").as_deref(), Some("alt+tab"));
        for key in ["alt+f4", "ctrl+tab", "alt + tab + enter", "a lt+tab"] {
            assert!(press(key).is_none());
        }
    }

    #[tokio::test]
    async fn alt_tab_uploader_cannot_race_live_readback_or_republish_cancelled_pixels() {
        let desktop = Desktop::default();
        desktop.next.store(401, AtomicOrdering::Release);
        let mut frame = desktop_frame();
        frame.published = false;
        desktop.frames.lock().unwrap().push_back(frame.clone());
        let target = SwitchTarget {
            receiver: (2, 7, 123),
            physical: InputEpoch::default(),
            settled: Instant::now(),
        };
        desktop.camera.lock().unwrap().switched_to = Some(target);
        assert!(desktop.publish_latest().is_none());
        {
            let mut read = Box::pin(desktop.readback());
            assert!(tokio::time::timeout(Duration::from_millis(8), &mut read)
                .await
                .is_err());
            assert!(desktop.publish_latest().is_none());
        }
        assert!(desktop.publish_latest().is_none());
        frame.number = desktop.next.fetch_add(1, AtomicOrdering::Relaxed);
        desktop.frames.lock().unwrap().push_back(frame.clone());
        assert_eq!(desktop.publish_latest(), Some(401));
        desktop.camera.lock().unwrap().switched_to = Some(SwitchTarget {
            settled: Instant::now() - MAX_AGE,
            ..target
        });
        assert!(desktop.publish_latest().is_none());
        frame.number = desktop.next.fetch_add(1, AtomicOrdering::Relaxed);
        desktop.frames.lock().unwrap().push_back(frame);
        assert_eq!(desktop.publish_latest(), Some(402));
    }

    #[test]
    fn alt_tab_drops_transition_frames_and_reframes_on_the_destination_monitor() {
        let desktop = Desktop::default();
        desktop.next.store(401, AtomicOrdering::Release);
        let mut frame = desktop_frame();
        desktop.frames.lock().unwrap().push_back(frame.clone());
        desktop.camera.lock().unwrap().mode = Framing::Detail(-500, 200);
        let guard = desktop.begin_switch();
        assert!(desktop.publish_latest().is_none());
        frame.number = desktop.next.fetch_add(1, AtomicOrdering::Relaxed);
        frame.published = false;
        drop(guard);
        desktop.frames.lock().unwrap().push_back(frame.clone());
        assert!(
            desktop.publish_latest().is_none(),
            "an in-flight sample survived"
        );
        let key = json!({"frame":400,"action":"press","key_sequence":"alt+tab"});
        assert_eq!(desktop.receiver(&key), None);
        assert!(matches!(
            desktop.camera.lock().unwrap().mode,
            Framing::Active
        ));
        frame.windows[0].focused = false;
        frame.windows[1].focused = true;
        frame.number = desktop.next.fetch_add(1, AtomicOrdering::Relaxed);
        desktop.frames.lock().unwrap().push_back(frame);
        assert_eq!(desktop.publish_latest(), Some(402));
        let fresh = json!({"frame":402,"action":"type","text":"draft"});
        assert_eq!(desktop.receiver(&fresh), Some((2, 7, 123)));
    }

    #[test]
    fn alt_tab_requires_exact_visible_foreground_without_panel_fallback() {
        let mut frame = desktop_frame();
        let target = SwitchTarget {
            receiver: (2, 7, 123),
            physical: InputEpoch::default(),
            settled: Instant::now(),
        };
        assert!(!target.matches(&frame));
        frame.windows[1].focused = true;
        assert!(!target.matches(&frame), "ambiguous foreground");
        frame.windows[0].focused = false;
        assert!(target.matches(&frame));
        frame.windows[1].observation_only = true;
        assert!(!target.matches(&frame), "private window");
        frame.windows[1].observation_only = false;
        frame.windows[1].process_started_at_100ns += 1;
        assert!(!target.matches(&frame), "reused process id");
    }

    #[tokio::test]
    async fn alt_tab_rejects_reverted_foreground_for_text_and_live_readback() {
        for streaming in [false, true] {
            let desktop = Desktop::default();
            desktop.next.store(401, AtomicOrdering::Release);
            desktop.camera.lock().unwrap().switched_to = Some(SwitchTarget {
                receiver: (2, 7, 123),
                physical: InputEpoch::default(),
                settled: Instant::now(),
            });
            let mut frame = desktop_frame();
            frame.published = false;
            if streaming {
                let read = desktop.readback();
                tokio::pin!(read);
                assert!(tokio::time::timeout(Duration::from_millis(8), &mut read)
                    .await
                    .is_err());
                frame.started = Instant::now();
                desktop.frames.lock().unwrap().push_back(frame);
                desktop.sampled.send_replace(());
                assert!(read.await.is_err());
            } else {
                desktop.frames.lock().unwrap().push_back(frame);
                assert!(desktop.publish_text_view().is_none());
            }
            assert!(desktop.publish_latest().is_none());
        }
    }

    #[test]
    fn layered_capture_survives_early_menu_samples_and_expires() {
        let desktop = Desktop::default();
        desktop.delivered("press", true);
        let mut camera = desktop.camera.lock().unwrap();
        assert!(camera.layered());
        assert!(camera.layered());
        assert!(
            camera
                .layered_until
                .unwrap()
                .saturating_duration_since(Instant::now())
                > Duration::from_millis(500)
        );
        camera.layered_until = Some(Instant::now() - Duration::from_millis(1));
        assert!(!camera.layered());
    }
    #[test]
    fn slow_text_frame_requires_identical_window_evidence_and_uses_a_bounded_budget() {
        let text = Desktop::for_conversation("slow-inference-test");
        let live = Desktop::default();
        let mut frame = desktop_frame();
        let target = &frame.windows[0];
        let mut fresh = (*frame.pixels).clone();
        fresh.put_pixel(900, 50, image::Rgba([1; 4]));
        assert!(frame
            .same_slow_view(&frame.windows, &fresh, Some(target))
            .unwrap());
        fresh.put_pixel(50, 50, image::Rgba([1; 4]));
        assert!(!frame
            .same_slow_view(&frame.windows, &fresh, Some(target))
            .unwrap());
        frame.started -= Duration::from_secs(10);
        let args = json!({"frame":400,"action":"type","text":"sample"});
        text.frames.lock().unwrap().push_back(frame.clone());
        live.frames.lock().unwrap().push_back(frame);
        assert!(text.receiver(&args).is_some());
        assert!(live.receiver(&args).is_none());
        text.frames.lock().unwrap()[0].started -= TEXT_MAX_AGE;
        assert!(text.receiver(&args).is_none());
        assert!(text.review(&args).is_err());
    }

    #[test]
    fn region_evidence_and_hit_testing_use_the_same_native_grid() {
        let mut frame = desktop_frame();
        frame.view = ScreenMapping {
            x: 0,
            y: -50,
            width: 1000,
            height: 500,
            image_width: 1000,
            image_height: 500,
        };
        frame.pixels = Arc::new(RgbaImage::from_pixel(
            1000,
            500,
            image::Rgba([119, 100, 15, 255]),
        ));
        let mut click = json!({"action":"click","x":500,"y":500});
        let (target, points) = frame.resolve(&mut click).unwrap();
        assert_eq!(target.id, 2);
        assert_eq!(points[0], (500, 200));
        let observation = frame.observation(target).unwrap();
        assert_eq!(observation.image_width, Some(1000));
        assert_eq!(
            observation.screenshot_guard.unwrap().desktop.unwrap().view,
            frame.view
        );
        assert!(frame.observation(&frame.windows[0]).is_err());
    }

    #[test]
    fn privacy_mask_offsets_negative_origins_and_disallows_clicks() {
        let mut f = desktop_frame();
        f.windows[1].app_name = "KeePassXC.exe".into();
        redact_private(
            &mut f.windows,
            f.mapping,
            Arc::make_mut(&mut f.pixels),
            |_| false,
        );
        assert_eq!(f.pixels.get_pixel(510, 30).0, [0, 0, 0, 0]);
        assert_eq!(f.pixels.get_pixel(310, 30)[0], 5);
        assert!(f.at((500, 50)).is_none());
    }

    #[test]
    fn one_frame_addresses_both_monitors_and_keeps_keyboard_on_the_focused_app() {
        let mut frame = desktop_frame();
        for (x, id, color) in [(250, 1, 5), (750, 2, 240)] {
            let mut args = json!({"action":"click","frame":400,"x":x,"y":browser_y(0.5,250)*1000.});
            adapt(&mut args, 250).unwrap();
            let (w, points) = frame.resolve(&mut args).unwrap();
            assert_eq!(w.id, id);
            assert_eq!(points.len(), 1);
            assert!((args["x"].as_f64().unwrap() - 500.).abs() < 1.);
            let guard = frame.observation(w).unwrap().screenshot_guard.unwrap();
            assert_eq!(guard.rgb[0], color);
            assert_eq!(guard.desktop, Some(frame.capture_mapping()));
        }
        let mut key = json!({"action":"press","key_sequence":"ENTER"});
        assert_eq!(frame.resolve(&mut key).unwrap().0.id, 1);
        frame.windows[0].focused = false;
        assert!(frame.resolve(&mut key).is_err());
        frame.windows[1].focused = true;
        assert_eq!(frame.resolve(&mut key).unwrap().0.id, 2);
    }

    #[test]
    fn aim_projects_back_to_edge_pixels_without_authorizing_input() {
        let desktop = Desktop::default();
        let f = desktop_frame();
        assert_eq!(marker_pixel(f.view, (-1000, -50)), Some((0, 0)));
        assert_eq!(marker_pixel(f.view, (999, 449)), Some((999, 249)));
        assert_eq!(marker_pixel(f.view, (1000, 449)), None);
        let zoom = ScreenMapping {
            x: -1000,
            y: -50,
            width: 500,
            height: 250,
            image_width: 1000,
            image_height: 500,
        };
        assert_eq!(marker_pixel(zoom, (-501, 199)), Some((999, 499)));
        assert_eq!(marker_pixel(zoom, (-1001, -50)), None);
        desktop.next.store(401, AtomicOrdering::Release);
        desktop.frames.lock().unwrap().push_back(f);
        let aim = json!({"action":"look","view":"aim","x":1000,"y":1000,"frame":400});
        desktop.look(&aim).unwrap();
        assert!(matches!(
            desktop.camera.lock().unwrap().mode,
            Framing::Aim(999, 449)
        ));
        assert!(desktop.look(&aim).is_err());
        assert!(desktop.publish_latest().is_none());
    }

    #[test]
    fn pointer_marker_is_only_in_the_provider_copy() {
        let source = image::RgbImage::from_pixel(640, 360, image::Rgb([25, 25, 25]));
        let (jpeg, _) = encode_marked(&source, 204, "2X", Some((320, 150))).unwrap();
        let image = image::load_from_memory(&STANDARD.decode(jpeg).unwrap())
            .unwrap()
            .to_rgb8();
        assert_eq!(source.get_pixel(326, 151).0, [25, 25, 25]);
        let marker = image.get_pixel(326, 151 + BAND);
        assert!(marker[0] > marker[1].saturating_add(50));
        let (candidate, _) = encode_marked(&source, 205, "AIM 2X", Some((320, 150))).unwrap();
        let candidate = image::load_from_memory(&STANDARD.decode(candidate).unwrap())
            .unwrap()
            .to_rgb8();
        let hint = candidate.get_pixel(326, 151 + BAND);
        assert!(hint[2] > hint[0].saturating_add(50));
        assert_eq!(source.get_pixel(320, 150).0, [25, 25, 25]);
    }

    #[test]
    fn view_coordinates_restore_negative_desktop_origin_and_magnification() {
        let mut frame = desktop_frame();
        frame.view = ScreenMapping {
            x: -800,
            y: -40,
            width: 600,
            height: 300,
            image_width: 1200,
            image_height: 600,
        };
        let mut input = json!({"action":"click","x":500,"y":500});
        let (w, points) = frame.resolve(&mut input).unwrap();
        assert_eq!(w.id, 1);
        assert_eq!(points[0], (-500, 110));
        assert_eq!(frame.mapping.x, -1000);
    }

    #[tokio::test]
    async fn continuous_capture_survives_input_and_readback_waits_for_new_evidence() {
        let desktop = Desktop::default();
        let f = desktop_frame();
        desktop.next.store(401, AtomicOrdering::Release);
        desktop.frames.lock().unwrap().push_back(f.clone());
        desktop.invalidate(&desktop.frames.lock().unwrap());
        assert_eq!(desktop.frames.lock().unwrap().len(), 1);
        assert!(desktop.publish_latest().is_none());
        let read = desktop.readback();
        tokio::pin!(read);
        assert!(tokio::time::timeout(Duration::from_millis(8), &mut read)
            .await
            .is_err());
        let mut next = f;
        next.number = 401;
        next.started = Instant::now();
        next.fingerprint = blake3::hash(b"next");
        desktop.frames.lock().unwrap().push_back(next);
        desktop.sampled.send_replace(());
        let view = read.await.unwrap();
        assert_eq!(view.number, 401);
        assert!(view.changed);
        assert_eq!(desktop.publish_latest(), Some(401));
    }

    #[test]
    fn approval_pauses_only_the_published_frame_and_never_revives_a_stale_frame() {
        let desktop = Arc::new(Desktop::default());
        desktop.next.store(401, AtomicOrdering::Release);
        let args = json!({"action":"click","frame":400,"x":250,"y":500});
        let mut frame = desktop_frame();
        frame.published = false;
        desktop.frames.lock().unwrap().push_back(frame);
        assert!(desktop.review(&args).is_err());
        desktop.publish_latest().unwrap();
        let mut review = desktop.review(&args).unwrap().unwrap();
        assert!(desktop.review(&args).is_err());
        let delay = Duration::from_secs(9);
        desktop.frames.lock().unwrap()[0].started -= delay;
        review.began -= delay;
        review.approved();
        assert_eq!(desktop.receiver(&args), Some((1, 7, 123)));
        assert!(
            desktop.frame_metadata(400).unwrap()["ageMs"]
                .as_u64()
                .unwrap()
                >= 9000
        );
        let review = desktop.review(&args).unwrap().unwrap();
        desktop.begin_external();
        review.approved();
        assert!(desktop.receiver(&args).is_none());
        assert!(desktop.review(&args).is_err());
    }

    #[test]
    fn denied_review_and_already_expired_frames_do_not_gain_lifetime() {
        let desktop = Arc::new(Desktop::default());
        let args = json!({"action":"type","frame":400,"text":"test"});
        desktop.frames.lock().unwrap().push_back(desktop_frame());
        let mut review = desktop.review(&args).unwrap().unwrap();
        desktop.frames.lock().unwrap()[0].started -= MAX_AGE;
        review.began -= MAX_AGE;
        drop(review);
        assert!(desktop.receiver(&args).is_none());
        assert!(desktop.review(&args).is_err());
    }

    #[test]
    fn only_a_point_relative_look_needs_a_published_frame() {
        let desktop = Desktop::default();
        desktop
            .look(&json!({"action":"look","view":"desktop"}))
            .unwrap();
        assert!(matches!(desktop.camera.lock().unwrap().mode, Framing::Full));
        assert!(desktop
            .look(&json!({"action":"look","view":"detail","x":50,"y":80}))
            .is_err());
        desktop
            .look(&json!({"action":"look","view":"active"}))
            .unwrap();
        assert!(matches!(
            desktop.camera.lock().unwrap().mode,
            Framing::Active
        ));
    }

    #[test]
    fn look_projects_the_new_view_and_cannot_reuse_an_old_image() {
        let desktop = Desktop::default();
        desktop.frames.lock().unwrap().push_back(desktop_frame());
        desktop.next.store(401, AtomicOrdering::Release);
        let cmd = json!({"action":"look","frame":400,"x":250,"y":browser_y(0.5,250)*1000.});
        desktop.look(&cmd).unwrap();
        assert!(matches!(
            desktop.camera.lock().unwrap().mode,
            Framing::Detail(-500, 200)
        ));
        assert!(desktop.look(&cmd).is_err());
    }

    #[test]
    fn desktop_never_clicks_through_a_cover_or_retargets_a_drag() {
        let mut frame = desktop_frame();
        let mut drag = json!({"action":"drag","x":100,"y":100,"to_x":900,"to_y":100});
        assert!(frame.resolve(&mut drag).is_err());
        let mut overlay = frame.windows[1].clone();
        overlay.id = 3;
        overlay.observation_only = true;
        frame.windows.insert(0, overlay);
        let mut click = json!({"action":"click","x":900,"y":500});
        assert!(frame.resolve(&mut click).is_err());
        frame.windows.remove(0);
        assert_eq!(frame.resolve(&mut click).unwrap().0.id, 2);
        let mut offscreen = frame.windows[0].clone();
        offscreen.x -= 500;
        let crop = window_pixels(frame.mapping, &frame.pixels, &offscreen).unwrap();
        assert_eq!(crop.dimensions(), (500, 250));
        assert_eq!(crop.get_pixel(200, 20)[0], 0);
        assert_eq!(crop.get_pixel(300, 20)[0], 5);
    }

    #[test]
    #[ignore = "reads the local Windows desktop into memory without sending any input or frames"]
    fn native_fast_desktop_reuses_borderless_capture_for_readback() {
        let desktop = Desktop::default();
        let (jpeg, _) = desktop.sample().unwrap();
        let image = image::load_from_memory(&STANDARD.decode(jpeg).unwrap()).unwrap();
        let frames = desktop.frames.lock().unwrap();
        let frame = frames.back().unwrap();
        assert_eq!(image.height(), frame.view.image_height as u32 + BAND);
        assert_eq!(image.width(), frame.view.image_width as u32);
        assert!(!frame.windows.is_empty());
        assert!(monitors::matches_display_bounds(frame.mapping));
        assert!(frame.windows.iter().any(|w| frame.observation(w).is_ok()));
    }
    #[test]
    fn numbered_frame_fits_realtime_limits_and_there_is_no_header_click() {
        let (jpeg, h) = encode(image::RgbaImage::new(640, 480), 327).unwrap();
        assert!(jpeg.len() <= 256 * 1024);
        let image = image::load_from_memory(&STANDARD.decode(jpeg).unwrap()).unwrap();
        assert!(image.width() <= 1280 && image.height() == h + BAND);
        let mut click = json!({"frame":327,"action":"click","x":973,"y":491});
        adapt(&mut click, h).unwrap();
        let translated = bind(
            &click.to_string(),
            "327",
            &json!({"kind":"window","window_id":2}),
            "evidence",
            PointUnits::Normalized1000,
        )
        .unwrap();
        let action: Value = serde_json::from_str(&translated).unwrap();
        assert_eq!(action["x"], 973);
        assert!(action["y"].as_f64().unwrap() < 491.);
        assert_eq!(action["observation_id"], "evidence");
        assert_eq!(action["target"]["window_id"], 2);
    }

    #[test]
    fn control_rejects_label_host_fields_and_other_targets() {
        for mut args in [
            json!({"frame":444,"action":"click","x":1,"y":1}),
            json!({"frame":444,"action":"click","x":1,"y":300,"target":{"kind":"screen"}}),
            json!({"frame":444,"action":"observe"}),
            json!({"frame":444,"action":"click","x":1,"y":300,"control":"P"}),
        ] {
            assert!(adapt(&mut args, 502).is_err());
        }
        let mut args = json!({"frame":444,"action":"drag","y":500,"to_y":1000});
        adapt(&mut args, 502).unwrap();
        assert_eq!(args["control"], "444");
        assert!((args["y"].as_f64().unwrap() - 462.07).abs() < 0.1);
        assert_eq!(args["to_y"], 1000.);
    }
}
