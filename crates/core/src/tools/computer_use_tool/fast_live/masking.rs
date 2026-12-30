//! A protected background may span the whole monitor. Never punch a hole
//! in its mask on the assumption that the foreground rectangle is opaque.
//! Only independent, opaque foreground pixels may fill that part of a view.
use super::*;
use std::ops::Range;

struct Region {
    x: Range<u32>,
    y: Range<u32>,
}

fn region(view: ScreenMapping, w: &WindowSnapshot) -> Option<Region> {
    rectangle(view, w.x, w.y, w.width, w.height)
}

// The foreground uses the opposite rounding rule to an occluder. A
// downsampled pixel touching a neighbouring window cannot be used by OCR.
fn inside_foreground(view: ScreenMapping, w: &WindowSnapshot) -> Option<Region> {
    let axis = |pos: i32, extent: u32, origin: i32, span: i32, samples: i32| {
        let left = (i64::from(pos) - i64::from(origin)).clamp(0, i64::from(span));
        let right =
            (i64::from(pos) - i64::from(origin) + i64::from(extent)).clamp(0, i64::from(span));
        let span = i64::from(span);
        let first = (left * i64::from(samples) + span - 1) / span;
        let end = right * i64::from(samples) / span;
        (first < end).then_some(first as u32..end as u32)
    };
    Some(Region {
        x: axis(w.x, w.width, view.x, view.width, view.image_width)?,
        y: axis(w.y, w.height, view.y, view.height, view.image_height)?,
    })
}

fn rectangle(view: ScreenMapping, x: i32, y: i32, width: u32, height: u32) -> Option<Region> {
    // Round outwards so edge pixels blended by GDI remain masked.
    let axis = |p: i32, size: u32, start: i32, span: i32, samples: i32| {
        let scale = f64::from(samples) / f64::from(span);
        let offset = f64::from(p) - f64::from(start);
        let clipped = |n: f64| n.clamp(0., f64::from(samples)) as u32;
        let left = clipped((offset * scale).floor());
        let right = clipped(((offset + f64::from(size)) * scale).ceil());
        (left < right).then_some(left..right)
    };
    Some(Region {
        x: axis(x, width, view.x, view.width, view.image_width)?,
        y: axis(y, height, view.y, view.height, view.image_height)?,
    })
}

#[derive(Default)]
pub(super) struct Redaction {
    pub(super) any: bool,
    pub(super) foreground_recovered: bool,
    protected_foreground: bool,
}

pub(super) fn redact(
    windows: &mut [WindowSnapshot],
    view: ScreenMapping,
    pixels: &mut RgbaImage,
    mut sensitive: impl FnMut(&WindowSnapshot) -> bool,
) -> Redaction {
    let mut result = Redaction::default();
    for w in windows {
        // A window entirely outside this crop cannot contribute any pixels.
        // Scanning its controls can cost an entire UIA timeout per monitor.
        let Some(area) = region(view, w) else {
            continue;
        };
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
        result.any = true;
        result.protected_foreground |= w.focused;
        for row in pixels
            .as_flat_samples_mut()
            .samples
            .chunks_exact_mut(view.image_width as usize * 4)
            .skip(area.y.start as usize)
            .take(area.y.len())
        {
            row[area.x.start as usize * 4..area.x.end as usize * 4].fill(0);
        }
    }
    result
}

/// The GDI reader supplies alpha 255 everywhere. A zero marks privacy
/// removal. Retain the full rectangles of *all* windows above the foreground,
/// including topmost palettes and protected overlays, even if transparent.
fn missing_foreground(
    windows: &[WindowSnapshot],
    view: ScreenMapping,
    pixels: &RgbaImage,
) -> Option<(usize, Region, Vec<Region>)> {
    let mut focused = windows.iter().enumerate().filter(|(_, w)| w.focused);
    let (index, target) = focused.next()?;
    if focused.next().is_some() || target.observation_only || target.minimized {
        return None;
    }
    let area = region(view, target)?;
    let above = windows[..index]
        .iter()
        .filter_map(|w| region(view, w))
        .collect::<Vec<_>>();
    let missing = area.y.clone().any(|y| {
        area.x.clone().any(|x| {
            pixels.get_pixel(x, y)[3] == 0
                && !above.iter().any(|r| r.x.contains(&x) && r.y.contains(&y))
        })
    });
    missing.then_some((index, area, above))
}

/// Project only complete native footprints inside the target. A rounded
/// corner or a single translucent source pixel keeps the output pixel black.
fn fill(
    pixels: &mut RgbaImage,
    view: ScreenMapping,
    target: &WindowSnapshot,
    area: &Region,
    above: &[Region],
    isolated: &RgbaImage,
) -> bool {
    if isolated.dimensions() != (target.width, target.height) {
        return false;
    }
    let mut recovered = false;
    let axis = |p: u32, origin: i32, size: u32, start: i32, span: i32, samples: i32| {
        let first = (i64::from(start) - i64::from(origin)) * i64::from(samples)
            + i64::from(p) * i64::from(span);
        let end = first + i64::from(span);
        let stride = i64::from(samples);
        if first < 0 || end > i64::from(size) * stride {
            return None;
        }
        Some((first / stride) as u32..((end + stride - 1) / stride) as u32)
    };
    for y in area.y.clone() {
        let Some(rows) = axis(
            y,
            target.y,
            target.height,
            view.y,
            view.height,
            view.image_height,
        ) else {
            continue;
        };
        'pixel: for x in area.x.clone() {
            if pixels.get_pixel(x, y)[3] != 0
                || above.iter().any(|r| r.x.contains(&x) && r.y.contains(&y))
            {
                continue;
            }
            let Some(columns) = axis(
                x,
                target.x,
                target.width,
                view.x,
                view.width,
                view.image_width,
            ) else {
                continue;
            };
            let mut rgb = [0u64; 3];
            let count = (rows.len() * columns.len()) as u64;
            for py in rows.clone() {
                for px in columns.clone() {
                    let source = isolated.get_pixel(px, py);
                    if source[3] != 255 {
                        continue 'pixel;
                    }
                    for c in 0..3 {
                        rgb[c] += u64::from(source[c]);
                    }
                }
            }
            let [r, g, b] = rgb.map(|v| ((v + count / 2) / count) as u8);
            pixels.put_pixel(x, y, image::Rgba([r, g, b, 255]));
            recovered = true;
        }
    }
    recovered
}

fn has_visible_pixels(area: &Region, above: &[Region], pixels: &RgbaImage) -> bool {
    area.y.clone().any(|y| {
        area.x.clone().any(|x| {
            pixels.get_pixel(x, y)[3] != 0
                && !above.iter().any(|r| r.x.contains(&x) && r.y.contains(&y))
        })
    })
}

// A host window stays observation-only. Distinguish a visible panel
// from one hidden entirely by a privacy mask or another top-level HWND.
pub(super) fn foreground_exposed(frame: &Evidence) -> bool {
    let Some(index) = frame.windows.iter().position(|w| w.focused) else {
        return false;
    };
    let Some(area) = region(frame.view, &frame.windows[index]) else {
        return false;
    };
    let above: Vec<_> = frame.windows[..index]
        .iter()
        .filter_map(|w| region(frame.view, w))
        .collect();
    has_visible_pixels(&area, &above, &frame.pixels)
}

/// A full-desktop frame can contain a protected window on a different
/// monitor. A targeted hint may use only a fully visible foreground control
/// or the explicitly opaque portion of that foreground's OCR crop.
pub(super) fn locator_mask_known(frame: &Evidence) -> bool {
    let m = frame.view;
    if m.width < 2
        || m.height < 2
        || m.image_width < 2
        || m.image_height < 2
        || frame.pixels.dimensions() != (m.image_width as u32, m.image_height as u32)
        || frame.visible_foreground().is_none()
    {
        return false;
    }
    !frame.redacted
        || (frame
            .windows
            .iter()
            .filter(|w| !w.focused && w.observation_only)
            .filter_map(|w| region(m, w))
            .any(|mask| {
                mask.y
                    .clone()
                    .any(|y| mask.x.clone().any(|x| frame.pixels.get_pixel(x, y)[3] == 0))
            })
            && foreground_exposed(frame))
}

/// A midpoint is insufficient to authorize retrieving a UIA name. Check
/// the entire control, including edge pixels blended during downsampling.
pub(super) fn visible_hint_bounds(frame: &Evidence, [left, top, right, bottom]: [i32; 4]) -> bool {
    let view = frame.view;
    let Some(front) = frame.visible_foreground() else {
        return false;
    };
    if left >= right
        || top >= bottom
        || left < view.x
        || top < view.y
        || right > view.x.saturating_add(view.width)
        || bottom > view.y.saturating_add(view.height)
        || left < front.x
        || top < front.y
        || right > front.x.saturating_add_unsigned(front.width)
        || bottom > front.y.saturating_add_unsigned(front.height)
        || view.width < 2
        || view.height < 2
        || view.image_width < 2
        || view.image_height < 2
        || frame.pixels.dimensions() != (view.image_width as u32, view.image_height as u32)
    {
        return false;
    }
    let Some(area) = rectangle(view, left, top, right.abs_diff(left), bottom.abs_diff(top)) else {
        return false;
    };
    let Some(interior) = inside_foreground(view, front) else {
        return false;
    };
    if area.x.start < interior.x.start
        || area.x.end > interior.x.end
        || area.y.start < interior.y.start
        || area.y.end > interior.y.end
    {
        return false;
    }
    if frame
        .windows
        .iter()
        .take_while(|w| !w.focused)
        .filter_map(|w| region(view, w))
        .any(|r| {
            r.x.start < area.x.end
                && r.x.end > area.x.start
                && r.y.start < area.y.end
                && r.y.end > area.y.start
        })
    {
        return false;
    }
    area.y.clone().all(|y| {
        area.x
            .clone()
            .all(|x| frame.pixels.get_pixel(x, y)[3] == 255)
    })
}

/// For a verified system layer the foreground may be a 40-pixel strip.
/// Use the same *composited* authorized canvas, without requesting any
/// window contents. Retain all privacy masks and topmost occluders.
pub(super) fn target_luma(frame: &Evidence) -> Option<(u32, u32, image::GrayImage)> {
    if !frame.shell_full() || frame.shell == Some(super::shell_scene::Layer::Menu) {
        return visible_luma(frame);
    }
    if !locator_mask_known(frame) {
        return None;
    }
    let m = frame.view;
    if !(2..=1280).contains(&m.image_width) || !(2..=1242).contains(&m.image_height) {
        return None;
    }
    let (width, height) = frame.pixels.dimensions();
    let mut luma = vec![255u8; width as usize * height as usize];
    for (out, &[r, g, b, a]) in luma
        .iter_mut()
        .zip(frame.pixels.as_raw().as_chunks::<4>().0)
    {
        if a == 255 {
            *out = ((54 * u32::from(r) + 183 * u32::from(g) + 19 * u32::from(b)) >> 8) as u8;
        }
    }
    for w in frame
        .windows
        .iter()
        .take_while(|w| !w.focused)
        .chain(frame.windows.iter().filter(|w| w.observation_only))
    {
        let Some(area) = region(m, w) else {
            continue;
        };
        for y in area.y {
            let base = y as usize * width as usize;
            luma[base + area.x.start as usize..base + area.x.end as usize].fill(255);
        }
    }
    Some((0, 0, image::GrayImage::from_raw(width, height, luma)?))
}

/// Build a local, single-channel OCR crop from the already approved image.
/// Discard every occluder and the outside of the focused window, even if
/// another app's pixels were included in the user's full-desktop view.
pub(super) fn visible_luma(frame: &Evidence) -> Option<(u32, u32, image::GrayImage)> {
    let front = frame.visible_foreground()?;
    let m = frame.view;
    if !locator_mask_known(frame)
        || m.width < 2
        || m.height < 2
        || frame.pixels.dimensions() != (m.image_width as u32, m.image_height as u32)
        || !(2..=1280).contains(&m.image_width)
        || !(2..=1242).contains(&m.image_height)
    {
        return None;
    }
    let area = inside_foreground(m, front)?;
    let width = area.x.len();
    let height = area.y.len();
    if width < 32 || height < 24 {
        return None;
    }
    let mut luma = vec![255u8; width * height];
    for (row, y) in area.y.clone().enumerate() {
        let begin = (y as usize * m.image_width as usize + area.x.start as usize) * 4;
        let pixels = &frame.pixels.as_raw()[begin..begin + width * 4];
        for (out, &[r, g, b, a]) in luma[row * width..(row + 1) * width]
            .iter_mut()
            .zip(pixels.as_chunks::<4>().0)
        {
            if a == 255 {
                *out = ((54 * u32::from(r) + 183 * u32::from(g) + 19 * u32::from(b)) >> 8) as u8;
            }
        }
    }
    for window in frame.windows.iter().take_while(|w| !w.focused) {
        let Some(cover) = region(m, window) else {
            continue;
        };
        let left = area.x.start.max(cover.x.start);
        let right = area.x.end.min(cover.x.end);
        if left >= right {
            continue;
        }
        for y in area.y.start.max(cover.y.start)..area.y.end.min(cover.y.end) {
            let index = (y - area.y.start) as usize * width;
            luma[index + (left - area.x.start) as usize..index + (right - area.x.start) as usize]
                .fill(255);
        }
    }
    Some((
        area.x.start,
        area.y.start,
        image::GrayImage::from_raw(width as u32, height as u32, luma)?,
    ))
}

// Compare just the stack over the area we're going to fill. An unrelated
// tooltip appearing on another display must not invalidate the foreground.
fn same_stack(
    original: &[WindowSnapshot],
    fresh: &[WindowSnapshot],
    view: ScreenMapping,
    area: &Region,
) -> bool {
    let relevant = |w: &&WindowSnapshot| {
        region(view, w).is_some_and(|r| {
            r.x.start < area.x.end
                && r.x.end > area.x.start
                && r.y.start < area.y.end
                && r.y.end > area.y.start
        })
    };
    let key = |w: &WindowSnapshot| (identity(w), w.focused, w.x, w.y, w.width, w.height);
    let Some(index) = fresh.iter().position(|w| w.focused) else {
        return false;
    };
    let target = &fresh[index];
    !target.observation_only
        && !target.minimized
        && original
            .last()
            .is_some_and(|w| w.input_epoch == target.input_epoch)
        && original
            .iter()
            .filter(relevant)
            .map(key)
            .eq(fresh[..=index].iter().filter(relevant).map(key))
}

pub(super) fn protect(
    windows: &mut [WindowSnapshot],
    mapping: monitors::DesktopMapping,
    pixels: &mut RgbaImage,
    explicit: bool,
) -> Result<Redaction, TextViewError> {
    let view = mapping.view;
    let mut unresolved = false;
    let mut masks = redact(windows, view, pixels, |w| {
        platform::screen_protection(w).unwrap_or_else(|| {
            unresolved |= w.focused;
            true
        })
    });
    if !explicit || !masks.any {
        return Ok(masks);
    }
    if !platform::foreground_matches(windows) {
        return Err(TextViewError::ForegroundChanged);
    }
    if masks.protected_foreground
        && !windows
            .iter()
            .any(|w| w.focused && w.pid == std::process::id())
    {
        return Err(if unresolved {
            TextViewError::PrivacyUnavailable
        } else {
            TextViewError::ForegroundProtected
        });
    }
    let Some((index, area, above)) = missing_foreground(windows, view, pixels) else {
        return Ok(masks);
    };
    let target = &windows[index];
    let epoch = physical_epoch();
    let Some(isolated) = platform::isolated_foreground(target) else {
        // A failed target capture never releases the underlying screen.
        return has_visible_pixels(&area, &above, pixels)
            .then_some(masks)
            .ok_or(TextViewError::ForegroundUnavailable);
    };
    let fresh = platform::fast_surfaces()?;
    if !same_stack(&windows[..=index], &fresh, view, &area)
        || physical_epoch() != epoch
        || !mapping.current()
    {
        return Err(TextViewError::ForegroundChanged);
    }
    masks.foreground_recovered = fill(pixels, view, target, &area, &above, &isolated);
    (masks.foreground_recovered || has_visible_pixels(&area, &above, pixels))
        .then_some(masks)
        .ok_or(TextViewError::ForegroundUnavailable)
}

#[cfg(test)]
mod tests {
    use super::super::tests::desktop_frame;
    use super::*;
    use image::Rgba;

    #[test]
    fn fast_desktop_rechecks_the_target_and_overlapping_windows_only() {
        let scene = desktop_frame();
        let area = region(scene.view, &scene.windows[0]).unwrap();
        let old = &scene.windows[..1];
        let mut fresh = scene.windows.clone();
        fresh.swap(0, 1);
        let matches = |windows: &[WindowSnapshot]| same_stack(old, windows, scene.view, &area);
        assert!(matches(&fresh));
        fresh[0].x -= 1;
        assert!(!matches(&fresh)); // even one native pixel now overlaps
        fresh.remove(0);
        fresh[0].width -= 1;
        assert!(!matches(&fresh));
        fresh[0].width += 1;
        fresh[0].process_started_at_100ns += 1;
        assert!(!matches(&fresh));
    }

    #[test]
    fn fast_desktop_masked_background_allows_only_verified_opaque_foreground_pixels() {
        let mut scene = desktop_frame();
        let view = scene.view;
        // A full-width protected window underneath a chat window on the
        // left display and a topmost protected overlay on its title bar.
        let mut overlay = scene.windows[0].clone();
        overlay.id = 17;
        overlay.focused = false;
        overlay.width = 14;
        overlay.height = 30;
        scene.windows[0].app_name = "Weixin.exe".into();
        scene.windows[0].window_class = "QtFixture".into();
        scene.windows[1].x = -1000;
        scene.windows[1].width = 2000;
        scene.windows[1].app_name = "KeePassXC.exe".into();
        scene.windows.insert(0, overlay);
        let pixels = Arc::make_mut(&mut scene.pixels);
        let masks = redact(&mut scene.windows, view, pixels, |w| w.id == 17);
        assert!(masks.any && !masks.protected_foreground);
        let (index, area, above) = missing_foreground(&scene.windows, view, pixels).unwrap();
        assert_eq!(index, 1);
        assert!(scene.windows[0].observation_only && scene.windows[2].observation_only);
        assert!(pixels.as_raw().iter().all(|n| *n == 0));
        let color = Rgba([71, 99, 127, 255]);
        let mut isolated = RgbaImage::from_pixel(1000, 500, color);
        // One of four native pixels is translucent at this scaled point.
        isolated.put_pixel(61, 81, Rgba([20, 30, 40, 254]));
        assert!(!has_visible_pixels(&area, &above, pixels));
        assert!(fill(
            pixels,
            view,
            &scene.windows[index],
            &area,
            &above,
            &isolated,
        ));
        assert!(has_visible_pixels(&area, &above, pixels));
        assert_eq!(*pixels.get_pixel(30, 40), Rgba([0; 4]));
        assert_eq!(*pixels.get_pixel(3, 4), Rgba([0; 4]));
        assert_eq!(*pixels.get_pixel(500, 124), Rgba([0; 4]));
        assert_eq!(*pixels.get_pixel(31, 40), color);
        assert_eq!(*pixels.get_pixel(499, 249), color);
    }

    #[test]
    fn fast_desktop_mask_never_restores_protected_or_ambiguous_foreground() {
        let mut scene = desktop_frame();
        let view = scene.view;
        let pixels = Arc::make_mut(&mut scene.pixels);
        let masks = redact(&mut scene.windows, view, pixels, |w| w.focused);
        assert!(masks.protected_foreground);
        assert!(missing_foreground(&scene.windows, view, pixels).is_none());
        scene.windows[0].observation_only = false;
        scene.windows[1].focused = true;
        assert!(missing_foreground(&scene.windows, view, pixels).is_none());
        scene.windows[1].focused = false;
        let (index, area, above) = missing_foreground(&scene.windows, view, pixels).unwrap();
        let wrong = RgbaImage::from_pixel(999, 500, Rgba([255; 4]));
        assert!(!fill(
            pixels,
            view,
            &scene.windows[index],
            &area,
            &above,
            &wrong
        ));
        assert_eq!(*pixels.get_pixel(15, 12), Rgba([0; 4]));
    }

    #[test]
    fn fast_desktop_mask_skips_probes_outside_the_requested_display() {
        let mut scene = desktop_frame();
        let mut view = scene.view;
        view.width = 1000;
        view.image_width = 500;
        let mut pixels = RgbaImage::from_pixel(500, 250, Rgba([10; 4]));
        let masks = redact(&mut scene.windows, view, &mut pixels, |w| {
            assert_eq!(w.id, 1);
            false
        });
        assert!(!masks.any);
        assert!(pixels.as_raw().iter().all(|&n| n == 10));
    }
}
