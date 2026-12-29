//! Draw short, public text into the same nonactivating, click-through
//! bitmap as the highlight. No edit control or second window owns the text.
use super::{ScreenPoint, COLORREF, HWND, POINT, SIZE};
use windows::core::w;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::{
    GetAncestor, GetForegroundWindow, WindowFromPoint, GA_ROOT,
};

pub(super) struct Placement {
    rect: RECT,
    target: HWND,
    foreground: HWND,
}

impl Placement {
    pub(super) fn visible(&self) -> bool {
        // Even if the marker itself remains visible, never draw the note
        // across a different app or continue through a foreground change.
        if unsafe { GetForegroundWindow() } != self.foreground {
            return false;
        }
        let r = self.rect;
        [r.top, r.top.midpoint(r.bottom), r.bottom - 1]
            .into_iter()
            .all(|y| {
                [r.left, r.left.midpoint(r.right), r.right - 1]
                    .into_iter()
                    .all(|x| unsafe {
                        GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) == self.target
                    })
            })
    }
}

type Image = (i32, i32, ScreenPoint, Vec<u8>);
type Bounds = (i32, i32, u32, u32);

/// Use the window's actual DPI. Select an adjacent free area inside both
/// the approved window and the monitor containing the pointer hotspot.
pub(super) fn compose(
    marker: &mut Image,
    label: &str,
    target: u64,
    point: ScreenPoint,
    bounds: Bounds,
    element: Option<Bounds>,
    scale: f64,
) -> Option<Placement> {
    let mut monitor = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let handle = unsafe {
        MonitorFromPoint(
            POINT {
                x: point.0,
                y: point.1,
            },
            MONITOR_DEFAULTTONULL,
        )
    };
    if !unsafe { GetMonitorInfoW(handle, &mut monitor) }.as_bool() {
        return None;
    }
    let gap = (8. * scale).ceil() as i32;
    let work = monitor.rcWork;
    let (x, y, w, h) = bounds;
    let left = x.max(work.left).checked_add(gap)?;
    let top = y.max(work.top).checked_add(gap)?;
    let right = x
        .saturating_add_unsigned(w)
        .min(work.right)
        .checked_sub(gap)?;
    let bottom = y
        .saturating_add_unsigned(h)
        .min(work.bottom)
        .checked_sub(gap)?;
    let (nw, nh, pixels) = rasterize(label, right.checked_sub(left)?, scale)?;
    if nh > bottom.checked_sub(top)? {
        return None;
    }
    let (mw, mh, (mx, my), _) = *marker;
    let mut area = RECT {
        left: mx,
        top: my,
        right: mx.checked_add(mw)?,
        bottom: my.checked_add(mh)?,
    };
    if let Some((x, y, w, h)) = element
        .filter(|(_, _, w, h)| f64::from(*w) <= 480. * scale && f64::from(*h) <= 160. * scale)
    {
        area.left = area.left.min(x);
        area.top = area.top.min(y);
        area.right = area.right.max(x.saturating_add_unsigned(w));
        area.bottom = area.bottom.max(y.saturating_add_unsigned(h));
    }
    let cx = point.0.checked_sub(nw / 2)?.clamp(left, right - nw);
    let cy = point.1.checked_sub(nh / 2)?.clamp(top, bottom - nh);
    let foreground = unsafe { GetForegroundWindow() };
    let place = [
        (cx, area.bottom.checked_add(gap)?),
        (cx, area.top.checked_sub(gap + nh)?),
        (area.right.checked_add(gap)?, cy),
        (area.left.checked_sub(gap + nw)?, cy),
    ]
    .into_iter()
    .filter(|&(x, y)| x >= left && x <= right - nw && y >= top && y <= bottom - nh)
    .map(|(x, y)| Placement {
        target: HWND(target as usize as *mut _),
        foreground,
        rect: RECT {
            left: x,
            top: y,
            right: x + nw,
            bottom: y + nh,
        },
    })
    .find(Placement::visible)?;
    let rect = place.rect;
    let (ox, oy) = (mx.min(rect.left), my.min(rect.top));
    let width = (mx + mw).max(rect.right).checked_sub(ox)?;
    let height = (my + mh).max(rect.bottom).checked_sub(oy)?;
    // A very tall or wide UIA pane must not force a screen-sized allocation.
    if i64::from(width) * i64::from(height) > 4 * 1024 * 1024 {
        return None;
    }
    let mut result = vec![0u8; (width * height * 4) as usize];
    for (x, y, w, source) in [(mx, my, mw, &marker.3), (rect.left, rect.top, nw, &pixels)] {
        for (row, bytes) in source.chunks_exact(w as usize * 4).enumerate() {
            let start = (((y - oy) as usize + row) * width as usize + (x - ox) as usize) * 4;
            result[start..start + bytes.len()].copy_from_slice(bytes);
        }
    }
    *marker = (width, height, (ox, oy), result);
    Some(place)
}

pub(super) fn rasterize(label: &str, available: i32, scale: f64) -> Option<(i32, i32, Vec<u8>)> {
    let dip = |n: f64| (n * scale).round() as i32;
    let mut text = label.encode_utf16().collect::<Vec<_>>();
    let brand = "Nexa".encode_utf16().collect::<Vec<_>>();
    let dc = unsafe { CreateCompatibleDC(None) };
    if dc.is_invalid() {
        return None;
    }
    let font = unsafe {
        CreateFontW(
            -dip(13.),
            0,
            0,
            0,
            FW_SEMIBOLD.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            ANTIALIASED_QUALITY,
            0,
            w!("Segoe UI"),
        )
    };
    if font.is_invalid() {
        let _ = unsafe { DeleteDC(dc) };
        return None;
    }
    let previous = unsafe { SelectObject(dc, font.into()) };
    let result = (|| {
        if previous.is_invalid() {
            return None;
        }
        let mut size = SIZE::default();
        if !unsafe { GetTextExtentPoint32W(dc, &brand, &mut size) }.as_bool() {
            return None;
        }
        let pad = dip(11.);
        let body = 2 * pad + size.cx;
        let limit = available.min(dip(340.)) - body - pad;
        if limit < dip(40.) {
            return None;
        }
        let flags = DT_WORDBREAK | DT_NOPREFIX;
        let mut measured = RECT {
            right: limit,
            ..Default::default()
        };
        let lines = unsafe { DrawTextW(dc, &mut text, &mut measured, flags | DT_CALCRECT) };
        if !(1..=dip(100.)).contains(&lines) || !(1..=limit).contains(&measured.right) {
            return None;
        }
        let width = body + measured.right + pad;
        let height = lines.max(size.cy) + dip(16.);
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
        let bitmap =
            unsafe { CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0) }
                .ok()?;
        let old = unsafe { SelectObject(dc, bitmap.into()) };
        let image = (|| {
            if old.is_invalid() || bits.is_null() {
                return None;
            }
            let count = (width * height) as usize;
            // The DIB belongs to this thread. Do not keep a Rust slice alive
            // across GDI writes, and flush them before restoring the alpha.
            unsafe { std::slice::from_raw_parts_mut(bits.cast::<[u8; 4]>(), count) }
                .fill([36, 30, 28, 255]);
            let mut rect = RECT {
                left: body,
                top: (height - lines) / 2,
                right: width - pad,
                bottom: height,
            };
            let ok = unsafe {
                SetBkMode(dc, TRANSPARENT);
                SetTextColor(dc, COLORREF(0x00d4ee88));
                let brand_drawn = TextOutW(dc, pad, (height - size.cy) / 2, &brand);
                SetTextColor(dc, COLORREF(0x00fdfbfa));
                let written = DrawTextW(dc, &mut text, &mut rect, flags);
                GdiFlush().as_bool() && brand_drawn.as_bool() && written == lines
            };
            if !ok {
                return None;
            }
            let mut pixels =
                unsafe { std::slice::from_raw_parts(bits.cast::<u8>(), count * 4) }.to_vec();
            let r = dip(11.);
            for (i, pixel) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let (x, y) = (i as i32 % width, i as i32 / width);
                let dx = (r - x.min(width - 1 - x)).max(0);
                let dy = (r - y.min(height - 1 - y)).max(0);
                let d = dx * dx + dy * dy;
                if d > r * r {
                    *pixel = [0; 4];
                } else if d > (r - dip(1.)).pow(2) {
                    *pixel = [222, 219, 213, 255];
                } else {
                    pixel[3] = 255;
                }
            }
            Some((width, height, pixels))
        })();
        unsafe {
            SelectObject(dc, old);
            let _ = DeleteObject(bitmap.into());
        }
        image
    })();
    unsafe {
        SelectObject(dc, previous);
        let _ = DeleteObject(font.into());
        let _ = DeleteDC(dc);
    }
    result
}

#[cfg(test)]
mod tests {
    #[test]
    fn labelled_guides_preserve_legible_glyphs_and_bounded_premultiplied_pixels() {
        for scale in [1., 1.5, 2.] {
            let (w, h, pixels) = super::rasterize("Chart title · 图表标题", 600, scale).unwrap();
            assert!(w <= 600 && h > 20);
            assert!(pixels
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| p[..3].iter().all(|c| *c <= p[3])));
            assert!(pixels
                .as_chunks::<4>()
                .0
                .iter()
                .any(|p| p[0] > 220 && p[1] > 220 && p[2] > 220));
            assert!(pixels
                .as_chunks::<4>()
                .0
                .iter()
                .any(|p| p[1] > 220 && p[2] < 160));
        }
        assert!(super::rasterize("Narrow", 64, 2.).is_none());
    }
}
