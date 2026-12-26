//! One short, cancellable UI Automation probe for an approved numbered
//! frame. The result cannot be used as a click or a new observation.
use super::*;

fn project(frame: &Evidence, window: &WindowSnapshot, point: (i32, i32)) -> Option<(u32, u32)> {
    let view = frame.view;
    let (x, y) = point;
    if frame.redacted
        || frame.at(point) != Some(window)
        || view.width < 2
        || view.height < 2
        || view.image_height < 2
        || !window.focused
        || window.observation_only
        || window.minimized
    {
        return None;
    }
    let axis = |coordinate: i32, origin: i32, extent: i32| {
        let n = coordinate.checked_sub(origin)?;
        (0..extent)
            .contains(&n)
            .then(|| f64::from(n) / f64::from(extent - 1))
    };
    let u = axis(x, view.x, view.width)? * 1000.;
    let v = super::super::fast_frame::browser_y(
        axis(y, view.y, view.height)?,
        view.image_height as u32,
    ) * 1000.;
    let (u, v) = (u.round() as u32, v.round() as u32);
    // Round trip through the same header and physical mapping as a model
    // proposal. This also checks cropped views and negative monitor origins.
    let mut args = json!({"action":"highlight","frame":frame.number,"x":u,"y":v});
    if !crate::live_analysis::fast_control::valid_proposal(&args) {
        return None;
    }
    super::super::fast_frame::adapt(&mut args, view.image_height as u32).ok()?;
    let resolved = frame.point(&args, "x", "y").ok()?;
    // The public protocol uses integers on a 1000-unit grid. Every
    // candidate is at least 12x12 physical pixels. Reject a projection
    // outside the central area or on a different foreground receiver.
    (resolved.0.abs_diff(x) <= 3
        && resolved.1.abs_diff(y) <= 3
        && frame.at(resolved) == Some(window))
    .then_some((u, v))
}

impl Desktop {
    pub(crate) fn tint_guide(&self, number: u64, ink: [u8; 3]) {
        if let Ok(mut frames) = self.frames.lock() {
            if let Some(frame) = frames.back_mut().filter(|f| {
                f.published
                    && !f.reviewing
                    && f.number == number
                    && number > self.invalid_through.load(AtomicOrdering::Acquire)
                    && f.effective_start().elapsed() < self.max_age
            }) {
                frame.guide_ink = Some(ink);
            }
        }
    }

    pub(crate) async fn locate_button(&self, number: u64, name: String) -> Option<(u32, u32)> {
        // A slow or hung accessibility provider must not hold up later
        // observations. No detached retries, even after the timeout.
        static SLOT: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);
        let permit = SLOT.try_acquire().ok()?;
        let expires = Instant::now() + Duration::from_millis(175);
        let frame = {
            let frames = self.frames.lock().ok()?;
            let current = frames.back()?;
            if current.number != number
                || !current.published
                || current.reviewing
                || current.redacted
                || current.effective_start().elapsed() > Duration::from_secs(2)
                || current.epoch != physical_epoch()
            {
                return None;
            }
            current.clone()
        };
        let window = frame.focused()?.clone();
        if !window.focused
            || !frame.capture_mapping().current()
            || self.published_deadline(number)? <= expires
        {
            return None;
        }
        let lease = Arc::new(());
        let weak = Arc::downgrade(&lease);
        let epoch = frame.epoch;
        let task = tokio::task::spawn_blocking(move || {
            let _permit = permit;
            let valid = || {
                weak.strong_count() != 0 && Instant::now() < expires && physical_epoch() == epoch
            };
            let point = platform::named_button_center(&window, &name, valid)?;
            if !valid() || !frame.capture_mapping().current() {
                return None;
            }
            project(&frame, &window, point)
        });
        let remaining = expires.saturating_duration_since(Instant::now());
        let result = tokio::time::timeout(remaining, task).await.ok()?.ok()??;
        drop(lease);
        self.published_deadline(number)?;
        (self.frames.lock().ok()?.back()?.number == number && physical_epoch() == epoch)
            .then_some(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fast_button_proposal_round_trips_the_band_and_rejects_obscured_targets() {
        let mut frame = super::super::tests::desktop_frame();
        let window = frame.windows[0].clone();
        let center = (window.x + 300, window.y + 120);
        let (x, y) =
            project(&frame, &window, center).expect("unobscured button in a numbered view");
        let proposal = json!({"action":"highlight","frame":frame.number,"x":x,"y":y,"highlight_style":"arrow"});
        assert!(crate::live_analysis::fast_control::valid_proposal(
            &proposal
        ));
        // Non-integral target coordinates on a 4K monitor must survive
        // rounding without pointing at another button.
        let mut large = frame.clone();
        large.view.width = 3840;
        large.view.height = 2160;
        large.view.image_height = 810;
        assert!(project(&large, &window, (center.0 + 1, center.1 + 3)).is_some());
        assert!(project(&frame, &window, (20, 50)).is_none());
        frame.redacted = true;
        assert!(project(&frame, &window, center).is_none());
        frame.redacted = false;
        let mut cover = window.clone();
        cover.observation_only = true;
        cover.id = 555;
        frame.windows.insert(0, cover);
        assert!(project(&frame, &window, center).is_none());
        frame.windows.remove(0);
        frame.view.x = center.0 + 1;
        assert!(project(&frame, &window, center).is_none());
    }
}
