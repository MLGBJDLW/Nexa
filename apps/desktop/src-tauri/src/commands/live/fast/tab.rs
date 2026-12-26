//! macOS and Linux use the existing focused Browser Workspace. Never turn a
//! read-only monitor capture into permission to inject desktop input.
use super::*;
use crate::browser::BrowserState;
use nexa_core::{browser_runtime::BrowserControlOwner, tools::computer_use_tool::fast_frame};
use serde_json::{json, Value};
use std::sync::atomic::AtomicU64;

struct TabFrame {
    number: u64,
    id: String,
    map: fast_frame::BrowserFrameMap,
    at: Instant,
    data: String,
}

pub(super) struct Tab {
    state: BrowserState,
    session: String,
    conversation: String,
    tab: String,
    owner: String,
    last: Mutex<Option<String>>,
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
                    || self.last.lock().unwrap().as_ref() == Some(&call_id) =>
            {
                Ok(())
            }
            _ => Err(ENDED.into()),
        }
    }

    pub async fn sample(&self) -> Result<(String, bool), String> {
        self.check_focus()?;
        let started = Instant::now();
        let prior = self.frame.lock().unwrap().clone();
        let view = self
            .state
            .observe_fast(
                &self.session,
                &self.tab,
                &self.owner,
                prior.as_ref().map(|f| f.id.as_str()),
            )
            .await?;
        self.check_focus()?;
        if let Some(prior) = prior.filter(|f| f.id == view.observation_id) {
            return Ok((prior.data.clone(), false));
        }
        if view.viewport["elementRefInputAvailable"] != true
            || view.viewport["coordinateInputAvailable"] != true
        {
            return Err("Tab controls are not stable.".into());
        }
        let shot = view.screenshot.ok_or("No tab image")?;
        let number = self.next_number.fetch_add(1, Ordering::Relaxed);
        let (data, map) = tokio::task::spawn_blocking(move || {
            let encoded = fast_frame::mapped_browser_view(&shot.image_bytes, number)?;
            if encoded.1.capture != (shot.width, shot.height) {
                return Err::<_, String>("Browser screenshot dimensions changed.".into());
            }
            Ok(encoded)
        })
        .await
        .map_err(|_| ENDED)??;
        self.check_focus()?;
        *self.frame.lock().unwrap() = Some(Arc::new(TabFrame {
            number,
            id: view.observation_id,
            map,
            at: started,
            data: data.clone(),
        }));
        Ok((data, true))
    }

    pub async fn action(&self, call: &str, args: Value) -> Result<Value, String> {
        use crate::browser::state::FastPointError;
        self.check_focus().map_err(|_| "browser_owner_changed")?;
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
            .filter(|f| args["frame"] == f.number && f.at.elapsed() < Duration::from_secs(5))
            .ok_or(control_session::STALE_VIEW)?;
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
                FastPointError::Stale => control_session::STALE_VIEW,
                FastPointError::InvalidPoint => "browser_invalid_point",
                FastPointError::Unavailable => "browser_target_unavailable",
                FastPointError::OwnerChanged => "browser_owner_changed",
            })?;
        self.check_focus().map_err(|_| "browser_owner_changed")?;
        let result = json!({"action":action,"target":{"kind":"browser","session_id":self.session,"tab_id":self.tab},
            "observation_id":f.id,"target_ref":target});
        *self.frame.lock().unwrap() = None;
        *self.last.lock().unwrap() = Some(call.to_owned());
        Ok(result)
    }
}

impl Drop for Tab {
    fn drop(&mut self) {
        let _ = self.state.release_fast_control(
            &self.session,
            &self.owner,
            self.last.lock().unwrap().clone(),
        );
    }
}
