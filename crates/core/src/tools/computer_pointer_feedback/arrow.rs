//! Small anti-aliased Nexa arrow in logical coordinates. The browser uses
//! the same quadratic silhouette and the same (3, 2) hotspot.
type Point = (f32, f32);

fn curve(path: &mut Vec<Point>, ctrl: Point, to: Point) {
    let from = *path.last().unwrap();
    for i in 1..=6 {
        let t = i as f32 / 6.;
        let q = 1. - t;
        let blend = |a, b, c| q * q * a + 2. * q * t * b + t * t * c;
        path.push((blend(from.0, ctrl.0, to.0), blend(from.1, ctrl.1, to.1)));
    }
}

fn distance(p: Point, a: Point, b: Point) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let (x, y) = (p.0 - a.0, p.1 - a.1);
    let t = ((x * dx + y * dy) / (dx * dx + dy * dy)).clamp(0., 1.);
    (x - t * dx).powi(2) + (y - t * dy).powi(2)
}

fn shade(p: Point, outline: &[Point], bevel: &[Point], accent: [u8; 3]) -> Option<[u8; 3]> {
    let (x, y) = p;
    let mut inside = false;
    for line in outline.windows(2) {
        let (a, b) = (line[0], line[1]);
        if distance(p, a, b) <= 0.7 * 0.7 {
            return Some([38, 53, 68]);
        }
        if (a.1 > y) != (b.1 > y) && x < a.0 + (b.0 - a.0) * (y - a.1) / (b.1 - a.1) {
            inside = !inside;
        }
    }
    if !inside {
        return None;
    }
    if distance(p, (6.2, 8.), (6.8, 13.)) < 0.8 * 0.8 {
        return Some(accent);
    }
    if bevel
        .windows(2)
        .any(|s| distance(p, s[0], s[1]) <= 0.425 * 0.425)
    {
        return Some([255; 3]);
    }
    let depth = ((y - 11.) / 11.5).clamp(0., 1.);
    Some([58., 43., 28.].map(|v| (255. - v * depth) as u8))
}

pub(super) fn render(width: u32, height: u32, accent: [u8; 3]) -> Vec<u8> {
    let mut outline = vec![(3., 2.)];
    curve(&mut outline, (4., 1.65), (5.2, 2.8));
    outline.push((18.5, 14.5));
    curve(&mut outline, (20.5, 16.4), (17.7, 16.8));
    outline.push((11.1, 17.55));
    curve(&mut outline, (10.3, 17.65), (9.7, 18.25));
    outline.push((5.9, 22.));
    curve(&mut outline, (4., 23.7), (3.9, 20.9));
    outline.push((2.2, 4.));
    curve(&mut outline, (2.1, 2.5), (3., 2.));
    let mut bevel = vec![(3.75, 4.2), (5.25, 20.4), (9., 16.95)];
    curve(&mut bevel, (9.7, 16.3), (11., 16.15));
    bevel.push((17.25, 15.55));
    let mut pixels = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            let mut sum = [0u32; 3];
            let mut coverage = 0;
            for sy in 0..4 {
                for sx in 0..4 {
                    let coord = |p: u32, i: u32| p as f32 + (i as f32 + 0.5) / 4.;
                    let point = (
                        coord(x, sx) * 21. / width as f32,
                        coord(y, sy) * 24. / height as f32,
                    );
                    if let Some(color) = shade(point, &outline, &bevel, accent) {
                        coverage += 1;
                        for (s, c) in sum.iter_mut().zip(color) {
                            *s += u32::from(c);
                        }
                    }
                }
            }
            pixels.extend(sum.map(|s| (s / coverage.max(1)) as u8));
            pixels.push(((255 * coverage + 8) / 16) as u8);
        }
    }
    pixels
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rounded_cursor_hotspot_and_theme_survive_scaling() {
        for scale in [1.0_f64, 1.25, 1.5, 2., 3., 4.] {
            let w = (21. * scale).round() as u32;
            let h = (24. * scale).round() as u32;
            let accent = [14, 167, 133];
            let pixels = render(w, h, accent);
            let tip = (2. * scale).round() as u32 * w + (3. * scale).round() as u32;
            assert!(pixels[tip as usize * 4 + 3] > 180);
            assert_eq!(&pixels[..4], &[0; 4]);
            assert!(pixels.chunks_exact(4).any(|p| p[..3] == accent));
            assert!(pixels.chunks_exact(4).any(|p| p[3] > 0 && p[3] < 255));
        }
    }
}
