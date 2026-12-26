//! Shared accent and reduced-motion preference for desktop interaction feedback.
use crate::app_settings::ComputerUseMode;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

// Neutral only until the main renderer projects the current CSS theme.
static APPEARANCE: AtomicU32 = AtomicU32::new(0x0080_8080);

pub fn configure(accent: [u8; 3], reduced_motion: bool) {
    APPEARANCE.store(
        u32::from_be_bytes([u8::from(reduced_motion), accent[0], accent[1], accent[2]]),
        Ordering::Release,
    );
}

pub fn accent() -> [u8; 3] {
    let bytes = APPEARANCE.load(Ordering::Acquire).to_be_bytes();
    [bytes[1], bytes[2], bytes[3]]
}

pub fn reduced_motion() -> bool {
    APPEARANCE.load(Ordering::Acquire) >> 24 != 0
}

/// Work in logical pixels for timing and physical pixels for the hotspot.
/// A bounded bend keeps diagonal reaches inside the start/end rectangle.
pub fn pointer_motion_path(
    from: (i32, i32),
    to: (i32, i32),
    scale: f64,
    mode: ComputerUseMode,
) -> (Duration, Vec<(i32, i32)>) {
    let dx = f64::from(to.0) - f64::from(from.0);
    let dy = f64::from(to.1) - f64::from(from.1);
    let span = dx.hypot(dy);
    let scale = scale.max(1.0);
    let distance = span / scale;
    // Tiny corrections stay direct. Longer Fast movements get a few
    // compositor frames so the user can follow a change of target.
    if distance <= 2.0 || (mode.is_fast() && distance <= 12.0) {
        return (Duration::ZERO, vec![to]);
    }
    let millis = if mode.is_fast() {
        (40.0 + (1.0 + distance / 85.0).log2() * 27.0).clamp(45.0, 164.0)
    } else {
        (90.0 + distance.sqrt() * 8.0).clamp(100.0, 360.0)
    } as u64;
    let frames = millis.div_ceil(if mode.is_fast() { 12 } else { 16 });
    let bend = if mode.is_fast() {
        (dx.abs().min(dy.abs()) * 0.10).min(18.0 * scale)
    } else {
        0.0
    };
    let points = (1..=frames)
        .map(|frame| {
            let t = frame as f64 / frames as f64;
            let eased = t * t * (3.0 - 2.0 * t);
            let arc = 4.0 * bend * eased * (1.0 - eased) / span;
            (
                (f64::from(from.0) + dx * eased - dy * arc).round() as i32,
                (f64::from(from.1) + dy * eased + dx * arc).round() as i32,
            )
        })
        .collect();
    (Duration::from_millis(millis), points)
}

pub fn browser_appearance() -> serde_json::Value {
    let [red, green, blue] = accent();
    serde_json::json!({ "accent": format!("rgb({red} {green} {blue})"), "reducedMotion": reduced_motion() })
}
