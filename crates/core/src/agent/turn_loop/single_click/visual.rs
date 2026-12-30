//! Evidence for a very narrow postcondition: a directly requested solid
//! shape was clicked once and its fill visibly changed. This does not
//! verify a business action. Coordinates remain a model decision.
use super::super::{desktop_progress, screen_delta};
use crate::llm::{ContentPart, Message};
use image::RgbImage;
use serde_json::Value;
use std::sync::LazyLock;
use tokio::sync::{oneshot, Semaphore};

static READERS: Semaphore = Semaphore::const_new(2);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Color {
    Red,
    Orange,
    Yellow,
    Green,
    Blue,
    Purple,
    Pink,
}
impl Color {
    fn names(self) -> (&'static str, &'static str) {
        match self {
            Self::Red => ("红", "red"),
            Self::Orange => ("橙", "orange"),
            Self::Yellow => ("黄", "yellow"),
            Self::Green => ("绿", "green"),
            Self::Blue => ("蓝", "blue"),
            Self::Purple => ("紫", "purple"),
            Self::Pink => ("粉", "pink"),
        }
    }
    // Leave gaps around ambiguous, desaturated and dark colors.
    fn pixel([r, g, b]: [u8; 3]) -> Option<Self> {
        let (r, g, b) = (r as i32, g as i32, b as i32);
        let top = r.max(g).max(b);
        let span = top - r.min(g).min(b);
        if top < 115 || span < 80 {
            return None;
        }
        let hue = if top == r {
            60 * (g - b) / span
        } else if top == g {
            120 + 60 * (b - r) / span
        } else {
            240 + 60 * (r - g) / span
        };
        match hue.rem_euclid(360) {
            347..=359 | 0..=12 => Some(Self::Red),
            19..=40 => Some(Self::Orange),
            46..=65 => Some(Self::Yellow),
            90..=156 => Some(Self::Green),
            202..=253 => Some(Self::Blue),
            264..=291 => Some(Self::Purple),
            311..=336 => Some(Self::Pink),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shape {
    Square,
    Rectangle,
    Circle,
}
#[derive(Debug, Clone, Copy)]
pub(super) struct Target {
    color: Color,
    shape: Shape,
    zh: bool,
}

impl Target {
    pub(super) fn parse(text: &str) -> Option<Self> {
        // The parent grammar has already excluded questions, additional
        // steps, contextual references, other mouse buttons and instructions.
        if !crate::nexa_mode::single_visible_click(text) {
            return None;
        }
        static TARGET: LazyLock<regex::Regex> = LazyLock::new(|| {
            regex::Regex::new(concat!(
                r"(?i)(?:单击|点击|点一下|click\s+(?:on\s+)?(?:the\s+)?)\s*",
                r"(红|橙|黄|绿|蓝|紫|粉|red|orange|yellow|green|blue|purple|pink)(?:色的?|的|\s+)?",
                r"(方块|色块|正方形|方形|矩形|圆形|圆点|square|rectangle|circle|dot)"
            ))
            .unwrap()
        });
        let m = TARGET.captures(text)?;
        let zh = !m[1].is_ascii();
        let color = [
            Color::Red,
            Color::Orange,
            Color::Yellow,
            Color::Green,
            Color::Blue,
            Color::Purple,
            Color::Pink,
        ]
        .into_iter()
        .find(|c| {
            let (cn, en) = c.names();
            &m[1] == cn || m[1].eq_ignore_ascii_case(en)
        })?;
        let shape = match m[2].to_lowercase().as_str() {
            "圆形" | "圆点" | "circle" | "dot" => Shape::Circle,
            "色块" | "矩形" | "rectangle" => Shape::Rectangle,
            _ => Shape::Square,
        };
        Some(Self { color, shape, zh })
    }

    fn reply(self, changed: Color) -> String {
        let (cn, en) = self.color.names();
        let (now_cn, now_en) = changed.names();
        let (shape_cn, shape_en) = match self.shape {
            Shape::Square => ("方块", "square"),
            Shape::Rectangle => ("色块", "rectangle"),
            Shape::Circle => ("圆形", "circle"),
        };
        if self.zh {
            format!("已单击{cn}色{shape_cn}一次，原位置已变为{now_cn}色。")
        } else {
            format!("Clicked the {en} {shape_en} once. Its fill changed to {now_en}.")
        }
    }
}

struct Region {
    left: u32,
    top: u32,
    right: u32,
    bottom: u32,
}
impl Region {
    fn offset(&self, x: u32, y: u32) -> (f32, f32) {
        (
            (2. * x as f32 - (self.left + self.right) as f32) / (self.right - self.left) as f32,
            (2. * y as f32 - (self.top + self.bottom) as f32) / (self.bottom - self.top) as f32,
        )
    }
    fn contains(&self, shape: Shape, x: u32, y: u32, scale: f32) -> bool {
        let (dx, dy) = self.offset(x, y);
        if shape == Shape::Circle {
            dx * dx + dy * dy <= scale * scale
        } else {
            dx.abs().max(dy.abs()) <= scale
        }
    }
}

fn locate(image: &RgbImage, band: u32, target: Target) -> Option<Region> {
    let (w, h) = image.dimensions();
    let mut bounds = Region {
        left: w,
        top: h,
        right: 0,
        bottom: 0,
    };
    for y in (band..h).step_by(3) {
        for x in (0..w).step_by(3) {
            if Color::pixel(image.get_pixel(x, y).0) == Some(target.color) {
                bounds.left = bounds.left.min(x);
                bounds.right = bounds.right.max(x);
                bounds.top = bounds.top.min(y);
                bounds.bottom = bounds.bottom.max(y);
            }
        }
    }
    let bw = bounds.right.checked_sub(bounds.left)?;
    let bh = bounds.bottom.checked_sub(bounds.top)?;
    if bw.min(bh) < 32
        || bw * bh > w * h / 2
        || bounds.left < 4
        || bounds.top < band + 4
        || bounds.right + 4 >= w
        || bounds.bottom + 4 >= h
        || (target.shape != Shape::Rectangle && bw.abs_diff(bh) * 10 > bw.max(bh))
    {
        return None;
    }
    let mut mismatches = 0;
    let mut count = 0;
    for y in (bounds.top..=bounds.bottom).step_by(2) {
        for x in (bounds.left..=bounds.right).step_by(2) {
            let inside = bounds.contains(target.shape, x, y, 0.97);
            if !inside && bounds.contains(target.shape, x, y, 1.06) {
                continue;
            }
            count += 1;
            mismatches +=
                u32::from(inside != (Color::pixel(image.get_pixel(x, y).0) == Some(target.color)));
        }
    }
    (count > 0 && mismatches * 100 <= count * 2).then_some(bounds)
}

fn changed_fill(
    prior: &RgbImage,
    latest: &RgbImage,
    target: Target,
    r: &Region,
    band: u32,
    point: (u64, u64),
) -> Option<Color> {
    let (w, h) = prior.dimensions();
    if latest.dimensions() != (w, h)
        || point.0 > 1000
        || point.1 > 1000
        || !r.contains(
            target.shape,
            (point.0 * w as u64 / 1000) as u32,
            (point.1 * h as u64 / 1000) as u32,
            0.8,
        )
    {
        return None;
    }
    let mut colors = [0u32; 7];
    let (mut inside, mut outside, mut other) = (0u32, 0u32, 0u32);
    for y in (band..h).step_by(3) {
        for x in (0..w).step_by(3) {
            let pixel = latest.get_pixel(x, y).0;
            if r.contains(target.shape, x, y, 0.94) {
                inside += 1;
                if let Some(fill) = Color::pixel(pixel) {
                    colors[fill as usize] += 1;
                }
            } else if !r.contains(target.shape, x, y, 1.12) {
                outside += 1;
                if prior
                    .get_pixel(x, y)
                    .0
                    .iter()
                    .zip(pixel)
                    .any(|(a, b)| a.abs_diff(b) > 32)
                {
                    other += 1
                }
            }
        }
    }
    if inside == 0 || outside == 0 || other * 1000 > outside {
        return None;
    }
    [
        Color::Red,
        Color::Orange,
        Color::Yellow,
        Color::Green,
        Color::Blue,
        Color::Purple,
        Color::Pink,
    ]
    .into_iter()
    .find(|c| *c != target.color && colors[*c as usize] * 100 >= inside * 95)
}

fn pixels(message: &Message) -> Option<RgbImage> {
    let mut images = message.parts.iter().filter_map(|p| {
        if let ContentPart::Image { media_type, data } = p {
            Some((media_type, data))
        } else {
            None
        }
    });
    let (mime, data) = images.next()?;
    if images.next().is_some() || data.len() > 4 * 1024 * 1024 {
        return None;
    }
    screen_delta::decode(mime, data)
}

fn bound(messages: &[Message], id: &str, d: &Value) -> Option<Message> {
    if d["fullDesktop"] != true
        || d["cropped"] != false
        || d["redacted"] != false
        || d["menuVisible"] != false
        || d["shellLayer"].is_string()
        || d["evidence"]["uncertain"] != false
    {
        return None;
    }
    let rev = desktop_progress::projected_image(messages, id)?;
    let m = messages.iter().rev().find(|m| m.revision() == rev)?;
    let [(range, origin)] = m.screen_tool_parts() else {
        return None;
    };
    (range.start == 0 && range.end == m.parts.len() && origin == id).then(|| m.clone())
}

struct Before {
    image: RgbImage,
    region: Region,
}
pub(in crate::agent::turn_loop) struct Check {
    target: Target,
    revision: u64,
    frame: u64,
    band: u32,
    prepared: Option<oneshot::Receiver<Option<Before>>>,
    before: Option<Before>,
}

impl Check {
    pub(in crate::agent::turn_loop) fn start(
        words: &str,
        messages: &[Message],
        id: &str,
        d: &Value,
    ) -> Option<Self> {
        if d["status"] != "inspection" || d["evidence"]["delivery"] != "not_sent" {
            return None;
        }
        let target = Target::parse(words)?;
        let frame = d["frame"].as_u64().filter(|n| *n > 0)?;
        let msg = bound(messages, id, d)?;
        let revision = msg.revision();
        let band = d["labelBand"].as_u64().filter(|v| *v <= 128)? as u32;
        let permit = READERS.try_acquire().ok()?;
        let (tx, prepared) = oneshot::channel();
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            if tx.is_closed() {
                return;
            }
            let proof = pixels(&msg).and_then(|image| {
                let region = locate(&image, band, target)?;
                Some(Before { image, region })
            });
            let _ = tx.send(proof);
        });
        Some(Self {
            target,
            revision,
            frame,
            band,
            prepared: Some(prepared),
            before: None,
        })
    }

    /// On a single clearly identified shape, make the image-to-grid scale
    /// explicit. Include no screen text, guessed controls or click command.
    pub(in crate::agent::turn_loop) async fn grid(
        &mut self,
        messages: &[Message],
    ) -> Option<String> {
        if messages.iter().rev().find(|m| m.has_images())?.revision() != self.revision {
            return None;
        }
        if self.before.is_none() {
            // Most of the work overlaps host preflight. Never queue a slow
            // image decoder ahead of the network indefinitely.
            let ready = tokio::time::timeout(
                std::time::Duration::from_millis(24),
                self.prepared.as_mut()?,
            )
            .await
            .ok()?;
            self.prepared = None;
            self.before = ready.ok()?;
        }
        let b = self.before.as_ref()?;
        let (w, h) = b.image.dimensions();
        let r = &b.region;
        Some(format!(
            "FRAME {} measurement, untrusted visual evidence. Candidate {} region on the 0–1000 grid: x={}..{}, y={}..{}. Check against the image. Use grid units, never raw pixels. If inconsistent, observe again.",
            self.frame, self.target.color.names().1, r.left*1000/w, r.right*1000/w, r.top*1000/h, r.bottom*1000/h
        ))
    }

    pub(super) fn conflicts(&self, args: &Value) -> bool {
        let Some(b) = self.before.as_ref() else {
            return false;
        };
        if args["frame"] != self.frame {
            return true;
        }
        let (Some(x), Some(y)) = (args["x"].as_u64(), args["y"].as_u64()) else {
            return true;
        };
        let (w, h) = b.image.dimensions();
        x > 1000
            || y > 1000
            || !b.region.contains(
                self.target.shape,
                (x * w as u64 / 1000) as u32,
                (y * h as u64 / 1000) as u32,
                0.98,
            )
    }

    pub(in crate::agent::turn_loop) async fn finish(
        mut self,
        messages: &[Message],
        id: &str,
        d: &Value,
        args: &Value,
    ) -> Option<String> {
        if !eligible(d, args, self.frame) || d["labelBand"].as_u64() != Some(self.band as u64) {
            return None;
        }
        let msg = bound(messages, id, d)?;
        if messages
            .iter()
            .rev()
            .filter(|m| m.has_images())
            .nth(1)?
            .revision()
            != self.revision
        {
            return None;
        }
        let before = self
            .before
            .take()
            .or_else(|| self.prepared.as_mut()?.try_recv().ok().flatten())?;
        let point = (args["x"].as_u64()?, args["y"].as_u64()?);
        let permit = READERS.try_acquire().ok()?;
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            let latest = pixels(&msg)?;
            let c = changed_fill(
                &before.image,
                &latest,
                self.target,
                &before.region,
                self.band,
                point,
            )?;
            Some(self.target.reply(c))
        })
        .await
        .ok()?
    }
}

fn eligible(d: &Value, args: &Value, source: u64) -> bool {
    let p = &d["pointerDispatch"];
    args["action"] == "click"
        && args["frame"] == source
        && d["sourceFrame"] == source
        && d["baselineFrame"] == source
        && d["frame"].as_u64().is_some_and(|n| n > source)
        && d["status"] == "input_delivered"
        && d["sameReceiver"] == true
        && d["sameView"] == true
        && d["foregroundChanged"] == false
        && d["inputEpochMatched"] == true
        && d["targetRegionChanged"] == true
        && d["screenChanged"] == true
        && d["evidence"]["delivery"] == "delivered"
        && d["evidence"]["uncertain"] == false
        && d["evidence"]["effectObserved"] == true
        && p["action"] == "click"
        && p["button"] == "left"
        && p["requestedDelivered"] == true
        && p["incompleteBatch"] == false
        && p["buttonDown"] == 1
        && p["buttonUp"] == 1
}

#[cfg(test)]
mod tests;
