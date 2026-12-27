//! Compare fresh, same-projection pixels across a known pointer move. The
//! initial approval check is always strict. This only recognizes a neutral
//! hover background at the exact receiver immediately before an action.
use super::*;
use crate::tools::computer_input::{physical_epoch, InputEpoch};
use windows::Win32::UI::Input::KeyboardAndMouse::MOUSEEVENTF_MOVE;

type Point = (i32, i32);

/// Mechanical facts only. An accepted motion or modifier is a possible
/// side effect, but not a delivered click, drag or scroll. Never retain
/// coordinates, HWNDs, keys or window names in this receipt.
#[derive(Debug)]
pub struct Dispatch {
    action: ControlAction,
    wanted: (i32, i32),
    button: Option<&'static str>,
    started: Instant,
    moves: u32,
    downs: u32,
    ups: u32,
    wheel: (i32, i32),
    first_move: Option<u64>,
    first_down: Option<u64>,
    first_wheel: Option<u64>,
    last_ack: Option<u64>,
    incomplete: bool,
    finished_path: bool,
}

impl Dispatch {
    pub(super) fn new(action: ControlAction, args: &ControlArgs) -> Option<Self> {
        let wanted = match action {
            ControlAction::MoveMouse | ControlAction::Drag => (1, 0),
            ControlAction::Click => (i32::from(args.click_count.unwrap_or(1)), 0),
            ControlAction::Scroll => (args.scroll_x.unwrap_or(0), args.scroll_y.unwrap_or(0)),
            _ => return None,
        };
        Some(Self {
            action,
            wanted,
            button: None,
            started: Instant::now(),
            moves: 0,
            downs: 0,
            ups: 0,
            wheel: (0, 0),
            first_move: None,
            first_down: None,
            first_wheel: None,
            last_ack: None,
            incomplete: false,
            finished_path: false,
        })
    }

    /// SendInput returns the accepted prefix length. Include compensating
    /// releases in physical counts without turning partial batches into
    /// successful gestures. The timestamps bracket the OS call.
    pub(super) fn record(&mut self, inputs: &[INPUT], sent: u32, dispatch: Instant, ack: Instant) {
        self.incomplete |= sent as usize != inputs.len();
        let at = dispatch.saturating_duration_since(self.started).as_micros() as u64;
        for input in inputs
            .iter()
            .take(sent as usize)
            .filter(|i| i.r#type == INPUT_MOUSE)
        {
            let event = unsafe { input.Anonymous.mi };
            let flags = event.dwFlags;
            self.last_ack = Some(ack.saturating_duration_since(self.started).as_micros() as u64);
            if flags.contains(MOUSEEVENTF_MOVE) {
                self.moves += 1;
                self.first_move.get_or_insert(at);
            }
            for (name, down, up) in [
                ("left", MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP),
                ("right", MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP),
                ("middle", MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP),
            ] {
                if flags.contains(down) {
                    self.downs += 1;
                    self.button = Some(name);
                    self.first_down.get_or_insert(at);
                }
                if flags.contains(up) {
                    self.ups += 1;
                }
            }
            let detents = event.mouseData as i32 / WHEEL_DELTA as i32;
            if flags.contains(MOUSEEVENTF_WHEEL) {
                self.wheel.1 -= detents;
                self.first_wheel.get_or_insert(at);
            }
            if flags.contains(MOUSEEVENTF_HWHEEL) {
                self.wheel.0 += detents;
                self.first_wheel.get_or_insert(at);
            }
        }
    }

    pub(super) fn finish_path(&mut self) {
        self.finished_path = true;
    }

    pub(super) fn delivered(&self) -> bool {
        !self.incomplete
            && match self.action {
                ControlAction::Click => {
                    self.downs == self.wanted.0 as u32 && self.ups == self.downs
                }
                ControlAction::Drag => self.finished_path && self.downs == 1 && self.ups == 1,
                ControlAction::MoveMouse => self.finished_path && self.moves != 0,
                ControlAction::Scroll => self.first_wheel.is_some() && self.wheel == self.wanted,
                _ => false,
            }
    }

    pub fn facts(&self, worker_active: bool) -> serde_json::Value {
        let partial = self.downs > 0
            || self.ups > 0
            || self.first_wheel.is_some()
            || self.action == ControlAction::MoveMouse && self.moves > 0;
        let delivered = if self.delivered() {
            Some(true)
        } else if worker_active || partial {
            None
        } else {
            Some(false)
        };
        serde_json::json!({
            "action": if self.action == ControlAction::MoveMouse {"move"} else {self.action.label()},
            "moveEvents": self.moves, "button": self.button,
            "buttonDown": self.downs, "buttonUp": self.ups,
            "wheelX": self.wheel.0, "wheelY": self.wheel.1,
            "firstMoveUs":self.first_move, "firstButtonDownUs":self.first_down,
            "firstWheelUs":self.first_wheel, "lastAckUs":self.last_ack,
            "requestedDelivered":delivered, "incompleteBatch":self.incomplete,
        })
    }
}

#[derive(Clone, Copy)]
pub(super) struct Arrival {
    pub from: Point,
    pub at: Point,
    pub foreground: HWND,
    pub epoch: InputEpoch,
}

/// A transient receiver can vanish before a pointer animation reaches
/// it. Skip only the cosmetic approach, never the final pixel or hit tests.
pub(super) fn direct_click(
    window: &WindowSnapshot,
    fast_desktop: bool,
    pixel_target: bool,
    count: u8,
) -> bool {
    fast_desktop
        && pixel_target
        && count == 1
        && !window.observation_only
        && !window.minimized
        && (!window.focused
            || window.title.trim().is_empty()
            || matches!(
                window.window_class.as_str(),
                "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" | "NotifyIconOverflowWindow" | "#32768"
            ))
}

pub(super) fn stationary(tracker: &ControlCommitTracker) -> Result<Arrival, CoreError> {
    tracker.check_input_target()?;
    for button in [MouseButton::Left, MouseButton::Right, MouseButton::Middle] {
        ensure_mouse_button_not_physically_pressed(button)?;
    }
    let cursor = cursor_position()?;
    Ok(Arrival {
        from: cursor,
        at: cursor,
        foreground: unsafe { GetForegroundWindow() },
        epoch: physical_epoch(),
    })
}

pub(super) fn after_motion(
    observed: &ObservedWindow,
    window: &WindowSnapshot,
    point: Point,
    receiver: HWND,
    arrival: Arrival,
    first: Option<&WindowPixels>,
) -> Result<(), CoreError> {
    let fresh = capture_model_pixels(window, None)?;
    let check = check_target_patches(observed, window, [point], Some(&fresh));
    if check.is_ok() {
        return check;
    }
    let Some(first) = first else { return check };
    let Some(mapping) = observed.screenshot_guard.as_ref().and_then(|g| g.desktop) else {
        return check;
    };
    // Only a genuine, short final approach over the same native child.
    // A reinterpretation of the initial approval or a different window,
    // DPI, title, control, monitor, focus or input generation is forbidden.
    let radius = window.dpi.clamp(96, 384) / 3;
    if first.backend != "desktop_gdi"
        || fresh.backend != first.backend
        || first.native_dimensions != fresh.native_dimensions
        || first.image.dimensions() != fresh.image.dimensions()
        || first.snapshot != fresh.snapshot
        || !same_capture_surface(&first.snapshot, &observed.snapshot)
        || first.snapshot.input_epoch != observed.snapshot.input_epoch
        || first.snapshot.focused != observed.snapshot.focused
        || arrival.at == arrival.from
        || arrival.at.0.abs_diff(point.0) > radius
        || arrival.at.1.abs_diff(point.1) > radius
        || receiver.0.is_null()
        || window_at(point) != receiver
        || window_at(arrival.at) != receiver
        || arrival.foreground.0.is_null()
        || unsafe { GetForegroundWindow() } != arrival.foreground
        || !arrival.epoch.is_monitored()
        || physical_epoch() != arrival.epoch
        || cursor_position().ok() != Some(arrival.at)
        || !mapping.current()
    {
        return check;
    }
    let project = |v: Point| {
        let axis = |p: i32, start: i32, size: u32, image: u32| {
            let delta = f64::from(p) - f64::from(start);
            (delta * f64::from(image.saturating_sub(1)) / f64::from(size.saturating_sub(1).max(1)))
                .round() as i32
        };
        (
            axis(v.0, window.x, window.width, first.image.width()),
            axis(v.1, window.y, window.height, first.image.height()),
        )
    };
    let scale = f64::from(window.dpi.clamp(96, 384)) / 96.0 * f64::from(first.image.width())
        / f64::from(window.width.max(1));
    let span = (64.0 * scale).round().clamp(12.0, 96.0) as i32;
    if neutral_hover(
        &first.image,
        &fresh.image,
        project(point),
        project(arrival.from),
        project(arrival.at),
        span,
    ) {
        ensure_point_targets_window(point, window)?;
        check_input_queue(window, true)?;
        return Ok(());
    }
    check
}

fn neutral_hover(
    before: &RgbaImage,
    after: &RgbaImage,
    target: Point,
    from: Point,
    reached: Point,
    radius: i32,
) -> bool {
    if before.dimensions() != after.dimensions() || from == reached {
        return false;
    }
    let (width, height) = before.dimensions();
    let (x, y) = target;
    let left = x.saturating_sub(radius).max(0);
    let top = y.saturating_sub(radius).max(0);
    let right = x.saturating_add(radius).min(width as i32 - 1);
    let bottom = y.saturating_add(radius).min(height as i32 - 1);
    let inside = |(x, y)| (left..=right).contains(&x) && (top..=bottom).contains(&y);
    if !inside(target) || !inside(reached) || right - left < 12 || bottom - top < 12 {
        return false;
    }
    let pair = |x: i32, y: i32| {
        (
            before.get_pixel(x as u32, y as u32).0,
            after.get_pixel(x as u32, y as u32).0,
        )
    };
    let mut direction = 0;
    let (mut changed, mut anchors, mut broad_rows) = (0, 0, 0);
    let (mut near_target, mut near_cursor) = (false, false);
    let near = (radius / 8).clamp(2, 8) as u32;
    for y in top..=bottom {
        let mut run = 0;
        let mut longest = 0;
        for x in left..=right {
            let (a, b) = pair(x, y);
            if a[3] != 255 || b[3] != 255 {
                return false;
            }
            let delta = |i: usize| i16::from(b[i]) - i16::from(a[i]);
            let d = [delta(0), delta(1), delta(2)];
            let lo = *d.iter().min().unwrap();
            let hi = *d.iter().max().unwrap();
            if hi > 32 || lo < -32 || hi - lo > 4 {
                return false;
            }
            let shift = d.iter().sum::<i16>() / 3;
            if shift.abs() >= 5 {
                if direction != 0 && direction != shift.signum() || (x, y) == from {
                    return false;
                }
                direction = shift.signum();
                changed += 1;
                run += 1;
                longest = longest.max(run);
                let near_point = |p: Point| x.abs_diff(p.0) <= near && y.abs_diff(p.1) <= near;
                near_target |= near_point(target);
                near_cursor |= near_point(reached);
            } else {
                run = 0;
            }
            // A tint may affect antialiasing slightly, but moving or
            // replacing a stroke cannot create, reverse, or erase edges.
            for (nx, ny) in [(x - 1, y), (x, y - 1)] {
                if nx < left || ny < top {
                    continue;
                }
                let (u, v) = pair(nx, ny);
                for channel in 0..3 {
                    let old = i16::from(a[channel]) - i16::from(u[channel]);
                    let new = i16::from(b[channel]) - i16::from(v[channel]);
                    let other = i16::from(v[channel]) - i16::from(u[channel]);
                    if shift.abs() >= 5
                        && other.abs() >= 5
                        && old.abs().min(new.abs()) <= 2
                        && old.abs().max(new.abs()) >= 8
                    {
                        // No small new text or icons inside the shaded area.
                        return false;
                    }
                    if old.abs().max(new.abs()) >= 36 {
                        if old.signum() != new.signum()
                            || old.abs().min(new.abs()) * 4 < old.abs().max(new.abs()) * 3
                        {
                            return false;
                        }
                        if old.abs().min(new.abs()) >= 48 {
                            anchors += 1;
                        }
                    }
                }
            }
        }
        if longest >= (right - left + 1) / 4 {
            broad_rows += 1;
        }
    }
    near_target
        && near_cursor
        && anchors >= 18
        && broad_rows >= 4
        && changed * 12 >= (right - left + 1) * (bottom - top + 1)
}

pub(super) fn multi_click_pause(limit: Duration) -> Duration {
    (limit / 4).min(Duration::from_millis(65))
}

pub(super) fn wheel(horizontal: bool, steps: i32) -> Result<Vec<INPUT>, CoreError> {
    if steps == 0 || !(-20..=20).contains(&steps) {
        return Err(invalid("Invalid wheel step count."));
    }
    let flags = if horizontal {
        MOUSEEVENTF_HWHEEL
    } else {
        MOUSEEVENTF_WHEEL
    };
    let delta = steps.signum()
        * if horizontal {
            WHEEL_DELTA as i32
        } else {
            -(WHEEL_DELTA as i32)
        };
    Ok(vec![
        mouse_input(flags, delta as u32);
        steps.unsigned_abs() as usize
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::observed_interaction::InputDelivery;

    #[test]
    fn fast_desktop_direct_single_click_keeps_the_last_move_in_the_checked_batch() {
        let mut w: WindowSnapshot = serde_json::from_value(serde_json::json!({
            "id":66,"pid":7,"processStartedAt100ns":42,"sessionId":1,"executablePathHash":"fixture",
            "windowClass":"QtWindow","appName":"fixture","title":"Notice",
            "x":-430,"y":500,"width":340,"height":120,"focused":false,
            "minimized":false,"maximized":false
        }))
        .unwrap();
        let direct = |w: &WindowSnapshot| direct_click(w, true, true, 1);
        assert!(direct(&w));
        assert!(!direct_click(&w, false, true, 1));
        assert!(!direct_click(&w, true, false, 1));
        assert!(!direct_click(&w, true, true, 2));
        w.focused = true;
        assert!(!direct(&w));
        w.title.clear();
        assert!(direct(&w));
        w.title = "Taskbar".into();
        w.window_class = "Shell_TrayWnd".into();
        assert!(direct(&w));
        w.observation_only = true;
        assert!(!direct(&w));

        let tracker = track(ControlAction::Click, 1);
        let mut batches = 0;
        dispatch_balanced_inputs(
            Some(mouse_input(MOUSEEVENTF_MOVE, 0)),
            &[(
                mouse_input(MOUSEEVENTF_LEFTDOWN, 0),
                mouse_input(MOUSEEVENTF_LEFTUP, 0),
            )],
            |batch| {
                batches += 1;
                assert_eq!(batch.len(), 3);
                record_input_dispatch(&tracker, batch, || 3) as usize
            },
        )
        .unwrap();
        let receipt = tracker.pointer_dispatch().unwrap();
        assert_eq!(batches, 1);
        assert_eq!(receipt["moveEvents"], 1);
        assert_eq!(receipt["firstMoveUs"], receipt["firstButtonDownUs"]);
        assert_eq!(receipt["requestedDelivered"], true);
    }

    fn track(action: ControlAction, count: u8) -> ControlCommitTracker {
        let args: ControlArgs = serde_json::from_value(serde_json::json!({
            "action":action.label(),"observation_id":"test","window_id":1,
            "click_count":count,"scroll_x":-2,"scroll_y":3
        }))
        .unwrap();
        let tracker = ControlCommitTracker::default();
        *tracker.pointer.lock().unwrap() = Dispatch::new(action, &args);
        tracker.interaction.before_effect();
        tracker
    }

    #[test]
    fn fast_desktop_pointer_dispatch_motion_is_never_a_button_receipt() {
        let tracker = track(ControlAction::Click, 1);
        let movement = [mouse_input(MOUSEEVENTF_MOVE, 0)];
        record_input_dispatch(&tracker, &movement, || 1);
        let data = tracker.pointer_dispatch().unwrap();
        assert_eq!(data["moveEvents"], 1);
        assert_eq!(data["buttonDown"], 0);
        assert_eq!(data["requestedDelivered"], false);
        assert!(data["firstMoveUs"].is_u64());
        assert!(data["firstButtonDownUs"].is_null());
        let failed = tracker.failure_as(PreCommitFailureKind::ObservationStale, invalid("hover"));
        assert_eq!(
            failed.interaction(&tracker.interaction).delivery,
            InputDelivery::MayHaveOccurred
        );
        assert!(tracker
            .pointer
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .facts(true)["requestedDelivered"]
            .is_null());
    }

    #[test]
    fn fast_desktop_pointer_dispatch_counts_only_an_accepted_click_prefix() {
        let batch = [
            mouse_input(MOUSEEVENTF_MOVE, 0),
            virtual_key_input(VK_CONTROL, false),
            mouse_input(MOUSEEVENTF_RIGHTDOWN, 0),
            mouse_input(MOUSEEVENTF_RIGHTUP, 0),
            virtual_key_input(VK_CONTROL, true),
        ];
        for accepted in 0..=5 {
            let tracker = track(ControlAction::Click, 1);
            record_input_dispatch(&tracker, &batch, || accepted);
            let data = tracker.pointer_dispatch().unwrap();
            assert_eq!(data["moveEvents"], u32::from(accepted >= 1));
            assert_eq!(data["buttonDown"], u32::from(accepted >= 3));
            assert_eq!(data["buttonUp"], u32::from(accepted >= 4));
            assert_eq!(data["firstButtonDownUs"].is_u64(), accepted >= 3);
            assert_eq!(data["incompleteBatch"], accepted != 5);
            assert_eq!(
                tracker.interaction.failure().delivery == InputDelivery::InputSent,
                accepted == 5
            );
            if accepted == 3 {
                record_input_dispatch(&tracker, &batch[3..], || 2);
                let released = tracker.pointer_dispatch().unwrap();
                assert_eq!(released["buttonUp"], 1);
                assert!(released["requestedDelivered"].is_null());
                assert_eq!(
                    tracker.interaction.failure().delivery,
                    InputDelivery::MayHaveOccurred
                );
            }
        }
    }

    #[test]
    fn fast_desktop_pointer_dispatch_tracks_both_presses_and_both_wheel_axes() {
        let tracker = track(ControlAction::Click, 2);
        let pair = [
            mouse_input(MOUSEEVENTF_LEFTDOWN, 0),
            mouse_input(MOUSEEVENTF_LEFTUP, 0),
        ];
        record_input_dispatch(&tracker, &pair, || 2);
        let first = tracker.pointer_dispatch().unwrap();
        assert!(first["requestedDelivered"].is_null());
        record_input_dispatch(&tracker, &pair, || 2);
        let both = tracker.pointer_dispatch().unwrap();
        assert_eq!(both["requestedDelivered"], true);
        assert_eq!(both["buttonDown"], 2);
        assert_eq!(both["buttonUp"], 2);
        assert_eq!(both["firstButtonDownUs"], first["firstButtonDownUs"]);
        assert_eq!(
            tracker.interaction.failure().delivery,
            InputDelivery::InputSent
        );

        let scroll = track(ControlAction::Scroll, 1);
        record_input_dispatch(&scroll, &wheel(false, 3).unwrap(), || 3);
        assert!(scroll.pointer_dispatch().unwrap()["requestedDelivered"].is_null());
        record_input_dispatch(&scroll, &wheel(true, -2).unwrap(), || 2);
        let facts = scroll.pointer_dispatch().unwrap();
        assert_eq!(facts["wheelY"], 3);
        assert_eq!(facts["wheelX"], -2);
        assert_eq!(facts["requestedDelivered"], true);
        assert!(facts["firstWheelUs"].is_u64());
        let drag = track(ControlAction::Drag, 1);
        record_input_dispatch(&drag, &pair, || 2);
        assert!(
            drag.pointer_dispatch().unwrap()["requestedDelivered"].is_null(),
            "an emergency release cannot establish a completed drag"
        );
    }

    #[test]
    fn fast_desktop_hover_requires_an_anchored_neutral_band_at_both_hotspots() {
        let grey = |n| image::Rgba([n, n, n, 255]);
        let original = RgbaImage::from_fn(128, 128, |x, y| {
            if (43..48).contains(&x) && (54..72).contains(&y) {
                grey(32)
            } else {
                grey(245)
            }
        });
        let mut hover = original.clone();
        for (_, y, p) in hover.enumerate_pixels_mut() {
            if (48..80).contains(&y) && p[0] == 245 {
                *p = grey(224);
            }
        }
        let accepts =
            |fresh: &RgbaImage| neutral_hover(&original, fresh, (64, 64), (1, 1), (40, 64), 60);
        assert!(accepts(&hover));
        assert!(!neutral_hover(
            &original,
            &hover,
            (64, 64),
            (1, 1),
            (64, 16),
            60
        ));
        assert!(!neutral_hover(
            &original,
            &hover,
            (64, 64),
            (40, 64),
            (40, 64),
            60
        ));
        for bad in [
            grey(208),
            grey(38),
            image::Rgba([220, 233, 246, 255]),
            image::Rgba([0; 4]),
        ] {
            let mut wrong = hover.clone();
            wrong.put_pixel(61, 63, bad);
            assert!(!accepts(&wrong));
        }
        assert!(!neutral_hover(
            &RgbaImage::from_pixel(128, 128, grey(245)),
            &RgbaImage::from_pixel(128, 128, grey(224)),
            (64, 64),
            (1, 1),
            (40, 64),
            60
        ));
    }

    #[test]
    fn fast_desktop_primary_secondary_and_double_click_batches_are_balanced() {
        for button in [MouseButton::Left, MouseButton::Right, MouseButton::Middle] {
            let (down, up) = mouse_button_flags(button);
            for count in [1, 2] {
                let mut sent = Vec::new();
                for _ in 0..count {
                    dispatch_balanced_inputs(
                        None,
                        &[(mouse_input(down, 0), mouse_input(up, 0))],
                        |batch| {
                            sent.extend(batch.iter().map(|i| unsafe { i.Anonymous.mi.dwFlags }));
                            batch.len()
                        },
                    )
                    .unwrap();
                }
                assert_eq!(sent, [down, up].repeat(count));
            }
        }
        for ms in [60, 100, 500, 1000] {
            let limit = Duration::from_millis(ms);
            assert!(multi_click_pause(limit) < limit);
        }
    }

    #[test]
    fn fast_desktop_wheel_keeps_each_detent_direction_and_bounds() {
        for (horizontal, n, delta) in [
            (true, 3, 120),
            (false, 4, -120),
            (true, -2, -120),
            (false, -20, 120),
        ] {
            let events = wheel(horizontal, n).unwrap();
            assert_eq!(events.len(), n.unsigned_abs() as usize);
            for input in events {
                let e = unsafe { input.Anonymous.mi };
                assert_eq!(e.mouseData as i32, delta);
                assert_eq!(
                    e.dwFlags,
                    if horizontal {
                        MOUSEEVENTF_HWHEEL
                    } else {
                        MOUSEEVENTF_WHEEL
                    }
                );
            }
        }
        for n in [0, -21, 21, i32::MIN] {
            assert!(wheel(false, n).is_err());
        }
    }
}
