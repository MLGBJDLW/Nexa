//! Test-only locator for two opt-in public page trials. Input is a decoded
//! model JPEG without its number strip. No runtime code imports this module.
use image::RgbaImage;

#[derive(Clone, Copy)]
struct Edge {
    left: usize,
    right: usize,
    row: usize,
}

#[derive(Clone, Copy)]
struct Field {
    x: usize,
    y: usize,
    width: usize,
    height: usize,
}

#[inline]
fn contrast(a: &[u8], b: &[u8]) -> u8 {
    a[0].abs_diff(b[0])
        .max(a[1].abs_diff(b[1]))
        .max(a[2].abs_diff(b[2]))
}

impl Field {
    // A long horizontal line alone can be a separator. Require both ends of
    // an enclosed control, including ends extending beyond the straight run
    // at rounded corners, and a mostly quiet text entry region.
    fn enclosed(self, pixels: &RgbaImage) -> bool {
        let Self {
            x,
            y,
            width,
            height,
        } = self;
        let half = width / 2;
        if x <= half || x + half >= pixels.width() as usize - 1 {
            return false;
        }
        let pixel = |x: usize, y: usize| {
            let offset = (y * pixels.width() as usize + x) * 4;
            &pixels.as_raw()[offset..offset + 4]
        };
        let left = x - half;
        let right = x + half;
        let flank = |end: usize| {
            let first = end.saturating_sub(height).max(2);
            let last = (end + height).min(pixels.width() as usize - 1);
            [y - height / 7, y, y + height / 7]
                .iter()
                .filter(|&&row| {
                    (first..=last).any(|i| contrast(pixel(i - 2, row), pixel(i, row)) >= 4)
                })
                .count()
                >= 2
        };
        if !flank(left) || !flank(right) {
            return false;
        }
        // Text and icons can cross individual samples. Estimate background
        // from evenly spaced interior probes, allowing antialiasing.
        let mut base = pixel(x, y);
        let mut votes = 0i32;
        let samples = [y - height / 5, y, y + height / 5]
            .into_iter()
            .flat_map(|row| (3..=29).map(move |i| pixel(left + i * width / 32, row)));
        for p in samples.clone() {
            if votes == 0 {
                base = p;
            }
            votes += if contrast(base, p) <= 10 { 1 } else { -1 };
        }
        if base[3] < 250 || base[..3].iter().max().unwrap() - base[..3].iter().min().unwrap() > 52 {
            return false;
        }
        samples
            .filter(|p| p[3] >= 250 && contrast(base, p) <= 12)
            .count()
            >= 55
            && [y - height / 5, y, y + height / 5]
                .iter()
                .any(|&row| contrast(base, pixel(x, row)) <= 12)
    }
}

/// Look for a long, thin field in page content. A hint can choose between
/// distinct controls only when it lies inside exactly one of them. Invalid,
/// hidden, cropped or ambiguous geometry yields no proposal.
pub(super) fn locate(pixels: &RgbaImage, hint: Option<(u32, u32)>) -> Option<(u32, u32)> {
    let (w, h) = pixels.dimensions();
    if w < 200 || h < 120 || w > 4096 || h > 4096 || hint.is_some_and(|(x, y)| x >= w || y >= h) {
        return None;
    }
    let (w, h) = (w as usize, h as usize);
    let min_width = (w / 7).max(96);
    let max_height = (h / 6).min(120);
    let mut edges: Vec<Edge> = Vec::new();
    let mut boxes: Vec<Field> = Vec::new();
    // Work from raw screen samples. The single pass checks a two-pixel
    // baseline to retain faint shadows and scaled one-pixel outlines.
    for y in h / 7..h - h / 18 {
        let row = |j: usize| &pixels.as_raw()[j * w * 4..(j + 1) * w * 4];
        let (a, b) = (row(y - 1), row(y + 1));
        let mut start = 0;
        for x in (0..w).step_by(2) {
            if contrast(&a[x * 4..], &b[x * 4..]) >= 3 {
                continue;
            }
            let width = x - start;
            let left = start;
            start = x + 2;
            if width < min_width || width > w * 4 / 5 || left < 3 || x + 3 >= w {
                continue;
            }
            let current = Edge {
                left,
                right: x,
                row: y,
            };
            for top in edges.iter().rev().take_while(|e| y - e.row <= max_height) {
                let height = y - top.row;
                if height < 12
                    || width < height * 5
                    || width > height * 22
                    || top.left.abs_diff(left) > height / 2
                    || top.right.abs_diff(x) > height / 2
                    || (top.left + top.right).abs_diff(left + x) > height / 2
                {
                    continue;
                }
                let field = Field {
                    x: (top.left + top.right + left + x) / 4,
                    y: (top.row + y) / 2,
                    width,
                    height,
                };
                // Never span an intervening border. Stacked controls can
                // have identical widths, leaving a convincing false pair.
                if edges
                    .iter()
                    .rev()
                    .take_while(|e| e.row > top.row + height / 5)
                    .any(|e| {
                        e.row + height / 5 < y
                            && e.left < left + width / 4
                            && e.right > x - width / 4
                    })
                {
                    continue;
                }
                if !field.enclosed(pixels) {
                    continue;
                }
                // Multiple inner/outer/shadow edges belong to a single box.
                if let Some(old) = boxes.iter_mut().find(|b| {
                    b.x.abs_diff(field.x) < height / 2 && b.y.abs_diff(field.y) <= height / 3
                }) {
                    if height > old.height {
                        *old = field;
                    }
                } else {
                    if boxes.len() == 8 {
                        return None;
                    }
                    boxes.push(field);
                }
            }
            // Reject pathological striped or textured scenes at fixed cost.
            if edges.len() == 192 {
                return None;
            }
            edges.push(current);
        }
    }
    let best = match boxes.as_slice() {
        [] => return None,
        [single] => *single,
        _ => {
            let (x, y) = hint?;
            let mut hits = boxes.iter().filter(|b| {
                b.x.abs_diff(x as usize) < b.width / 2 && b.y.abs_diff(y as usize) < b.height / 2
            });
            let only = *hits.next()?;
            if hits.next().is_some() {
                return None;
            }
            only
        }
    };
    if let Some((x, y)) = hint {
        if best.x.abs_diff(x as usize) > best.width / 2 + best.height
            || best.y.abs_diff(y as usize) > 2 * h / 5
        {
            return None;
        }
    }
    Some((best.x as u32, best.y as u32))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{
        imageops::{resize, FilterType},
        Rgba,
    };

    fn shade(l: u8) -> Rgba<u8> {
        Rgba([l, l, l, 255])
    }
    fn pill(image: &mut RgbaImage, left: u32, top: u32, width: u32, height: u32, fill: u8) {
        let radius = height / 2;
        for y in 0..height {
            let dy = radius.abs_diff(y);
            let inset = radius - ((radius * radius - dy * dy) as f32).sqrt().round() as u32;
            for x in inset..width - inset {
                image.put_pixel(left + x, top + y, shade(fill));
            }
        }
    }
    fn near(point: Option<(u32, u32)>, x: u32, y: u32) {
        let (actual_x, actual_y) = point.expect("Expected a visible field");
        assert!(
            actual_x.abs_diff(x) <= 3 && actual_y.abs_diff(y) <= 3,
            "expected ({x},{y}), found ({actual_x},{actual_y})"
        );
    }

    #[test]
    fn faint_shadow_and_icons_survive_downsampling_and_a_bad_initial_guess() {
        let mut image = RgbaImage::from_pixel(1280, 720, shade(255));
        pill(&mut image, 80, 42, 920, 36, 235); // omnibox
        pill(&mut image, 1002, 147, 155, 22, 231); // history filter
        pill(&mut image, 325, 250, 630, 54, 250);
        pill(&mut image, 327, 253, 626, 52, 244);
        pill(&mut image, 328, 252, 624, 49, 255);
        pill(&mut image, 346, 266, 21, 21, 80);
        pill(&mut image, 880, 266, 20, 20, 60);
        for x in (390..552).step_by(8) {
            for y in 269..282 {
                image.put_pixel(x, y, shade(94));
            }
        }
        near(locate(&image, Some((500, 380))), 640, 276);
        let scaled = resize(&image, 640, 360, FilterType::Triangle);
        near(locate(&scaled, None), 320, 138);
    }

    #[test]
    fn small_dark_field_and_flat_rectangular_box_can_be_off_center() {
        let mut image = RgbaImage::from_pixel(1280, 720, shade(25));
        pill(&mut image, 526, 480, 300, 22, 65);
        near(locate(&image, Some((655, 253))), 676, 491);
        assert_eq!(locate(&image, Some((10, 490))), None);
        let mut flat = RgbaImage::from_pixel(1080, 620, shade(235));
        for y in 270..306 {
            for x in 150..560 {
                flat.put_pixel(x, y, shade(255));
            }
        }
        near(locate(&flat, None), 355, 288);
    }

    #[test]
    fn two_visible_fields_need_a_unique_hint_and_headers_are_ignored() {
        let mut image = RgbaImage::from_pixel(1000, 640, shade(248));
        assert_eq!(locate(&image, None), None);
        pill(&mut image, 96, 36, 676, 41, 220);
        assert_eq!(locate(&image, Some((405, 55))), None);
        pill(&mut image, 230, 220, 445, 42, 210);
        pill(&mut image, 230, 280, 445, 42, 210);
        assert_eq!(locate(&image, None), None);
        assert_eq!(locate(&image, Some((425, 272))), None);
        near(locate(&image, Some((425, 307))), 452, 301);
    }

    #[test]
    fn no_target_for_separators_solid_buttons_or_obscured_centers() {
        let mut image = RgbaImage::from_pixel(940, 600, shade(255));
        for x in 200..740 {
            for y in [224, 270] {
                image.put_pixel(x, y, shade(211));
            }
        }
        assert_eq!(locate(&image, None), None);
        for y in 224..271 {
            for x in 200..740 {
                image.put_pixel(x, y, Rgba([16, 89, 230, 255]));
            }
        }
        assert_eq!(locate(&image, None), None);
        pill(&mut image, 200, 224, 540, 46, 235);
        for x in 438..502 {
            for y in 195..304 {
                image.put_pixel(x, y, shade(45));
            }
        }
        assert_eq!(locate(&image, Some((470, 245))), None);
    }
}
