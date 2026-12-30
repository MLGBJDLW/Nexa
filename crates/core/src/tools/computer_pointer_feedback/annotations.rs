//! A display-local, capture-excluded, non-activating BGRA surface.
//! No pointer API, target HWND, or screenshot is needed by the painter.
use super::{guide_note, FrameSurface};
use crate::tools::desktop_annotations::Shape;
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, IsWindowVisible, PeekMessageW, MSG, PM_REMOVE,
};

pub(in crate::tools) struct Layer(FrameSurface);

impl Layer {
    pub(in crate::tools) fn visible(&self) -> bool {
        let handle = self.0.handle;
        unsafe {
            // A drawing can outlive a turn. Keep its worker responsive
            // through display/power changes without touching the host queue.
            let mut msg = MSG::default();
            for _ in 0..8 {
                if !PeekMessageW(&mut msg, Some(handle), 0, 0, PM_REMOVE).as_bool() {
                    break;
                }
                let _ = DispatchMessageW(&msg);
            }
            IsWindowVisible(handle).as_bool()
        }
    }
    pub(in crate::tools) fn show(
        display: [i32; 4],
        shapes: &[Shape],
        allowed: impl Fn([i32; 2]) -> bool,
        current: impl Fn() -> bool,
    ) -> Result<Self, &'static str> {
        let image = raster(display, shapes, allowed)?;
        if !current() {
            return Err("Annotation expired before presentation.");
        }
        let layer = Self(
            FrameSurface::layer(image.w, image.h, (image.x, image.y), &image.bytes, true)
                .map_err(|_| "Could not show a capture-excluded annotation window.")?,
        );
        if !layer.visible() || !current() {
            return Err("Annotation no longer visible.");
        }
        Ok(layer)
    }
}

const LIMIT: &str = "Annotation geometry exceeds the selected display or drawing budget.";
struct Pixels {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    bytes: Vec<u8>,
    remaining: i64,
}

impl Pixels {
    fn cover(&mut self, x: i32, y: i32, rgb: [u8; 3], alpha: f32) {
        let a = (alpha.clamp(0., 1.) * 255.).round() as u32;
        if a == 0 {
            return;
        }
        let offset = ((y - self.y) * self.w + x - self.x) as usize * 4;
        let p = &mut self.bytes[offset..offset + 4];
        for (dst, c) in p[..3].iter_mut().zip(rgb.into_iter().rev()) {
            *dst = ((u32::from(c) * a + u32::from(*dst) * (255 - a) + 127) / 255) as u8;
        }
        p[3] = (a + (u32::from(p[3]) * (255 - a) + 127) / 255) as u8;
    }
    // Only visit the primitive's clipped bounds, with one transaction-wide
    // budget for adversarial paths and oversized monitor arrangements.
    fn stroke(
        &mut self,
        a: [i32; 2],
        b: [i32; 2],
        s: &Shape,
        edge: impl Fn(f32, f32) -> f32,
    ) -> Result<(), &'static str> {
        let marker = s.kind == "highlighter";
        let r = f32::from(s.width.clamp(1, 32)) * 0.5;
        let pad = (r + 2.).ceil() as i32;
        let lo = [
            (a[0].min(b[0]) - pad).max(self.x),
            (a[1].min(b[1]) - pad).max(self.y),
        ];
        let hi = [
            (a[0].max(b[0]) + pad + 1).min(self.x + self.w),
            (a[1].max(b[1]) + pad + 1).min(self.y + self.h),
        ];
        self.remaining -= i64::from((hi[0] - lo[0]).max(0)) * i64::from((hi[1] - lo[1]).max(0));
        if self.remaining < 0 {
            return Err(LIMIT);
        }
        for y in lo[1]..hi[1] {
            for x in lo[0]..hi[0] {
                let d = edge(x as f32, y as f32);
                if marker {
                    // No dark outline or opaque core over the underlying text.
                    self.cover(x, y, s.color, (r + 0.5 - d).clamp(0., 1.) * 0.43);
                    continue;
                }
                if d < -r && s.fill {
                    self.cover(x, y, s.color, 0.16);
                }
                let d = d.abs();
                if d < r + 1.5 {
                    self.cover(x, y, [15, 20, 35], (r + 1.5 - d).min(1.) * 0.56);
                    self.cover(x, y, s.color, r + 0.5 - d);
                }
            }
        }
        Ok(())
    }
    fn line(&mut self, a: [i32; 2], b: [i32; 2], s: &Shape) -> Result<(), &'static str> {
        let dx = (b[0] - a[0]) as f32;
        let dy = (b[1] - a[1]) as f32;
        let length = (dx * dx + dy * dy).max(1.);
        self.stroke(a, b, s, |x, y| {
            let x = x - a[0] as f32;
            let y = y - a[1] as f32;
            let t = ((x * dx + y * dy) / length).clamp(0., 1.);
            ((x - t * dx).powi(2) + (y - t * dy).powi(2)).sqrt()
        })
    }
    fn primitive(&mut self, s: &Shape) -> Result<(), &'static str> {
        match s.kind.as_str() {
            "rect" | "circle" => {
                let [a, b] = s.points.as_slice() else {
                    return Err(LIMIT);
                };
                let cx = (a[0] + b[0]) as f32 / 2.;
                let cy = (a[1] + b[1]) as f32 / 2.;
                let w = (a[0] - b[0]).abs() as f32 / 2.;
                let h = (a[1] - b[1]).abs() as f32 / 2.;
                if w < 0.5 || h < 0.5 {
                    return Err(LIMIT);
                }
                let oval = s.kind == "circle";
                self.stroke(*a, *b, s, |x, y| {
                    let (u, v) = ((x - cx).abs(), (y - cy).abs());
                    if oval {
                        let q = (u / w).powi(2) + (v / h).powi(2);
                        (q.sqrt() - 1.) * w.min(h)
                    } else {
                        (u - w).max(v - h)
                    }
                })?;
            }
            "line" | "polyline" | "highlighter" => {
                for pair in s.points.windows(2) {
                    self.line(pair[0], pair[1], s)?;
                }
                if s.arrow {
                    let [.., a, b] = s.points.as_slice() else {
                        return Err(LIMIT);
                    };
                    let (dx, dy) = ((b[0] - a[0]) as f32, (b[1] - a[1]) as f32);
                    let length = dx.hypot(dy);
                    if length < 1. {
                        return Err(LIMIT);
                    }
                    let tail = (10. + f32::from(s.width) * 2.).min(length * 0.65) / length;
                    for side in [-0.52, 0.52] {
                        self.line(
                            *b,
                            [
                                b[0] - ((dx + side * dy) * tail).round() as i32,
                                b[1] - ((dy - side * dx) * tail).round() as i32,
                            ],
                            s,
                        )?;
                    }
                }
            }
            _ => return Err(LIMIT),
        }
        Ok(())
    }
}

fn raster(
    [x, y, w, h]: [i32; 4],
    shapes: &[Shape],
    allowed: impl Fn([i32; 2]) -> bool,
) -> Result<Pixels, &'static str> {
    if !(1..=16384).contains(&w)
        || !(1..=16384).contains(&h)
        || x.unsigned_abs() > 1_000_000
        || y.unsigned_abs() > 1_000_000
        || shapes.is_empty()
    {
        return Err(LIMIT);
    }
    let mut min = [x + w, y + h];
    let mut max = [x, y];
    let mut labels = Vec::new();
    let mut label_bounds = std::collections::BTreeMap::new();
    for s in shapes {
        if s.points.is_empty() {
            return Err(LIMIT);
        }
        for &[u, v] in &s.points {
            if !(x..x + w).contains(&u) || !(y..y + h).contains(&v) {
                return Err(LIMIT);
            }
            let pad = (i32::from(s.width) / 2 + 2).max(12);
            min = [min[0].min(u - pad), min[1].min(v - pad)];
            max = [max[0].max(u + pad + 1), max[1].max(v + pad + 1)];
        }
        if s.kind == "label" {
            let [u, v] = s.points[0];
            let label = crate::tools::computer_use_tool::GuideLabel::try_from(
                s.text.clone().ok_or(LIMIT)?,
            )?;
            let (lw, lh, bytes) = guide_note::rasterize(
                label.as_str(),
                w,
                f64::from(s.font_size.clamp(10, 36)) / 13.,
            )
            .ok_or("Label cannot fit. Shorten it or reduce font_size.")?;
            if lw > w || lh > h {
                return Err(LIMIT);
            }
            let left = (u - lw / 2).clamp(x, x + w - lw);
            let top = (v - lh / 2).clamp(y, y + h - lh);
            min = [min[0].min(left), min[1].min(top)];
            max = [max[0].max(left + lw), max[1].max(top + lh)];
            labels.push((left, top, lw, bytes, s.color));
            label_bounds.insert(s.id.as_str(), [left, top, left + lw - 1, top + lh - 1]);
        }
    }
    let left = min[0].max(x);
    let top = min[1].max(y);
    let width = max[0].min(x + w) - left;
    let height = max[1].min(y + h) - top;
    let area = i64::from(width) * i64::from(height);
    if !(1..=16_777_216).contains(&area) {
        return Err(LIMIT);
    }
    let mut image = Pixels {
        x: left,
        y: top,
        w: width,
        h: height,
        bytes: vec![0; area as usize * 4],
        remaining: 48_000_000,
    };
    for shape in shapes.iter().filter(|s| s.kind != "label") {
        let mut laid_out = shape.clone();
        laid_out.snap_labels(|id| label_bounds.get(id).copied());
        image.primitive(&laid_out)?;
    }
    // Keep public labels above their connectors, including the Nexa brand.
    for (left, top, width, bytes, color) in labels {
        for (i, pixel) in bytes.as_chunks::<4>().0.iter().enumerate() {
            if pixel[3] == 0 {
                continue;
            }
            let x = left + i as i32 % width;
            let y = top + i as i32 / width;
            let rgb = if x - left < 5 {
                color
            } else {
                [pixel[2], pixel[1], pixel[0]]
            };
            image.cover(x, y, rgb, 1.);
        }
    }
    let mut visible = false;
    for (i, p) in image.bytes.as_chunks::<4>().0.iter().enumerate() {
        if p[3] != 0 {
            visible = true;
            if !allowed([left + i as i32 % width, top + i as i32 / width]) {
                return Err("Annotation crosses a masked area. Choose a visible location.");
            }
        }
    }
    if !visible {
        return Err(LIMIT);
    }
    Ok(image)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::desktop_annotations::Canvas;
    use serde_json::json;

    fn fixture() -> Vec<Shape> {
        let mut scene = Canvas::default();
        scene.apply(&json!([
            {"op":"put","id":"a","kind":"rect","points":[[24,90],[140,175]],"fill":true},
            {"op":"put","id":"b","kind":"circle","points":[[410,90],[535,175]],"color":"#bf525b"},
            {"op":"put","id":"s","kind":"polyline","source":{"id":"a","port":"right"},
             "target":{"id":"b","port":"left"},"points":[[256,132],[320,148]],"arrow":true},
            {"op":"put","id":"caption","kind":"label","points":[[264,42]],"text":"Next step · 下一步"}
        ]),Some).unwrap();
        scene.shapes()
    }

    #[test]
    fn desktop_annotation_box_keeps_all_four_edges_visible_and_its_center_readable() {
        let mut scene = Canvas::default();
        scene
            .apply(
                &json!([{"op":"put","id":"value","kind":"rect","fill":true,
            "points":[[410,160],[210,120]]}]),
                |[x, y]| Some([x - 960, y - 240]),
            )
            .unwrap();
        let image = raster([-960, -240, 960, 540], &scene.shapes(), |_| true).unwrap();
        let alpha = |x: i32, y: i32| {
            image.bytes[(((y - image.y) * image.w + x - image.x) * 4 + 3) as usize]
        };
        for (x, y) in [(-750, -100), (-550, -100), (-650, -120), (-650, -80)] {
            assert_eq!(alpha(x, y), 255);
        }
        assert!((30..=50).contains(&alpha(-650, -100)));
        assert_eq!(alpha(-650, -126), 0);
    }

    #[test]
    fn translucent_highlighter_never_obscures_text_or_crosses_a_private_edge() {
        let mut scene = Canvas::default();
        let edit = json!([{"op":"put","id":"mark","kind":"highlighter","points":[[50,80],[160,80]],"width":32}]);
        scene.apply(&edit, Some).unwrap();
        let shapes = scene.shapes();
        let area = [0, 0, 220, 110];
        let image = raster(area, &shapes, |_| true).unwrap();
        let peak = image.bytes.chunks_exact(4).map(|p| p[3]).max().unwrap();
        assert_eq!(peak, 110);
        assert!(raster(area, &shapes, |[_, y]| y != 95).is_err());
    }

    #[test]
    fn drawing_raster_preserves_alpha_and_checks_entire_connectors_and_labels() {
        let display = [0, 0, 560, 200];
        let shapes = fixture();
        let bitmap = raster(display, &shapes, |_| true).unwrap();
        assert!(bitmap
            .bytes
            .as_chunks::<4>()
            .0
            .iter()
            .all(|c| c.iter().take(3).all(|v| *v <= c[3])));
        assert!(bitmap
            .bytes
            .as_chunks::<4>()
            .0
            .iter()
            .any(|p| p[3] > 0 && p[3] < 200));
        assert!(raster(display, &shapes, |[x, _]| x != 202).is_err());
        assert!(raster(display, &shapes, |[_, y]| y > 68).is_err());
        assert!(raster([0, 0, 475, 200], &shapes, |_| true).is_err());
    }

    #[test]
    #[ignore = "requires an interactive Windows desktop, shows a temporary input-transparent drawing"]
    fn desktop_annotation_overlay_never_owns_input_or_capture() {
        use windows::Win32::Foundation::POINT;
        use windows::Win32::UI::WindowsAndMessaging::{
            GetCursorPos, GetForegroundWindow, GetWindowDisplayAffinity, IsWindow, WindowFromPoint,
            WDA_EXCLUDEFROMCAPTURE,
        };
        let probe = POINT { x: 24, y: 132 };
        let hit = unsafe { WindowFromPoint(probe) };
        let owner = unsafe { GetForegroundWindow() };
        let mut before = POINT::default();
        unsafe { GetCursorPos(&mut before) }.unwrap();
        let layer = Layer::show([0, 0, 560, 200], &fixture(), |_| true, || true).unwrap();
        let handle = layer.0.handle;
        let mut affinity = 0;
        unsafe { GetWindowDisplayAffinity(handle, &mut affinity) }.unwrap();
        assert_eq!(affinity, WDA_EXCLUDEFROMCAPTURE.0);
        assert_eq!(unsafe { GetForegroundWindow() }, owner);
        assert_eq!(unsafe { WindowFromPoint(probe) }, hit);
        let mut after = POINT::default();
        unsafe { GetCursorPos(&mut after) }.unwrap();
        assert_eq!((before.x, before.y), (after.x, after.y));
        drop(layer);
        assert!(!unsafe { IsWindow(Some(handle)) }.as_bool());
    }
}
