use super::{CapturedWindow, DetailRegion, ElementBounds};
use crate::error::CoreError;
use crate::ocr::{OcrConfig, OcrTextRegion};
use serde_json::{json, Value};

/// Use the same installed model as document OCR. Screen pixels remain in memory.
pub(super) fn recognize(
    capture: &CapturedWindow,
    config: Result<OcrConfig, CoreError>,
    limit: usize,
) -> Value {
    static SLOT: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let Ok(mut config) = config else {
        return json!({"status":"configurationUnavailable"});
    };
    if !config.enabled || !crate::ocr::check_ocr_models_exist(&config) {
        return json!({"status":"unavailable","reason":"Enable local OCR and install its models in Settings."});
    }
    let Ok(_slot) = SLOT.try_lock() else {
        return json!({"status":"busy"});
    };
    config.llm_fallback_enabled = false;
    let (bytes, crop) = capture
        .detail
        .as_ref()
        .map_or((capture.png.as_slice(), None), |(crop, bytes)| {
            (bytes.as_slice(), Some(*crop))
        });
    let result = match crate::ocr::extract_text_from_image(bytes, "image/png", &config, None) {
        Ok(result) => result,
        Err(_) => return json!({"status":"recognitionFailed"}),
    };
    let scale = (
        capture.image_width as f32 / capture.native_image_width as f32,
        capture.image_height as f32 / capture.native_image_height as f32,
    );
    let mut regions = Vec::new();
    let mut truncated = false;
    for region in result.regions {
        if !region.confidence.is_finite()
            || region.confidence < config.confidence_threshold
            || region.text.trim().is_empty()
        {
            continue;
        }
        let Some(bounds) = overview_bounds(
            &region,
            crop,
            scale,
            (capture.image_width, capture.image_height),
        ) else {
            continue;
        };
        if capture
            .elements
            .iter()
            .any(|e| e.password && e.menu_image.is_none() && intersects(&e.bounds, &bounds))
        {
            continue;
        }
        if regions.len() == limit {
            truncated = true;
            break;
        }
        regions.push(json!({"text":region.text.chars().take(256).collect::<String>(), "bounds":bounds, "confidence":region.confidence}));
    }
    json!({"status":"ready","coordinateSpace":super::CAPTURED_IMAGE_COORDINATE_SPACE,"regions":regions,"truncated":truncated})
}

fn overview_bounds(
    region: &OcrTextRegion,
    crop: Option<DetailRegion>,
    scale: (f32, f32),
    size: (u32, u32),
) -> Option<ElementBounds> {
    let [mut x, mut y, mut w, mut h] = region.bbox;
    if !region.bbox.iter().all(|n| n.is_finite()) || w <= 0.0 || h <= 0.0 {
        return None;
    }
    if let Some(crop) = crop {
        x = (x + crop.x as f32) * scale.0;
        y = (y + crop.y as f32) * scale.1;
        w *= scale.0;
        h *= scale.1;
    }
    let left = x.floor().clamp(0.0, size.0 as f32) as i32;
    let top = y.floor().clamp(0.0, size.1 as f32) as i32;
    let right = (x + w).ceil().clamp(0.0, size.0 as f32) as i32;
    let bottom = (y + h).ceil().clamp(0.0, size.1 as f32) as i32;
    (right > left && bottom > top).then_some(ElementBounds {
        x: left,
        y: top,
        width: (right - left) as u32,
        height: (bottom - top) as u32,
    })
}

fn intersects(a: &ElementBounds, b: &ElementBounds) -> bool {
    a.x < b.x.saturating_add_unsigned(b.width)
        && b.x < a.x.saturating_add_unsigned(a.width)
        && a.y < b.y.saturating_add_unsigned(b.height)
        && b.y < a.y.saturating_add_unsigned(a.height)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_crop_text_maps_to_overview_pixels_and_overlaps_protected_fields() {
        let region = OcrTextRegion {
            text: "Save".into(),
            confidence: 0.91,
            bbox: [10.0, 5.0, 20.0, 10.0],
        };
        let crop = DetailRegion {
            x: 100,
            y: 50,
            width: 80,
            height: 40,
        };
        let bounds = overview_bounds(&region, Some(crop), (0.5, 0.5), (640, 360)).unwrap();
        assert_eq!(
            (bounds.x, bounds.y, bounds.width, bounds.height),
            (55, 27, 10, 6)
        );
        assert!(intersects(
            &bounds,
            &ElementBounds {
                x: 64,
                y: 32,
                width: 4,
                height: 4
            }
        ));
        assert!(!intersects(
            &bounds,
            &ElementBounds {
                x: 65,
                y: 27,
                width: 4,
                height: 4
            }
        ));
    }
}
