//! Read-only screenshot of a local X11 screen. Capability discovery only reads
//! server metadata. The registered connection also pins the display and screen.

use crate::{agent::CancellationToken, error::CoreError, tools::ToolOutput};
use rustix::net::{connect, socket_with, AddressFamily, SocketAddrUnix, SocketFlags, SocketType};
use std::{
    ffi::OsString,
    io,
    net::Shutdown,
    os::{
        fd::AsFd,
        unix::{fs::MetadataExt, net::UnixStream},
    },
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, Mutex, OnceLock,
    },
    time::{Duration, Instant},
};
use x11rb::{
    connection::Connection,
    image::{Image, PixelLayout},
    protocol::xproto::{ConnectionExt, VisualClass, Window},
    reexports::x11rb_protocol::{parse_display::parse_display, xauth::get_auth},
    rust_connection::{DefaultStream, RustConnection},
};

use super::{desktop_screenshot_output, DesktopScreenshotSource};

pub(in crate::tools) struct X11Desktop {
    key: DisplayKey,
    connection: RustConnection,
    root: Window,
    visual: u32,
    layout: PixelLayout,
    capture_lock: Mutex<()>,
    broken: AtomicBool,
}

type ProbeResult = Result<Arc<X11Desktop>, String>;

enum Probe {
    Pending(mpsc::Receiver<ProbeResult>),
    Done(ProbeResult, Instant),
}

#[derive(Clone, PartialEq, Eq)]
struct DisplayKey {
    name: String,
    authority: Option<OsString>,
    server_lock: Option<(u64, u64, i64, i64)>,
}

// Closing the duplicate shuts down the same connected socket and wakes x11rb's
// poll even if the X server stops replying. Dropping the sender disarms it.
fn interrupt_after(stream: &DefaultStream, budget: Duration) -> io::Result<mpsc::Sender<()>> {
    let socket = UnixStream::from(stream.as_fd().try_clone_to_owned()?);
    let (done, wait) = mpsc::channel();
    std::thread::Builder::new()
        .name("nexa-x11-deadline".into())
        .spawn(move || {
            if matches!(
                wait.recv_timeout(budget),
                Err(mpsc::RecvTimeoutError::Timeout)
            ) {
                let _ = socket.shutdown(Shutdown::Both);
            }
        })?;
    Ok(done)
}

fn local_display(display: &str, session: Option<&str>, wayland: Option<&str>) -> Option<String> {
    let address = display
        .strip_prefix(':')
        .or_else(|| display.strip_prefix("unix:"))
        .or_else(|| display.strip_prefix("unix/:"))?;
    let numeric = |part: &str| !part.is_empty() && part.bytes().all(|c| c.is_ascii_digit());
    let (display, screen) = address.split_once('.').unwrap_or((address, "0"));
    (numeric(display)
        && numeric(screen)
        && session.is_none_or(|name| name.is_empty() || name.eq_ignore_ascii_case("x11"))
        && wayland.is_none_or(str::is_empty))
    .then(|| format!("unix/:{address}"))
}

fn error(message: impl std::fmt::Display) -> CoreError {
    CoreError::Internal(format!("X11 desktop observation: {message}"))
}

impl X11Desktop {
    pub(in crate::tools) fn connect() -> Result<Arc<Self>, CoreError> {
        static CACHE: OnceLock<Mutex<Option<(DisplayKey, Probe)>>> = OnceLock::new();
        let display = std::env::var("DISPLAY").unwrap_or_default();
        let display = local_display(
            &display,
            std::env::var("XDG_SESSION_TYPE").ok().as_deref(),
            std::env::var("WAYLAND_DISPLAY").ok().as_deref(),
        )
        .ok_or_else(|| error("a local native X11 session is required"))?;
        let parsed = parse_display(Some(&display)).map_err(error)?;
        let key = DisplayKey {
            name: display.clone(),
            authority: std::env::var_os("XAUTHORITY"),
            server_lock: std::fs::metadata(format!("/tmp/.X{}-lock", parsed.display))
                .ok()
                .map(|m| (m.dev(), m.ino(), m.ctime(), m.ctime_nsec())),
        };
        let mut cache = CACHE
            .get_or_init(Default::default)
            .lock()
            .map_err(|_| error("display discovery stopped"))?;
        let current = cache.as_ref().is_some_and(|(previous, probe)| {
            previous == &key
                && match probe {
                    Probe::Pending(_) => true,
                    Probe::Done(Ok(source), _) => !source.broken.load(Ordering::Acquire),
                    Probe::Done(Err(_), at) => at.elapsed() < Duration::from_secs(2),
                }
        });
        if !current {
            let (send, recv) = mpsc::channel();
            let (number, screen) = (parsed.display, usize::from(parsed.screen));
            let pinned = key.clone();
            std::thread::Builder::new()
                .name("nexa-x11-discovery".into())
                .spawn(move || {
                    let _ = send.send(
                        Self::probe(number, screen, pinned)
                            .map(Arc::new)
                            .map_err(|e| e.to_string()),
                    );
                })
                .map_err(error)?;
            *cache = Some((key, Probe::Pending(recv)));
        }
        let (_, probe) = cache.as_mut().expect("cache contains a probe");
        if let Probe::Pending(recv) = probe {
            let budget = if current {
                Duration::ZERO
            } else {
                Duration::from_millis(40)
            };
            match recv.recv_timeout(budget) {
                Ok(result) => *probe = Probe::Done(result, Instant::now()),
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    return Err(error("display discovery is in progress"))
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    *probe = Probe::Done(Err("display discovery stopped".into()), Instant::now())
                }
            }
        }
        match probe {
            Probe::Done(result, _) => result.clone().map_err(CoreError::Internal),
            Probe::Pending(_) => Err(error("display discovery is in progress")),
        }
    }

    fn probe(number: u16, screen: usize, key: DisplayKey) -> Result<Self, CoreError> {
        let path = format!("/tmp/.X11-unix/X{number}");
        let open = |addr| -> io::Result<_> {
            let fd = socket_with(
                AddressFamily::UNIX,
                SocketType::STREAM,
                SocketFlags::CLOEXEC | SocketFlags::NONBLOCK,
                None,
            )?;
            connect(&fd, &addr)?;
            Ok(UnixStream::from(fd))
        };
        let socket = open(SocketAddrUnix::new_abstract_name(path.as_bytes()).map_err(error)?)
            .or_else(|_| open(SocketAddrUnix::new(path.as_str())?))
            .map_err(error)?;
        let (stream, (family, address)) = DefaultStream::from_unix_stream(socket).map_err(error)?;
        let _deadline = interrupt_after(&stream, Duration::from_millis(500)).map_err(error)?;
        let authority = std::env::var_os("XAUTHORITY")
            .map(std::path::PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME")
                    .map(|home| std::path::PathBuf::from(home).join(".Xauthority"))
            });
        if authority
            .and_then(|path| std::fs::metadata(path).ok())
            .is_some_and(|metadata| !metadata.is_file())
        {
            return Err(error("the X11 authority path must be a regular file"));
        }
        let (method, cookie) = match get_auth(family, &address, number) {
            Ok(auth) => auth.unwrap_or_default(),
            // The server may authorize local peers itself. It still decides
            // whether a connection with no client cookie can proceed.
            Err(err) if err.kind() == io::ErrorKind::NotFound => Default::default(),
            Err(err) => return Err(error(err)),
        };
        let connection =
            RustConnection::connect_to_stream_with_auth_info(stream, screen, method, cookie)
                .map_err(error)?;
        if connection
            .query_extension(b"XWAYLAND")
            .map_err(error)?
            .reply()
            .map_err(error)?
            .present
        {
            return Err(error("Xwayland cannot observe the complete desktop"));
        }
        let screen = connection
            .setup()
            .roots
            .get(screen)
            .ok_or_else(|| error("display has no selected X11 screen"))?;
        let visual = screen
            .allowed_depths
            .iter()
            .flat_map(|depth| &depth.visuals)
            .find(|visual| {
                visual.visual_id == screen.root_visual && visual.class == VisualClass::TRUE_COLOR
            })
            .ok_or_else(|| error("screen does not use a supported TrueColor visual"))?;
        Ok(Self {
            key,
            root: screen.root,
            visual: visual.visual_id,
            layout: PixelLayout::from_visual_type(*visual).map_err(error)?,
            connection,
            capture_lock: Mutex::new(()),
            broken: AtomicBool::new(false),
        })
    }
    fn read_frame(&self, stopped: &CancellationToken) -> Result<ToolOutput, CoreError> {
        let deadline =
            interrupt_after(self.connection.stream(), Duration::from_secs(4)).map_err(error)?;
        let geometry = || {
            self.connection
                .get_geometry(self.root)
                .map_err(error)?
                .reply()
                .map_err(error)
        };
        let before = geometry()?;
        let (w, h) = (before.width, before.height);
        // Keep the single X11 snapshot bounded before requesting its pixel data.
        if w == 0 || h == 0 || u64::from(w) * u64::from(h) > 40_000_000 {
            return Err(error("screen dimensions exceed the capture limit"));
        }
        if stopped.is_cancelled() {
            return Err(error("capture stopped"));
        }
        let (image, visual) = Image::get(&self.connection, self.root, 0, 0, w, h).map_err(error)?;
        let after = geometry()?;
        if visual != self.visual || (after.width, after.height) != (w, h) {
            return Err(error(
                "the display changed during capture; request a new observation",
            ));
        }
        drop(deadline);
        let scale =
            (f64::from(crate::media::MAX_LLM_IMAGE_DIMENSION) / f64::from(w.max(h))).min(1.0);
        let width = (f64::from(w) * scale).round().max(1.0) as u32;
        let height = (f64::from(h) * scale).round().max(1.0) as u32;
        let frame = image::RgbImage::from_fn(width, height, |x, y| {
            let pixel = image.get_pixel(
                (x * u32::from(w) / width) as u16,
                (y * u32::from(h) / height) as u16,
            );
            let (r, g, b) = self.layout.decode(pixel);
            image::Rgb([(r >> 8) as u8, (g >> 8) as u8, (b >> 8) as u8])
        });
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 80)
            .encode_image(&frame)
            .map_err(error)?;
        Ok(desktop_screenshot_output(
            format!("Captured the default X11 screen in one {width} x {height} image."),
            width,
            height,
            jpeg,
            None,
        ))
    }
}

impl DesktopScreenshotSource for X11Desktop {
    fn capture(&self, stopped: &CancellationToken) -> Result<ToolOutput, CoreError> {
        let source = Self::connect()?;
        // A fresh approved call may reconnect to the same X server generation.
        // A different or unidentifiable server needs a freshly registered source.
        if !std::ptr::eq(self, source.as_ref())
            && (self.key.server_lock.is_none()
                || self.key != source.key
                || self.root != source.root
                || self.visual != source.visual)
        {
            return Err(error(
                "the X11 session changed; request a fresh observation",
            ));
        }
        let _capture = source
            .capture_lock
            .try_lock()
            .map_err(|_| error("a capture is already in progress"))?;
        let frame = source.read_frame(stopped);
        if frame.is_err() {
            source.broken.store(true, Ordering::Release);
        } else if !Arc::ptr_eq(&source, &Self::connect()?) {
            return Err(error(
                "the X11 session changed during capture; request a fresh observation",
            ));
        }
        frame
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silent_local_x11_server_releases_the_probe_at_its_deadline() {
        use std::io::Read;
        let (client, mut peer) = UnixStream::pair().unwrap();
        let server = std::thread::spawn(move || {
            peer.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
            let mut handshake = Vec::new();
            peer.read_to_end(&mut handshake).unwrap();
            assert!(!handshake.is_empty());
        });
        let (stream, _) = DefaultStream::from_unix_stream(client).unwrap();
        let budget = Duration::from_millis(150);
        let start = Instant::now();
        let _deadline = interrupt_after(&stream, budget).unwrap();
        assert!(RustConnection::connect_to_stream(stream, 0).is_err());
        assert!(start.elapsed() >= budget);
        assert!(start.elapsed() < Duration::from_secs(3));
        server.join().unwrap();
    }

    #[test]
    fn only_local_native_x11_displays_are_eligible() {
        assert_eq!(
            local_display(":4.0", Some("x11"), None).as_deref(),
            Some("unix/:4.0")
        );
        assert_eq!(
            local_display("unix:4", None, None).as_deref(),
            Some("unix/:4")
        );
        for display in ["server:1", "localhost:10.0", ":1.2.3", ":", ":foo", ""] {
            assert!(local_display(display, Some("x11"), None).is_none());
        }
        assert!(local_display(":0", Some("wayland"), None).is_none());
        assert!(local_display(":0", None, Some("wayland-0")).is_none());
    }

    #[tokio::test]
    #[ignore = "requires a dedicated Xvfb screen; see the Computer Use guide"]
    async fn dedicated_x11_screen_returns_only_approved_desktop_pixels() {
        use crate::{
            db::Database,
            tools::{default_tool_registry, ToolExecutionContext},
        };
        use base64::Engine;
        use serde_json::json;
        use x11rb::protocol::xproto::{CreateWindowAux, WindowClass};

        let fixture =
            std::env::var("NEXA_X11_FIXTURE_DISPLAY").expect("use a dedicated Xvfb server");
        assert_eq!(std::env::var("DISPLAY").unwrap(), fixture);
        let (conn, screen) = x11rb::connect(Some(&fixture)).unwrap();
        let screen = &conn.setup().roots[screen];
        assert_eq!(
            (screen.width_in_pixels, screen.height_in_pixels),
            (320, 200)
        );
        let window = conn.generate_id().unwrap();
        conn.create_window(
            screen.root_depth,
            window,
            screen.root,
            64,
            48,
            192,
            104,
            0,
            WindowClass::INPUT_OUTPUT,
            screen.root_visual,
            &CreateWindowAux::new()
                .override_redirect(1)
                .background_pixel(0x16be40),
        )
        .unwrap()
        .check()
        .unwrap();
        conn.map_window(window).unwrap().check().unwrap();

        let registry = default_tool_registry().filtered(&["computer_observe".into()]);
        assert!(Arc::ptr_eq(
            &X11Desktop::connect().unwrap(),
            &X11Desktop::connect().unwrap()
        ));
        let defs = registry.definitions();
        assert_eq!(defs.len(), 1);
        assert_eq!(defs[0].name, "computer_use");
        assert_eq!(
            defs[0]
                .parameters
                .pointer("/properties/target/properties/kind/enum")
                .unwrap(),
            &json!(["desktop"])
        );
        let args =
            json!({"action":"observe","target":{"kind":"desktop"},"approval_scope":"action"});
        let invocation = registry.build_invocation("x11-contract", "computer_use", args.clone());
        assert!(invocation.access_profile.needs_approval);
        let consent = registry
            .get("computer_observe")
            .unwrap()
            .confirmation_message_in_context(&invocation.arguments, None)
            .unwrap()
            .unwrap();
        assert!(consent.contains("default X11 screen"));
        let db = Database::open_memory().unwrap();
        let result = registry
            .execute(
                "computer_use",
                ToolExecutionContext::new("x11-contract", &args.to_string(), &db, &[]),
            )
            .await
            .unwrap();
        assert!(!result.is_error, "{}", result.llm_context_content());
        let output = result.output_channels();
        let data = output.data.unwrap();
        assert_eq!(data["imageWidth"], 320);
        assert_eq!(data["imageHeight"], 200);
        assert_eq!(data["observationOnly"], true);
        assert!(data.get("observationId").is_none());
        let jpeg = base64::engine::general_purpose::STANDARD
            .decode(output.attachments[0].data["base64"].as_str().unwrap())
            .unwrap();
        assert_eq!(
            data["screenshotHash"],
            blake3::hash(&jpeg).to_hex().as_str()
        );
        let rgb = image::load_from_memory(&jpeg).unwrap().to_rgb8();
        let [r, g, b] = rgb.get_pixel(160, 100).0;
        assert!(
            r.abs_diff(22) <= 3 && g.abs_diff(190) <= 3 && b.abs_diff(64) <= 3,
            "{r} {g} {b}"
        );
        assert!(rgb.get_pixel(0, 0).0.iter().all(|channel| *channel < 5));
        let original = X11Desktop::connect().unwrap();
        let socket = UnixStream::from(
            original
                .connection
                .stream()
                .as_fd()
                .try_clone_to_owned()
                .unwrap(),
        );
        socket.shutdown(Shutdown::Both).unwrap();
        let args = args.to_string();
        let failed = registry
            .execute(
                "computer_use",
                ToolExecutionContext::new("x11-disconnected", &args, &db, &[]),
            )
            .await;
        assert!(failed.is_err() || failed.unwrap().is_error);
        let fresh = registry
            .execute(
                "computer_use",
                ToolExecutionContext::new("x11-reconnect", &args, &db, &[]),
            )
            .await
            .unwrap();
        assert!(!fresh.is_error, "{}", fresh.llm_context_content());
        assert_eq!(
            fresh.output_channels().data.unwrap()["screenshotHash"],
            data["screenshotHash"]
        );
        assert!(!Arc::ptr_eq(&original, &X11Desktop::connect().unwrap()));
        for action in ["click", "observe"] {
            let kind = if action == "click" {
                "desktop"
            } else {
                "window"
            };
            let args = json!({"action":action,"target":{"kind":kind,"window_id":1}}).to_string();
            let result = registry
                .execute(
                    "computer_use",
                    ToolExecutionContext::new("x11-denied", &args, &db, &[]),
                )
                .await;
            assert!(result.is_err() || result.unwrap().is_error);
        }
    }
}
