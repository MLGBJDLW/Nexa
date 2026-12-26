//! A temporary, input-transparent drawing on an already verified desktop
//! surface. The worker owns every HWND from creation through destruction.
//! The caller waits for the stroke to finish, not its reading lifetime.
use super::{
    accent, guide_note, highlight_pixels, reduced_motion, FrameSurface, Highlight, HighlightStyle,
    ScreenPoint, ACTIVE_HIGHLIGHT,
};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, Arc,
};
use std::time::{Duration, Instant};

type Bounds = (i32, i32, u32, u32);
type Bitmap = (i32, i32, ScreenPoint, Vec<u8>);

#[derive(Clone, Copy)]
pub(in crate::tools) struct GuideSurface {
    pub target: u64,
    pub bounds: Bounds,
    pub scale: f64,
}

// Leave room around the other targets and the previously placed numbers.
// Try both vertical directions before changing the side of a number.
fn layout_tail(
    point: ScreenPoint,
    bounds: Bounds,
    scale: f64,
    occupied: &mut Vec<ScreenPoint>,
) -> Option<(f64, f64, f64, f64)> {
    let (left, top, w, h) = bounds;
    let x = f64::from(point.0) - f64::from(left);
    let y = f64::from(point.1) - f64::from(top);
    let right = f64::from(w) - 1. - x;
    let bottom = f64::from(h) - 1. - y;
    let horizontal = if x <= right { 1. } else { -1. };
    let vertical = if y <= bottom { 1. } else { -1. };
    for length in [108., 73., 48.] {
        for sx in [horizontal, -horizontal] {
            for sy in [vertical, -vertical] {
                let reach = ((if sx > 0. { right } else { x }) / scale - 13.).min(length);
                let rise = ((if sy > 0. { bottom } else { y }) / scale - 13.).min(45.);
                if reach < 26. || rise < 14. {
                    continue;
                }
                let tail = (
                    f64::from(point.0) + sx * reach * scale,
                    f64::from(point.1) + sy * rise * scale,
                );
                if occupied.iter().any(|&(bx, by)| {
                    (tail.0 - f64::from(bx)).hypot(tail.1 - f64::from(by)) < 32. * scale
                }) {
                    continue;
                }
                occupied.push((tail.0.round() as i32, tail.1.round() as i32));
                return Some((sx, sy, reach, rise));
            }
        }
    }
    None
}

fn digit_ink(number: u8, x: f64, y: f64, scale: f64) -> f64 {
    let path: &[(f64, f64)] = match number {
        1 => &[(-2.4, -2.7), (0.6, -4.7), (0.6, 4.5)],
        2 => &[
            (-3., -2.7),
            (-2.4, -3.8),
            (-1., -4.6),
            (1., -4.6),
            (2.5, -3.8),
            (3., -2.4),
            (2.6, -1.),
            (-2.9, 4.4),
            (3., 4.4),
        ],
        _ => &[
            (-2.6, -3.5),
            (-1.6, -4.3),
            (0.2, -4.6),
            (2.2, -4.),
            (2.9, -2.6),
            (2.4, -1.1),
            (0., -0.1),
            (2.1, 0.4),
            (3., 2.),
            (2.6, 3.6),
            (1.4, 4.5),
            (-1., 4.5),
            (-2.8, 3.5),
        ],
    };
    let mut closest = f64::MAX;
    for pair in path.windows(2) {
        let (a, b) = pair[0];
        let (dx, dy) = (pair[1].0 - a, pair[1].1 - b);
        let t = (((x - a) * dx + (y - b) * dy) / (dx * dx + dy * dy)).clamp(0., 1.);
        closest = closest.min((x - a - t * dx).hypot(y - b - t * dy));
    }
    ((0.97 - closest) * scale + 0.5).clamp(0., 1.)
}

/// Draw along a curve from the free side to the target, then the two arms.
/// Each pixel stores when it first becomes visible, avoiding a full geometry
/// pass on every animation frame. Pixel coordinates are premultiplied BGRA.
fn arrow(
    point: ScreenPoint,
    bounds: Bounds,
    scale: f64,
    number: Option<u8>,
    ink: Option<[u8; 3]>,
    occupied: &mut Vec<ScreenPoint>,
) -> Option<(Bitmap, Vec<u8>)> {
    let (left, top, width, height) = bounds;
    let px = i64::from(point.0);
    let py = i64::from(point.1);
    let x0 = px - i64::from(left);
    let y0 = py - i64::from(top);
    let right = i64::from(width) - 1 - x0;
    let below = i64::from(height) - 1 - y0;
    if x0.min(y0).min(right).min(below) < 0 || !(1.0..=8.0).contains(&scale) {
        return None;
    }
    let (sx, sy, reach, rise) = layout_tail(point, bounds, scale, occupied)?;
    let dx = |x: f64| (x * scale).ceil() as i64;
    let mx = dx(reach + 14.);
    let my = dx(rise + 14.);
    let ox = if sx > 0. { px - dx(6.) } else { px - mx };
    let oy = if sy > 0. { py - dx(12.) } else { py - my };
    let w = (mx + dx(6.) + 1) as i32;
    let h = (my + dx(12.) + 1) as i32;
    let stride = w as usize;
    let len = stride * h as usize;
    let mut pixels = vec![0; len * 4];
    let mut times = vec![0; len];
    let [r, g, b] = ink.unwrap_or_else(accent);
    let mut distance = vec![f32::MAX; len];
    let mut mark = |x: f64, y: f64, at: u8| {
        let cx = (px - ox) as f64 + sx * x * scale;
        let cy = (py - oy) as f64 + sy * y * scale;
        let radius = (3.25 * scale).ceil() as i32;
        let min_x = (cx as i32 - radius).max(0);
        let max_x = (cx as i32 + radius).min(w - 1);
        for iy in (cy as i32 - radius).max(0)..=(cy as i32 + radius).min(h - 1) {
            for ix in min_x..=max_x {
                let idx = iy as usize * stride + ix as usize;
                let d = ((ix as f64 - cx).powi(2) + (iy as f64 - cy).powi(2)) as f32;
                if d < distance[idx] {
                    distance[idx] = d;
                    times[idx] = at;
                }
            }
        }
    };
    let steps = dx(reach * 1.6).max(48);
    for i in 0..=steps {
        let u = i as f64 / steps as f64;
        let t = 1. - u;
        let x = 4. + (reach - 4.) * t;
        let y = 3. + (rise - 3.) * (0.23 * t + 0.77 * t * t * (3. - 2. * t));
        mark(x, y, (u * 197.) as u8);
    }
    let head = dx(18.);
    for i in 0..=head {
        let u = i as f64 / head as f64;
        mark(4. + 11. * u, 3. - 5. * u, (198. + u * 27.) as u8);
        mark(4. + 9. * u, 3. + 8. * u, (226. + u * 28.) as u8);
    }
    // A small numbered tail makes two or three arrows unambiguous even
    // when the user cannot distinguish colors. Never use text from the app.
    let mut visible = false;
    for (idx, rgba) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        let x = ox + (idx % stride) as i64;
        let y = oy + (idx / stride) as i64;
        if x < i64::from(left) || x > px + right || y < i64::from(top) || y > py + below {
            continue;
        }
        if let Some(number) = number {
            let dx = (x - px) as f64 / scale - sx * reach;
            let dy = (y - py) as f64 / scale - sy * rise;
            let d = dx.hypot(dy);
            if d <= 12. {
                let edge = ((d - 10.0) * scale + 0.5).clamp(0., 1.);
                let ink = digit_ink(number, dx, dy, scale).max(edge);
                let alpha = ((11.5 - d) * scale + 0.5).clamp(0., 1.);
                for (out, base) in rgba[..3].iter_mut().zip([48., 39., 25.]) {
                    *out = ((base + (255. - base) * ink) * alpha).round() as u8;
                }
                rgba[3] = (255. * alpha).round() as u8;
                times[idx] = 0;
                continue;
            }
        }
        if distance[idx] == f32::MAX {
            continue;
        }
        let d = f64::from(distance[idx].sqrt());
        let a = (2.60 * scale + 0.5 - d).clamp(0., 1.);
        let bright = (2.02 * scale + 0.5 - d).clamp(0., 1.);
        let core = (1.22 * scale + 0.5 - d).clamp(0., 1.);
        let alpha = a * (0.38 + 0.62 * bright);
        let edge = 30. + 225. * bright;
        for (c, ink) in rgba[..3].iter_mut().zip([b, g, r]) {
            *c = ((edge + (f64::from(ink) - edge) * core) * alpha).round() as u8;
        }
        rgba[3] = (255. * alpha).round() as u8;
        visible |= core > 0.7;
    }
    visible.then_some((
        (
            w,
            h,
            (i32::try_from(ox).ok()?, i32::try_from(oy).ok()?),
            pixels,
        ),
        times,
    ))
}

struct Stroke {
    full: Bitmap,
    times: Vec<u8>,
    note: Option<guide_note::Placement>,
}

impl Stroke {
    fn frame(&self, progress: u8) -> Vec<u8> {
        let mut pixels = self.full.3.clone();
        for (i, p) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            if p[3] == 0 {
                continue;
            }
            if let Some(time) = self.times.get(i) {
                if *time > progress {
                    p.fill(0);
                }
            } else if progress < 255 {
                for c in p {
                    *c = (u16::from(*c) * u16::from(progress) / 255) as u8;
                }
            }
        }
        pixels
    }

    fn make(
        GuideSurface {
            target,
            bounds,
            scale,
        }: GuideSurface,
        point: ScreenPoint,
        style: HighlightStyle,
        index: Option<u8>,
        label: Option<&str>,
        ink: Option<[u8; 3]>,
        occupied: &mut Vec<ScreenPoint>,
    ) -> Option<Self> {
        let (mut full, mut times) = if style == HighlightStyle::Arrow {
            arrow(point, bounds, scale, index, ink, occupied)?
        } else {
            (highlight_pixels(point, bounds, scale, style, None)?, vec![])
        };
        let note = if let Some(text) = label {
            // The layout helper checks every corner against the original
            // window and work area. A label cannot cover a different app.
            let old = (full.0, full.2);
            let place = guide_note::compose(&mut full, text, target, point, bounds, None, scale)?;
            if !times.is_empty() {
                let mut map = vec![0; full.3.len() / 4];
                for (i, row) in times.chunks_exact(old.0 as usize).enumerate() {
                    let at = ((old.1 .1 - full.2 .1) as usize + i) * full.0 as usize
                        + (old.1 .0 - full.2 .0) as usize;
                    map[at..at + row.len()].copy_from_slice(row);
                }
                times = map;
            }
            Some(place)
        } else {
            None
        };
        Some(Self { full, times, note })
    }
}

pub(in crate::tools) fn show(
    surface: GuideSurface,
    points: Vec<ScreenPoint>,
    style: HighlightStyle,
    label: Option<String>,
    ink: Option<[u8; 3]>,
    valid: impl Fn() -> bool + Send + 'static,
) -> Option<bool> {
    if !(1..=3).contains(&points.len()) || (points.len() > 1 && label.is_some()) {
        return None;
    }
    let dismissed = Arc::new(AtomicBool::new(false));
    let flag = dismissed.clone();
    let (tx, rx) = mpsc::sync_channel(0);
    let numbered = points.len() > 1;
    let duration = Duration::from_secs(if numbered || label.is_some() { 9 } else { 6 });
    let immediate = reduced_motion();
    {
        let mut slot = ACTIVE_HIGHLIGHT.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(old) = slot.upgrade() {
            old.store(true, Ordering::Release);
        }
        *slot = Arc::downgrade(&flag);
    }
    std::thread::Builder::new()
        .name("nexa-guides".into())
        .spawn(move || {
            let Ok(_physical) = crate::tools::computer_use_tool::PhysicalPixels::enter() else {
                return;
            };
            let alive = || !flag.load(Ordering::Acquire) && valid();
            if !alive() {
                return;
            }
            let mut drawings = Vec::new();
            let mut occupied = points.clone();
            for (i, p) in points.iter().enumerate() {
                let Some(stroke) = Stroke::make(
                    surface,
                    *p,
                    style,
                    numbered.then_some(i as u8 + 1),
                    label.as_deref(),
                    ink,
                    &mut occupied,
                ) else {
                    return;
                };
                drawings.push(stroke);
            }
            let mut markers = Vec::new();
            let start = Instant::now();
            loop {
                if !alive() {
                    return;
                }
                let progress = if immediate {
                    255
                } else {
                    ((start.elapsed().as_millis() + 15) * 255 / 160).min(255) as u8
                };
                for (i, s) in drawings.iter_mut().enumerate() {
                    let bitmap = s.frame(progress);
                    let (width, height, origin, _) = s.full;
                    if flag.load(Ordering::Acquire) {
                        return;
                    }
                    if i >= markers.len() {
                        let Ok(surface) =
                            FrameSurface::create_surface(width, height, origin, &bitmap)
                        else {
                            return;
                        };
                        markers.push(Highlight {
                            surface,
                            dismissed: flag.clone(),
                            note: s.note.take(),
                        });
                    } else if markers[i].surface.paint(origin, &bitmap).is_err() {
                        return;
                    }
                    if !markers[i].visible() {
                        return;
                    }
                }
                if progress == 255 {
                    break;
                }
                std::thread::sleep(Duration::from_millis(15));
            }
            if !alive() || tx.send(()).is_err() {
                return;
            }
            drop(drawings);
            let shown = Instant::now();
            while shown.elapsed() < duration && alive() && markers.iter().all(Highlight::visible) {
                std::thread::sleep(Duration::from_millis(42));
            }
        })
        .ok()?;
    match rx.recv_timeout(Duration::from_millis(950)) {
        Ok(()) => Some(dismissed.load(Ordering::Acquire)),
        Err(_) if dismissed.swap(true, Ordering::AcqRel) => Some(true),
        Err(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "renders transparent guide frames to target, no desktop or capture device"]
    fn fast_guide_render_fixture() {
        // Match the desktop's teal fixture theme in this isolated export.
        crate::agent_pointer::configure([0, 139, 135], false);
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/skystudy-guide-ink");
        std::fs::create_dir_all(&folder).unwrap();
        for (style, tag) in [
            (HighlightStyle::Arrow, "arrow"),
            (HighlightStyle::Ring, "ring"),
            (HighlightStyle::Box, "box"),
        ] {
            for (idx, (x, y)) in [(180, 130), (850, 130), (150, 500), (830, 510)]
                .into_iter()
                .enumerate()
            {
                for number in [None, Some(1), Some(2), Some(3)] {
                    if number.is_some() && style != HighlightStyle::Arrow {
                        continue;
                    }
                    let stroke = Stroke::make(
                        GuideSurface {
                            target: 0,
                            bounds: (0, 0, 1000, 600),
                            scale: 1.,
                        },
                        (x, y),
                        style,
                        number,
                        None,
                        None,
                        &mut vec![],
                    )
                    .unwrap();
                    let (w, h, (left, top), _) = stroke.full;
                    for phase in [24, 48, 72, 96, 120, 144, 168, 192, 216, 240, 255] {
                        let mut pixels = stroke.frame(phase);
                        for px in pixels.as_chunks_mut::<4>().0 {
                            if px[3] > 0 {
                                let a = u16::from(px[3]);
                                for c in &mut px[..3] {
                                    *c = ((u16::from(*c) * 255 + a / 2) / a).min(255) as u8;
                                }
                                px.swap(0, 2);
                            }
                        }
                        let name = format!("{tag}-{idx}-{}-{phase}.png", number.unwrap_or(0));
                        image::save_buffer(
                            folder.join(&name),
                            &pixels,
                            w as u32,
                            h as u32,
                            image::ColorType::Rgba8,
                        )
                        .unwrap();
                        if phase == 255 {
                            println!("fixture {name} {} {}", left - x, top - y);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn fast_guide_numbers_do_not_overlap_adjacent_targets_or_each_other() {
        let points = [(428, 275), (432, 493), (660, 280)];
        let mut occupied = points.to_vec();
        for p in points {
            let (_, sy, _, _) = layout_tail(p, (0, 0, 1080, 640), 1., &mut occupied).unwrap();
            if p == (660, 280) {
                assert!(sy < 0.);
            }
        }
        assert_eq!(occupied.len(), 6);
        for (i, &(x, y)) in occupied.iter().enumerate().skip(3) {
            assert!(occupied[..i]
                .iter()
                .all(|&(u, v)| f64::from(x - u).hypot(f64::from(y - v)) >= 32.));
        }
    }

    #[test]
    fn fast_arrow_ink_is_scoped_to_one_drawing() {
        let shape = |color| {
            arrow(
                (90, 100),
                (0, 0, 400, 300),
                1.,
                Some(1),
                Some(color),
                &mut Vec::new(),
            )
            .unwrap()
            .0
             .3
        };
        let red = shape([211, 34, 65]);
        let blue = shape([22, 94, 221]);
        assert!(red.chunks_exact(4).any(|p| p == [65, 34, 211, 255]));
        assert!(blue.chunks_exact(4).any(|p| p == [221, 94, 22, 255]));
        assert!(red
            .chunks_exact(4)
            .zip(blue.chunks_exact(4))
            .all(|(a, b)| a[3] == b[3]));
    }
    #[test]
    fn fast_guide_ink_progresses_without_crossing_the_window() {
        for (x, y) in [(-180, 10), (319, 10), (-180, 409), (319, 409), (70, 209)] {
            for scale in [1., 1.25, 2., 3.] {
                let (full, times) = arrow(
                    (x, y),
                    (-180, 10, 500, 400),
                    scale,
                    Some(2),
                    None,
                    &mut vec![],
                )
                .unwrap();
                let ink = Stroke {
                    full,
                    times,
                    note: None,
                };
                let mut previous = 0;
                for phase in [0, 72, 150, 204, 255] {
                    let pixels = ink.frame(phase);
                    let mut visible = 0;
                    for (i, p) in pixels.as_chunks::<4>().0.iter().enumerate() {
                        if p[3] == 0 {
                            continue;
                        }
                        assert!(p[..3].iter().all(|c| *c <= p[3]));
                        let u = i as i32 % ink.full.0 + ink.full.2 .0;
                        let v = i as i32 / ink.full.0 + ink.full.2 .1;
                        assert!((-180..320).contains(&u) && (10..410).contains(&v));
                        visible += 1;
                    }
                    assert!(visible > previous);
                    previous = visible;
                }
            }
        }
        assert!(arrow((100, 50), (0, 0, 100, 100), 1., None, None, &mut vec![]).is_none());
    }
}
