//! Start, Search and the taskbar are layers on a composed desktop. Keep
//! the whole approved scene in view across shell transitions. This file
//! neither samples a hidden surface nor issues input or control IDs.
use super::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Layer {
    Start,
    Search,
    Taskbar,
    Tray,
    Panel,
    Menu,
}

impl Layer {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Search => "search",
            Self::Taskbar => "taskbar",
            Self::Tray => "tray",
            Self::Panel => "panel",
            Self::Menu => "menu",
        }
    }

    pub(super) fn header(self) -> &'static str {
        match self {
            Self::Start => "FULL START",
            Self::Search => "FULL SEARCH",
            Self::Taskbar => "FULL TASKBAR",
            Self::Tray => "FULL TRAY",
            Self::Panel => "FULL PANEL",
            Self::Menu => "FULL MENU",
        }
    }

    pub(super) fn detect(windows: &[WindowSnapshot]) -> Option<Self> {
        let mut owners = windows.iter().filter(|w| w.focused);
        let active = owners.next()?;
        if owners.next().is_some() || active.observation_only || active.minimized {
            return None;
        }
        if let Some(surface) = platform::start::verified_surface(active) {
            return match surface {
                "start" => Some(Self::Start),
                "search" => Some(Self::Search),
                _ => None,
            };
        }
        if active.window_class == "#32768" {
            return Some(Self::Menu);
        }
        match platform::taskbar::surface(active)? {
            "taskbar" => Some(Self::Taskbar),
            "tray" => Some(Self::Tray),
            "shell_panel" => Some(Self::Panel),
            _ => None,
        }
    }
}

pub(super) fn reset_zoom(
    mode: Framing,
    previous: Option<&Evidence>,
    next: Option<Layer>,
    foreground: u64,
) -> bool {
    if !matches!(
        mode,
        Framing::Detail(..) | Framing::Aim(..) | Framing::Pointer(..)
    ) {
        return false;
    }
    let Some(last) = previous else {
        return next.is_some();
    };
    (last.shell.is_some() || next.is_some())
        && (last.shell != next
            || last.windows.iter().find(|w| w.focused).map(|w| w.id) != Some(foreground))
}

fn inside(w: &WindowSnapshot, (x, y): (i32, i32)) -> bool {
    w.x <= x
        && x < w.x.saturating_add_unsigned(w.width)
        && w.y <= y
        && y < w.y.saturating_add_unsigned(w.height)
}

impl Desktop {
    pub(in crate::tools) fn shell_overview(&self, number: u64) -> bool {
        self.frames.lock().ok().is_some_and(|frames| {
            frames.back().is_some_and(|frame| {
                frame.published
                    && frame.number == number
                    && frame.epoch == physical_epoch()
                    && frame.number > self.invalid_through.load(AtomicOrdering::Acquire)
                    && frame.effective_start().elapsed() < self.max_age
                    && frame.shell_full()
            })
        })
    }
}

impl Evidence {
    pub(super) fn outside_matches(&self, items: &[platform::Hint]) -> Vec<Value> {
        let mut result = Vec::new();
        if !self.shell_full() || self.shell == Some(Layer::Menu) {
            return result;
        }
        for hint in items
            .iter()
            .filter(|h| h.role == "visual_text" && super::locator::safe_category(&h.name))
        {
            let Some(region) = self.outside_region(hint.center) else {
                continue;
            };
            let value = json!({"match":hint.name,"region":region});
            if !result.contains(&value) {
                result.push(value);
            }
            if result.len() == 4 {
                break;
            }
        }
        result
    }

    pub(super) fn shell_full(&self) -> bool {
        self.shell.is_some()
            && self.framing == Framing::Full
            && self.view == self.mapping
            && self.visible_foreground().is_some()
            && !self.reviewing
    }

    /// Describe availability, not screen contents. Exclude gaps between
    /// monitors, all non-opaque pixels and the entire overlay rectangle.
    pub(super) fn describe_shell(&self, meta: &mut Value) {
        let Some(kind) = self.shell else {
            return;
        };
        let Some(front) = self.visible_foreground() else {
            return;
        };
        meta["shellLayer"] = json!(kind.name());
        if !self.shell_full() {
            meta["desktopContext"] = json!("limited_view");
            return;
        }
        let map = self.mapping;
        if map.width < 2
            || map.height < 2
            || map.image_width < 2
            || map.image_height < 2
            || self.pixels.dimensions() != (map.image_width as u32, map.image_height as u32)
        {
            return;
        }
        let mut visible = 0;
        let mut obscured = 0;
        let mut areas = [false; 4];
        for row in 0..36 {
            for col in 0..64 {
                let at = |start: i32, extent: i32, k: i32, steps: i32| {
                    start.saturating_add(
                        (i64::from(extent) * i64::from(2 * k + 1) / i64::from(2 * steps)) as i32,
                    )
                };
                let point = (
                    at(map.x, map.width, col, 64),
                    at(map.y, map.height, row, 36),
                );
                if inside(front, point)
                    || (!self.displays.is_empty()
                        && !self.displays.iter().any(|&[x, y, w, h]| {
                            point.0 >= x
                                && point.0 < x.saturating_add(w)
                                && point.1 >= y
                                && point.1 < y.saturating_add(h)
                        }))
                {
                    continue;
                }
                let Some((x, y)) = marker_pixel(map, point) else {
                    continue;
                };
                if self.pixels.get_pixel(x as u32, y as u32)[3] != 255 {
                    obscured += 1;
                    continue;
                }
                visible += 1;
                areas[usize::from(col >= 32) + 2 * usize::from(row >= 18)] = true;
            }
        }
        meta["desktopContext"] = json!(match (visible, obscured) {
            (0, 0) => "overlay_bounds_cover_view",
            (0, _) => "outside_masked",
            (_, 0) => "visible_outside",
            _ => "partly_masked",
        });
        let visible: Vec<_> = ["upper_left", "upper_right", "lower_left", "lower_right"]
            .into_iter()
            .zip(areas)
            .filter_map(|(name, visible)| visible.then_some(name))
            .collect();
        if !visible.is_empty() {
            meta["visibleOutsideRegions"] = json!(visible);
        }
    }

    /// Only a coarse direction outside the menu can reach the prompt.
    /// Never turn text in another window into a native target.
    pub(super) fn outside_region(&self, point: (i32, i32)) -> Option<&'static str> {
        if !self.shell_full() || inside(self.visible_foreground()?, point) {
            return None;
        }
        let (x, y) = marker_pixel(self.view, point)?;
        if self.pixels.get_pixel_checked(x as u32, y as u32)?[3] != 255 {
            return None;
        }
        if self
            .windows
            .iter()
            .find(|w| !w.minimized && inside(w, point))
            .is_some_and(|w| w.observation_only)
        {
            return None;
        }
        let x = usize::from(x >= self.view.image_width / 2);
        let y = usize::from(y >= self.view.image_height / 2);
        Some(["upper_left", "upper_right", "lower_left", "lower_right"][x + 2 * y])
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::desktop_frame;
    use super::*;

    #[test]
    fn fast_shell_scene_reports_visible_context_without_releasing_window_or_pixel_identity() {
        let mut frame = desktop_frame();
        frame.shell = Some(Layer::Start);
        frame.windows[0].title = "private window title".into();
        let meta = frame.metadata();
        assert_eq!(meta["desktopContext"], "visible_outside");
        assert_eq!(meta["shellLayer"], "start");
        assert_eq!(
            meta["visibleOutsideRegions"],
            json!(["upper_right", "lower_right"])
        );
        assert_eq!(meta["cropped"], false);
        assert!(!meta.to_string().contains("private window"));
        assert_eq!(frame.outside_region((600, 50)), Some("upper_right"));
        assert_eq!(frame.outside_region((-600, 50)), None);
        Arc::make_mut(&mut frame.pixels).fill(0);
        assert_eq!(frame.metadata()["desktopContext"], "outside_masked");
        assert_eq!(frame.outside_region((600, 50)), None);
        frame.framing = Framing::Detail(20, 10);
        assert_eq!(frame.metadata()["desktopContext"], "limited_view");
        assert!(frame.metadata().get("visibleOutsideRegions").is_none());
    }

    #[test]
    fn fast_shell_scene_full_frame_keeps_the_desktop_without_exposing_other_windows_as_controls() {
        let mut frame = desktop_frame();
        let mut popup = frame.windows[0].clone();
        popup.width = 560;
        popup.height = 310;
        popup.x = -280;
        popup.y = 45;
        popup.id = 12;
        frame.windows[0].focused = false;
        frame.windows.insert(0, popup);
        frame.shell = Some(Layer::Search);
        let pixels = Arc::make_mut(&mut frame.pixels);
        for y in 48..202 {
            for x in 360..640 {
                pixels.put_pixel(x, y, image::Rgba([32, 109, 184, 255]));
            }
        }
        let (_, _, ordinary) = masking::visible_luma(&frame).unwrap();
        assert!(ordinary.width() < 300 && ordinary.height() < 180);
        let (x, y, all) = masking::target_luma(&frame).unwrap();
        assert_eq!((x, y, all.dimensions()), (0, 0, (1000, 250)));
        assert_ne!(all.get_pixel(40, 50), all.get_pixel(820, 60));
        let jpeg =
            native_image::encode(&frame.pixels, frame.number, "FULL SEARCH", None, None).unwrap();
        use base64::Engine as _;
        let image = image::load_from_memory(
            &base64::engine::general_purpose::STANDARD
                .decode(jpeg.0)
                .unwrap(),
        )
        .unwrap()
        .into_rgb8();
        let band = super::super::super::fast_frame::BAND;
        assert_eq!(image.dimensions(), (1000, 250 + band));
        assert!(image.get_pixel(50, 110 + band)[0] < 30);
        assert!(image.get_pixel(920, 110 + band)[0] > 215);
        assert!(image.get_pixel(500, 110 + band)[2] > 150);
        let hints = vec![
            platform::Hint {
                role: "button",
                name: "query_term".into(),
                center: (660, 300),
            },
            platform::Hint {
                role: "visual_text",
                name: "secret title".into(),
                center: (640, 200),
            },
            platform::Hint {
                role: "visual_text",
                name: "plan".into(),
                center: (0, 190),
            },
            platform::Hint {
                role: "visual_text",
                name: "tab_target".into(),
                center: (500, 35),
            },
        ];
        assert_eq!(
            frame.outside_matches(&hints),
            vec![json!({"match":"tab_target","region":"upper_right"})]
        );
        assert!(label::project_hint(&frame, &frame.windows[0], (500, 35)).is_none());
        frame.windows[2].observation_only = true;
        frame.redacted = true;
        let pixels = Arc::make_mut(&mut frame.pixels);
        for row in 0..250 {
            for col in 640..1000 {
                pixels.put_pixel(col, row, image::Rgba([0; 4]));
            }
        }
        let (_, _, masked) = masking::target_luma(&frame).unwrap();
        assert_eq!(masked.get_pixel(800, 80)[0], 255);
        assert!(frame.outside_matches(&hints).is_empty());
        assert_eq!(frame.metadata()["desktopContext"], "partly_masked");
        frame.shell = None;
        assert!(masking::target_luma(&frame).unwrap().2.width() < 300);
    }

    #[test]
    fn fast_shell_scene_drops_an_old_zoom_on_entry_and_exit_only() {
        let mut frame = desktop_frame();
        for mode in [
            Framing::Aim(4, 5),
            Framing::Detail(4, 5),
            Framing::Pointer(4, 5),
        ] {
            frame.shell = None;
            assert!(reset_zoom(mode, Some(&frame), Some(Layer::Taskbar), 8));
            frame.shell = Some(Layer::Start);
            assert!(reset_zoom(mode, Some(&frame), Some(Layer::Search), 1));
            assert!(reset_zoom(mode, Some(&frame), None, 8));
            assert!(!reset_zoom(mode, Some(&frame), Some(Layer::Start), 1));
            assert!(!reset_zoom(Framing::Full, Some(&frame), None, 8));
        }
    }
}
