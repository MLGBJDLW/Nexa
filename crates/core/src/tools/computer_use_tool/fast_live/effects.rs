//! Post-delivery observations. A changed desktop hash alone is not an
//! acknowledgement from the control that received an action.
use super::*;
use readback::{Menu, State};

type Receiver = (u64, u32, u64);
type Point = (i32, i32);

// An intersecting frame rectangle can still be entirely redacted or
// obscured by other windows. Require some exposed image evidence.
pub(super) fn visible(
    windows: &[WindowSnapshot],
    view: ScreenMapping,
    pixels: &RgbaImage,
    target: &WindowSnapshot,
) -> bool {
    let sample = |start: i32, span: i32, origin: i32, extent: u32| {
        let lo = start.max(origin);
        let hi = start
            .saturating_add(span)
            .min(origin.saturating_add_unsigned(extent));
        (lo < hi).then(|| {
            std::array::from_fn::<_, 5, _>(|i| {
                lo + ((i64::from(hi) - i64::from(lo)) * (2 * i as i64 + 1) / 10) as i32
            })
        })
    };
    let Some(xs) = sample(view.x, view.width, target.x, target.width) else {
        return false;
    };
    let Some(ys) = sample(view.y, view.height, target.y, target.height) else {
        return false;
    };
    xs.into_iter().any(|x| {
        ys.into_iter().any(|y| {
            let Some((px, py)) = marker_pixel(view, (x, y)) else {
                return false;
            };
            pixels
                .get_pixel_checked(px as u32, py as u32)
                .is_some_and(|p| p.0[3] == 255)
                && platform::receiver_at(windows, (x, y))
                    .is_some_and(|w| identity(w) == identity(target) && !w.observation_only)
        })
    })
}

#[derive(Default, Clone, Copy)]
pub(super) struct Facts {
    pub foreground_changed: Option<bool>,
    pub focus_changed: Option<bool>,
    pub menu_changed: Option<bool>,
    pub selection_changed: Option<bool>,
    pub target_region_changed: Option<bool>,
    pub click_transition: Option<&'static str>,
    pub click_foreground_observed: bool,
    pub shell_click_source: Option<&'static str>,
    pub shell_transition: Option<&'static str>,
    pub background_route: Option<&'static str>,
}

pub(super) fn menu_visible(state: Option<State>) -> Option<bool> {
    match state?.menu {
        Menu::Unknown => None,
        Menu::Closed => Some(false),
        Menu::Open(_) => Some(true),
    }
}

pub(super) fn selection_active(state: Option<State>) -> Option<bool> {
    let selection = state?.selection?;
    Some((selection & 0xffff) != (selection >> 16))
}

#[derive(Clone, Copy)]
pub(super) struct Action {
    region: Option<Region>,
    owner: Option<Receiver>,
    pub shell: Option<&'static str>,
    pub background_route: Option<&'static str>,
    from_shell: bool,
    pub click: bool,
    pub delivered_click: bool,
}

impl Action {
    pub fn prepare(
        frame: &Evidence,
        window: &WindowSnapshot,
        point: Option<Point>,
        click: bool,
    ) -> Self {
        let at = point.or_else(|| {
            frame
                .input_state
                .filter(|s| s.foreground == identity(window))?
                .caret
        });
        // Explorer can move keyboard focus between its task buttons after
        // Win+T. This is not an input grant for a different point. Only
        // recognize a departure to the verified, exposed click receiver.
        let from_shell = click
            && !window.focused
            && frame.visible_foreground().is_some_and(|front| {
                platform::taskbar::departing(front)
                    || ((platform::taskbar::surface(front).is_some()
                        || platform::start::system_host(front))
                        && platform::foreground_receiver() == Some(identity(front))
                        && readback::shell_idle(front))
            });
        let shell = click.then(|| platform::taskbar::surface(window)).flatten();
        // A registered control bar deliberately has no exposed input
        // state. It may be the source of a taskbar click, never its target.
        let from_bar = shell == Some("taskbar")
            && frame
                .control_bar_foreground()
                .is_some_and(readback::shell_idle);
        let click = click
            && (from_shell
                || from_bar
                || frame
                    .input_state
                    .is_some_and(|s| s.still_current(&frame.windows, false)));
        Self {
            region: at.and_then(|p| Region::sample(frame, window, p)),
            shell,
            background_route: None,
            from_shell,
            owner: if click {
                readback::popup_owner(window, &frame.windows)
            } else {
                None
            },
            click,
            delivered_click: false,
        }
    }
}

// A taskbar click can open a flyout away from the pointer. The post-click
// hit then still belongs to Explorer. Verify the new OS foreground itself
// rather than treating a changed desktop or a matching title as proof.
fn shell_transition(
    before: &Baseline,
    frame: &Evidence,
    source: Option<&str>,
) -> Option<&'static str> {
    if source.is_none() && !matches!(before.shell_key, Some("win+n" | "win+t")) {
        return None;
    }
    let front = frame.visible_foreground()?;
    let state = frame.input_state?;
    if state.foreground != identity(front)
        || state.menu != Menu::Closed
        || !state.still_current(&frame.windows, false)
        || platform::foreground_receiver() != Some(identity(front))
        || !visible(&frame.windows, frame.view, &frame.pixels, front)
    {
        return None;
    }
    let destination = platform::taskbar::surface(front).or_else(|| {
        (source == Some("taskbar"))
            .then(|| platform::start::inspect(front, state.focus?, false))
            .flatten()
    })?;
    match (before.shell_key, source, destination) {
        (Some("win+t"), None, "taskbar")
        | (Some("win+n"), None, "shell_panel")
        | (None, Some("taskbar"), "start" | "search" | "taskbar" | "tray" | "shell_panel")
        | (None, Some("tray" | "shell_panel"), "taskbar") => Some(destination),
        _ => None,
    }
}

// Fixed-size RGB555 samples, taken before drawing the guide/marker.
// Spacing is physical and DPI-aware. A monitor gap, masked pixel or
// unrelated overlapping window supplies no positive evidence.
const SIDE: usize = 13;
const MISSING: u16 = u16::MAX;

#[derive(Clone, Copy)]
struct Region {
    point: Point,
    stride: i32,
    rgb: [u16; SIDE * SIDE],
}

impl Region {
    fn sample(frame: &Evidence, target: &WindowSnapshot, point: Point) -> Option<Self> {
        let stride = (target.dpi.clamp(96, 384) as i32 + 6) / 12;
        let mut region = Self {
            point,
            stride,
            rgb: [MISSING; SIDE * SIDE],
        };
        region.rgb = region.read(frame, target);
        (region.rgb[SIDE * SIDE / 2] != MISSING).then_some(region)
    }

    fn read(&self, frame: &Evidence, target: &WindowSnapshot) -> [u16; SIDE * SIDE] {
        std::array::from_fn(|i| {
            let offset = |n: usize| (n as i32 - (SIDE as i32 / 2)) * self.stride;
            let point = (
                self.point.0.saturating_add(offset(i % SIDE)),
                self.point.1.saturating_add(offset(i / SIDE)),
            );
            let Some((x, y)) = marker_pixel(frame.view, point) else {
                return MISSING;
            };
            if frame.at(point).map(identity) != Some(identity(target))
                || !frame.displays.iter().any(|&[x, y, w, h]| {
                    (0..w).contains(&point.0.saturating_sub(x))
                        && (0..h).contains(&point.1.saturating_sub(y))
                })
            {
                return MISSING;
            }
            let Some(pixel) = frame.pixels.get_pixel_checked(x as u32, y as u32) else {
                return MISSING;
            };
            let [r, g, b, a] = pixel.0;
            if a != 255 {
                return MISSING;
            }
            (u16::from(r >> 3) << 10) | (u16::from(g >> 3) << 5) | u16::from(b >> 3)
        })
    }

    fn changed(&self, frame: &Evidence) -> Option<bool> {
        let target = frame.at(self.point)?;
        let current = self.read(frame, target);
        if current[SIDE * SIDE / 2] == MISSING {
            return None;
        }
        let (mut available, mut changed, mut cols, mut rows) = (0, 0, 0_u16, 0_u16);
        for (i, (&a, b)) in self.rgb.iter().zip(current).enumerate() {
            if a == MISSING || b == MISSING {
                continue;
            }
            available += 1;
            let channel = |p: u16, shift: u32| (p >> shift) & 31;
            if [0, 5, 10]
                .iter()
                .any(|&s| channel(a, s).abs_diff(channel(b, s)) >= 4)
            {
                changed += 1;
                cols |= 1 << (i % SIDE);
                rows |= 1 << (i / SIDE);
            }
        }
        // Isolated blinking caret, thin focus outline, or a small glyph
        // is insufficient. Missing evidence never turns into "unchanged".
        (available >= 16)
            .then_some(changed >= 10 && cols.count_ones() >= 4 && rows.count_ones() >= 3)
    }
}

/// A newer candidate may revoke an earlier decision but cannot grant
/// input or silently replace the image on which that decision was made.
pub(super) fn invalidates(before: &Evidence, after: &Evidence, point: Option<Point>) -> bool {
    if before.visible_foreground().map(identity) != after.visible_foreground().map(identity)
        || before.capture_mapping() != after.capture_mapping()
        || before.epoch != after.epoch
    {
        return true;
    }
    if let Some(a) = before.input_state {
        let Some(b) = after.input_state else {
            return true;
        };
        if a.menu != b.menu
            || (point.is_none() && (a.focus != b.focus || a.selection != b.selection))
        {
            return true;
        }
    }
    let Some(p) = point else { return false };
    let (Some(old), Some(new)) = (before.at(p), after.at(p)) else {
        return true;
    };
    identity(old) != identity(new)
        || (old.x, old.y, old.width, old.height) != (new.x, new.y, new.width, new.height)
        || Region::sample(before, old, p).and_then(|r| r.changed(after)) != Some(false)
}

struct Click {
    target: Receiver,
    hit: Receiver,
    before_owner: Option<Receiver>,
    after_owner: Option<Receiver>,
    former_gone: bool,
    before: State,
    after: State,
}

impl Click {
    fn transition(&self) -> Option<&'static str> {
        let source = self.before.foreground;
        let dest = self.after.foreground;
        let target = self.target;
        let hit = self.hit;
        if target.1 != hit.1 || target.2 != hit.2 {
            return None;
        }
        match (self.before.menu, self.after.menu) {
            (Menu::Closed, Menu::Open(menu))
                if source == target && dest == target && menu == hit.0 && hit != target =>
            {
                Some("menu")
            }
            (Menu::Open(menu), Menu::Closed)
                if menu == target.0 && source == hit && dest == hit && self.former_gone =>
            {
                Some("menu_closed")
            }
            (Menu::Closed, Menu::Closed)
                if hit == dest
                    && source == target
                    && hit != target
                    && self.after_owner == Some(target) =>
            {
                Some("popup")
            }
            (Menu::Closed, Menu::Closed)
                if hit == dest
                    && source == target
                    && hit != target
                    && self.before_owner == Some(hit)
                    && self.former_gone =>
            {
                Some("popup_closed")
            }
            (Menu::Closed, Menu::Closed) if target == hit && hit == dest && source != dest => {
                Some("foreground")
            }
            _ => None,
        }
    }
}

pub(super) fn compare(
    before: &Baseline,
    frame: &Evidence,
    same_view: bool,
    changed: bool,
) -> Facts {
    let foreground = frame.visible_foreground().map(identity);
    let mut facts = Facts {
        foreground_changed: before.foreground.zip(foreground).map(|(a, b)| a != b),
        background_route: before.action.and_then(|a| a.background_route),
        ..Default::default()
    };
    if same_view {
        facts.target_region_changed = before.action.and_then(|a| a.region?.changed(frame));
    }
    if same_view && before.dispatch_epoch.is_some_and(InputEpoch::is_monitored) {
        facts.shell_click_source = before
            .action
            .filter(|action| action.delivered_click)
            .and_then(|action| action.shell);
        facts.shell_transition = shell_transition(before, frame, facts.shell_click_source);
        if let (Some(action), Some(point), Some(target), Some(after)) = (
            before.action.filter(|a| a.from_shell && a.delivered_click),
            before.point,
            before.target,
            frame.input_state,
        ) {
            if changed
                && facts.foreground_changed == Some(true)
                && foreground == Some(target)
                && after.foreground == target
                && after.menu == Menu::Closed
                && after.still_current(&frame.windows, false)
                && frame.at(point).is_some_and(|w| {
                    identity(w) == target
                        && readback::click_hit(point, w, target, action.background_route.is_none())
                })
            {
                facts.click_foreground_observed = true;
                facts.click_transition = Some("foreground");
            }
        }
    }
    let Some((a, b)) = before.input_state.zip(frame.input_state) else {
        return facts;
    };
    if Some(a.foreground) != before.foreground || Some(b.foreground) != foreground {
        return facts;
    }
    facts.focus_changed = a
        .focus
        .zip(b.focus)
        .map(|(x, y)| x != y || a.foreground != b.foreground);
    if facts.focus_changed == Some(false) {
        facts.selection_changed = a.selection.zip(b.selection).map(|(x, y)| x != y);
    }
    if a.menu != Menu::Unknown && b.menu != Menu::Unknown {
        facts.menu_changed = Some(a.menu != b.menu);
    }
    let Some(action) = before.action.filter(|a| a.delivered_click) else {
        return facts;
    };
    if !same_view || !changed || !before.dispatch_epoch.is_some_and(InputEpoch::is_monitored) {
        return facts;
    }
    let Some((point, target)) = before.point.zip(before.target) else {
        return facts;
    };
    let Some(hit) = frame.at(point) else {
        return facts;
    };
    if !readback::click_hit(point, hit, b.foreground, action.background_route.is_none())
        || !b.still_current(&frame.windows, false)
    {
        return facts;
    }
    facts.click_foreground_observed = facts.foreground_changed == Some(true);
    if facts.click_transition.is_none() && facts.target_region_changed == Some(true) {
        facts.click_transition = Click {
            target,
            hit: identity(hit),
            before_owner: action.owner,
            after_owner: readback::popup_owner(hit, &frame.windows),
            former_gone: !frame.windows.iter().any(|w| identity(w) == target),
            before: a,
            after: b,
        }
        .transition();
    }
    facts
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::computer_use_tool::fast_live::tests::desktop_frame;

    const APP: Receiver = (1, 7, 123);
    const OTHER: Receiver = (2, 7, 123);

    fn state(foreground: Receiver, menu: Menu) -> State {
        State {
            foreground,
            focus: Some(5001),
            selection: None,
            caret: None,
            menu,
        }
    }

    #[test]
    fn fast_desktop_click_transition_requires_an_exact_popup_or_menu_relationship() {
        let mut click = Click {
            target: APP,
            hit: OTHER,
            before_owner: None,
            after_owner: None,
            former_gone: false,
            before: state(APP, Menu::Closed),
            after: state(OTHER, Menu::Closed),
        };
        assert_eq!(
            click.transition(),
            None,
            "same process cannot prove a popup"
        );
        click.after_owner = Some((1, 7, 124));
        assert_eq!(
            click.transition(),
            None,
            "a reused HWND is not its old owner"
        );
        click.after_owner = Some(APP);
        assert_eq!(click.transition(), Some("popup"));
        click.after_owner = None;
        click.before_owner = Some(OTHER);
        assert_eq!(
            click.transition(),
            None,
            "parent exposed but dialog still present"
        );
        click.former_gone = true;
        assert_eq!(click.transition(), Some("popup_closed"));
        click.before_owner = None;
        click.after = state(APP, Menu::Open(OTHER.0));
        assert_eq!(click.transition(), Some("menu"));
        click.hit.2 += 1;
        assert_eq!(click.transition(), None);
        click.hit = OTHER;
        click.after.menu = Menu::Open(3);
        assert_eq!(click.transition(), None);
        click.before = state(OTHER, Menu::Open(APP.0));
        click.after = state(OTHER, Menu::Closed);
        assert_eq!(click.transition(), Some("menu_closed"));
        click.after.menu = Menu::Unknown;
        assert_eq!(click.transition(), None);
        click.before = state(OTHER, Menu::Closed);
        click.after = state(APP, Menu::Closed);
        click.hit = APP;
        click.former_gone = false;
        assert_eq!(click.transition(), Some("foreground"));
    }

    #[test]
    fn fast_desktop_foreground_proof_requires_unobscured_nonmasked_pixels() {
        let mut f = desktop_frame();
        let target = f.windows[0].clone();
        let shown = |f: &Evidence| visible(&f.windows, f.view, &f.pixels, &target);
        assert!(shown(&f));
        let mut overlay = target.clone();
        overlay.id = 3;
        overlay.focused = false;
        f.windows.insert(0, overlay);
        assert!(!shown(&f));
        f.windows.remove(0);
        f.pixels = Arc::new(RgbaImage::new(1000, 250));
        assert!(!shown(&f));
    }

    #[test]
    fn fast_desktop_region_ignores_another_monitor_caret_and_masked_or_unmapped_pixels() {
        let mut frame = desktop_frame();
        frame.windows[0].dpi = 192;
        let p = (-500, 200);
        let region = Region::sample(&frame, &frame.windows[0], p).unwrap();
        let (x, y) = marker_pixel(frame.view, p).unwrap();
        let pixels = Arc::make_mut(&mut frame.pixels);
        let white = image::Rgba([255; 4]);
        pixels.put_pixel(700, 90, white);
        for row in 0..pixels.height() {
            pixels.put_pixel(x as u32, row, white);
        }
        assert_eq!(region.changed(&frame), Some(false));
        let pixels = Arc::make_mut(&mut frame.pixels);
        for row in 75..175 {
            for col in 200..300 {
                pixels.put_pixel(col, row, white);
            }
        }
        assert_eq!(region.changed(&frame), Some(true));
        Arc::make_mut(&mut frame.pixels).put_pixel(x as u32, y as u32, image::Rgba([0; 4]));
        assert_eq!(region.changed(&frame), None);
        Arc::make_mut(&mut frame.pixels).put_pixel(x as u32, y as u32, white);
        frame.displays = Arc::new(vec![[0, -50, 1000, 500]]);
        assert_eq!(region.changed(&frame), None);
    }

    #[test]
    fn fast_desktop_selection_and_focus_are_local_facts_not_input_or_text_proof() {
        let mut frame = desktop_frame();
        frame.input_state = Some(State {
            selection: Some(0),
            caret: Some((-500, 200)),
            ..state(APP, Menu::Closed)
        });
        let before = Baseline {
            action: Some(Action::prepare(&frame, &frame.windows[0], None, false)),
            ..Baseline::from_frame(&frame)
        };
        frame.number += 1;
        frame.input_state.as_mut().unwrap().selection = Some(37 << 16);
        before.compare(&mut frame, None).unwrap();
        let meta = frame.metadata();
        assert_eq!(meta["selectionActive"], true);
        assert_eq!(meta["selectionChanged"], true);
        assert_eq!(meta["focusChanged"], false);
        assert_eq!(meta["targetRegionChanged"], false);
        assert_eq!(meta["clickTransitionVerified"], false);
        assert!(!meta.to_string().contains("5001"));
        frame.input_state.as_mut().unwrap().focus = Some(5002);
        frame.topology += 1;
        before.compare(&mut frame, None).unwrap();
        let meta = frame.metadata();
        assert_eq!(meta["focusChanged"], true);
        assert!(meta["selectionChanged"].is_null());
        assert!(meta["targetRegionChanged"].is_null());
        assert_eq!(meta["sameView"], false);
        frame.input_state = None;
        frame.windows[0].observation_only = true;
        before.compare(&mut frame, None).unwrap();
        let meta = frame.metadata();
        assert!(meta["foregroundChanged"].is_null());
        assert!(meta["selectionActive"].is_null());
        assert!(meta["menuVisible"].is_null());
        assert_eq!(meta["clickForegroundObserved"], false);
    }
}
