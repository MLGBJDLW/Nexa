//! One bounded capture owner, with a same-window Win32 fallback for WGC failures.
use super::*;
use crate::tools::computer_capture_lifecycle::CaptureCleanupPool;
#[path = "readback.rs"]
mod readback;
use std::sync::{mpsc, Arc, Mutex};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, GetWindowDC,
    PatBlt, ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLACKNESS,
    DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ,
};
use windows::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS};
use windows::Win32::UI::WindowsAndMessaging::{
    GetWindowDisplayAffinity, GetWindowRect, PW_RENDERFULLCONTENT,
};
use windows_capture::{
    capture::{Context, GraphicsCaptureApiError, GraphicsCaptureApiHandler},
    frame::Frame,
    graphics_capture_api::InternalCaptureControl,
    settings::{
        ColorFormat, CursorCaptureSettings, DirtyRegionSettings, DrawBorderSettings,
        GraphicsCaptureItemType, MinimumUpdateIntervalSettings, SecondaryWindowSettings, Settings,
    },
};

type FrameResult = Result<RgbaImage, String>;
type FrameSender = mpsc::SyncSender<FrameResult>;

pub(super) struct CaptureFrame {
    pub image: RgbaImage,
    pub backend: &'static str,
    pub native_dimensions: (u32, u32),
}

#[derive(Clone, Copy)]
enum CaptureBackend {
    GraphicsCapture,
    PrintWindow,
}

// The same two worker slots have distinct owners. A hung WGC startup or
// teardown cannot also consume the worker needed to read the exact HWND via
// PrintWindow, and a blocked WM_PRINT cannot stall the graphics pipeline.
fn pool(backend: CaptureBackend) -> Result<&'static CaptureCleanupPool, String> {
    static WGC: OnceLock<Result<CaptureCleanupPool, String>> = OnceLock::new();
    static PRINT: OnceLock<Result<CaptureCleanupPool, String>> = OnceLock::new();
    let owner = match backend {
        CaptureBackend::GraphicsCapture => &WGC,
        CaptureBackend::PrintWindow => &PRINT,
    };
    owner
        .get_or_init(|| CaptureCleanupPool::new(1))
        .as_ref()
        .map_err(Clone::clone)
}

// A WGC frame can arrive just before its worker joins. Prefer a short
// handoff before falling back to PrintWindow on the very same surface.
const WGC_HANDOFF: Duration = Duration::from_millis(240);

fn run_capture_job(
    backend: CaptureBackend,
    operation: impl FnOnce(FrameSender) -> Result<(), String> + Send + 'static,
    timeout: Duration,
) -> FrameResult {
    let started = Instant::now();
    let pool = pool(backend)?;
    let permit = pool.acquire_for(match backend {
        CaptureBackend::GraphicsCapture => WGC_HANDOFF.min(timeout),
        // This is the last eligible source. A busy previous read can hand
        // its worker back at any point within the existing capture budget.
        CaptureBackend::PrintWindow => timeout,
    })?;
    if started.elapsed() >= timeout {
        return Err("Native capture deadline expired during admission".into());
    }
    let (sender, receiver) = mpsc::sync_channel(1);
    let _completion = pool.dispatch(permit, move || {
        // Admission and scheduling both consume the same deadline. Never
        // open a late driver session after the waiting caller timed out.
        if started.elapsed() >= timeout {
            return Err("Native capture deadline expired before worker startup".into());
        }
        operation(sender)
    })?;
    // This includes the upstream startup handshake, which itself has no deadline.
    receiver
        .recv_timeout(timeout.saturating_sub(started.elapsed()))
        .map_err(|error| format!("Native capture startup/frame unavailable: {error}"))?
}

struct DiagnosticItem {
    window: Window,
    error: Arc<Mutex<Option<String>>>,
}
impl TryInto<GraphicsCaptureItemType> for DiagnosticItem {
    type Error = windows::core::Error;
    fn try_into(self) -> Result<GraphicsCaptureItemType, Self::Error> {
        self.window
            .try_into()
            .inspect_err(|error: &windows::core::Error| {
                if let Ok(mut detail) = self.error.lock() {
                    *detail = Some(format!("{error} (HRESULT 0x{:08X})", error.code().0 as u32));
                }
            })
    }
}

struct FrameRequest {
    after_qpc: i64,
    sender: FrameSender,
}

enum FrameRequests {
    Once(FrameSender),
    DuringAction(mpsc::Receiver<FrameRequest>),
}

struct WindowFrames {
    requests: FrameRequests,
    pending: Option<FrameRequest>,
    readback: readback::Readback,
}
impl GraphicsCaptureApiHandler for WindowFrames {
    type Flags = FrameRequests;
    type Error = String;
    fn new(context: Context<Self::Flags>) -> Result<Self, Self::Error> {
        Ok(Self {
            requests: context.flags,
            pending: None,
            readback: readback::Readback::default(),
        })
    }
    fn on_frame_arrived(
        &mut self,
        frame: &mut Frame,
        control: InternalCaptureControl,
    ) -> Result<(), Self::Error> {
        let output = match &self.requests {
            FrameRequests::Once(sender) => sender,
            FrameRequests::DuringAction(requests) => {
                if self.pending.is_none() {
                    self.pending = requests.try_recv().ok();
                }
                let Some(request) = &self.pending else {
                    return Ok(());
                };
                if frame
                    .timestamp()
                    .map_err(|error| error.to_string())?
                    .Duration
                    < request.after_qpc
                {
                    return Ok(());
                }
                &request.sender
            }
        };
        let (width, height) = (frame.width(), frame.height());
        let result = (|| {
            let pixels = u64::from(width) * u64::from(height);
            if pixels == 0 || pixels > MAX_NATIVE_CAPTURE_PIXELS {
                return Err(format!(
                    "Capture frame {width}x{height} exceeds the native pixel budget"
                ));
            }
            self.readback.copy(frame)
        })();
        let _ = output.try_send(result);
        self.pending = None;
        if matches!(self.requests, FrameRequests::Once(_)) {
            control.stop();
        }
        Ok(())
    }
}

fn start_wgc(window: Window, requests: FrameRequests) -> Result<JoiningCapture, String> {
    // windows-capture creates a new WinRT thread for each session and drops
    // that thread's MTA reference on return. Windows can still be executing
    // GraphicsCapture.dll callbacks after the capture thread has joined.
    // Keep the apartment alive on our existing WGC pool worker across
    // one-shot and action captures. Its Drop runs on the same worker.
    thread_local! {
        static CAPTURE_APARTMENT: Result<ComApartment, String> =
            ComApartment::initialize().map_err(|error| error.to_string());
    }
    CAPTURE_APARTMENT.with(|owner| owner.as_ref().map(|_| ()).map_err(Clone::clone))?;
    let diagnostic = Arc::new(Mutex::new(None));
    let settings = Settings::new(
        DiagnosticItem {
            window,
            error: diagnostic.clone(),
        },
        CursorCaptureSettings::WithoutCursor,
        DrawBorderSettings::Default,
        SecondaryWindowSettings::Default,
        MinimumUpdateIntervalSettings::Default,
        DirtyRegionSettings::Default,
        ColorFormat::Rgba8,
        requests,
    );
    let control = WindowFrames::start_free_threaded(settings).map_err(|error| {
        let detail = diagnostic.lock().ok().and_then(|detail| detail.clone());
        format!(
            "Windows Graphics Capture startup: {error}{}",
            detail
                .map(|detail| format!(": {detail}"))
                .unwrap_or_default()
        )
    })?;
    Ok(JoiningCapture {
        halt: control.halt_handle(),
        worker: Some(control.into_thread_handle()),
    })
}

fn wgc(window: Window, output: FrameSender) -> Result<(), String> {
    let (sender, receiver) = mpsc::sync_channel(1);
    let control = match start_wgc(window, FrameRequests::Once(sender)) {
        Ok(control) => control,
        Err(error) => {
            let _ = output.try_send(Err(error));
            // Upstream joined its failed startup thread; this slot is reusable.
            return Ok(());
        }
    };
    match receiver.recv_timeout(Duration::from_secs(2)) {
        Ok(frame) => {
            let _ = output.try_send(frame);
            // wait() consumes and joins the worker even when the callback returned an error.
            control.wait();
            Ok(())
        }
        Err(error) => {
            let _ = output.try_send(Err(format!("Windows Graphics Capture frame: {error}")));
            drop(control);
            Ok(())
        }
    }
}

/// Own the upstream thread immediately after its startup handshake. The pool
/// cannot return its admission slot until the OS thread has actually exited.
struct JoiningCapture {
    halt: Arc<std::sync::atomic::AtomicBool>,
    worker: Option<std::thread::JoinHandle<Result<(), GraphicsCaptureApiError<String>>>>,
}

impl JoiningCapture {
    fn wait(mut self) {
        if let Some(worker) = self.worker.take() {
            match worker.join() {
                Ok(Ok(())) => {}
                Ok(Err(error)) => tracing::debug!(%error, "Capture worker exited with an error"),
                Err(_) => tracing::debug!("Capture worker panicked"),
            }
        }
    }
}

impl Drop for JoiningCapture {
    fn drop(&mut self) {
        use std::os::windows::io::AsRawHandle;
        use windows::Win32::Foundation::{HANDLE, LPARAM, WPARAM};
        use windows::Win32::System::Threading::GetThreadId;
        use windows::Win32::UI::WindowsAndMessaging::{PostThreadMessageW, WM_QUIT};
        let Some(worker) = self.worker.take() else {
            return;
        };
        self.halt.store(true, std::sync::atomic::Ordering::Release);
        let thread_id = unsafe { GetThreadId(HANDLE(worker.as_raw_handle())) };
        while !worker.is_finished() {
            if unsafe { PostThreadMessageW(thread_id, WM_QUIT, WPARAM(0), LPARAM(0)) }.is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = worker.join();
    }
}

/// A synchronous native action owns one capture session for exactly its window.
/// Idle callbacks leave GPU buffers untouched. A read waits for a compositor
/// frame rendered after the request, even if older callbacks are still queued.
struct ActionSession {
    requests: mpsc::SyncSender<FrameRequest>,
    _lifetime: mpsc::Sender<()>,
}

impl ActionSession {
    fn open(window: Window) -> Result<Self, String> {
        let pool = pool(CaptureBackend::GraphicsCapture)?;
        let permit = pool.acquire_for(WGC_HANDOFF)?;
        let (requests, incoming) = mpsc::sync_channel(1);
        let (lifetime, ended) = mpsc::channel();
        pool.dispatch(permit, move || {
            if !matches!(ended.try_recv(), Err(mpsc::TryRecvError::Empty)) {
                return Ok(());
            }
            let control = start_wgc(window, FrameRequests::DuringAction(incoming))?;
            let _ = ended.recv();
            drop(control);
            Ok(())
        })?;
        Ok(Self {
            requests,
            _lifetime: lifetime,
        })
    }

    fn frame(&self, timeout: Duration) -> FrameResult {
        use windows::Win32::System::Performance::{
            QueryPerformanceCounter, QueryPerformanceFrequency,
        };
        if timeout.is_zero() {
            return Err("Native capture startup deadline expired".into());
        }
        let (mut tick, mut frequency) = (0, 0);
        unsafe {
            QueryPerformanceFrequency(&mut frequency)
                .and_then(|_| QueryPerformanceCounter(&mut tick))
        }
        .map_err(|error| error.to_string())?;
        if frequency <= 0 {
            return Err("No compositor clock is available".into());
        }
        let after_qpc = ((i128::from(tick) * 10_000_000) / i128::from(frequency)) as i64;
        let (sender, receiver) = mpsc::sync_channel(1);
        self.requests
            .try_send(FrameRequest { after_qpc, sender })
            .map_err(|e| e.to_string())?;
        receiver.recv_timeout(timeout).map_err(|e| e.to_string())?
    }
}

struct ActionCapture {
    target: WindowSnapshot,
    desktop: Option<super::super::monitors::DesktopMapping>,
    frame_timeout: Duration,
    source: ActionSource,
}

enum ActionSource {
    Stream(Option<ActionSession>),
    Single,
    PrintWindow(String),
}

impl ActionCapture {
    // None requests a normal one-shot WGC read. A failed *initial* frame
    // goes directly to the same-window fallback. Starting WGC twice could
    // consume both cleanup slots on two copies of a stalled startup.
    fn sample(
        &mut self,
        expected: &WindowSnapshot,
        open: impl FnOnce() -> Result<ActionSession, String>,
    ) -> Option<FrameResult> {
        if !same_capture_surface(&self.target, expected) {
            // Release the old driver before a title/geometry transition or
            // an owned menu needs its own capture.
            self.source = ActionSource::Single;
            return None;
        }
        match &self.source {
            ActionSource::Single => None,
            ActionSource::PrintWindow(reason) => Some(Err(reason.clone())),
            ActionSource::Stream(Some(session)) => {
                // Static surfaces can stop producing frames. Re-open a single
                // capture instead of reusing pixels from before the request.
                match session.frame(self.frame_timeout) {
                    Ok(image) => Some(Ok(image)),
                    Err(_) => {
                        self.source = ActionSource::Single;
                        None
                    }
                }
            }
            ActionSource::Stream(None) => {
                let started = Instant::now();
                let first = open().and_then(|session| {
                    let budget = Duration::from_secs(3).saturating_sub(started.elapsed());
                    let image = session.frame(budget)?;
                    Ok((session, image))
                });
                Some(match first {
                    Ok((session, image)) => {
                        self.source = ActionSource::Stream(Some(session));
                        Ok(image)
                    }
                    Err(reason) => {
                        self.source = ActionSource::PrintWindow(reason.clone());
                        Err(reason)
                    }
                })
            }
        }
    }
}

thread_local! {
    static ACTION_CAPTURE: std::cell::RefCell<Option<ActionCapture>> = const { std::cell::RefCell::new(None) };
}

pub(super) struct ActionScope(bool);
impl ActionScope {
    pub(super) fn enter(target: &WindowSnapshot) -> Self {
        Self::for_action(target, false, None)
    }

    pub(super) fn for_action(
        target: &WindowSnapshot,
        fast: bool,
        desktop: Option<super::super::monitors::DesktopMapping>,
    ) -> Self {
        Self(ACTION_CAPTURE.with_borrow_mut(|active| {
            if active.is_some() {
                return false;
            }
            *active = Some(ActionCapture {
                target: target.clone(),
                desktop,
                // GDI dialogs often stop producing compositor frames. Use
                // their own HWND for each fresh read rather than repeatedly
                // reopening WGC. All the visibility, protection, patch and
                // identity checks remain in the existing PrintWindow path.
                source: if fast
                    && (target.window_class.starts_with("WindowsForms10.Window.")
                        || target.window_class == "#32770")
                {
                    ActionSource::PrintWindow("native GDI control surface".into())
                } else {
                    ActionSource::Stream(None)
                },
                // Wait three display frames on a 60 Hz desktop, then obtain a
                // fresh one-shot capture if the compositor has gone idle.
                frame_timeout: Duration::from_millis(if fast { 50 } else { 160 }),
            });
            true
        }))
    }
}
impl Drop for ActionScope {
    fn drop(&mut self) {
        if self.0 {
            ACTION_CAPTURE.with_borrow_mut(|active| {
                active.take();
            });
        }
    }
}

// The first WGC texture can still have GetWindowRect's invisible resize
// borders. Later textures use the visible DWM dimensions. Recognize only
// zero-filled padding at the right and bottom. Never rescale or trim a
// nonempty pixel to make a mismatched coordinate transform appear valid.
fn visible_wgc_frame(image: RgbaImage, target: &WindowSnapshot) -> RgbaImage {
    let (width, height) = (target.width, target.height);
    let mut rect = RECT::default();
    if image.dimensions() == (width, height)
        || width == 0
        || height == 0
        || image.width() < width
        || image.height() < height
        || unsafe { GetWindowRect(hwnd(target.id), &mut rect) }.is_err()
        || image.dimensions()
            != (
                rect.right.abs_diff(rect.left),
                rect.bottom.abs_diff(rect.top),
            )
    {
        return image;
    }
    let stride = image.width() as usize * 4;
    let kept = width as usize * 4;
    if image
        .as_raw()
        .chunks_exact(stride)
        .enumerate()
        .any(|(y, row)| {
            let padding = if y < height as usize {
                &row[kept..]
            } else {
                row
            };
            padding.iter().any(|&byte| byte != 0)
        })
    {
        return image;
    }
    image::imageops::crop_imm(&image, 0, 0, width, height).to_image()
}

pub(super) fn desktop_mapping() -> Option<super::super::monitors::DesktopMapping> {
    ACTION_CAPTURE.with_borrow(|active| active.as_ref()?.desktop)
}

/// Only an independent image of this exact HWND may fill the foreground.
/// The ordinary GDI path paints into its own blank bitmap. It has no alpha
/// channel, so never use it for a layered surface or outside the client.
pub(super) fn foreground_only(window: Window, expected: &WindowSnapshot) -> Option<RgbaImage> {
    let gdi = expected.window_class.starts_with("WindowsForms10.Window.")
        || expected.window_class == "#32770";
    let texture = || {
        let raw = run_capture_job(
            CaptureBackend::GraphicsCapture,
            move |sender| wgc(window, sender),
            Duration::from_millis(400),
        )
        .ok()?;
        let image = visible_wgc_frame(raw, expected);
        (image.dimensions() == (expected.width, expected.height)).then_some(image)
    };
    if gdi {
        if let Some(image) = foreground_gdi(expected) {
            return Some(image);
        }
    }
    texture()
}

fn foreground_gdi(expected: &WindowSnapshot) -> Option<RgbaImage> {
    use windows::Win32::{
        Graphics::Gdi::{CreateRectRgn, DeleteObject, GetWindowRgn, RGN_ERROR},
        UI::WindowsAndMessaging::{
            GetWindowLongPtrW, GWL_EXSTYLE, WS_EX_LAYERED, WS_EX_TRANSPARENT,
        },
    };
    let handle = hwnd(expected.id);
    // PrintWindow cannot preserve alpha. Refuse transparent styles and
    // custom clipping even on traditional GDI controls.
    let rectangular = || unsafe {
        if GetWindowLongPtrW(handle, GWL_EXSTYLE) as u32 & (WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0)
            != 0
        {
            return false;
        }
        let region = CreateRectRgn(0, 0, 0, 0);
        if region.0.is_null() {
            return false;
        }
        let no_region = GetWindowRgn(handle, region) == RGN_ERROR;
        let _ = DeleteObject(region.into());
        no_region
    };
    if !rectangular() {
        return None;
    }
    let target = expected.clone();
    let mut image = run_capture_job(
        CaptureBackend::PrintWindow,
        move |sender| {
            let _ = sender.try_send(
                print_window(&target).map_err(|_| "Foreground rendering unavailable.".into()),
            );
            Ok(())
        },
        Duration::from_millis(180),
    )
    .ok()?;
    if image.dimensions() != (expected.width, expected.height) || !rectangular() {
        return None;
    }
    use windows::Win32::{
        Foundation::POINT, Graphics::Gdi::ClientToScreen, UI::WindowsAndMessaging::GetClientRect,
    };
    let mut origin = POINT::default();
    let mut client = RECT::default();
    unsafe {
        GetClientRect(handle, &mut client).ok()?;
        if !ClientToScreen(handle, &mut origin).as_bool() {
            return None;
        }
    }
    // Keep non-client shadows, borders and rounded corners masked.
    let inset = (expected.dpi / 8).max(12) as i64;
    let left = i64::from(origin.x) - i64::from(expected.x);
    let top = i64::from(origin.y) - i64::from(expected.y);
    let x_range = left + inset..left + i64::from(client.right) - inset;
    let y_range = top + inset..top + i64::from(client.bottom) - inset;
    for (x, y, pixel) in image.enumerate_pixels_mut() {
        if !x_range.contains(&i64::from(x)) || !y_range.contains(&i64::from(y)) {
            pixel[3] = 0;
        }
    }
    Some(image)
}

pub(super) fn capture_rgba(
    window: Window,
    expected: &WindowSnapshot,
) -> Result<CaptureFrame, CoreError> {
    // Preflight, hover checks and readback must see the same composited
    // surface as the live model. Never open a WGC session for these probes.
    if let Some(mapping) = desktop_mapping() {
        ensure_visible(expected)?;
        if excluded_from_capture(expected) {
            return Err(invalid("The target window excludes capture."));
        }
        let pixels = mapping.read().map_err(invalid)?;
        return Ok(CaptureFrame {
            image: super::super::fast_live::window_pixels(mapping.view, &pixels, expected)
                .map_err(invalid)?,
            backend: "desktop_gdi",
            native_dimensions: (expected.width, expected.height),
        });
    }
    capture_with_primary(
        expected,
        || ActionSession::open(window),
        move |sender| wgc(window, sender),
    )
}

fn capture_with_primary(
    expected: &WindowSnapshot,
    open: impl FnOnce() -> Result<ActionSession, String>,
    primary: impl FnOnce(FrameSender) -> Result<(), String> + Send + 'static,
) -> Result<CaptureFrame, CoreError> {
    ensure_visible(expected)?;
    let warm = ACTION_CAPTURE.with_borrow_mut(|active| active.as_mut()?.sample(expected, open));
    match warm.unwrap_or_else(|| {
        run_capture_job(
            CaptureBackend::GraphicsCapture,
            primary,
            Duration::from_secs(3),
        )
    }) {
        Ok(image) => {
            let image = visible_wgc_frame(image, expected);
            Ok(CaptureFrame {
                native_dimensions: image.dimensions(),
                image,
                backend: "windows_graphics_capture",
            })
        }
        Err(primary_error) => {
            // Validate again after a delayed driver failure. Never switch HWNDs,
            // restore a hidden window, or capture desktop pixels as a substitute.
            let (_, current) = current_window_for_access(expected, true)?;
            ensure_visible(&current)?;
            if !same_capture_surface(expected, &current) {
                return Err(invalid(
                    "Window changed during capture startup. Refresh its observation.",
                ));
            }
            let expected = current.clone();
            let fallback = run_capture_job(
                CaptureBackend::PrintWindow,
                move |sender| {
                    let result = print_window(&expected).map_err(|error| error.to_string());
                    let _ = sender.try_send(result);
                    Ok(())
                },
                Duration::from_secs(2),
            );
            fallback
                .map(|image| CaptureFrame {
                    native_dimensions: image.dimensions(),
                    image,
                    backend: "print_window",
                })
                .map_err(|error| {
                    platform_error(
                        "capture exact window",
                        format!("{primary_error}; same-window fallback: {error}"),
                    )
                })
        }
    }
}

pub(super) fn excluded_from_capture(window: &WindowSnapshot) -> bool {
    let mut affinity = 0;
    match unsafe { GetWindowDisplayAffinity(hwnd(window.id), &mut affinity) } {
        Ok(()) => affinity != 0,
        // Unsupported affinity queries occur for ordinary, non-layered
        // windows too. Do not equate that condition with access denied.
        Err(error) => error.code() == windows::Win32::Foundation::E_ACCESSDENIED,
    }
}

pub(super) fn ensure_visible(window: &WindowSnapshot) -> Result<(), CoreError> {
    use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
    if !unsafe { IsWindow(Some(hwnd(window.id))).as_bool() } {
        return Err(CoreError::NotFound(format!(
            "Window {} no longer exists; refresh the window inventory.",
            window.id
        )));
    }
    if window.minimized || !unsafe { IsWindowVisible(hwnd(window.id)).as_bool() } {
        return Err(invalid(format!(
            "Window {} is minimized or hidden; restore the intended window before observing it.",
            window.id
        )));
    }
    let mut cloaked = 0_u32;
    unsafe {
        DwmGetWindowAttribute(
            hwnd(window.id),
            DWMWA_CLOAKED,
            (&mut cloaked as *mut u32).cast(),
            std::mem::size_of::<u32>() as u32,
        )
    }
    .map_err(|error| platform_error("check compositor window visibility", error))?;
    if cloaked != 0 {
        return Err(invalid(format!("Window {} is cloaked by Windows; select its visible window or desktop before observing it.", window.id)));
    }
    Ok(())
}

struct GdiFrame {
    window: HWND,
    source: HDC,
    memory: HDC,
    bitmap: HBITMAP,
    original: HGDIOBJ,
}
impl Drop for GdiFrame {
    fn drop(&mut self) {
        unsafe {
            if !self.original.0.is_null() && self.original.0 as isize != -1 {
                SelectObject(self.memory, self.original);
            }
            if !self.bitmap.0.is_null() {
                let _ = DeleteObject(self.bitmap.into());
            }
            if !self.memory.0.is_null() {
                let _ = DeleteDC(self.memory);
            }
            if !self.source.0.is_null() {
                ReleaseDC(Some(self.window), self.source);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn unwinding_wgc_owner_retains_admission_until_native_thread_exits() {
        use crate::tools::computer_capture_lifecycle::CaptureCleanupPool;
        use std::sync::atomic::{AtomicBool, Ordering};
        let pool = CaptureCleanupPool::new(1).unwrap();
        let (stopped, stopping) = mpsc::channel();
        let (release, released) = mpsc::channel();
        let completion = pool
            .dispatch(pool.acquire().unwrap(), move || {
                let halt = Arc::new(AtomicBool::new(false));
                let native_halt = halt.clone();
                let worker = std::thread::spawn(move || {
                    while !native_halt.load(Ordering::Acquire) {
                        std::thread::yield_now();
                    }
                    stopped.send(()).unwrap();
                    released.recv().unwrap();
                    Ok(())
                });
                let _owner = JoiningCapture {
                    halt,
                    worker: Some(worker),
                };
                panic!("capture owner unwound after startup");
            })
            .unwrap();
        stopping.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(
            pool.acquire().is_err(),
            "a still-live native thread owns its slot"
        );
        release.send(()).unwrap();
        assert_eq!(
            completion
                .recv_timeout(Duration::from_secs(2))
                .unwrap()
                .unwrap_err(),
            "Native capture cleanup panicked"
        );
        assert!(pool.acquire().is_ok());
    }

    use super::*;
    use crate::tools::computer_use_tool::screenshot_signature;
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};

    #[test]
    #[ignore = "requires an interactive Windows desktop; observes only an isolated helper"]
    fn windows_capture_falls_back_on_wgc_startup_failure_without_changing_target() {
        let title = format!("Nexa Capture Fallback {}", uuid::Uuid::new_v4().simple());
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--ignored",
                "--exact",
                "tools::computer_use_tool::tests::windows_computer_control_helper_window",
                "--nocapture",
            ])
            .env("NEXA_COMPUTER_USE_HELPER", "1")
            .env("NEXA_COMPUTER_USE_HELPER_TITLE", &title)
            .env("NEXA_COMPUTER_USE_HELPER_BACKGROUND", "1")
            .creation_flags(0x08000000)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let result = (|| -> Result<(), String> {
            let deadline = Instant::now() + Duration::from_secs(10);
            let target = loop {
                if let Some(target) = list_windows()
                    .map_err(|error| error.to_string())?
                    .into_iter()
                    .find(|window| window.title == title)
                {
                    break target;
                }
                if Instant::now() >= deadline {
                    return Err("Capture fixture did not appear".into());
                }
                std::thread::sleep(Duration::from_millis(50));
            };
            let (release, blocked) = mpsc::channel();
            let startup_started = Instant::now();
            // A stalled stream still owns one of the two driver slots. The
            // other one must remain available for the exact-window fallback.
            let (restart, restarts) = mpsc::channel();
            let delayed = {
                let _scope = ActionScope::enter(&target);
                capture_with_primary(
                    &target,
                    move || {
                        let pool = pool(CaptureBackend::GraphicsCapture)?;
                        let (requests, incoming) = mpsc::sync_channel(1);
                        let (lifetime, _ended) = mpsc::channel();
                        pool.dispatch(pool.acquire_for(WGC_HANDOFF)?, move || {
                            let _ = blocked.recv();
                            drop(incoming);
                            Ok(())
                        })?;
                        Ok(ActionSession {
                            requests,
                            _lifetime: lifetime,
                        })
                    },
                    move |sender| {
                        let _ = restart.send(());
                        let _ = sender.try_send(Err("Unnecessary second WGC startup".into()));
                        Ok(())
                    },
                )
            };
            let startup_wait_ms = startup_started.elapsed().as_millis();
            // An unrelated read must also be able to use the fallback while
            // the previous stream is still blocked in the native driver.
            let concurrent = capture_rgba(Window::from_raw_hwnd(hwnd(target.id).0), &target);
            let _ = release.send(());
            let delayed = delayed.map_err(|error| error.to_string())?;
            let concurrent = concurrent.map_err(|error| error.to_string())?;
            if restarts.try_recv().is_ok()
                || !(2_500..=5_500).contains(&startup_wait_ms)
                || delayed.backend != "print_window"
                || concurrent.backend != "print_window"
            {
                return Err("WGC startup was not bounded with a same-target fallback".into());
            }
            let baseline = capture_rgba(Window::from_raw_hwnd(hwnd(target.id).0), &target)
                .map_err(|error| error.to_string())?;
            let started = Instant::now();
            let fallback = capture_with_primary(
                &target,
                || unreachable!(),
                |sender| {
                    let _ = sender.send(Err(
                        "Failed to convert item to GraphicsCaptureItem (injected startup failure)"
                            .into(),
                    ));
                    Ok(())
                },
            )
            .map_err(|error| error.to_string())?;
            if fallback.backend != "print_window"
                || fallback.image.dimensions() != (target.width, target.height)
            {
                return Err("Fallback changed the visible frame or did not run".into());
            }
            let primary_png = resized_png(baseline.image.clone())
                .map_err(|error| error.to_string())?
                .0;
            let fallback_png = resized_png(fallback.image.clone())
                .map_err(|error| error.to_string())?
                .0;
            let consistent = screenshot_signature(&primary_png)
                .zip(screenshot_signature(&fallback_png))
                .is_some_and(|(primary, fallback)| {
                    screenshot_signatures_match(&primary, &fallback)
                });
            let fallback_elapsed_ms = started.elapsed().as_millis();
            if let Some(root) = std::env::var_os("NEXA_COMPUTER_USE_EVIDENCE_DIR") {
                let root = std::path::PathBuf::from(root);
                std::fs::create_dir_all(&root).map_err(|error| error.to_string())?;
                baseline
                    .image
                    .save(root.join("capture-primary.png"))
                    .map_err(|error| error.to_string())?;
                fallback
                    .image
                    .save(root.join("capture-fallback.png"))
                    .map_err(|error| error.to_string())?;
                std::fs::write(
                    root.join("capture-fallback.json"),
                    serde_json::to_vec_pretty(&serde_json::json!({
                        "windowId": target.id, "width": target.width, "height": target.height,
                        "baselineBackend": baseline.backend, "fallbackBackend": fallback.backend,
                        "fallbackElapsedMs": fallback_elapsed_ms, "inputSent": false,
                        "startupFailureInjected": true,
                        "physicalPixelsConsistent": consistent,
                        "boundedStartupFallbackMs": startup_wait_ms,
                    }))
                    .unwrap(),
                )
                .map_err(|error| error.to_string())?;
            }
            if !consistent {
                return Err("Fallback pixels do not match the native physical frame; reject DPI padding or scaling drift.".into());
            }
            use windows::Win32::Foundation::{LPARAM, WPARAM};
            use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, WM_APP};
            {
                let _scope = ActionScope::enter(&target);
                let window = Window::from_raw_hwnd(hwnd(target.id).0);
                let before = capture_rgba(window, &target).map_err(|e| e.to_string())?;
                let started = Instant::now();
                if unsafe { SendMessageW(hwnd(target.id), WM_APP + 97, None, None) }.0 != 1 {
                    return Err("Could not repaint the capture fixture".into());
                }
                unsafe { windows::Win32::Graphics::Dwm::DwmFlush() }.map_err(|e| e.to_string())?;
                let after = capture_rgba(window, &target).map_err(|e| e.to_string())?;
                if super::super::super::screenshot_signatures_match(
                    &super::super::super::frame_signature(&before.image),
                    &super::super::super::frame_signature(&after.image),
                ) {
                    return Err("The next capture returned evidence from before the repaint".into());
                }
                let reused = ACTION_CAPTURE.with_borrow(|active| {
                    active
                        .as_ref()
                        .is_some_and(|a| matches!(&a.source, ActionSource::Stream(Some(_))))
                });
                eprintln!(
                    "Post-repaint frame via {}, WGC session reused={reused}, elapsed={}ms",
                    after.backend,
                    started.elapsed().as_millis()
                );
            }
            if let Some(count) = std::env::var("NEXA_WGC_SMOKE_FRAMES")
                .ok()
                .and_then(|s| s.parse::<usize>().ok())
                .filter(|n| *n > 1)
            {
                let _scope = ActionScope::enter(&target);
                let window = Window::from_raw_hwnd(hwnd(target.id).0);
                let baseline = readback::stats::counts();
                let start = Instant::now();
                let mut wgc = 0;
                for index in 0..count {
                    unsafe {
                        windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                            Some(hwnd(target.id)),
                            WM_APP + 96,
                            WPARAM(index),
                            LPARAM(0),
                        )
                    }
                    .map_err(|error| error.to_string())?;
                    let capture = capture_rgba(window, &target).map_err(|e| e.to_string())?;
                    if capture.image.dimensions() != (target.width, target.height) {
                        return Err("Stress capture changed window dimensions".into());
                    }
                    wgc += usize::from(capture.backend == "windows_graphics_capture");
                }
                let end = readback::stats::counts();
                let [created, mapped, unmapped] =
                    std::array::from_fn(|index| end[index] - baseline[index]);
                eprintln!("WGC stress requested={count} WGC={wgc} textures={created} mapped={mapped} unmapped={unmapped} elapsed={:?}", start.elapsed());
                if wgc != count || mapped != unmapped || created >= mapped {
                    return Err(
                        "Expected repeated WGC reads with balanced mapping and texture reuse"
                            .into(),
                    );
                }
            }
            if unsafe {
                SendMessageW(
                    hwnd(target.id),
                    WM_APP + 98,
                    Some(WPARAM(0x11)),
                    Some(LPARAM(0)),
                )
            }
            .0 != 1
            {
                return Err("Fixture could not enable its capture-exclusion policy".into());
            }
            let protected =
                print_window(&target).expect_err("Fallback must respect capture exclusion");
            if !protected.to_string().contains("excludes capture") {
                return Err(protected.to_string());
            }
            Ok(())
        })();
        let _ = child.kill();
        let _ = child.wait();
        result.unwrap();
    }
}

fn print_window(expected: &WindowSnapshot) -> Result<RgbaImage, CoreError> {
    let _physical_pixels = PhysicalPixels::enter()?;
    let (_, current) = current_window_for_access(expected, true)?;
    ensure_visible(&current)?;
    if !same_capture_surface(expected, &current) {
        return Err(invalid("Window changed before fallback capture."));
    }
    let window = hwnd(current.id);
    let check_affinity = || -> Result<(), CoreError> {
        let mut affinity = 0_u32;
        unsafe { GetWindowDisplayAffinity(window, &mut affinity) }
            .map_err(|error| platform_error("check window capture permission", error))?;
        if affinity != 0 {
            return Err(invalid(
                "This window excludes capture; fallback is unavailable.",
            ));
        }
        Ok(())
    };
    check_affinity()?;
    let mut rect = RECT::default();
    unsafe { GetWindowRect(window, &mut rect) }
        .map_err(|error| platform_error("read fallback bounds", error))?;
    let (width, height) = (
        i64::from(rect.right) - i64::from(rect.left),
        i64::from(rect.bottom) - i64::from(rect.top),
    );
    if width <= 0 || height <= 0 || width * height > MAX_NATIVE_CAPTURE_PIXELS as i64 {
        return Err(invalid(
            "Fallback capture dimensions exceed the native pixel budget.",
        ));
    }
    let (width, height) = (width as u32, height as u32);
    // PrintWindow renders in the target's own logical coordinate space. A DPI-
    // unaware app on a scaled monitor otherwise paints only the top-left of a
    // physical-sized bitmap. Capture that exact source size, then map the full
    // frame to physical pixels before cropping the compositor's visible bounds.
    let target_dpi = unsafe { windows::Win32::UI::HiDpi::GetWindowDpiAwarenessContext(window) };
    if target_dpi.0.is_null() {
        return Err(invalid("Window DPI context is unavailable."));
    }
    let render_rect = {
        let previous =
            unsafe { windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(target_dpi) };
        if previous.0.is_null() {
            return Err(platform_error(
                "enter target capture coordinates",
                windows::core::Error::from_thread(),
            ));
        }
        let _restore = PhysicalPixels(previous);
        let mut logical = RECT::default();
        unsafe { GetWindowRect(window, &mut logical) }
            .map_err(|error| platform_error("read target rendering bounds", error))?;
        logical
    };
    let (render_width, render_height) = (
        i64::from(render_rect.right) - i64::from(render_rect.left),
        i64::from(render_rect.bottom) - i64::from(render_rect.top),
    );
    if render_width <= 0
        || render_height <= 0
        || render_width * render_height > MAX_NATIVE_CAPTURE_PIXELS as i64
    {
        return Err(invalid(
            "Target rendering dimensions exceed the native pixel budget.",
        ));
    }
    let (render_width, render_height) = (render_width as u32, render_height as u32);
    let x = i64::from(current.x) - i64::from(rect.left);
    let y = i64::from(current.y) - i64::from(rect.top);
    if x < 0
        || y < 0
        || x + i64::from(current.width) > i64::from(width)
        || y + i64::from(current.height) > i64::from(height)
    {
        return Err(invalid(
            "Fallback capture cannot map the visible physical frame exactly.",
        ));
    }
    let mut frame = GdiFrame {
        window,
        source: unsafe { GetWindowDC(Some(window)) },
        memory: HDC::default(),
        bitmap: HBITMAP::default(),
        original: HGDIOBJ::default(),
    };
    if frame.source.0.is_null() {
        return Err(platform_error(
            "get window drawing context",
            windows::core::Error::from_thread(),
        ));
    }
    frame.memory = unsafe { CreateCompatibleDC(Some(frame.source)) };
    if frame.memory.0.is_null() {
        return Err(platform_error(
            "create capture drawing context",
            windows::core::Error::from_thread(),
        ));
    }
    frame.bitmap =
        unsafe { CreateCompatibleBitmap(frame.source, render_width as i32, render_height as i32) };
    if frame.bitmap.0.is_null() {
        return Err(platform_error(
            "create capture bitmap",
            windows::core::Error::from_thread(),
        ));
    }
    frame.original = unsafe { SelectObject(frame.memory, frame.bitmap.into()) };
    if frame.original.0.is_null() || frame.original.0 as isize == -1 {
        return Err(invalid("Could not select the capture bitmap."));
    }
    unsafe {
        PatBlt(
            frame.memory,
            0,
            0,
            render_width as i32,
            render_height as i32,
            BLACKNESS,
        )
    }
    .ok()
    .map_err(|error| platform_error("initialize capture bitmap", error))?;
    let rendered = {
        let previous =
            unsafe { windows::Win32::UI::HiDpi::SetThreadDpiAwarenessContext(target_dpi) };
        if previous.0.is_null() {
            return Err(platform_error(
                "enter target rendering context",
                windows::core::Error::from_thread(),
            ));
        }
        let _restore = PhysicalPixels(previous);
        unsafe {
            PrintWindow(
                window,
                frame.memory,
                PRINT_WINDOW_FLAGS(PW_RENDERFULLCONTENT),
            )
            .as_bool()
        }
    };
    if !rendered {
        return Err(invalid("The window does not support PrintWindow capture."));
    }
    unsafe {
        SelectObject(frame.memory, frame.original);
    }
    frame.original = HGDIOBJ::default();
    let mut info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: render_width as i32,
            biHeight: -(render_height as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bytes = vec![0_u8; render_width as usize * render_height as usize * 4];
    if unsafe {
        GetDIBits(
            frame.memory,
            frame.bitmap,
            0,
            render_height,
            Some(bytes.as_mut_ptr().cast()),
            &mut info,
            DIB_RGB_COLORS,
        )
    } != render_height as i32
    {
        return Err(invalid("The fallback returned an incomplete bitmap."));
    }
    check_affinity()?;
    let (_, after) = current_window_for_access(&current, true)?;
    ensure_visible(&after)?;
    if !same_capture_surface(&current, &after) {
        return Err(invalid("Window changed during fallback capture."));
    }
    if bytes
        .as_chunks::<4>()
        .0
        .iter()
        .all(|pixel| pixel[..3] == [0, 0, 0])
    {
        return Err(invalid(
            "The fallback returned a blank frame; no observation was accepted.",
        ));
    }
    for pixel in bytes.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
        pixel[3] = 255;
    }
    let image = RgbaImage::from_raw(render_width, render_height, bytes)
        .ok_or_else(|| invalid("Invalid fallback bitmap dimensions."))?;
    let image = if (render_width, render_height) == (width, height) {
        image
    } else {
        image::imageops::resize(&image, width, height, FilterType::Triangle)
    };
    if image.dimensions() == (current.width, current.height) {
        return Ok(image);
    }
    Ok(
        image::imageops::crop_imm(&image, x as u32, y as u32, current.width, current.height)
            .to_image(),
    )
}
