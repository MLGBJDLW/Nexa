//! Each text desktop camera owns its display-local diagrams. This code has
//! no path to input authorization and never stores a screenshot in a canvas.
use super::*;
use crate::tools::computer_pointer_feedback::annotations::Layer;
use crate::tools::desktop_annotations::Canvas;
use std::collections::BTreeMap;
use std::sync::mpsc;

const EXPIRES: Duration = Duration::from_secs(600);
const UNAVAILABLE: &str =
    "Annotations need a current shared desktop frame on the selected display.";
pub fn annotations_enabled() -> bool {
    !std::env::var("NEXA_DESKTOP_ANNOTATIONS").is_ok_and(|s| {
        matches!(
            s.trim().to_ascii_lowercase().as_str(),
            "0" | "false" | "off"
        )
    })
}

#[derive(Clone)]
struct Plane {
    index: usize,
    bounds: [i32; 4],
    mapping: monitors::DesktopMapping,
    // Keep only mask bits, never source colors or window titles.
    allowed: Arc<Vec<bool>>,
}
impl Plane {
    fn from_frame(frame: &Evidence, requested: Option<usize>) -> Result<Self, &'static str> {
        let m = frame.view;
        let index = match frame.framing {
            Framing::Display(peek) if requested.is_none_or(|i| i == peek.index) => peek.index,
            Framing::Detail(..) | Framing::Aim(..) | Framing::Pointer(..) => {
                // A number is often legible only after zooming in. Project
                // directly from that numbered crop, never from the prior
                // full desktop. Reject ambiguous and cross-display crops.
                let contains = |start: i32, span: i32, origin: i32, size: i32| {
                    start >= origin
                        && i64::from(start) + i64::from(span) <= i64::from(origin) + i64::from(size)
                };
                let mut matches = frame.displays.iter().enumerate().filter(|(i, bounds)| {
                    requested.is_none_or(|r| r == *i)
                        && contains(m.x, m.width, bounds[0], bounds[2])
                        && contains(m.y, m.height, bounds[1], bounds[3])
                });
                let (index, _) = matches.next().ok_or(UNAVAILABLE)?;
                if matches.next().is_some() {
                    return Err(UNAVAILABLE);
                }
                index
            }
            Framing::Full if frame.displays.len() == 1 => requested.unwrap_or(0),
            Framing::Full => requested
                .ok_or("Choose display_index from this frame or look at a single display first.")?,
            _ => return Err(UNAVAILABLE),
        };
        let bounds = *frame.displays.get(index).ok_or(UNAVAILABLE)?;
        let [x, y, w, h] = bounds;
        if w <= 0
            || h <= 0
            || m.width <= 1
            || m.height <= 1
            || m.image_width <= 1
            || m.image_height <= 1
            || frame.pixels.dimensions() != (m.image_width as u32, m.image_height as u32)
            || x.checked_add(w).is_none()
            || y.checked_add(h).is_none()
        {
            return Err(UNAVAILABLE);
        }
        let allowed = frame.pixels.pixels().map(|p| p[3] == 255).collect();
        Ok(Self {
            index,
            bounds,
            mapping: frame.capture_mapping(),
            allowed: Arc::new(allowed),
        })
    }
    fn allows(&self, [x, y]: [i32; 2]) -> bool {
        let [left, top, w, h] = self.bounds;
        if !(left..left + w).contains(&x) || !(top..top + h).contains(&y) {
            return false;
        }
        let m = self.mapping.view;
        let col = i64::from(x) - i64::from(m.x);
        let row = i64::from(y) - i64::from(m.y);
        if !(0..i64::from(m.width)).contains(&col) || !(0..i64::from(m.height)).contains(&row) {
            return false;
        }
        let u = col * i64::from(m.image_width) / i64::from(m.width);
        let v = row * i64::from(m.image_height) / i64::from(m.height);
        self.allowed
            .get((v * i64::from(m.image_width) + u) as usize)
            == Some(&true)
    }
    fn project(&self, frame: &Evidence, [x, y]: [i32; 2]) -> Option<[i32; 2]> {
        let mut p = json!({"action":"highlight","frame":frame.number,"x":x,"y":y});
        adapt(&mut p, frame.view.image_height as u32).ok()?;
        let (x, y) = frame.point(&p, "x", "y").ok()?;
        self.allows([x, y]).then_some([x, y])
    }

    // A panel command can arrive long after the original frame. Re-evaluate
    // the current privacy policy against a blank mask, without recapturing,
    // publishing a new frame, or allowing any originally masked location.
    fn narrow_masks(&mut self) -> Result<(), &'static str> {
        let mut windows = platform::fast_surfaces().map_err(|_| UNAVAILABLE)?;
        let m = self.mapping.view;
        let mut mask = RgbaImage::from_pixel(
            m.image_width as u32,
            m.image_height as u32,
            image::Rgba([0, 0, 0, 255]),
        );
        masking::redact(&mut windows, m, &mut mask, platform::fast_private_window);
        if !platform::foreground_matches(&windows) {
            return Err(UNAVAILABLE);
        }
        for (was, now) in Arc::make_mut(&mut self.allowed)
            .iter_mut()
            .zip(mask.pixels())
        {
            *was &= now[3] == 255;
        }
        Ok(())
    }
}

struct Page {
    canvas: Canvas,
    plane: Plane,
    live: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    touched: Instant,
    worker: Option<std::thread::JoinHandle<()>>,
}
impl Drop for Page {
    fn drop(&mut self) {
        self.live.store(false, AtomicOrdering::Release);
        if let Some(worker) = self.worker.take() {
            worker.thread().unpark();
            let _ = worker.join();
        }
    }
}

#[derive(Default)]
pub(super) struct Book(BTreeMap<usize, Page>);
impl Book {
    fn prune(&mut self) {
        self.0.retain(|_, p| {
            annotations_enabled()
                && p.live.load(AtomicOrdering::Acquire)
                && !p.stop.load(AtomicOrdering::Acquire)
                && p.touched.elapsed() < EXPIRES
                && p.plane.mapping.current()
        });
    }
    fn summary(&self) -> Value {
        let displays = self
            .0
            .iter()
            .map(|(index, p)| {
                let ids = p
                    .canvas
                    .shapes()
                    .into_iter()
                    .map(|s| s.id)
                    .collect::<Vec<_>>();
                json!({"index":index,"count":ids.len(),"ids":ids})
            })
            .collect::<Vec<_>>();
        json!({"enabled":annotations_enabled(),"displays":displays})
    }
    fn publish(
        &mut self,
        plane: Plane,
        canvas: Canvas,
        stop: Arc<AtomicBool>,
        cancel: Option<crate::agent::CancellationToken>,
    ) -> Result<(), &'static str> {
        let index = plane.index;
        if self.0.len() >= 8 && !self.0.contains_key(&index) {
            return Err("Close an unused display drawing first.");
        }
        let mut next = Page {
            canvas,
            plane: plane.clone(),
            live: Arc::new(AtomicBool::new(true)),
            stop: stop.clone(),
            touched: Instant::now(),
            worker: None,
        };
        let shapes = next.canvas.shapes();
        let valid = || {
            annotations_enabled()
                && !next.stop.load(AtomicOrdering::Acquire)
                && cancel.as_ref().is_none_or(|t| !t.is_cancelled())
                && next.plane.mapping.current()
        };
        if !valid() {
            return Err(UNAVAILABLE);
        }
        if !shapes.is_empty() {
            let alive = next.live.clone();
            let cancelled = cancel.clone();
            let (ack, rx) = mpsc::sync_channel(0);
            let worker = std::thread::Builder::new()
                .name("nexa-drawing".into())
                .spawn(move || {
                    let _dpi = match platform::PhysicalPixels::enter() {
                        Ok(d) => d,
                        Err(_) => return,
                    };
                    let keep = || {
                        alive.load(AtomicOrdering::Acquire)
                            && !stop.load(AtomicOrdering::Acquire)
                            && annotations_enabled()
                            && plane.mapping.current()
                    };
                    let result = Layer::show(
                        plane.bounds,
                        &shapes,
                        |p| plane.allows(p),
                        || keep() && cancelled.as_ref().is_none_or(|c| !c.is_cancelled()),
                    );
                    let surface = match result {
                        Ok(s) => s,
                        Err(e) => {
                            let _ = ack.send(Err(e));
                            return;
                        }
                    };
                    if ack.send(Ok(())).is_err() {
                        return;
                    }
                    drop(shapes);
                    let shown = Instant::now();
                    while keep() && shown.elapsed() < EXPIRES && surface.visible() {
                        std::thread::park_timeout(Duration::from_millis(160));
                    }
                    alive.store(false, AtomicOrdering::Release);
                })
                .map_err(|_| UNAVAILABLE)?;
            rx.recv_timeout(Duration::from_secs(4))
                .map_err(|_| UNAVAILABLE)??;
            // Join only acknowledged workers. A timed-out render retains
            // no live permit and checks this before presenting a window.
            next.worker = Some(worker);
        }
        if !valid() || !next.live.load(AtomicOrdering::Acquire) {
            return Err(UNAVAILABLE);
        }
        self.0.insert(index, next);
        Ok(())
    }
}

impl Desktop {
    pub(in crate::tools) fn drawing_summary(&self) -> Option<Value> {
        let mut book = self.annotations.try_lock().ok()?;
        if book.0.is_empty() {
            return None;
        }
        book.prune();
        (!book.0.is_empty()).then(|| book.summary())
    }
    pub(in crate::tools) fn draw(
        &self,
        args: &Value,
        stop: Arc<AtomicBool>,
        cancel: Option<crate::agent::CancellationToken>,
    ) -> Result<Value, String> {
        if !annotations_enabled()
            || args["action"] != "annotate"
            || !crate::live_analysis::fast_control::valid_proposal(args)
        {
            return Err(UNAVAILABLE.into());
        }
        let number = args["frame"].as_u64().ok_or(UNAVAILABLE)?;
        let frame = self
            .frames
            .lock()
            .map_err(|_| UNAVAILABLE)?
            .iter()
            .rev()
            .find(|f| f.published)
            .filter(|f| {
                f.number == number
                    && !f.reviewing
                    && number > self.invalid_through.load(AtomicOrdering::Acquire)
                    && f.effective_start().elapsed() < self.max_age
            })
            .cloned()
            .ok_or(UNAVAILABLE)?;
        let plane = Plane::from_frame(&frame, args["display_index"].as_u64().map(|i| i as usize))?;
        let mut book = self.annotations.lock().map_err(|_| UNAVAILABLE)?;
        book.prune();
        let mut scene = book
            .0
            .get(&plane.index)
            .map(|p| p.canvas.clone())
            .unwrap_or_default();
        scene.apply(&args["edits"], |p| plane.project(&frame, p))?;
        // Validate the live owner again without minting, renewing or consuming
        // its input frame. A replaced or now-protected foreground cannot draw.
        if number <= self.invalid_through.load(AtomicOrdering::Acquire)
            || !platform::foreground_matches(&frame.windows)
            || frame
                .windows
                .iter()
                .any(|w| w.focused && platform::fast_private_window(w))
        {
            return Err(UNAVAILABLE.into());
        }
        book.publish(plane, scene, stop, cancel)?;
        Ok(book.summary())
    }
}

/// The local user may edit a live drawing, never create a new camera or
/// select a frame, inject text, or dispatch input through the panel.
pub fn annotation_panel(
    conversation_id: &str,
    display_index: usize,
    action: &str,
) -> Result<Value, String> {
    if !matches!(action, "list" | "dismiss" | "undo" | "redo" | "clear") {
        return Err("Unknown drawing action.".into());
    }
    let camera = CAMERAS.get().and_then(|cache| {
        cache
            .lock()
            .ok()?
            .iter()
            .find(|(scope, ..)| scope == conversation_id)
            .map(|(_, _, c)| c.clone())
    });
    let Some(camera) = camera else {
        return Ok(Book::default().summary());
    };
    let mut book = camera.annotations.lock().map_err(|_| UNAVAILABLE)?;
    book.prune();
    if action == "dismiss" {
        book.0.clear()
    } else if action != "list" {
        let page = book.0.get(&display_index).ok_or(UNAVAILABLE)?;
        let mut scene = page.canvas.clone();
        scene.apply(&json!([{"op":action}]), |_| None)?;
        let (mut plane, stop) = (page.plane.clone(), page.stop.clone());
        if action != "clear" {
            plane.narrow_masks()?;
        }
        book.publish(plane, scene, stop, None)?;
    }
    Ok(book.summary())
}

#[cfg(test)]
mod tests {
    use super::super::tests::desktop_frame;
    use super::*;
    #[test]
    fn desktop_annotation_planes_bind_negative_origins_header_masks_and_display_index() {
        let mut frame = desktop_frame();
        assert!(Plane::from_frame(&frame, None).is_err());
        assert!(Plane::from_frame(&frame, Some(2)).is_err());
        let left = Plane::from_frame(&frame, Some(0)).unwrap();
        let right = Plane::from_frame(&frame, Some(1)).unwrap();
        assert!(left.project(&frame, [100, 0]).is_none());
        assert_eq!(left.project(&frame, [0, 1000]), Some([-1000, 449]));
        assert_eq!(right.project(&frame, [1000, 1000]), Some([999, 449]));
        assert!(left.project(&frame, [1000, 1000]).is_none());
        let [x, y] = left.project(&frame, [200, 500]).unwrap();
        Arc::make_mut(&mut frame.pixels).put_pixel(
            ((x + 1000) / 2) as u32,
            ((y + 50) / 2) as u32,
            image::Rgba([0; 4]),
        );
        let masked = Plane::from_frame(&frame, Some(0)).unwrap();
        assert_eq!(masked.project(&frame, [200, 500]), None);
        assert!(right.project(&frame, [800, 500]).is_some());
        frame.framing = Framing::Display(peek::Selection::new(&frame, 1).unwrap());
        assert_eq!(Plane::from_frame(&frame, None).unwrap().index, 1);
        assert!(Plane::from_frame(&frame, Some(0)).is_err());
    }

    #[test]
    fn desktop_annotation_boxes_a_number_in_the_latest_zoomed_frame() {
        let mut frame = desktop_frame();
        frame.view.x = -700;
        frame.view.y = 100;
        frame.view.width = 400;
        frame.view.height = 200;
        frame.view.image_width = 400;
        frame.view.image_height = 200;
        frame.pixels = Arc::new(RgbaImage::from_pixel(400, 200, image::Rgba([255; 4])));
        frame.framing = Framing::Detail(-500, 200);
        assert!(Plane::from_frame(&frame, Some(1)).is_err());
        let crop = Plane::from_frame(&frame, None).unwrap();
        assert_eq!(crop.index, 0);
        assert!(!crop.allows([-701, 100]));
        assert_eq!(crop.project(&frame, [500, 0]), None);
        let mut scene = Canvas::default();
        scene
            .apply(
                &json!([{"op":"put","id":"amount","kind":"rect",
            "points":[[300,500],[700,640]],"fill":true}]),
                |p| crop.project(&frame, p),
            )
            .unwrap();
        // Frame has 38 header rows and negative monitor origin.
        assert_eq!(scene.shapes()[0].points, vec![[-580, 181], [-421, 214]]);
        frame.view.x = -100;
        assert!(Plane::from_frame(&frame, None).is_err());
    }

    #[test]
    fn desktop_annotation_rejects_unpublished_reviewing_and_expired_frames_without_rebinding() {
        for state in 0..3 {
            let camera = Desktop::default();
            let mut frame = desktop_frame();
            match state {
                0 => frame.published = false,
                1 => frame.reviewing = true,
                _ => frame.started -= Duration::from_secs(90),
            }
            camera.frames.lock().unwrap().push_back(frame);
            let proposal =
                json!({"action":"annotate","frame":400,"display_index":0,"edits":[{"op":"clear"}]});
            assert!(camera.draw(&proposal, Default::default(), None).is_err());
            assert!(camera.annotations.lock().unwrap().0.is_empty());
            assert!(camera.before_input.lock().unwrap().is_none());
            assert_eq!(camera.invalid_through.load(AtomicOrdering::Acquire), 0);
        }
    }

    #[test]
    #[ignore = "interactive Windows desktop, briefly shows a click-through shape"]
    fn desktop_annotation_native_book_is_scoped_and_panel_clear_releases_the_drawing() {
        if !annotations_enabled() {
            return;
        }
        let scope = uuid::Uuid::new_v4().to_string();
        let camera = Desktop::for_conversation(&scope);
        let mapping = monitors::desktop_mapping(None, false, false).unwrap();
        let m = mapping.view;
        // Split one real desktop into two simulated display rectangles. Both
        // layers use real native windows, independent worker lifetimes and
        // the same current physical topology check as production.
        let plane = Plane {
            index: 0,
            bounds: [0, 0, 320, 240],
            mapping,
            allowed: Arc::new(vec![true; (m.image_width * m.image_height) as usize]),
        };
        let edits =
            json!([{"op":"put","id":"callout","kind":"rect","points":[[22,100],[230,185]]}]);
        let mut scene = Canvas::default();
        scene.apply(&edits, Some).unwrap();
        camera
            .annotations
            .lock()
            .unwrap()
            .publish(plane.clone(), scene, Default::default(), None)
            .unwrap();
        let mut second = Canvas::default();
        second.apply(&edits, |[x, y]| Some([x + 320, y])).unwrap();
        let second_stop = Arc::new(AtomicBool::new(false));
        let (alive_left, alive_right) = {
            let mut book = camera.annotations.lock().unwrap();
            book.publish(
                Plane {
                    index: 1,
                    bounds: [320, 0, 320, 240],
                    ..plane
                },
                second,
                second_stop.clone(),
                None,
            )
            .unwrap();
            (book.0[&0].live.clone(), book.0[&1].live.clone())
        };
        let status = |op| annotation_panel(&scope, 0, op).unwrap();
        assert_eq!(status("list")["displays"][0]["ids"], json!(["callout"]));
        assert_eq!(
            annotation_panel("other-drawing", 0, "list").unwrap()["displays"],
            json!([])
        );
        assert!(annotation_panel(&scope, 0, "click").is_err());
        assert_eq!(status("clear")["displays"][0]["count"], 0);
        assert!(!alive_left.load(AtomicOrdering::Acquire));
        assert!(alive_right.load(AtomicOrdering::Acquire));
        assert_eq!(status("list")["displays"][1]["count"], 1);
        second_stop.store(true, AtomicOrdering::Release);
        assert_eq!(status("list")["displays"].as_array().unwrap().len(), 1);
        assert!(!alive_right.load(AtomicOrdering::Acquire));
        assert_eq!(status("dismiss")["displays"], json!([]));
        assert!(camera.frames.lock().unwrap().is_empty());
        assert!(camera.before_input.lock().unwrap().is_none());
    }
}
