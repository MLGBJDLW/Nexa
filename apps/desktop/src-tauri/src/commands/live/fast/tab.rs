//! macOS and Linux use the existing focused Browser Workspace. Never turn a
//! read-only monitor capture into permission to inject desktop input.
use super::*;
use crate::browser::BrowserState;
use nexa_core::{browser_runtime::BrowserControlOwner, tools::computer_use_tool::fast_frame};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::AtomicU64;

// Local, bounded projection of already observed controls. Do not keep or
// return accessible names, field values, URLs, page text or raw selectors.
type Controls = HashMap<blake3::Hash, (bool, Option<bool>)>;

fn control_changes(before: &Controls, after: &Controls, target: blake3::Hash) -> Value {
    let mut added = 0;
    let mut changed = 0;
    for (id, state) in after {
        match before.get(id) {
            None => added += 1,
            Some(old) if old != state => changed += 1,
            _ => {}
        }
    }
    let target_changed = before
        .get(&target)
        .zip(after.get(&target))
        .map(|(a, b)| a != b);
    json!({"added":added,"removed":before.len() + added - after.len(),"stateChanged":changed,
        "targetStateChanged":target_changed})
}

struct TabFrame {
    number: u64,
    id: String,
    map: fast_frame::BrowserFrameMap,
    at: Instant,
    data: String,
    pixels: blake3::Hash,
    capture_ms: u64,
    page: blake3::Hash,
    controls: Arc<Controls>,
    submissions: std::collections::HashSet<blake3::Hash>,
    closures: std::collections::HashSet<blake3::Hash>,
}

struct Dispatch {
    call: String,
    frame: u64,
    pixels: blake3::Hash,
    page: blake3::Hash,
    target: blake3::Hash,
    controls: Arc<Controls>,
}

pub(super) struct Tab {
    state: BrowserState,
    session: String,
    conversation: String,
    tab: String,
    owner: String,
    last: Mutex<Option<Dispatch>>,
    frame: Mutex<Option<Arc<TabFrame>>>,
    next_number: AtomicU64,
    pub gate: tokio::sync::Mutex<()>,
}

impl Tab {
    pub fn open(app: &AppHandle, conversation: &str) -> Result<Self, String> {
        let state = app.state::<BrowserState>().inner().clone();
        let mut sessions = state.list_sessions()?.into_iter().filter(|s| {
            s.workspace_visible
                && !s.cleanup_pending
                && s.active_tab_id.is_some()
                && s.conversation_id.is_some()
                && (conversation.starts_with("fast-control-")
                    || s.conversation_id.as_deref() == Some(conversation))
        });
        let active = sessions
            .next()
            .ok_or("Open a visible Nexa Browser tab first.")?;
        if sessions.next().is_some() || !matches!(active.control_owner, BrowserControlOwner::None) {
            return Err(
                "Keep one Browser Workspace visible and release manual control first.".into(),
            );
        }
        Ok(Self {
            state,
            session: active.id,
            tab: active.active_tab_id.ok_or("Select a visible browser tab")?,
            owner: format!("fast-view-{}", uuid::Uuid::new_v4()),
            conversation: active.conversation_id.ok_or(ENDED)?,
            last: Mutex::default(),
            frame: Mutex::default(),
            next_number: AtomicU64::new(1000),
            gate: Default::default(),
        })
    }

    pub fn owner_conversation(&self) -> &str {
        &self.conversation
    }

    pub fn check_focus(&self) -> Result<(), String> {
        let session = self.state.session_info(&self.session)?;
        if session.conversation_id.as_deref() != Some(&self.conversation)
            || session.active_tab_id.as_ref() != Some(&self.tab)
            || !session.workspace_visible
            || session.cleanup_pending
        {
            return Err(ENDED.into());
        }
        match session.control_owner {
            BrowserControlOwner::None
                if self.frame.lock().unwrap().is_none() && self.last.lock().unwrap().is_none() =>
            {
                Ok(())
            }
            BrowserControlOwner::Agent { call_id }
                if call_id == self.owner
                    || self
                        .last
                        .lock()
                        .unwrap()
                        .as_ref()
                        .is_some_and(|last| last.call == call_id) =>
            {
                Ok(())
            }
            _ => Err(ENDED.into()),
        }
    }

    // The watcher and the post-action readback share the gate, observation
    // cache and frame clock. Only an actual capture may advance that clock.
    pub async fn sample(&self, readback: bool) -> Result<control_session::View, String> {
        self.check_focus()?;
        let started = Instant::now();
        let prior = self.frame.lock().unwrap().clone();
        let previous_call = self
            .last
            .lock()
            .unwrap()
            .as_ref()
            .map(|last| last.call.clone());
        let view = self
            .state
            .observe_fast(
                &self.session,
                &self.tab,
                &self.owner,
                // Even an unsent, rejected proposal needs a new observation.
                // A cached image with an old number cannot reopen the sequence.
                prior.as_ref().filter(|_| !readback).map(|f| f.id.as_str()),
                previous_call.as_deref(),
            )
            .await?;
        self.check_focus()?;
        if let Some(prior) = prior.filter(|f| f.id == view.observation_id) {
            return Ok(self.view(&prior, readback, false));
        }
        let observed = Instant::now();
        let page = blake3::hash(view.url.as_bytes());
        let controls = view
            .elements
            .iter()
            .filter(|el| el.visible)
            .take(300)
            .map(|el| {
                (
                    blake3::hash(el.element_ref.as_bytes()),
                    (el.enabled, el.checked.as_ref().and_then(Value::as_bool)),
                )
            })
            .collect::<Controls>();
        let submissions = view
            .elements
            .iter()
            .filter(|el| {
                el.visible
                    && (el.input_type.as_deref() == Some("submit")
                        || control_session::submission_label(&el.name))
            })
            .map(|el| blake3::hash(el.element_ref.as_bytes()))
            .collect();
        let closures = view
            .elements
            .iter()
            .filter(|el| el.visible && control_session::close_label(&el.name))
            .map(|el| blake3::hash(el.element_ref.as_bytes()))
            .collect();
        let shot = view.screenshot.ok_or("No tab image")?;
        let masks: Vec<[f64; 4]> = serde_json::from_value(view.viewport["opaqueAreas"].clone())
            .map_err(|_| "Invalid private browser regions.")?;
        let number = self.next_number.fetch_add(1, Ordering::Relaxed);
        let (data, map, pixels) = tokio::task::spawn_blocking(move || {
            let encoded = fast_frame::masked_browser_view(&shot.image_bytes, number, &masks)?;
            if encoded.1.capture != (shot.width, shot.height) {
                return Err::<_, String>("Browser screenshot dimensions changed.".into());
            }
            Ok(encoded)
        })
        .await
        .map_err(|_| ENDED)??;
        self.check_focus()?;
        let frame = Arc::new(TabFrame {
            number,
            id: view.observation_id,
            map,
            at: observed,
            data,
            pixels,
            page,
            capture_ms: started.elapsed().as_millis() as u64,
            controls: Arc::new(controls),
            submissions,
            closures,
        });
        *self.frame.lock().unwrap() = Some(frame.clone());
        Ok(self.view(&frame, readback, true))
    }

    fn view(&self, frame: &TabFrame, readback: bool, renewed: bool) -> control_session::View {
        // New labels and renewed leases must never count as visual progress.
        // Compare against the dispatched pixels even if the watcher sampled first.
        let changed = if readback {
            self.last
                .lock()
                .unwrap()
                .as_ref()
                .is_some_and(|last| frame.number > last.frame && frame.pixels != last.pixels)
        } else {
            renewed
        };
        control_session::View {
            number: frame.number,
            jpeg: frame.data.clone(),
            changed,
        }
    }

    pub fn metadata(&self, number: u64) -> Option<Value> {
        let frame = self
            .frame
            .lock()
            .ok()?
            .clone()
            .filter(|f| f.number == number)?;
        let last = self.last.lock().ok()?;
        let before = last.as_ref().filter(|b| b.frame < number);
        let changes = before
            .filter(|b| b.page == frame.page)
            .map(|b| control_changes(&b.controls, &frame.controls, b.target));
        Some(
            json!({"surface":"browser","backend":"browser","sameReceiver":before.map(|b|b.page==frame.page),"frame":number,"captureMs":frame.capture_ms,
            "ageMs":frame.at.elapsed().as_millis() as u64, "controlChanges":changes,
            "baselineFrame":before.map(|b|b.frame),"pageChanged":before.map(|b|b.page!=frame.page),
            "image":frame.map.image_metadata()}),
        )
    }

    pub async fn action(&self, call: &str, mut args: Value) -> Result<(Value, bool), String> {
        use crate::browser::state::FastPointError;
        self.check_focus().map_err(|_| control_session::TAB_LOST)?;
        if !matches!(args["action"].as_str(), Some("click" | "highlight"))
            && !(cfg!(windows) && args["action"] == "move")
        {
            return Err("browser_input_unsupported".into());
        }
        let f = self
            .frame
            .lock()
            .unwrap()
            .clone()
            .filter(|f| {
                args["frame"] == f.number && f.at.elapsed() < crate::browser::state::FAST_INPUT_TTL
            })
            .ok_or(control_session::TAB_STALE)?;
        // The browser binder accepts only action/frame/x/y. Review hints
        // have already been validated and must not change the bound point.
        let close = args["intent"] == "close";
        if args["action"] == "click" && (close || args["intent"] == "submit") {
            args.as_object_mut()
                .ok_or(control_session::TAB_INVALID)?
                .remove("intent");
        }
        let (action, target) = self
            .state
            .bind_fast_point(
                &self.session,
                &self.tab,
                &self.owner,
                &f.id,
                call,
                f.map,
                args,
            )
            .await
            .map_err(|e| match e {
                FastPointError::Stale => control_session::TAB_STALE,
                FastPointError::InvalidPoint => control_session::TAB_INVALID,
                FastPointError::Unavailable => control_session::TAB_UNAVAILABLE,
                FastPointError::OwnerChanged => control_session::TAB_LOST,
            })?;
        self.check_focus().map_err(|_| control_session::TAB_LOST)?;
        if action == "click" && !close && f.closures.contains(&blake3::hash(target.as_bytes())) {
            *self.frame.lock().unwrap() = None;
            return Err(control_session::TAB_INVALID.into());
        }
        let result = json!({"action":action,"target":{"kind":"browser","session_id":self.session,"tab_id":self.tab},
            "observation_id":f.id,"target_ref":target});
        *self.frame.lock().unwrap() = None;
        *self.last.lock().unwrap() = Some(Dispatch {
            call: call.to_owned(),
            frame: f.number,
            pixels: f.pixels,
            page: f.page,
            controls: f.controls.clone(),
            target: blake3::hash(target.as_bytes()),
        });
        let submit = action == "click" && f.submissions.contains(&blake3::hash(target.as_bytes()));
        Ok((result, submit))
    }
}

#[test]
fn fast_control_delta_drops_control_identity_and_distinguishes_removal_from_change() {
    let id = |name: &str| blake3::hash(name.as_bytes());
    let before = Controls::from([
        (id("first"), (true, Some(false))),
        (id("other"), (true, None)),
    ]);
    let after = Controls::from([
        (id("first"), (true, Some(true))),
        (id("new"), (false, None)),
    ]);
    assert_eq!(
        control_changes(&before, &after, id("first")),
        json!({"added":1,"removed":1,"stateChanged":1,"targetStateChanged":true})
    );
    assert!(control_changes(&before, &after, id("other"))["targetStateChanged"].is_null());
}

impl Drop for Tab {
    fn drop(&mut self) {
        let _ = self.state.release_fast_control(
            &self.session,
            &self.owner,
            self.last
                .lock()
                .unwrap()
                .as_ref()
                .map(|last| last.call.clone()),
        );
    }
}
