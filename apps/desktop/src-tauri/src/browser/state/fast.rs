//! A Fast proposal can only bind a point to a ref already present in its
//! observation. Page code cannot mint a new target for the permission check.
use super::*;
use nexa_core::live_analysis::fast_control::BrowserPointer;
use nexa_core::tools::computer_use_tool::fast_frame::BrowserFrameMap;

pub(super) const INPUT_TTL: Duration = Duration::from_secs(5);
const RENEW_AFTER: Duration = Duration::from_millis(2500);
pub(crate) enum FastPointError {
    Stale,
    InvalidPoint,
    Unavailable,
    OwnerChanged,
}

#[derive(Clone)]
pub(super) struct BoundPoint {
    pub(super) point: BrowserViewportPoint,
    call: String,
    gesture: BrowserPointer,
    target: String,
}

impl BoundPoint {
    pub(super) fn matches(
        &self,
        call: &str,
        action: &str,
        target: Option<&str>,
        button: Option<&str>,
        scroll: (i64, i64),
    ) -> bool {
        self.call == call
            && self.gesture.action == action
            && target == Some(self.target.as_str())
            && self.gesture.button == button
            && (self.gesture.scroll_x, self.gesture.scroll_y) == scroll
    }
}

impl StoredObservation {
    fn available(&self, tab: &str, generation: u64) -> bool {
        self.tab_id == tab
            && self.lease_generation == generation
            && !self.claimed_for_action
            && self.fast_pointer.is_none()
            && self.created_at.elapsed() < INPUT_TTL
            && self.viewport["elementRefInputAvailable"] == true
            && self.coordinate_fingerprint.is_some()
    }

    pub(super) fn reusable_for(&self, new: &Self) -> bool {
        self.available(&new.tab_id, new.lease_generation)
            && self.created_at.elapsed() < RENEW_AFTER
            && self.url == new.url
            && self.viewport == new.viewport
            && self.screenshot_size == new.screenshot_size
            && self.user_epoch == new.user_epoch
            && self.screenshot_hash == new.screenshot_hash
            && self.dom_fingerprint == new.dom_fingerprint
            && self.interaction_fingerprint == new.interaction_fingerprint
            && self.coordinate_fingerprint == new.coordinate_fingerprint
            && self
                .elements
                .iter()
                .map(|e| &e.element_ref)
                .eq(new.elements.iter().map(|e| &e.element_ref))
    }
}

impl BrowserState {
    pub(crate) async fn observe_fast(
        &self,
        session: &str,
        tab: &str,
        owner: &str,
        previous: Option<&str>,
        previous_call: Option<&str>,
    ) -> Result<BrowserObservationPayload, String> {
        // A normal acquire clears every observation. Refreshing an existing
        // owner must neither invalidate the original id nor re-acquire it
        // after takeover. The normal before/after capture checks still run.
        let begin = async {
            if previous.is_none() {
                let expected = previous_call.map_or(BrowserControlOwner::None, |call| {
                    BrowserControlOwner::Agent {
                        call_id: call.to_owned(),
                    }
                });
                self.acquire_observer(session, owner, Some(expected))?;
            }
            self.wait_until_workspace_visible(session, tab).await
        };
        observe_across_navigation(
            begin,
            || self.stable_fast_observation(session, tab, owner, previous),
            || self.agent_lease_generation(session, tab, owner),
            BROWSER_FINAL_OBSERVATION_TIMEOUT,
        )
        .await
    }

    async fn stable_fast_observation(
        &self,
        session: &str,
        tab: &str,
        owner: &str,
        previous: Option<&str>,
    ) -> Result<BrowserObservationPayload, String> {
        // Retry only capture instability, never an action or lost ownership.
        // All attempts share the navigation deadline and the original lease.
        let options = BrowserObservationOptions::default();
        let mut prior = previous.map(str::to_owned);
        let generation = self.agent_lease_generation(session, tab, owner)?;
        for delay in [0, 60, 160] {
            if delay > 0 {
                tokio::time::sleep(Duration::from_millis(delay)).await;
                self.revalidate_agent_lease(session, tab, owner, generation)?;
            }
            let view = match self
                .observe_once(session, tab, owner, &options, prior.as_deref())
                .await
            {
                Err(e) if e == UNSTABLE_CAPTURE => continue,
                other => other?,
            };
            if view.viewport["privateInputVisible"] != false {
                return Err(
                    "Tab sharing stopped for a private input. Complete it manually.".into(),
                );
            }
            if view.viewport["elementRefInputAvailable"] == true
                && view.viewport["coordinateInputAvailable"] == true
            {
                return Ok(view);
            }
            prior = Some(view.observation_id);
        }
        Err("Tab controls did not settle. No input was sent.".into())
    }

    pub(crate) async fn bind_fast_point(
        &self,
        session: &str,
        tab: &str,
        owner: &str,
        id: &str,
        call: &str,
        map: BrowserFrameMap,
        proposal: serde_json::Value,
    ) -> Result<(BrowserPointer, String), FastPointError> {
        use FastPointError::*;
        let gesture = BrowserPointer::from_proposal(&proposal).ok_or(InvalidPoint)?;
        let (_, x, y) = map
            .point(serde_json::json!({
                "action":proposal["action"], "frame":proposal["frame"],
                "x":proposal["x"], "y":proposal["y"]
            }))
            .map_err(|_| InvalidPoint)?;
        let generation = self
            .agent_lease_generation(session, tab, owner)
            .map_err(|_| OwnerChanged)?;
        self.require_visible_focused_host_window()
            .map_err(|_| OwnerChanged)?;
        let (point, input) = {
            let runtime = self.inner.lock().map_err(|_| Stale)?;
            let obs = runtime
                .sessions
                .get(session)
                .and_then(|s| s.observations.get(id))
                .filter(|obs| obs.available(tab, generation) && obs.screenshot_size == map.capture)
                .ok_or(Stale)?;
            let point = BrowserCoordinateSpace::Unit
                .project(
                    BrowserViewportPoint { x, y },
                    &obs.viewport,
                    obs.screenshot_size,
                )
                .map_err(|_| InvalidPoint)?;
            let input = serde_json::json!({
                "action":gesture.action, "point":point, "userEpoch":obs.user_epoch,
                "interactionFingerprint":obs.interaction_fingerprint,
                "coordinateFingerprint":obs.coordinate_fingerprint
            });
            (point, input)
        };
        let js = format!("window.__NEXA_BROWSER_RUNTIME__.resolveObservedPointer({input})");
        let target = self
            .dispatch_agent_action(session, tab, id, owner, &js)
            .map_err(|_| Stale)?
            .resolve()
            .await
            .map_err(|_| Unavailable)?
            .as_str()
            .ok_or(Unavailable)?
            .to_owned();
        self.require_visible_focused_host_window()
            .map_err(|_| OwnerChanged)?;
        let mut runtime = self.inner.lock().map_err(|_| Stale)?;
        let active = runtime.sessions.get_mut(session).ok_or(Stale)?;
        require_agent_tab_surface(active, tab).map_err(|_| OwnerChanged)?;
        if active.control_lease.generation() != generation
            || !matches!(active.control_lease.owner(),BrowserControlOwner::Agent{call_id} if call_id==owner)
        {
            return Err(OwnerChanged);
        }
        let obs = active
            .observations
            .get_mut(id)
            .filter(|o| o.available(tab, generation))
            .ok_or(Stale)?;
        if !obs
            .elements
            .iter()
            .any(|e| e.element_ref == target && e.visible && e.enabled)
        {
            return Err(Unavailable);
        }
        obs.fast_pointer = Some(BoundPoint {
            point,
            call: call.to_owned(),
            gesture,
            target: target.clone(),
        });
        Ok((gesture, target))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn fast_browser_cache_never_rebinds_an_old_frame_after_a_page_change_or_takeover() {
        let first = StoredObservation {
            #[cfg(windows)]
            pointer_focus: crate::browser::system_pointer::ObservedPointerFocus::unavailable(),
            #[cfg(windows)]
            delivery: BrowserInputDelivery::default(),
            created_at: Instant::now(),
            tab_id: "tab".into(),
            url: "about:blank".into(),
            dom_fingerprint: "dom".into(),
            screenshot_hash: "image".into(),
            screenshot_size: (1280, 720),
            interaction_fingerprint: "state".into(),
            coordinate_fingerprint: Some("grid".into()),
            user_epoch: 2,
            lease_generation: 5,
            elements: Arc::default(),
            viewport: json!({"width":640,"height":360,"elementRefInputAvailable":true}),
            options: BrowserObservationOptions::default(),
            claimed_for_action: false,
            fast_pointer: None,
        };
        let mut candidate = first.clone();
        candidate.created_at = Instant::now();
        assert!(first.reusable_for(&candidate));
        for change in [
            |o: &mut StoredObservation| o.user_epoch += 1,
            |o: &mut StoredObservation| o.lease_generation += 1,
            |o: &mut StoredObservation| o.interaction_fingerprint.push('!'),
            |o: &mut StoredObservation| o.coordinate_fingerprint = None,
            |o: &mut StoredObservation| o.dom_fingerprint.push('!'),
            |o: &mut StoredObservation| o.screenshot_hash.push('!'),
            |o: &mut StoredObservation| o.screenshot_size.0 += 1,
            |o: &mut StoredObservation| o.viewport["deviceScaleFactor"] = json!(1.5),
            |o: &mut StoredObservation| o.tab_id.push('!'),
            |o: &mut StoredObservation| o.url.push('!'),
            |o: &mut StoredObservation| o.created_at -= RENEW_AFTER,
            |o: &mut StoredObservation| o.claimed_for_action = true,
        ] {
            let mut old = first.clone();
            change(&mut old);
            assert!(!old.reusable_for(&candidate));
        }
    }

    #[test]
    fn fast_browser_binding_is_exclusive_to_the_approved_point_and_action() {
        let b = BoundPoint {
            point: BrowserViewportPoint { x: 25., y: 50. },
            call: "a".into(),
            gesture: BrowserPointer {
                action: "click",
                button: Some("right"),
                scroll_x: 0,
                scroll_y: 0,
            },
            target: "r".into(),
        };
        let right = Some("right");
        assert!(b.matches("a", "click", Some("r"), right, (0, 0)));
        assert!(!b.matches("b", "click", Some("r"), right, (0, 0)));
        assert!(!b.matches("a", "move", Some("r"), right, (0, 0)));
        assert!(!b.matches("a", "click", Some("other"), right, (0, 0)));
        assert!(!b.matches("a", "click", None, right, (0, 0)));
        assert!(!b.matches("a", "click", Some("r"), None, (0, 0)));
        assert!(!b.matches("a", "double_click", Some("r"), right, (0, 0)));
        assert!(!b.matches("a", "click", Some("r"), right, (0, 100)));
    }

    #[test]
    fn fast_browser_maps_numbered_points_to_css_once_across_capture_geometries() {
        for width in [640u32, 960, 1280, 1920, 2560] {
            for ratio in [9, 10] {
                let height = width * ratio / 16;
                for dpr in [1., 1.25, 1.5, 2.] {
                    let capture = (
                        (width as f64 * dpr).round() as u32,
                        (height as f64 * dpr).round() as u32,
                    );
                    let shrink = (1280. / capture.0 as f64).min(1.);
                    let map = BrowserFrameMap {
                        capture,
                        content: (
                            (capture.0 as f64 * shrink).round() as u32,
                            (capture.1 as f64 * shrink).round() as u32,
                        ),
                    };
                    let viewport = json!({"width":width,"height":height,"deviceScaleFactor":dpr});
                    for (nx, ny) in [(0., 0.), (0.201, 0.812), (0.5, 0.5), (0.88, 0.17), (1., 1.)] {
                        let banded = nexa_core::tools::computer_use_tool::fast_frame::browser_y(
                            ny,
                            map.content.1,
                        );
                        let (_,x,y)=map.point(json!({"action":"click","frame":1001,"x":nx*1000.,"y":banded*1000.})).unwrap();
                        let (_,wheel_x,wheel_y)=map.point(json!({"action":"scroll","frame":1001,"x":nx*1000.,"y":banded*1000.})).unwrap();
                        assert_eq!((wheel_x, wheel_y), (x, y));
                        let css = BrowserCoordinateSpace::Unit
                            .project(BrowserViewportPoint { x, y }, &viewport, capture)
                            .unwrap();
                        assert!((0.0..width as f64).contains(&css.x));
                        assert!((0.0..height as f64).contains(&css.y));
                        assert!((css.x - nx * width as f64).abs() <= 1.01);
                        assert!((css.y - ny * height as f64).abs() <= 1.01);
                    }
                }
            }
        }
    }
}
