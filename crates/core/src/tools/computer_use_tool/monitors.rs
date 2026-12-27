//! Windows display capture for the explicit share picker and desktop observation.
//! Source coordinates stay in physical pixels. Only the bounded output is allocated.

use super::UserShareMonitor;

#[derive(Debug, PartialEq, Eq, Clone, Copy, serde::Serialize)]
pub(super) struct Area {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
}

impl Area {
    fn frame_size(self) -> Result<(i32, i32), String> {
        let edge = crate::media::MAX_LLM_IMAGE_DIMENSION as i32;
        self.fit(edge, edge)
    }

    fn fit(self, max_width: i32, max_height: i32) -> Result<(i32, i32), String> {
        if self.width <= 0 || self.height <= 0 {
            return Err("The desktop has no capturable display area".into());
        }
        let scale = (f64::from(max_width) / f64::from(self.width))
            .min(f64::from(max_height) / f64::from(self.height))
            .min(1.0);
        Ok((
            (f64::from(self.width) * scale).round().max(1.0) as i32,
            (f64::from(self.height) * scale).round().max(1.0) as i32,
        ))
    }
}

struct Frame {
    width: i32,
    height: i32,
    jpeg: Vec<u8>,
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
struct Layout {
    area: Area,
    monitors: i32,
}

pub(super) struct DesktopFrame {
    pub(super) bounds: Area,
    pub(super) width: i32,
    pub(super) height: i32,
    pub(super) monitors: i32,
    pub(super) jpeg: Vec<u8>,
}

impl DesktopFrame {
    pub(super) fn mapping(&self) -> super::ScreenMapping {
        super::ScreenMapping {
            x: self.bounds.x,
            y: self.bounds.y,
            width: self.bounds.width,
            height: self.bounds.height,
            image_width: self.width,
            image_height: self.height,
        }
    }
}

pub(super) fn matches_display_bounds(mapping: super::ScreenMapping) -> bool {
    let Ok(_physical) = super::platform::PhysicalPixels::enter() else {
        return false;
    };
    matches_physical_bounds(mapping)
}

fn matches_physical_bounds(mapping: super::ScreenMapping) -> bool {
    let current = native::layout().area;
    current.x == mapping.x
        && current.y == mapping.y
        && current.width == mapping.width
        && current.height == mapping.height
}

fn capture_virtual_screen(
    layout: impl Fn() -> Layout,
    capture: impl FnOnce(Area) -> Result<Frame, String>,
) -> Result<DesktopFrame, String> {
    let before = layout();
    if before.monitors <= 0 {
        return Err("No active display is available".into());
    }
    let frame = capture(before.area)?;
    if layout() != before {
        return Err(
            "The display layout changed during the screenshot. Request a fresh observation.".into(),
        );
    }
    Ok(DesktopFrame {
        bounds: before.area,
        monitors: before.monitors,
        width: frame.width,
        height: frame.height,
        jpeg: frame.jpeg,
    })
}

pub fn monitors() -> Result<Vec<UserShareMonitor>, String> {
    let _pixels = super::platform::PhysicalPixels::enter().map_err(|e| e.to_string())?;
    native::read_monitors()
}

pub fn capture_monitor(id: &str) -> Result<String, String> {
    Ok(read_selected_monitor(id)?.encoded())
}

impl Frame {
    fn encoded(&self) -> String {
        use base64::Engine;
        base64::engine::general_purpose::STANDARD.encode(&self.jpeg)
    }
}

pub fn observe_monitor(id: &str) -> Result<serde_json::Value, String> {
    let frame = read_selected_monitor(id)?;
    Ok(serde_json::json!({
        "controlAvailable": false,
        "image": {"width": frame.width, "height": frame.height, "mimeType": "image/jpeg", "base64": frame.encoded()}
    }))
}

fn read_selected_monitor(id: &str) -> Result<Frame, String> {
    let _pixels = super::platform::PhysicalPixels::enter().map_err(|e| e.to_string())?;
    let selected_area = || -> Result<Area, String> {
        let monitor = native::read_monitors()?
            .into_iter()
            .find(|monitor| monitor.id == id)
            .ok_or("The selected monitor is no longer connected")?;
        Ok(Area {
            x: monitor.x,
            y: monitor.y,
            width: monitor.width,
            height: monitor.height,
        })
    };
    let area = selected_area()?;
    let frame = native::read_frame(area)?;
    if selected_area()? != area {
        return Err("The selected display moved during capture. Request a fresh frame.".into());
    }
    Ok(frame)
}

pub(super) fn capture_desktop() -> Result<DesktopFrame, String> {
    let _pixels = super::platform::PhysicalPixels::enter().map_err(|e| e.to_string())?;
    capture_virtual_screen(native::layout, native::read_frame)
}

/// Fast uses the composed desktop for both the numbered image and input
/// verification. Scale once in GDI, before allocating the pixel buffer.
/// Plan the selected monitor/crop before allocating a bitmap. Commit checks
/// re-read precisely this area and scaling, with the original display bounds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct DesktopMapping {
    pub full: super::ScreenMapping,
    pub view: super::ScreenMapping,
    pub layered: bool,
    pub topology: u64,
}

// Monitor handles remain local. Reordering the same screens must invalidate
// coordinates even when the virtual bounding rectangle remains identical.
fn layout_stamp(displays: &mut [(usize, [i32; 4])]) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    displays.sort_unstable();
    let mut hash = DefaultHasher::new();
    displays.hash(&mut hash);
    hash.finish()
}

impl DesktopMapping {
    pub(super) fn current(&self) -> bool {
        // Keep both probes in the same DPI context used by desktop_mapping.
        // A pool thread can otherwise enumerate scaled monitor rectangles.
        let Ok(_physical) = super::platform::PhysicalPixels::enter() else {
            return false;
        };
        matches_physical_bounds(self.full) && native::topology() == Some(self.topology)
    }

    pub(super) fn read(self) -> Result<image::RgbaImage, String> {
        let _dpi = super::platform::PhysicalPixels::enter().map_err(|e| e.to_string())?;
        let layout = native::layout();
        if !self.current() {
            return Err("Display layout changed".into());
        }
        let view = self.view;
        let area = Area {
            x: view.x,
            y: view.y,
            width: view.width,
            height: view.height,
        };
        let mut pixels =
            native::read_bgra(area, view.image_width, view.image_height, self.layered)?;
        if layout != native::layout() || native::topology() != Some(self.topology) {
            return Err("Display layout changed".into());
        }
        for p in pixels.as_chunks_mut::<4>().0 {
            p.swap(0, 2);
            p[3] = 255;
        }
        image::RgbaImage::from_raw(view.image_width as u32, view.image_height as u32, pixels)
            .ok_or_else(|| "Invalid desktop bitmap".into())
    }
}

pub(super) fn desktop_mapping(
    center: Option<(i32, i32)>,
    zoom: bool,
    layered: bool,
) -> Result<DesktopMapping, String> {
    let _dpi = super::platform::PhysicalPixels::enter().map_err(|e| e.to_string())?;
    let layout = native::layout();
    if layout.monitors <= 0 {
        return Err("No desktop display available".into());
    }
    let topology = native::topology().ok_or("Display layout unavailable")?;
    let area = layout.area;
    let (width, height) = area.fit(1280, 1242)?;
    let full = super::ScreenMapping {
        x: area.x,
        y: area.y,
        width: area.width,
        height: area.height,
        image_width: width,
        image_height: height,
    };
    let view = match center {
        Some(point) if zoom || layout.monitors > 1 => live_region(point, zoom)?,
        _ => full,
    };
    if layout != native::layout() {
        return Err("Display layout changed".into());
    }
    Ok(DesktopMapping {
        full,
        view,
        layered,
        topology,
    })
}

fn live_region(center: (i32, i32), zoom: bool) -> Result<super::ScreenMapping, String> {
    use windows::Win32::Foundation::POINT;
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    };
    let _physical = super::platform::PhysicalPixels::enter().map_err(|e| e.to_string())?;
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let monitor = unsafe {
        MonitorFromPoint(
            POINT {
                x: center.0,
                y: center.1,
            },
            MONITOR_DEFAULTTONEAREST,
        )
    };
    if !unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
        return Err("Display unavailable".into());
    }
    let r = info.rcMonitor;
    let mut area = Area {
        x: r.left,
        y: r.top,
        width: r.right - r.left,
        height: r.bottom - r.top,
    };
    let (width, height) = area.fit(1280, 1242)?;
    if zoom {
        area.width = (area.width / 2).max(1);
        area.height = (area.height / 2).max(1);
        area.x = (center.0 - area.width / 2).clamp(r.left, r.right - area.width);
        area.y = (center.1 - area.height / 2).clamp(r.top, r.bottom - area.height);
    }
    let map = super::ScreenMapping {
        x: area.x,
        y: area.y,
        width: area.width,
        height: area.height,
        image_width: width,
        image_height: height,
    };
    Ok(map)
}

mod native {
    use super::{Area, Frame, Layout, UserShareMonitor};
    use windows::core::{BOOL, PCWSTR};
    use windows::Win32::Foundation::{LPARAM, RECT};
    use windows::Win32::Graphics::Gdi::*;
    use windows::Win32::UI::WindowsAndMessaging::{
        GetSystemMetrics, SM_CMONITORS, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
        SM_YVIRTUALSCREEN,
    };

    pub(super) fn layout() -> Layout {
        // Virtual-screen metrics span all active displays, including those
        // left of or above the primary. The desktop window itself does not.
        unsafe {
            Layout {
                area: Area {
                    x: GetSystemMetrics(SM_XVIRTUALSCREEN),
                    y: GetSystemMetrics(SM_YVIRTUALSCREEN),
                    width: GetSystemMetrics(SM_CXVIRTUALSCREEN),
                    height: GetSystemMetrics(SM_CYVIRTUALSCREEN),
                },
                monitors: GetSystemMetrics(SM_CMONITORS),
            }
        }
    }
    pub(super) fn topology() -> Option<u64> {
        // Use the enumeration's own physical rectangles. Walking display
        // devices or opening their interfaces on every frame is expensive.
        unsafe extern "system" fn collect(
            handle: HMONITOR,
            _: HDC,
            rect: *mut RECT,
            data: LPARAM,
        ) -> BOOL {
            let Some(rect) = (unsafe { rect.as_ref() }) else {
                return false.into();
            };
            let entries = unsafe { &mut *(data.0 as *mut Vec<(usize, [i32; 4])>) };
            entries.push((
                handle.0 as usize,
                [rect.left, rect.top, rect.right, rect.bottom],
            ));
            true.into()
        }
        let mut entries: Vec<(usize, [i32; 4])> = Vec::with_capacity(4);
        let ok = unsafe {
            EnumDisplayMonitors(
                None,
                None,
                Some(collect),
                LPARAM(&mut entries as *mut _ as isize),
            )
        };
        (ok.as_bool() && !entries.is_empty()).then(|| super::layout_stamp(&mut entries))
    }

    pub(super) fn read_monitors() -> Result<Vec<UserShareMonitor>, String> {
        unsafe extern "system" fn collect(
            handle: HMONITOR,
            _: HDC,
            _: *mut RECT,
            data: LPARAM,
        ) -> BOOL {
            let mut info = MONITORINFOEXW::default();
            info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
            if unsafe { GetMonitorInfoW(handle, &mut info.monitorInfo) }.as_bool() {
                let rect = info.monitorInfo.rcMonitor;
                let length = info
                    .szDevice
                    .iter()
                    .position(|c| *c == 0)
                    .unwrap_or(info.szDevice.len());
                let name = String::from_utf16_lossy(&info.szDevice[..length]);
                let mut device = DISPLAY_DEVICEW {
                    cb: std::mem::size_of::<DISPLAY_DEVICEW>() as u32,
                    ..Default::default()
                };
                // DISPLAY1/DISPLAY2 can be reassigned after hotplug. Bind the
                // selected source to its monitor interface instead of its slot.
                let has_interface = unsafe {
                    EnumDisplayDevicesW(PCWSTR(info.szDevice.as_ptr()), 0, &mut device, 1)
                }
                .as_bool();
                let interface_len = device
                    .DeviceID
                    .iter()
                    .position(|c| *c == 0)
                    .unwrap_or(device.DeviceID.len());
                let id = if has_interface && interface_len > 0 {
                    String::from_utf16_lossy(&device.DeviceID[..interface_len])
                } else {
                    // Virtual displays may not have a physical interface.
                    format!(
                        "{name}:{handle:?}:{}:{}:{}:{}",
                        rect.left, rect.top, rect.right, rect.bottom
                    )
                };
                let list = unsafe { &mut *(data.0 as *mut Vec<UserShareMonitor>) };
                list.push(UserShareMonitor {
                    id,
                    width: rect.right - rect.left,
                    height: rect.bottom - rect.top,
                    x: rect.left,
                    y: rect.top,
                    primary: info.monitorInfo.dwFlags & 1 != 0,
                });
            }
            true.into()
        }
        let mut result: Vec<UserShareMonitor> = Vec::new();
        if !unsafe {
            EnumDisplayMonitors(
                None,
                None,
                Some(collect),
                LPARAM(&mut result as *mut _ as isize),
            )
        }
        .as_bool()
        {
            return Err("Unable to enumerate desktop monitors".into());
        }
        result.sort_by_key(|m| (!m.primary, m.x, m.y));
        Ok(result)
    }

    struct CaptureResources {
        screen: HDC,
        memory: HDC,
        bitmap: HBITMAP,
        previous: HGDIOBJ,
    }
    impl Drop for CaptureResources {
        fn drop(&mut self) {
            unsafe {
                if !self.previous.is_invalid() {
                    SelectObject(self.memory, self.previous);
                }
                if !self.bitmap.is_invalid() {
                    let _ = DeleteObject(self.bitmap.into());
                }
                if !self.memory.is_invalid() {
                    let _ = DeleteDC(self.memory);
                }
                if !self.screen.is_invalid() {
                    ReleaseDC(None, self.screen);
                }
            }
        }
    }

    pub(super) fn read_frame(area: Area) -> Result<Frame, String> {
        let (width, height) = area.frame_size()?;
        super::encode_bgra(read_bgra(area, width, height, true)?, width, height)
    }

    pub(super) fn read_bgra(
        area: Area,
        width: i32,
        height: i32,
        layered: bool,
    ) -> Result<Vec<u8>, String> {
        let mut pixels = vec![0u8; width as usize * height as usize * 4];
        unsafe {
            let mut resources = CaptureResources {
                screen: GetDC(None),
                memory: HDC::default(),
                bitmap: HBITMAP::default(),
                previous: HGDIOBJ::default(),
            };
            if resources.screen.is_invalid() {
                return Err("Unable to access the desktop".into());
            }
            resources.memory = CreateCompatibleDC(Some(resources.screen));
            resources.bitmap = CreateCompatibleBitmap(resources.screen, width, height);
            if resources.memory.is_invalid() || resources.bitmap.is_invalid() {
                return Err("Unable to allocate desktop capture".into());
            }
            resources.previous = SelectObject(resources.memory, resources.bitmap.into());
            if resources.previous.is_invalid() {
                return Err("Unable to select desktop bitmap".into());
            }
            SetStretchBltMode(resources.memory, HALFTONE);
            let _ = SetBrushOrgEx(resources.memory, 0, 0, None);
            let copy = |operation| {
                StretchBlt(
                    resources.memory,
                    0,
                    0,
                    width,
                    height,
                    Some(resources.screen),
                    area.x,
                    area.y,
                    area.width,
                    area.height,
                    operation,
                )
                .as_bool()
            };
            // CAPTUREBLT can briefly withdraw the hardware cursor on every
            // sample. Use the composed screen for recurring Fast reads.
            let order = if layered {
                [SRCCOPY | CAPTUREBLT, SRCCOPY]
            } else {
                [SRCCOPY, SRCCOPY | CAPTUREBLT]
            };
            let copied = order.into_iter().any(copy);
            if !copied {
                return Err("Unable to capture the requested display area".into());
            }
            SelectObject(resources.memory, resources.previous);
            resources.previous = HGDIOBJ::default();
            let mut info = BITMAPINFO {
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
            if GetDIBits(
                resources.screen,
                resources.bitmap,
                0,
                height as u32,
                Some(pixels.as_mut_ptr().cast()),
                &mut info,
                DIB_RGB_COLORS,
            ) != height
            {
                return Err("Unable to read desktop pixels".into());
            }
        }
        Ok(pixels)
    }
}

fn encode_bgra(mut pixels: Vec<u8>, width: i32, height: i32) -> Result<Frame, String> {
    // RGB occupies less space than BGRA, so a forward pass never overwrites
    // the next source pixel and the encoder can reuse the capture buffer.
    let pixel_count = pixels.len() / 4;
    for index in 0..pixel_count {
        let source = index * 4;
        let rgb = [pixels[source + 2], pixels[source + 1], pixels[source]];
        pixels[index * 3..][..3].copy_from_slice(&rgb);
    }
    pixels.truncate(pixel_count * 3);
    let mut encoded = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut encoded, 70)
        .encode(
            &pixels,
            width as u32,
            height as u32,
            image::ExtendedColorType::Rgb8,
        )
        .map_err(|e| e.to_string())?;
    Ok(Frame {
        width,
        height,
        jpeg: encoded,
    })
}

#[cfg(test)]
#[test]
fn a_display_swap_with_identical_desktop_bounds_invalidates_old_points() {
    let left = [-1920, 0, 0, 1080];
    let right = [0, 0, 1920, 1080];
    let original = layout_stamp(&mut [(1, left), (2, right)]);
    assert_eq!(original, layout_stamp(&mut [(2, right), (1, left)]));
    assert_ne!(original, layout_stamp(&mut [(1, right), (2, left)]));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_observation_covers_offset_displays_with_one_bounded_read_only_frame() {
        // Synthetic dual-display canvas, left display above and left of primary.
        let layout = Layout {
            area: Area {
                x: -1280,
                y: -240,
                width: 3200,
                height: 1320,
            },
            monitors: 2,
        };
        let captured = capture_virtual_screen(
            || layout,
            |area| {
                assert_eq!(
                    (area.x, area.y, area.width, area.height),
                    (-1280, -240, 3200, 1320)
                );
                let (width, height) = area.frame_size()?;
                let mut pixels = Vec::new();
                for _ in 0..height {
                    for x in 0..width {
                        let color = if x * 3200 / width < 1280 {
                            [0, 0, 255, 0]
                        } else {
                            [255, 0, 0, 0]
                        };
                        pixels.extend_from_slice(&color);
                    }
                }
                encode_bgra(pixels, width, height)
            },
        )
        .unwrap();
        let image = image::load_from_memory(&captured.jpeg).unwrap().to_rgb8();
        assert_eq!((image.width(), image.height()), (1568, 647));
        assert!(image.get_pixel(20, 300).0[0] > 230);
        assert!(image.get_pixel(1500, 300).0[2] > 230);

        let output = super::super::desktop_frame_output(captured);
        assert_eq!(output.attachments.len(), 1);
        assert_eq!(output.attachments[0].mime_type, "image/jpeg");
        let data = output.data.unwrap();
        assert_eq!(data["target"]["kind"], "desktop");
        assert_eq!(data["monitorCount"], 2);
        assert_eq!(data["screenBoundsPhysical"]["x"], -1280);
        assert_eq!(data["screenBoundsPhysical"]["height"], 1320);
        assert!(output.llm_content.contains("-1280"));
        assert_eq!(data["observationOnly"], true);
        assert!(data.get("observationId").is_none() && data.get("windowId").is_none());
    }

    #[test]
    fn desktop_observation_discards_a_frame_if_the_display_layout_changes() {
        let original = Layout {
            area: Area {
                x: -100,
                y: 0,
                width: 200,
                height: 100,
            },
            monitors: 2,
        };
        let calls = std::cell::Cell::new(0);
        let result = capture_virtual_screen(
            || {
                let first = calls.replace(calls.get() + 1) == 0;
                if first {
                    original
                } else {
                    Layout {
                        monitors: 1,
                        ..original
                    }
                }
            },
            |_| {
                Ok(Frame {
                    width: 200,
                    height: 100,
                    jpeg: vec![],
                })
            },
        );
        assert!(result.err().unwrap().contains("layout changed"));
        assert!(capture_virtual_screen(
            || Layout {
                monitors: 0,
                ..original
            },
            |_| panic!("no display")
        )
        .is_err());
        assert!(Area {
            width: 0,
            ..original.area
        }
        .frame_size()
        .is_err());
    }
}
