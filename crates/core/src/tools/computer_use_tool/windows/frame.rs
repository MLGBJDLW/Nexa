//! Acquire and scale an identity-checked window frame once. Transient pixel
//! comparisons and native-resolution crops share the same capture path.
use super::super::DetailRegion;
use super::*;
use image::ImageFormat;
use std::io::Cursor;

pub(super) fn model_pixels(image: RgbaImage) -> RgbaImage {
    let native_width = image.width();
    let native_height = image.height();
    let longest = native_width.max(native_height);
    if longest <= MAX_CAPTURE_EDGE {
        return image;
    }
    let scale = MAX_CAPTURE_EDGE as f64 / longest as f64;
    let width = ((native_width as f64 * scale).round() as u32).max(1);
    let height = ((native_height as f64 * scale).round() as u32).max(1);
    image::imageops::resize(&image, width, height, FilterType::Triangle)
}

pub(super) fn resized_png(image: RgbaImage) -> Result<(Vec<u8>, u32, u32, u32, u32), CoreError> {
    let (native_width, native_height) = image.dimensions();
    let image = model_pixels(image);
    let (image_width, image_height) = image.dimensions();
    Ok((
        encode_png(&image)?,
        image_width,
        image_height,
        native_width,
        native_height,
    ))
}

pub(super) fn encode_png(image: &RgbaImage) -> Result<Vec<u8>, CoreError> {
    let mut png = Cursor::new(Vec::new());
    image
        .write_to(&mut png, ImageFormat::Png)
        .map_err(|error| platform_error("encode window screenshot", error))?;
    let png = png.into_inner();
    if png.len() > MAX_SCREENSHOT_PNG_BYTES {
        return Err(invalid(format!(
            "Encoded screenshot is {} bytes, exceeding the {} byte limit.",
            png.len(),
            MAX_SCREENSHOT_PNG_BYTES
        )));
    }
    Ok(png)
}

fn glyph_rows(character: char) -> Option<[u8; 7]> {
    match character {
        'E' => Some([
            0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b11111,
        ]),
        'e' => Some([
            0b00000, 0b00000, 0b01110, 0b10001, 0b11111, 0b10000, 0b01111,
        ]),
        '0' => Some([
            0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110,
        ]),
        '1' => Some([
            0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110,
        ]),
        '2' => Some([
            0b01110, 0b10001, 0b00001, 0b00010, 0b00100, 0b01000, 0b11111,
        ]),
        '3' => Some([
            0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110,
        ]),
        '4' => Some([
            0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010,
        ]),
        '5' => Some([
            0b11111, 0b10000, 0b10000, 0b11110, 0b00001, 0b00001, 0b11110,
        ]),
        '6' => Some([
            0b01110, 0b10000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110,
        ]),
        '7' => Some([
            0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000,
        ]),
        '8' => Some([
            0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110,
        ]),
        '9' => Some([
            0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00001, 0b01110,
        ]),
        _ => None,
    }
}

pub(super) fn annotate_elements(
    png: &[u8],
    elements: &[UiElementSnapshot],
) -> Result<Vec<u8>, CoreError> {
    let image = image::load_from_memory(png)
        .map_err(|error| platform_error("decode screenshot for set-of-marks", error))?
        .to_rgba8();
    annotate_pixels(image, elements)
}

pub(super) fn annotate_pixels(
    mut image: RgbaImage,
    elements: &[UiElementSnapshot],
) -> Result<Vec<u8>, CoreError> {
    let width = image.width();
    let height = image.height();
    let outline = image::Rgba([0, 235, 150, 255]);
    let label_background = image::Rgba([12, 20, 28, 235]);
    let label_foreground = image::Rgba([255, 255, 255, 255]);
    for element in elements.iter().filter(|element| element.interactive) {
        let left = element.bounds.x.max(0) as u32;
        let top = element.bounds.y.max(0) as u32;
        let right = left
            .saturating_add(element.bounds.width.saturating_sub(1))
            .min(width.saturating_sub(1));
        let bottom = top
            .saturating_add(element.bounds.height.saturating_sub(1))
            .min(height.saturating_sub(1));
        for thickness in 0..2_u32 {
            let x0 = left.saturating_add(thickness).min(right);
            let y0 = top.saturating_add(thickness).min(bottom);
            let x1 = right.saturating_sub(thickness).max(x0);
            let y1 = bottom.saturating_sub(thickness).max(y0);
            for x in x0..=x1 {
                image.put_pixel(x, y0, outline);
                image.put_pixel(x, y1, outline);
            }
            for y in y0..=y1 {
                image.put_pixel(x0, y, outline);
                image.put_pixel(x1, y, outline);
            }
        }
        let label = element.id.clone();
        let label_width = (label.chars().count() as u32 * 12 + 4).min(width);
        let label_height = 18_u32.min(height);
        let label_left = left.min(width.saturating_sub(label_width));
        let label_top = top.saturating_sub(label_height);
        for y in label_top..label_top.saturating_add(label_height).min(height) {
            for x in label_left..label_left.saturating_add(label_width).min(width) {
                image.put_pixel(x, y, label_background);
            }
        }
        for (character_index, character) in label.chars().enumerate() {
            let Some(rows) = glyph_rows(character) else {
                continue;
            };
            for (row_index, row) in rows.iter().enumerate() {
                for column in 0..5_u32 {
                    if row & (1 << (4 - column)) == 0 {
                        continue;
                    }
                    for dy in 0..2_u32 {
                        for dx in 0..2_u32 {
                            let x = label_left + 2 + character_index as u32 * 12 + column * 2 + dx;
                            let y = label_top + 2 + row_index as u32 * 2 + dy;
                            if x < width && y < height {
                                image.put_pixel(x, y, label_foreground);
                            }
                        }
                    }
                }
            }
        }
    }
    let mut annotated = Cursor::new(Vec::new());
    DynamicImage::ImageRgba8(image)
        .write_to(&mut annotated, ImageFormat::Png)
        .map_err(|error| platform_error("encode set-of-marks screenshot", error))?;
    Ok(annotated.into_inner())
}

pub(super) struct WindowPixels {
    pub(super) started_at: Instant,
    pub(super) captured_at_ms: u64,
    pub(super) snapshot: WindowSnapshot,
    pub(super) image: RgbaImage,
    pub(super) detail: Option<(DetailRegion, Vec<u8>)>,
    pub(super) native_dimensions: (u32, u32),
    pub(super) backend: &'static str,
}

pub(super) fn capture_model_pixels(
    expected: &WindowSnapshot,
    detail_region: Option<DetailRegion>,
) -> Result<WindowPixels, CoreError> {
    let started_at = Instant::now();
    let captured_at_ms = observation_time_ms();
    let _physical_pixels = PhysicalPixels::enter()?;
    let (window, current) = current_window_for_access(expected, true)?;
    if current.minimized {
        return Err(invalid(format!(
            "Window {} is minimized. Focus or restore it before capture.",
            current.id
        )));
    }
    let modal_owner = observed_modal_owner(&current);
    let frame = capture_rgba(window, &current)?;
    let capture_backend = frame.backend;
    let image = frame.image;
    let mut post_capture = current_window_for_access(&current, true)?.1;
    capture::ensure_visible(&post_capture)?;
    if !same_capture_surface(&current, &post_capture) {
        return Err(invalid(
            "Target identity, title, or geometry changed during screenshot capture. Capture again.",
        ));
    }
    post_capture.input_epoch = current.input_epoch;
    post_capture.modal_owner = modal_owner;
    let detail = detail_region
        .map(|region| -> Result<_, CoreError> {
            Ok((region, encode_png(&region.pixels(&image)?)?))
        })
        .transpose()?;
    Ok(WindowPixels {
        started_at,
        captured_at_ms,
        detail,
        snapshot: post_capture,
        // The desktop sampler has already scaled its image. A detail crop
        // may reconstruct a padded window larger than MAX_CAPTURE_EDGE.
        // A second resize here would misalign the original patch guard.
        image: if capture_backend == "desktop_gdi" {
            image
        } else {
            model_pixels(image)
        },
        native_dimensions: frame.native_dimensions,
        backend: capture_backend,
    })
}
