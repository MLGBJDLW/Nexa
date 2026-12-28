//! Display peeks are frame-bound camera changes. No cursor or keyboard API
//! is used to select a monitor. The header strip is outside the input area.
use super::{marker_pixel, platform, Desktop, Evidence, Framing, ScreenMapping, MAX_AGE};
use image::{buffer::ConvertBuffer, Rgb, RgbImage, RgbaImage};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Selection {
    pub index: usize,
    bounds: [i32; 4],
    topology: u64,
    source: u64,
}

impl Selection {
    pub(super) fn new(frame: &Evidence, index: usize) -> Option<Self> {
        let bounds = *frame.displays.get(index)?;
        let [x, y, w, h] = bounds;
        if w < 2 || h < 2 || x.checked_add(w).is_none() || y.checked_add(h).is_none() {
            return None;
        }
        Some(Self {
            index,
            bounds,
            topology: frame.topology,
            source: frame.number,
        })
    }

    pub(super) fn center(self) -> (i32, i32) {
        let [x, y, w, h] = self.bounds;
        (x + w / 2, y + h / 2)
    }

    pub(super) fn matches(self, topology: u64, view: ScreenMapping) -> bool {
        self.topology == topology && [view.x, view.y, view.width, view.height] == self.bounds
    }
}

fn display_at(displays: &[[i32; 4]], (x, y): (i32, i32)) -> Option<usize> {
    displays.iter().position(|&[l, t, w, h]| {
        x >= l && x < l.saturating_add(w) && y >= t && y < t.saturating_add(h)
    })
}

pub(super) fn pointer_display(displays: &[[i32; 4]]) -> Option<usize> {
    if displays.len() < 2 {
        return None;
    }
    let _dpi = platform::PhysicalPixels::enter().ok()?;
    display_at(displays, platform::cursor_position().ok()?)
}

const WIDTH: u32 = 50;
const HEIGHT: u32 = 30;
const GAP: u32 = 5;
const POINTER: Rgb<u8> = Rgb([255, 63, 74]);

// Only pixels already protected by masking::protect can enter the strip.
// A recent published full view may provide context for a peek. Never pull
// a new image from another screen or use an unbound historical screenshot.
fn strip(frame: &Evidence, pixels: &RgbaImage, previous: Option<&Evidence>) -> Option<RgbImage> {
    if frame.displays.len() < 2 || !matches!(frame.framing, Framing::Full | Framing::Display(_)) {
        return None;
    }
    let count = frame.displays.len().min(8) as u32;
    let mut image = RgbImage::from_pixel(count * (WIDTH + GAP) - GAP, HEIGHT, Rgb([20, 35, 56]));
    for (i, &[x, y, w, h]) in frame.displays.iter().take(count as usize).enumerate() {
        if w <= 0 || h <= 0 {
            continue;
        }
        let selected = matches!(frame.framing,Framing::Display(m) if m.index==i);
        let edge = if Some(i) == frame.pointer_display {
            POINTER
        } else if selected {
            Rgb([64, 214, 239])
        } else {
            Rgb([160, 178, 190])
        };
        let sample = if selected || frame.framing == Framing::Full {
            Some((frame.view, pixels))
        } else {
            previous.map(|p| (p.view, p.pixels.as_ref()))
        };
        let ratio = ((WIDTH - 4) as f64 / w as f64).min((HEIGHT - 4) as f64 / h as f64);
        let cols = (ratio * w as f64).round().clamp(1., (WIDTH - 4) as f64) as u32;
        let rows = (ratio * h as f64).round().clamp(1., (HEIGHT - 4) as f64) as u32;
        let left = i as u32 * (WIDTH + GAP) + (WIDTH - cols - 4) / 2;
        let top = (HEIGHT - rows - 4) / 2;
        for v in 0..rows + 4 {
            for u in 0..cols + 4 {
                let color = if u < 2 || v < 2 || u >= cols + 2 || v >= rows + 2 {
                    edge
                } else if let Some((map, source)) = sample {
                    let pos = |start: i32, span: i32, i: u32, total: u32| {
                        start.saturating_add(
                            ((u64::from(i) * 2 + 1) * span as u64 / (u64::from(total) * 2)) as i32,
                        )
                    };
                    let point = (pos(x, w, u - 2, cols), pos(y, h, v - 2, rows));
                    marker_pixel(map, point)
                        .and_then(|(px, py)| source.get_pixel_checked(px as u32, py as u32))
                        .filter(|p| p[3] == 255)
                        .map_or(Rgb([0, 0, 0]), |p| Rgb([p[0], p[1], p[2]]))
                } else {
                    Rgb([59, 68, 80])
                };
                image.put_pixel(left + u, top + v, color);
            }
        }
    }
    Some(image)
}

pub(super) fn encode_pixels(
    frame: &Evidence,
    pixels: &RgbaImage,
    number: u64,
    label: &str,
    previous: Option<&Evidence>,
) -> Result<(String, u32), String> {
    let overview = strip(frame, pixels, previous);
    super::super::fast_frame::encode_with_overview(
        &pixels.convert(),
        number,
        label,
        frame.marker,
        overview.as_ref(),
    )
}

pub(super) fn encode(
    desktop: &Desktop,
    frame: &Evidence,
    label: &str,
) -> Result<(String, u32), String> {
    let previous = match frame.framing {
        Framing::Display(selection) => desktop.frames.lock().ok().and_then(|frames| {
            frames
                .iter()
                .find(|source| {
                    source.number == selection.source
                        && source.published
                        && !source.reviewing
                        && source.framing == Framing::Full
                        && source.topology == frame.topology
                        && source.mapping == frame.mapping
                        && source.epoch == frame.epoch
                        && source.started.elapsed() < MAX_AGE
                })
                .cloned()
        }),
        _ => None,
    };
    encode_pixels(
        frame,
        frame.pixels.as_ref(),
        frame.number,
        label,
        previous.as_ref(),
    )
}

#[cfg(test)]
mod tests {
    use super::super::tests::desktop_frame;
    use super::*;
    use serde_json::json;

    #[test]
    fn peek_selects_an_exact_display_and_invalidates_old_coordinates_without_input() {
        let camera = Desktop::default();
        let frame = desktop_frame();
        assert_eq!(display_at(&frame.displays, (-1, 110)), Some(0));
        assert_eq!(display_at(&frame.displays, (0, 110)), Some(1));
        assert_eq!(display_at(&frame.displays, (1000, 110)), None);
        camera.next.store(401, std::sync::atomic::Ordering::Release);
        camera.frames.lock().unwrap().push_back(frame.clone());
        let peek = |n, i| {
            camera.look(&json!({"action":"look","view":"display","frame":n,"display_index":i}))
        };
        assert!(peek(399, 1).is_err());
        assert!(peek(400, 3).is_err());
        assert!(peek(400, 0).is_ok());
        let Framing::Display(choice) = camera.camera.lock().unwrap().mode else {
            panic!("missing display")
        };
        assert_eq!(choice.center(), (-500, 200));
        let left = ScreenMapping {
            width: 1000,
            ..frame.mapping
        };
        assert!(choice.matches(frame.topology, left));
        assert!(!choice.matches(frame.topology + 1, left));
        assert!(!choice.matches(frame.topology, ScreenMapping { x: 0, ..left }));
        assert!(peek(400, 1).is_err());
        assert!(camera
            .look(&json!({"action":"look","view":"desktop"}))
            .is_ok());
    }

    #[test]
    fn overview_uses_only_visible_pixels_and_never_adds_an_input_region() {
        let mut frame = desktop_frame();
        let overview = strip(&frame, &frame.pixels, None).unwrap();
        assert_eq!(overview.width(), 2 * WIDTH + GAP);
        assert_eq!(overview.get_pixel(0, HEIGHT / 2), &POINTER);
        assert_eq!(overview.get_pixel(WIDTH / 2, HEIGHT / 2)[0], 5);
        assert_eq!(
            overview.get_pixel(WIDTH + GAP + WIDTH / 2, HEIGHT / 2)[0],
            240
        );
        let masked = RgbaImage::from_pixel(1000, 250, image::Rgba([243, 0, 0, 0]));
        assert_eq!(
            strip(&frame, &masked, None).unwrap().get_pixel(20, 12)[0],
            0
        );
        frame.framing = Framing::Display(Selection::new(&frame, 1).unwrap());
        assert_eq!(frame.metadata()["peekDisplay"], 1);
        assert_eq!(frame.metadata()["pointerDisplay"], 0);
        let mut header_click = json!({"action":"click","frame":400,"x":950,"y":22});
        assert!(super::super::adapt(&mut header_click, 250).is_err());
    }
}
