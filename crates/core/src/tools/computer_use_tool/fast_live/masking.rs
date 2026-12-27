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
        x: axis(w.x, w.width, view.x, view.width, view.image_width)?,
        y: axis(w.y, w.height, view.y, view.height, view.image_height)?,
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
