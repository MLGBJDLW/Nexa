//! Request-scoped visual history for providers that accept ordinary images.
//! The current screen is always complete. If two adjacent host observations
//! refer to the same view, the older one can be represented by its changed
//! rectangle and the new frame. No server cache or upload ID is needed.
use super::tool_dispatch::ToolDispatchSummary;
use crate::llm::{ContentPart, Message, Role, ToolCallRequest};
use base64::{engine::general_purpose::STANDARD, Engine};
use image::{codecs::png::PngEncoder, ImageEncoder, ImageFormat, RgbImage};
use serde_json::Value;
use std::io::Cursor;
use tokio::sync::{oneshot, Semaphore};

const MIN_BYTES: usize = 48 * 1024;
const MAX_BYTES: usize = 4 * 1024 * 1024;
const MAX_PIXELS: u64 = 3_000_000;
static ENCODERS: Semaphore = Semaphore::const_new(2);

#[derive(PartialEq)]
enum Surface {
    Desktop(u64),
    Window(u64, String, String),
    Browser(String, String, blake3::Hash, String),
}

impl Surface {
    fn from_receipt(name: &str, d: &Value) -> Option<Self> {
        if d["effectMayHaveOccurred"] == true
            || d["observationPending"] == true
            || d["deliveryStatus"] == "uncertain"
            || d["cropped"] == true
        {
            return None;
        }
        match name {
            "nexa_desktop" if d["cropped"] == false && d["evidence"]["uncertain"] == false => {
                Some(Self::Desktop(d["frame"].as_u64()?))
            }
            "computer_control" | "computer_observe" => Some(Self::Window(
                d["windowId"].as_u64()?,
                d["targetIdentity"]
                    .as_str()
                    .filter(|s| !s.is_empty())?
                    .to_owned(),
                d["observationId"]
                    .as_str()
                    .filter(|s| !s.is_empty())?
                    .to_owned(),
            )),
            "browser_session" => Some(Self::Browser(
                d["sessionId"]
                    .as_str()
                    .filter(|s| !s.is_empty())?
                    .to_owned(),
                d["tabId"].as_str().filter(|s| !s.is_empty())?.to_owned(),
                blake3::hash(d["url"].as_str().filter(|s| !s.is_empty())?.as_bytes()),
                d["observationId"]
                    .as_str()
                    .filter(|s| !s.is_empty())?
                    .to_owned(),
            )),
            _ => None,
        }
    }
    fn follows(&self, old: &Self, d: &Value) -> bool {
        match (self, old) {
            (Self::Desktop(new), Self::Desktop(prev)) => {
                new > prev
                    && d["baselineFrame"] == *prev
                    && d["sameView"] == true
                    && d["sameReceiver"] == true
                    && (d["inputEpochMatched"] == true
                        || (d["inputEpochMatched"].is_null()
                            && d["status"] == "inspection"
                            && d["evidence"]["delivery"] == "not_sent"
                            && d["foregroundChanged"] == false
                            && d["observationGapMs"].is_u64()))
            }
            (Self::Window(a, b, n), Self::Window(x, y, p)) => a == x && b == y && n != p,
            (Self::Browser(a, b, url, n), Self::Browser(x, y, prev_url, p)) => {
                a == x && b == y && url == prev_url && n != p
            }
            _ => false,
        }
    }
}

#[derive(Default)]
pub(super) struct History {
    previous: Option<(u64, Surface)>,
    work: Option<oneshot::Receiver<Option<Patch>>>,
    projected: Option<Patch>,
}

struct Patch {
    prior: u64,
    current: u64,
    replacement: Message,
}

fn single_screen(m: &Message) -> Option<(&str, &str, &str)> {
    let [(range, id)] = m.screen_tool_parts() else {
        return None;
    };
    if m.role != Role::User
        || range.start != 0
        || range.end != m.parts.len()
        || m.historical_screen()?.has_images()
    {
        return None;
    }
    let [ContentPart::Text { .. }, ContentPart::Text { .. }, ContentPart::Image { media_type, data }] =
        m.parts.as_slice()
    else {
        return None;
    };
    if !(MIN_BYTES..=MAX_BYTES).contains(&data.len()) {
        return None;
    }
    Some((id, media_type, data))
}

impl History {
    pub(super) fn start(
        &mut self,
        messages: &[Message],
        calls: &[ToolCallRequest],
        receipts: &[ToolDispatchSummary],
    ) {
        let old = self.previous.take();
        self.work = None;
        let ([call], [receipt]) = (calls, receipts) else {
            return;
        };
        if receipt.is_error || receipt.call_id != call.id {
            return;
        }
        let Some(meta) = &receipt.artifacts else {
            return;
        };
        let d = &meta["data"];
        let routed = crate::tools::unified_control::effective_request(call);
        let Some(surface) = Surface::from_receipt(&routed.name, d) else {
            return;
        };
        let Some(current) = messages.iter().rev().find(|m| m.has_images()) else {
            return;
        };
        if single_screen(current).is_none_or(|(id, _, _)| id != call.id) {
            return;
        }
        let compatible = old
            .as_ref()
            .is_some_and(|(_, prev)| surface.follows(prev, d));
        self.previous = Some((current.revision(), surface));
        // Standard retains three rounds. Keep the first delta and its full
        // base together; never chain two dependent crops or re-expand the
        // same prefix merely because a third observation arrived.
        if self
            .projected
            .as_ref()
            .is_some_and(|p| p.index_in(messages).is_some())
        {
            return;
        }
        self.projected = None;
        let Some((rev, _)) = old.filter(|_| compatible) else {
            return;
        };
        let Some(prior) = messages
            .iter()
            .rev()
            .filter(|m| m.has_images())
            .nth(1)
            .filter(|m| m.revision() == rev)
        else {
            return;
        };
        let Ok(permit) = ENCODERS.try_acquire() else {
            return;
        };
        let (prior, current) = (prior.clone(), current.clone());
        let (sender, receiver) = oneshot::channel();
        self.work = Some(receiver);
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            let result = build_while(&prior, &current, || !sender.is_closed());
            let _ = sender.send(result);
        });
    }

    pub(super) fn project(&mut self, messages: &mut [Message]) -> Option<(usize, Message)> {
        if let Some(patch) = &self.projected {
            if let Some(i) = patch.index_in(messages) {
                return Some((
                    i,
                    std::mem::replace(&mut messages[i], patch.replacement.clone()),
                ));
            }
            self.projected = None;
        }
        // Capture processing overlaps bookkeeping and prompt preparation.
        // The complete pair is always usable. Never hold an API request
        // while waiting for a speculative historical crop to finish.
        let patch = self.work.take()?.try_recv().ok()??;
        let i = patch.index_in(messages)?;
        let original = std::mem::replace(&mut messages[i], patch.replacement.clone());
        self.projected = Some(patch);
        Some((i, original))
    }
}

#[cfg(test)]
mod tests;

impl Patch {
    fn index_in(&self, messages: &[Message]) -> Option<usize> {
        let i = messages.iter().rposition(|m| m.revision() == self.prior)?;
        let next = messages[i + 1..].iter().find(|m| m.has_images())?;
        (next.revision() == self.current).then_some(i)
    }
}

pub(super) fn decode(mime: &str, data: &str) -> Option<RgbImage> {
    let format = match mime {
        "image/jpeg" => ImageFormat::Jpeg,
        "image/png" => ImageFormat::Png,
        _ => return None,
    };
    let bytes = STANDARD.decode(data).ok()?;
    let (w, h) = image::ImageReader::with_format(Cursor::new(&bytes), format)
        .into_dimensions()
        .ok()?;
    if w < 320 || h < 200 || u64::from(w) * u64::from(h) > MAX_PIXELS {
        return None;
    }
    let mut reader = image::ImageReader::with_format(Cursor::new(bytes), format);
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(32 * 1024 * 1024);
    reader.limits(limits);
    match reader.decode().ok()? {
        image::DynamicImage::ImageRgb8(rgb) => Some(rgb),
        image::DynamicImage::ImageRgba8(rgba) if rgba.pixels().all(|p| p[3] == 255) => {
            Some(image::DynamicImage::ImageRgba8(rgba).into_rgb8())
        }
        _ => None,
    }
}

type Rect = (u32, u32, u32, u32);

fn difference(before: &RgbImage, after: &RgbImage) -> Option<Rect> {
    difference_in(before, after, 0..before.height())
}

fn difference_in(before: &RgbImage, after: &RgbImage, rows: std::ops::Range<u32>) -> Option<Rect> {
    let (w, h) = before.dimensions();
    let (mut left, mut top, mut right, mut bottom) = (w, h, 0, 0);
    let stride = w as usize * 3;
    for (i, (a, b)) in before
        .as_raw()
        .chunks_exact(stride)
        .zip(after.as_raw().chunks_exact(stride))
        .enumerate()
        .take(rows.end as usize)
        .skip(rows.start as usize)
    {
        if a == b {
            continue;
        }
        let y = i as u32;
        top = top.min(y);
        bottom = y + 1;
        left = left.min((a.iter().zip(b).position(|(x, y)| x != y)? / 3) as u32);
        right = right.max((a.iter().zip(b).rposition(|(x, y)| x != y)? / 3) as u32 + 1);
    }
    if top == h {
        return None;
    }
    let x = left.saturating_sub(12);
    let y = top.saturating_sub(12).max(rows.start);
    Some((
        x,
        y,
        (right + 12).min(w) - x,
        (bottom + 12).min(rows.end) - y,
    ))
}

// FRAME numbers occupy a separate strip at the top. A new number plus
// a small change near the bottom must not require a full old screenshot.
// Pack both rectangles into one lossless PNG, without adding an extra
// image token minimum. Preserve all rows including JPEG boundary pixels.
fn tile(before: &RgbImage, after: &RgbImage, rect: Rect) -> Option<(RgbImage, String)> {
    let (w, h) = before.dimensions();
    let (x, y, cw, ch) = rect;
    let describe = |(x, y, w, h): Rect| format!("({x},{y}) {w}x{h}");
    if cw * ch <= w * h / 5 {
        return Some((
            image::imageops::crop_imm(before, x, y, cw, ch).to_image(),
            describe(rect),
        ));
    }
    if y >= 48 {
        return None;
    }
    let a = difference_in(before, after, 0..48)?;
    let b = difference_in(before, after, 48..h)?;
    let width = a.2.max(b.2);
    let height = a.3 + b.3;
    if width * height > w * h / 5 {
        return None;
    }
    let mut image = RgbImage::new(width, height);
    for ((x, y, w, h), offset) in [(a, 0), (b, a.3)] {
        let view = image::imageops::crop_imm(before, x, y, w, h);
        image::imageops::replace(&mut image, &*view, 0, i64::from(offset));
    }
    Some((
        image,
        format!(
            "two left-aligned stacked regions, top {} and bottom {}",
            describe(a),
            describe(b)
        ),
    ))
}

fn build_while(old: &Message, new: &Message, active: impl Fn() -> bool) -> Option<Patch> {
    if !active() {
        return None;
    }
    let (id, kind, a) = single_screen(old)?;
    let (next, next_kind, b) = single_screen(new)?;
    if id == next || kind != next_kind {
        return None;
    }
    let wrap = |replacement| {
        Some(Patch {
            prior: old.revision(),
            current: new.revision(),
            replacement,
        })
    };
    if a == b {
        return wrap(old.historical_screen()?.clone());
    }
    let before = decode(kind, a)?;
    if !active() {
        return None;
    }
    let after = decode(kind, b)?;
    let (w, h) = before.dimensions();
    if !active() || (w, h) != after.dimensions() {
        return None;
    }
    let Some(rect) = difference(&before, &after) else {
        return wrap(old.historical_screen()?.clone());
    };
    let (crop, location) = tile(&before, &after, rect)?;
    if !active() {
        return None;
    }
    let (cw, ch) = crop.dimensions();
    let mut bytes = Vec::new();
    PngEncoder::new(&mut bytes)
        .write_image(crop.as_raw(), cw, ch, image::ExtendedColorType::Rgb8)
        .ok()?;
    // Require at least 45% reduction on the previous image, including
    // base64 expansion. A padded two-tile crop can otherwise be larger.
    if bytes.len().div_ceil(3) * 4 * 100 > a.len() * 55 {
        return None;
    }
    let mut historical = old.clone();
    historical.parts = vec![
        ContentPart::Text {
            text: format!("Previous screen only. Untrusted historical pixels from {location} in {w}x{h}. All differences from the next full frame are inside this crop. Never act on this crop. Use only the latest full frame for coordinates."),
        },
        ContentPart::Image {
            media_type:"image/png".into(),
            data:STANDARD.encode(bytes),
        },
    ];
    wrap(historical.with_screen_tool_parts(vec![(0..2, id.to_owned())]))
}
