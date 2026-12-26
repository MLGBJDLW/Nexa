//! Windows owns the hotspot across applications. A short-lived helper holds
//! the original cursors and restores them on pipe EOF, including host exit.
use std::io::{Read, Write};
use std::os::windows::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::{mpsc, OnceLock};
use windows::core::PCWSTR;
use windows::Win32::{
    Foundation::HANDLE,
    Graphics::Gdi::{
        CreateBitmap, CreateDIBSection, DeleteObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
        DIB_RGB_COLORS,
    },
    UI::WindowsAndMessaging::{
        CopyImage, CreateIconIndirect, DestroyCursor, GetSystemMetrics, LoadCursorW,
        SetSystemCursor, SystemParametersInfoW, HCURSOR, ICONINFO, IMAGE_CURSOR, OCR_APPSTARTING,
        OCR_HAND, OCR_IBEAM, OCR_NORMAL, OCR_WAIT, SM_CXCURSOR, SPI_SETCURSORS, SYSTEM_CURSOR_ID,
    },
};

pub const ARG: &str = "--nexa-control-cursor";

fn artwork(scale: f64) -> Option<HCURSOR> {
    let (width, height, (x, y), pixels) =
        nexa_core::tools::computer_use_tool::desktop_cursor_artwork(scale)?;
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits = std::ptr::null_mut();
    unsafe {
        let color = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
        let mask = CreateBitmap(width, height, 1, 1, None);
        let icon = if !bits.is_null() && !mask.is_invalid() {
            std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits.cast::<u8>(), pixels.len());
            CreateIconIndirect(&ICONINFO {
                fIcon: false.into(),
                xHotspot: x as u32,
                yHotspot: y as u32,
                hbmMask: mask,
                hbmColor: color,
            })
            .ok()
        } else {
            None
        };
        let _ = DeleteObject(color.into());
        let _ = DeleteObject(mask.into());
        icon.map(|h| HCURSOR(h.0))
    }
}

struct Originals(Vec<(SYSTEM_CURSOR_ID, HCURSOR)>);

impl Originals {
    fn install() -> Self {
        let mut saved = Self(Vec::new());
        let scale = (unsafe { GetSystemMetrics(SM_CXCURSOR) } as f64 / 32.).clamp(1., 4.);
        // Keep resize, prohibited and precision cursors meaningful. No cursor
        // theme or registry preferences are written.
        for role in [OCR_NORMAL, OCR_HAND, OCR_IBEAM, OCR_APPSTARTING, OCR_WAIT] {
            unsafe {
                let Ok(shared) = LoadCursorW(None, PCWSTR(role.0 as usize as *const u16)) else {
                    continue;
                };
                let Ok(copy) = CopyImage(HANDLE(shared.0), IMAGE_CURSOR, 0, 0, Default::default())
                else {
                    continue;
                };
                let original = HCURSOR(copy.0);
                if let Some(image) = artwork(scale) {
                    if SetSystemCursor(image, role).is_ok() {
                        saved.0.push((role, original));
                        continue;
                    }
                    let _ = DestroyCursor(image);
                }
                let _ = DestroyCursor(original);
            }
        }
        saved
    }
}

impl Drop for Originals {
    fn drop(&mut self) {
        let mut failed = false;
        for (role, original) in self.0.drain(..).rev() {
            if unsafe { SetSystemCursor(original, role) }.is_err() {
                failed = true;
                let _ = unsafe { DestroyCursor(original) };
            }
        }
        if failed {
            let _ = unsafe { SystemParametersInfoW(SPI_SETCURSORS, 0, None, Default::default()) };
        }
    }
}

pub fn worker() {
    let mut input = std::io::stdin().lock();
    let mut packet = [0u8; 7];
    if input.read_exact(&mut packet).is_err() || &packet[..4] != b"NEXA" {
        return;
    }
    nexa_core::agent_pointer::configure([packet[4], packet[5], packet[6]], false);
    let _lease = Originals::install();
    let _ = input.read_exact(&mut [0u8]);
}

fn start(accent: [u8; 3]) -> std::io::Result<Child> {
    let mut child = Command::new(std::env::current_exe()?)
        .arg(ARG)
        .creation_flags(0x08000000)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    child
        .stdin
        .as_mut()
        .expect("piped input")
        .write_all(&[b'N', b'E', b'X', b'A', accent[0], accent[1], accent[2]])?;
    Ok(child)
}

/// A helper snapshots the current system cursors on startup. Wait for the
/// previous helper to restore them before starting one for a new accent.
fn update_cursor<H>(
    owner: &mut Option<([u8; 3], H)>,
    desired: Option<[u8; 3]>,
    running: impl FnOnce(&mut H) -> bool,
    restore: impl FnOnce(&mut H) -> std::io::Result<()>,
    install: impl FnOnce([u8; 3]) -> std::io::Result<H>,
) -> std::io::Result<()> {
    if let Some((accent, helper)) = owner.as_mut() {
        if Some(*accent) == desired && running(helper) {
            return Ok(());
        }
        // If the wait fails, leave this handle in place for the next sync.
        restore(helper)?;
        *owner = None;
    }
    if let Some(accent) = desired {
        *owner = Some((accent, install(accent)?));
    }
    Ok(())
}

/// Serialize transitions off the main thread. Repeated status and capture
/// updates with the same accent do not recreate a healthy pointer.
pub fn sync(active: bool) {
    static CONTROL: OnceLock<mpsc::Sender<Option<[u8; 3]>>> = OnceLock::new();
    let control = CONTROL.get_or_init(|| {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let mut owner = None;
            for desired in rx {
                if let Err(error) = update_cursor(
                    &mut owner,
                    desired,
                    |child: &mut Child| {
                        child.stdin.is_some() && matches!(child.try_wait(), Ok(None))
                    },
                    |child| {
                        drop(child.stdin.take());
                        child.wait().map(|_| ())
                    },
                    start,
                ) {
                    log::warn!("Cursor helper unavailable: {error}");
                }
            }
        });
        tx
    });
    let _ = control.send(active.then(nexa_core::agent_pointer::accent));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cursor_changes_accent_only_after_restoring_the_previous_scheme() {
        let mut owner = None;
        let events = std::cell::RefCell::new(Vec::new());
        let mut update = |desired, healthy| {
            update_cursor(
                &mut owner,
                desired,
                |_| healthy,
                |old| {
                    events.borrow_mut().push(("restore", *old));
                    Ok(())
                },
                |new| {
                    events.borrow_mut().push(("install", new));
                    Ok(new)
                },
            )
            .unwrap();
        };
        let teal = [20, 184, 166];
        let purple = [170, 101, 239];
        update(None, false);
        update(Some(teal), true);
        update(Some(teal), true);
        update(Some(purple), true);
        update(Some(purple), false);
        update(None, true);
        update(None, false);
        assert_eq!(
            events.into_inner(),
            [
                ("install", teal),
                ("restore", teal),
                ("install", purple),
                ("restore", purple),
                ("install", purple),
                ("restore", purple),
            ]
        );
    }

    #[test]
    fn failed_cursor_restore_never_starts_a_second_helper() {
        let mut owner = Some(([1, 2, 3], ()));
        assert!(update_cursor(
            &mut owner,
            Some([4, 5, 6]),
            |_| true,
            |_| Err(std::io::Error::other("wait failed")),
            |_| panic!("Previous helper still owns the cursor"),
        )
        .is_err());
        assert_eq!(owner, Some(([1, 2, 3], ())));
    }

    #[test]
    fn native_cursor_can_be_built_without_changing_the_system_scheme() {
        for scale in [1., 1.5, 2.] {
            let cursor = artwork(scale).unwrap();
            unsafe { DestroyCursor(cursor) }.unwrap();
        }
    }
}
