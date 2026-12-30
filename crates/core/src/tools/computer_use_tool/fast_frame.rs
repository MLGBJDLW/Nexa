//! Image label and coordinate conversion for Fast desktops and browser tabs.
use base64::{engine::general_purpose::STANDARD, Engine as _};
use image::{Rgb, RgbImage};
use serde_json::{json, Value};
pub(super) const BAND: u32 = 38;
pub(super) const JPEG_LIMIT: usize = 192 * 1024;
pub(super) const JPEG_QUALITY: [u8; 5] = [82, 60, 40, 24, 12];

/// Both pixel extents belong to one capture. Coordinates supplied by a
/// model are fractions of the *numbered* image. After removing the band
/// the fractions are invariant under thumbnailing and DPR. The host maps
/// them through the originating observation's visual viewport exactly once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BrowserFrameMap {
    pub capture: (u32, u32),
    pub content: (u32, u32),
}

impl BrowserFrameMap {
    pub fn image_metadata(self) -> Value {
        json!({"width":self.content.0,"height":self.content.1+BAND,"band":BAND})
    }

    pub fn point(self, args: Value) -> Result<(String, f64, f64), String> {
        browser_point(args, self.content.1)
    }
}

pub fn browser_view(bytes: &[u8], number: u64) -> Result<(String, u32), String> {
    mapped_browser_view(bytes, number).map(|(jpeg, map)| (jpeg, map.content.1))
}

pub fn mapped_browser_view(bytes: &[u8], number: u64) -> Result<(String, BrowserFrameMap), String> {
    masked_browser_view(bytes, number, &[]).map(|(jpeg, map, _)| (jpeg, map))
}

/// A cross-origin subframe can contain an unobservable payment or sign-in
/// form. Mask on the model copy, using the same viewport as point projection.
pub fn masked_browser_view(
    bytes: &[u8],
    number: u64,
    areas: &[[f64; 4]],
) -> Result<(String, BrowserFrameMap, blake3::Hash), String> {
    if areas.len() > 32 {
        return Err("Too many private browser regions.".into());
    }
    let image = image::load_from_memory(bytes).map_err(|_| "Invalid browser screenshot")?;
    let capture = (image.width(), image.height());
    // Do not upscale a small WebView before compressing it a second time.
    let mut view = if capture.0 > 1280 || capture.1 > 1280 - BAND {
        image.thumbnail(1280, 1280 - BAND)
    } else {
        image
    }
    .into_rgb8();
    let map = BrowserFrameMap {
        capture,
        content: view.dimensions(),
    };
    for &[x, y, right, bottom] in areas {
        if ![x, y, right, bottom].into_iter().all(f64::is_finite) || right <= x || bottom <= y {
            return Err("Invalid private browser region.".into());
        }
        // Expand at both edges to cover fractional rounding and resampling.
        let range = |start: f64, end: f64, extent: u32| {
            let extent = extent as f64;
            ((start * extent).floor() - 3.).clamp(0., extent) as u32
                ..((end * extent).ceil() + 3.).clamp(0., extent) as u32
        };
        for row in range(y, bottom, view.height()) {
            for column in range(x, right, view.width()) {
                view.put_pixel(column, row, Rgb([0; 3]));
            }
        }
    }
    let (jpeg, _) = encode_view(&view, number)?;
    Ok((jpeg, map, blake3::hash(view.as_raw())))
}

pub fn browser_point(mut args: Value, height: u32) -> Result<(String, f64, f64), String> {
    if !(2..=1280).contains(&height) {
        return Err("Invalid image height".into());
    }
    adapt(&mut args, height)?;
    let action = args["action"].as_str().unwrap_or_default();
    if !matches!(action, "click" | "move" | "highlight" | "scroll")
        || args.as_object().unwrap().len() != 4
    {
        return Err("Only a single visible browser control can be targeted".into());
    }
    let coord = |k: &str| {
        args[k]
            .as_f64()
            .filter(|v| (0.0..=1000.0).contains(v))
            .map(|v| v / 1000.0)
            .ok_or("Invalid browser point")
    };
    Ok((action.to_owned(), coord("x")?, coord("y")?))
}

pub fn browser_y(y: f64, height: u32) -> f64 {
    (y * (height - 1) as f64 + BAND as f64) / (height + BAND - 1) as f64
}

pub(super) fn adapt(args: &mut Value, height: u32) -> Result<(), String> {
    const FIELDS: &[&str] = &[
        "action",
        "frame",
        "x",
        "y",
        "to_x",
        "to_y",
        "scroll_x",
        "scroll_y",
        "button",
        "click_count",
        "modifiers",
        "highlight_style",
        "key_sequence",
        "text",
    ];
    let fields = args.as_object_mut().ok_or("Missing visual action")?;
    if let Some(modifiers) = fields.get("modifiers") {
        if !matches!(
            fields.get("action").and_then(Value::as_str),
            Some("click" | "drag")
        ) || !crate::live_analysis::fast_control::valid_modifiers(modifiers)
        {
            return Err("Invalid gesture modifiers".into());
        }
    }
    if fields.keys().any(|key| !FIELDS.contains(&key.as_str()))
        || !matches!(
            fields.get("action").and_then(Value::as_str),
            Some("click" | "move" | "scroll" | "highlight" | "type" | "press" | "drag")
        )
    {
        return Err("Unsupported visual action".into());
    }
    let number = fields
        .remove("frame")
        .and_then(|v| v.as_u64())
        .ok_or("Missing frame")?;
    fields.insert("control".into(), json!(number.to_string()));
    for key in ["y", "to_y"] {
        if let Some(y) = fields.get_mut(key) {
            let normalized = y.as_f64().ok_or("Invalid coordinate")?;
            // Validate in the source space. Subtraction at the edge of the
            // band can otherwise round an exact first-row point below zero.
            if !(browser_y(0., height) * 1000. ..=1000.).contains(&normalized) {
                return Err("Target outside the captured area".into());
            }
            let pos = (normalized * (height + BAND - 1) as f64 - 1000. * BAND as f64)
                / (height - 1) as f64;
            *y = json!(pos.max(0.));
        }
    }
    Ok(())
}

// The number is a lookup key on the model's image only. Reserve a strip so
// the label never obscures a control. No desktop overlay or extra OCR pass.
#[cfg(all(test, windows, feature = "desktop-control"))]
pub(super) fn encode(pixels: image::RgbaImage, number: u64) -> Result<(String, u32), String> {
    let view = image::DynamicImage::ImageRgba8(pixels)
        .thumbnail(1280, 1242)
        .into_rgb8();
    encode_view(&view, number)
}

pub(super) fn encode_view(view: &RgbImage, number: u64) -> Result<(String, u32), String> {
    encode_marked(view, number, "", None)
}

pub(crate) fn encode_marked(
    view: &RgbImage,
    number: u64,
    mode: &str,
    cross: Option<(i32, i32)>,
) -> Result<(String, u32), String> {
    encode_with_overview(view, number, mode, cross, None)
}

/// The overview occupies only unused space in the non-interactive header.
/// It never changes the frame size, coordinate transform or guard pixels.
pub(super) fn encode_with_overview(
    view: &RgbImage,
    number: u64,
    mode: &str,
    cross: Option<(i32, i32)>,
    overview: Option<&RgbImage>,
) -> Result<(String, u32), String> {
    let (width, height) = view.dimensions();
    if width < 240 || height < 48 {
        return Err("The captured area is too small for Fast".into());
    }
    // The guarded image is already tightly packed RGB. Fill only the band
    // and copy the body once, without painting over every pixel twice.
    let mut canvas = RgbImage::new(width, height + BAND);
    let (band, body) = canvas.split_at_mut(width as usize * BAND as usize * 3);
    band.as_chunks_mut::<3>().0.fill([20, 35, 56]);
    body.copy_from_slice(&view.as_raw()[..body.len()]);
    decorate(
        width,
        height,
        number,
        mode,
        cross,
        overview,
        |x, y, color| canvas.put_pixel(x, y, color),
    );
    // Stop each oversized attempt immediately. The encoder writes to a
    // bounded slice and never publishes a partial frame or an old suffix.
    let mut data = vec![0; JPEG_LIMIT];
    for quality in JPEG_QUALITY {
        let mut remaining = data.as_mut_slice();
        let encoded = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut remaining, quality)
            .encode_image(&canvas);
        match encoded {
            Ok(()) => {
                let size = JPEG_LIMIT - remaining.len();
                return Ok((STANDARD.encode(&data[..size]), height));
            }
            Err(image::ImageError::IoError(e)) if e.kind() == std::io::ErrorKind::WriteZero => {}
            Err(e) => return Err(e.to_string()),
        }
    }
    Err("The image exceeds the realtime frame limit".into())
}

// The native Windows encoder accepts the captured RGBA layout directly.
// Both encoders must show exactly the same band, marker and monitor inset.
pub(super) fn decorate(
    width: u32,
    height: u32,
    number: u64,
    mode: &str,
    cross: Option<(i32, i32)>,
    overview: Option<&RgbImage>,
    mut paint: impl FnMut(u32, u32, Rgb<u8>),
) {
    // Annotate a provider-only copy, never the user's desktop, the pixel
    // guard or the change detector. Keep the exact impact pixel visible.
    if let Some((x, y)) = cross {
        for d in -12i32..=12 {
            if d.abs() < 3 {
                continue;
            }
            for q in -1..=1 {
                for (px, py) in [(x + d, y + q), (x + q, y + d)] {
                    if px >= 0 && py >= 0 && px < width as i32 && py < height as i32 {
                        paint(
                            px as u32,
                            py as u32 + BAND,
                            if q == 0 {
                                Rgb([255, 250, 250])
                            } else {
                                if mode == "AIM 2X" {
                                    Rgb([0, 102, 255])
                                } else {
                                    Rgb([240, 12, 28])
                                }
                            },
                        );
                    }
                }
            }
        }
    }
    // Include the dimensions on the actual provider copy. This remains
    // paired with the image even on audio transports without frame captions.
    let mut label = format!("FRAME {number}  {mode}");
    let geometry = format!("  {width}X{}  BAND {BAND}", height + BAND);
    let overview = overview.filter(|strip| {
        strip.height() <= BAND && strip.width() as usize + label.len() * 19 + 22 <= width as usize
    });
    let room = width - overview.map_or(0, |strip| strip.width() + 12);
    if (label.len() + geometry.len()) * 19 + 10 <= room as usize {
        label.push_str(&geometry);
    }
    for (i, c) in label.chars().enumerate() {
        let glyph = match c {
            'B' => [30, 17, 17, 30, 17, 17, 30],
            'N' => [17, 25, 25, 21, 19, 19, 17],
            'D' => [30, 17, 17, 17, 17, 17, 30],
            'F' => [31, 16, 16, 30, 16, 16, 16],
            'R' => [30, 17, 17, 30, 20, 18, 17],
            'A' => [14, 17, 17, 31, 17, 17, 17],
            'M' => [17, 27, 21, 21, 17, 17, 17],
            'E' => [31, 16, 16, 30, 16, 16, 31],
            'C' => [15, 16, 16, 16, 16, 16, 15],
            'T' => [31, 4, 4, 4, 4, 4, 4],
            'I' => [31, 4, 4, 4, 4, 4, 31],
            'V' => [17, 17, 17, 17, 17, 10, 4],
            'U' => [17, 17, 17, 17, 17, 17, 14],
            'L' => [16, 16, 16, 16, 16, 16, 31],
            'P' => [30, 17, 17, 30, 16, 16, 16],
            'S' => [15, 16, 16, 14, 1, 1, 30],
            'H' => [17, 17, 17, 31, 17, 17, 17],
            'K' => [17, 18, 20, 24, 20, 18, 17],
            'Y' => [17, 17, 10, 4, 4, 4, 4],
            'X' => [17, 17, 10, 4, 10, 17, 17],
            '0' => [14, 17, 19, 21, 25, 17, 14],
            '1' => [4, 12, 4, 4, 4, 4, 14],
            '2' => [14, 17, 1, 2, 4, 8, 31],
            '3' => [30, 1, 1, 14, 1, 1, 30],
            '4' => [2, 6, 10, 18, 31, 2, 2],
            '5' => [31, 16, 16, 30, 1, 1, 30],
            '6' => [14, 16, 16, 30, 17, 17, 14],
            '7' => [31, 1, 2, 4, 8, 8, 8],
            '8' => [14, 17, 17, 14, 17, 17, 14],
            '9' => [14, 17, 17, 15, 1, 1, 14],
            _ => continue,
        };
        if 24 + i * 19 >= width as usize {
            break;
        }
        for y in 0..28 {
            for x in 0..15 {
                let col = 10 + 19 * i as u32 + x;
                if col < width && glyph[y / 4] & (16 >> (x / 3)) != 0 {
                    paint(col, 5 + y as u32, Rgb([255, 255, 255]));
                }
            }
        }
    }
    if let Some(strip) = overview {
        for (x, y, pixel) in strip.enumerate_pixels() {
            paint(
                width - strip.width() - 6 + x,
                (BAND - strip.height()) / 2 + y,
                *pixel,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fast_frame_discards_an_oversized_attempt_before_publishing() {
        let mut seed = 1u32;
        let pixels = RgbImage::from_fn(840, 560, |_, _| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            Rgb([(seed >> 24) as u8; 3])
        });
        let (encoded, height) = encode_view(&pixels, 42).unwrap();
        let jpeg = STANDARD.decode(encoded).unwrap();
        assert!(jpeg.len() <= 192 * 1024 && jpeg.ends_with(&[0xff, 0xd9]));
        let decoded = image::load_from_memory(&jpeg).unwrap();
        assert_eq!(decoded.height(), height + BAND);
        assert_eq!(decoded.width(), pixels.width());
    }
    #[test]
    fn browser_mask_precedes_numbering_and_pixel_comparison() {
        let render = |color| {
            let mut image = RgbImage::new(640, 400);
            for y in 120..280 {
                for x in 180..460 {
                    image.put_pixel(x, y, Rgb([color; 3]));
                }
            }
            let mut raw = std::io::Cursor::new(Vec::new());
            image.write_to(&mut raw, image::ImageFormat::Png).unwrap();
            masked_browser_view(raw.get_ref(), 10, &[[0.25, 0.25, 0.75, 0.75]]).unwrap()
        };
        assert_eq!(render(255), render(0));
    }

    #[test]
    fn fast_browser_frame_keeps_source_and_encoded_dimensions_and_rejects_the_strip() {
        for (size, expected) in [((640, 400), (640, 400)), ((1600, 900), (1280, 720))] {
            let image = RgbImage::new(size.0, size.1);
            let mut raw = Vec::new();
            image::codecs::jpeg::JpegEncoder::new(&mut raw)
                .encode_image(&image)
                .unwrap();
            let (encoded, map) = mapped_browser_view(&raw, 1015).unwrap();
            assert_eq!(map.capture, size);
            assert_eq!(map.content, expected);
            let decoded = image::load_from_memory(&STANDARD.decode(encoded).unwrap()).unwrap();
            assert_eq!(
                (decoded.width(), decoded.height()),
                (expected.0, expected.1 + BAND)
            );
            let first = browser_y(0., map.content.1) * 1000.;
            let point =
                |x: f64, y: f64| map.point(json!({"action":"click","frame":1015,"x":x,"y":y}));
            assert!(point(0., first - 0.01).is_err());
            assert!(point(0., first).unwrap().2.abs() < 1e-9);
            assert_eq!(point(1000., 1000.).unwrap(), ("click".to_owned(), 1., 1.));
        }
    }
    #[test]
    fn browser_coordinates_remove_band_once_and_never_accept_host_fields() {
        let y = browser_y(0.45, 540);
        let (action, x, y) = browser_point(
            json!({"action":"click","frame":328,"x":890,"y":y*1000.}),
            540,
        )
        .unwrap();
        assert_eq!(action, "click");
        assert_eq!(x, 0.89);
        assert!((y - 0.45).abs() < 1e-6);
        for a in [
            json!({"action":"click","x":1,"y":0,"frame":1}),
            json!({"action":"click","x":500,"y":500,"frame":1,"target_ref":"another"}),
            json!({"action":"type","frame":1,"text":"x"}),
        ] {
            assert!(browser_point(a, 540).is_err());
        }
    }
}
