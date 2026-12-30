use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

pub use nexa_core::browser_runtime::{
    BrowserBounds, BrowserControlOwner, BrowserElement, BrowserElementBounds, ControlLease,
};
use nexa_core::browser_runtime::{
    BrowserFrameLimitations, BrowserObservation as CoreBrowserObservation,
    BrowserObservationCoverage, BrowserObservationOptions, BrowserScreenshot,
    BrowserSession as CoreBrowserSession, BrowserTab as CoreBrowserTab, BrowserTextMatch,
    BROWSER_FINAL_OBSERVATION_TIMEOUT,
};
use nexa_core::tools::run_shell_tool::{managed_loopback_permits, ManagedLoopbackPermit};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager, Webview};
use tokio::sync::{Mutex as AsyncMutex, OwnedSemaphorePermit, Semaphore};
use url::Url;

use super::network_proxy::BrowserNetworkProxy;
use super::operation_progress::{BrowserOperationPhase, BrowserOperationProgress};
use super::policy::{
    classify_agent_action, form_navigation_approval_key, managed_permit_matches_url,
    normalize_browser_url, normalize_browser_url_candidate, validate_agent_network_url_with_permit,
    BrowserActionRisk, NavigationActor,
};
use super::presentation::PresentationGuard;
use super::webview_host::{
    capture_webview_image, create_child_webview, dispatch_eval_json, dispatch_trusted_key,
    dispatch_trusted_pointer_click, eval_json, insert_trusted_text, trusted_key_input_match,
    BrowserCapturePlan, BrowserChildWebview, BrowserSurfaceFlight, BrowserSurfaceGate,
    BrowserTrustedInputGuard, PendingEvalJson, TrustedInputEventBudget, TrustedInputMatch,
};
#[cfg(windows)]
use super::windows_profile::ProfileRelease;

pub const BROWSER_EVENT: &str = "browser:event";
// DOM geometry and pointer events use layout-viewport CSS pixels. Chromium's
// Input.dispatchMouseEvent origin follows the visual viewport after pinch/pan.
#[cfg(windows)]
fn cdp_point(bounds: &BrowserElementBounds, viewport: &serde_json::Value) -> (f64, f64) {
    (
        bounds.x + bounds.width / 2.0 - viewport["visualOffsetX"].as_f64().unwrap_or_default(),
        bounds.y + bounds.height / 2.0 - viewport["visualOffsetY"].as_f64().unwrap_or_default(),
    )
}

const MAX_OBSERVATIONS: usize = 64;
mod fast;
mod settle;
pub(crate) const FAST_INPUT_TTL: Duration = fast::INPUT_TTL;
pub(crate) use fast::FastPointError;
const MAX_BROWSER_TABS_PER_SESSION: usize = 16;

pub(super) fn snapshot_document_ready(
    value: &serde_json::Value,
    target_url: &str,
    loading: bool,
) -> bool {
    if !matches!(
        value.get("readyState").and_then(|value| value.as_str()),
        Some("interactive" | "complete")
    ) {
        return false;
    }
    let Some(url) = value.get("url").and_then(|value| value.as_str()) else {
        return false;
    };
    // During navigation an old document (especially the factory's blank page)
    // can still answer eval. Once settled, history.pushState may change its URL.
    if url == "about:blank" && target_url != "about:blank" {
        return false;
    }
    !loading || url == target_url
}

/// A moving region invalidates that region of the screenshot. A viewport or
/// navigation change invalidates every coordinate in the observation.
pub(super) fn confirmed_coordinate_cells(before: &str, after: &str) -> Option<String> {
    let (header, before) = before.split_once(':')?;
    let (confirmed_header, after) = after.split_once(':')?;
    if header != confirmed_header {
        return None;
    }
    let before: Vec<_> = before.split(',').collect();
    let after: Vec<_> = after.split(',').collect();
    if before.len() != after.len() {
        return None;
    }
    let cells: Vec<_> = before
        .iter()
        .zip(after)
        .map(|(a, b)| if *a == b { b } else { "" })
        .collect();
    cells
        .iter()
        .any(|cell| !cell.is_empty())
        .then(|| format!("{header}:{}", cells.join(",")))
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct BrowserPageSnapshot {
    url: String,
    title: String,
    #[serde(default)]
    ready_state: Option<String>,
    text: String,
    #[serde(default)]
    text_match: Option<BrowserTextMatch>,
    viewport: serde_json::Value,
    history_length: usize,
    user_epoch: u64,
    dom_fingerprint: String,
    interaction_fingerprint: String,
    coordinate_fingerprint: String,
    elements: Vec<BrowserElement>,
    #[serde(default)]
    observation_coverage: Option<BrowserObservationCoverage>,
    #[serde(default)]
    frame_limitations: Option<BrowserFrameLimitations>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BrowserVisualWitness {
    url: String,
    private_input_visible: bool,
    opaque_areas: serde_json::Value,
    interaction_fingerprint: String,
    coordinate_fingerprint: String,
    user_epoch: u64,
    text_match: Option<BrowserTextMatch>,
}

const UNSTABLE_CAPTURE: &str =
    "stale observation: page changed while its visual evidence was captured; observe again";

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct BrowserHistoryTarget {
    key: String,
    url: String,
}

#[derive(Clone, Copy)]
pub(super) enum BrowserHistoryDirection {
    Back,
    Forward,
}

impl BrowserHistoryDirection {
    fn offset(self) -> i8 {
        match self {
            Self::Back => -1,
            Self::Forward => 1,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Back => "back",
            Self::Forward => "forward",
        }
    }
}

pub type BrowserObservationPayload = CoreBrowserObservation;

pub struct BrowserActOutcome {
    pub observation: BrowserObservationPayload,
    pub effect_observed: bool,
    pub pointer_delivery: Option<&'static str>,
    pub interaction: nexa_core::observed_interaction::InteractionReceipt,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrowserActFailurePhase {
    PreCommit,
    EffectMayHaveOccurred,
}

#[derive(Debug)]
pub struct BrowserActFailure {
    pub phase: BrowserActFailurePhase,
    pub observation_consumed: bool,
    pub message: String,
}

impl BrowserActFailure {
    pub fn effect_may_have_occurred(&self) -> bool {
        self.phase == BrowserActFailurePhase::EffectMayHaveOccurred
    }
}

/// Navigation invalidates observations without transferring control. A read-only
/// observation may restart on that transition, but never reclaim user control or
/// replay the input that initiated navigation.
pub(super) async fn observe_across_navigation<T, B, F, Fut, L>(
    begin: B,
    mut observe: F,
    lease: L,
    timeout: Duration,
) -> Result<T, String>
where
    B: std::future::Future<Output = Result<(), String>>,
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<T, String>>,
    L: Fn() -> Result<u64, String>,
{
    let deadline = tokio::time::Instant::now() + timeout;
    // Bind this call once before reading its lease. Acquiring from inside the
    // observation future made every subsequent call fail against its predecessor.
    // Never reacquire during retries: real user takeover must still cancel them.
    tokio::time::timeout_at(deadline, begin)
        .await
        .map_err(|_| {
            "Browser workspace did not become available before the observation deadline".to_string()
        })??;
    loop {
        let generation = lease()?;
        let result = tokio::time::timeout_at(deadline, observe())
            .await
            .map_err(|_| {
                "Browser page did not become stably observable before the observation deadline"
                    .to_string()
            })?;
        let current_generation = lease()?;
        if current_generation == generation {
            return result;
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("Browser page kept navigating during observation".into());
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

#[derive(Debug, Clone, Default)]
pub struct BrowserActCommitTracker(nexa_core::observed_interaction::InteractionCommit);

impl BrowserActCommitTracker {
    pub(super) fn mark_observation_consumed(&self) {
        self.0.consume_observation();
    }
    pub(super) fn mark_committed(&self) {
        self.0.before_effect();
    }
    pub(super) fn confirm_input_sent(&self) {
        self.0.confirm_input_sent();
    }
    pub(super) fn effect_may_have_occurred(&self) -> bool {
        self.0.effect_may_have_occurred()
    }
    pub(super) fn observation_consumed(&self) -> bool {
        self.0.observation_consumed()
    }
    pub(super) fn completed(
        &self,
        changed: bool,
        action: &str,
    ) -> nexa_core::observed_interaction::InteractionReceipt {
        use nexa_core::observed_interaction::{ObservedEvidence, RequestedCondition};
        self.0.completed(
            ObservedEvidence::from_changed(changed),
            if matches!(
                action,
                "set_checked" | "select" | "upload_files" | "highlight"
            ) {
                RequestedCondition::Matched
            } else {
                RequestedCondition::NotRequested
            },
        )
    }

    pub(super) fn failure_interaction(
        &self,
        action: &str,
    ) -> nexa_core::observed_interaction::InteractionReceipt {
        let mut receipt = self.0.failure();
        if matches!(
            action,
            "set_checked" | "select" | "upload_files" | "highlight"
        ) {
            receipt.condition = nexa_core::observed_interaction::RequestedCondition::Pending;
        }
        receipt
    }

    pub fn failure(&self, message: String) -> BrowserActFailure {
        BrowserActFailure {
            phase: if self.effect_may_have_occurred() {
                BrowserActFailurePhase::EffectMayHaveOccurred
            } else {
                BrowserActFailurePhase::PreCommit
            },
            observation_consumed: self.observation_consumed(),
            message,
        }
    }
}

#[derive(Clone)]
struct StoredObservation {
    #[cfg(windows)]
    pointer_focus: super::system_pointer::ObservedPointerFocus,
    #[cfg(windows)]
    delivery: BrowserInputDelivery,
    created_at: Instant,
    tab_id: String,
    url: String,
    dom_fingerprint: String,
    screenshot_hash: String,
    screenshot_size: (u32, u32),
    interaction_fingerprint: String,
    coordinate_fingerprint: Option<String>,
    user_epoch: u64,
    lease_generation: u64,
    elements: Arc<[BrowserElement]>,
    viewport: serde_json::Value,
    options: BrowserObservationOptions,
    claimed_for_action: bool,
    fast_pointer: Option<fast::BoundPoint>,
}

/// Page signature captured after preparation side effects and before the
/// agent's committed input. Settle must never compare against the older
/// claimed observation when preparation can scroll or focus the page.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ActionVerificationBaseline {
    #[serde(skip)]
    pointer_delivery: Option<&'static str>,
    url: String,
    dom_fingerprint: String,
    #[serde(default)]
    screenshot_hash: Option<String>,
    user_epoch: u64,
    #[serde(default)]
    observation_options: BrowserObservationOptions,
    #[serde(default)]
    form_matched: bool,
}

impl StoredObservation {
    fn verification_baseline(&self) -> ActionVerificationBaseline {
        ActionVerificationBaseline {
            pointer_delivery: None,
            url: self.url.clone(),
            dom_fingerprint: self.dom_fingerprint.clone(),
            screenshot_hash: Some(self.screenshot_hash.clone()),
            user_epoch: self.user_epoch,
            observation_options: self.options.clone(),
            form_matched: false,
        }
    }
}

impl ActionVerificationBaseline {
    fn observed_change(&self, settled_change: bool, observation: &CoreBrowserObservation) -> bool {
        settled_change
            || blake3::hash(self.dom_fingerprint.as_bytes())
                .to_hex()
                .as_str()
                != observation.content_hash
            || screenshot_evidence_changed(
                self.screenshot_hash.as_deref(),
                observation
                    .screenshot
                    .as_ref()
                    .map(|screenshot| screenshot.content_hash.as_str()),
            )
    }
}

pub(super) fn screenshot_evidence_changed(before: Option<&str>, after: Option<&str>) -> bool {
    matches!((before, after), (Some(before), Some(after)) if before != after)
}

pub type BrowserTabInfo = CoreBrowserTab;
pub type BrowserSessionInfo = CoreBrowserSession;

struct PointerOwner {
    turn_id: String,
    operation_id: String,
}

struct BrowserTab {
    pointer: Option<PointerOwner>,
    load_revision: u64,
    id: String,
    webview: Webview,
    url: String,
    title: String,
    loading: bool,
    status: String,
    bounds: BrowserBounds,
    approved_agent_urls: Arc<Mutex<HashSet<String>>>,
    agent_restricted: Arc<AtomicBool>,
    network_proxy: Arc<BrowserNetworkProxy>,
    preview_origin: Option<String>,
    // A preview owns its temporary storage, independently of a named profile.
    _preview_profile: Option<tempfile::TempDir>,
    trusted_input_guard: BrowserTrustedInputGuard,
    dialogs: Arc<super::dialogs::DialogPolicy>,
    #[cfg(windows)]
    _dialog_registration: super::dialogs::DialogRegistration,
    downloads: Arc<super::downloads::DownloadGate>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum BrowserSessionPhase {
    Active,
    Closing,
    CleanupPending,
}

impl BrowserSessionPhase {
    pub(super) fn accepts_new_tabs(self) -> bool {
        self == Self::Active
    }

    pub(super) fn begin_close(self, opening_tabs: usize) -> Result<Self, String> {
        if opening_tabs != 0 {
            return Err(
                "A browser tab is still opening; wait for it to finish before closing the session"
                    .to_string(),
            );
        }
        Ok(Self::Closing)
    }
}

struct BrowserSession {
    id: String,
    conversation_id: Option<String>,
    profile_id: String,
    temporary_profile: bool,
    active_tab_id: Option<String>,
    tabs: HashMap<String, BrowserTab>,
    control_lease: ControlLease,
    observations: HashMap<String, StoredObservation>,
    initializing: bool,
    workspace_visible: bool,
    visibility_revision: u64,
    visibility_requested: bool,
    visibility_request_revision: Option<u64>,
    opening_slots: Arc<Semaphore>,
    #[cfg(windows)]
    profile_releases: Vec<ProfileRelease>,
    phase: BrowserSessionPhase,
    surface_gate: BrowserSurfaceGate,
}

impl BrowserSession {
    fn opening_tabs(&self) -> usize {
        MAX_BROWSER_TABS_PER_SESSION - self.opening_slots.available_permits()
    }

    #[cfg(windows)]
    fn track_release(&mut self, release: ProfileRelease) {
        self.profile_releases.retain(|item| !item.is_released());
        self.profile_releases.push(release);
    }
}

struct BrowserRuntimeState {
    sessions: HashMap<String, BrowserSession>,
}

#[derive(Clone)]
pub struct BrowserState {
    event_sequence: Arc<AtomicU64>,
    app: AppHandle,
    profile_root: Arc<PathBuf>,
    inner: Arc<Mutex<BrowserRuntimeState>>,
    creation_locks: Arc<Mutex<HashMap<String, Weak<AsyncMutex<()>>>>>,
    html_previews: Arc<Mutex<HashMap<String, super::local_html::HtmlServer>>>,
}

struct AgentNavigationPermitGuard {
    state: BrowserState,
    session_id: String,
    tab_id: String,
    url: Url,
    form_navigation: bool,
}

impl Drop for AgentNavigationPermitGuard {
    fn drop(&mut self) {
        self.state.revoke_agent_action_url(
            &self.session_id,
            &self.tab_id,
            &self.url,
            self.form_navigation,
        );
    }
}

struct InitializingSessionGuard {
    state: BrowserState,
    session_id: String,
    armed: bool,
}

/// A child belongs to Tauri as soon as add_child succeeds, even if installing
/// its native handlers is cancelled. Hold the opening slot until the child is
/// either registered or placed on the same release path as an ordinary tab.
pub(super) struct OpeningTab {
    pub(super) state: BrowserState,
    pub(super) session_id: String,
    pub(super) view: Option<Webview>,
    preview: Option<tempfile::TempDir>,
    slot: Option<OwnedSemaphorePermit>,
}

impl Drop for OpeningTab {
    fn drop(&mut self) {
        let Some(view) = self.view.take() else { return };
        let slot = self.slot.take();
        #[cfg(windows)]
        let (state, session_id, preview) = (
            self.state.clone(),
            self.session_id.clone(),
            self.preview.take(),
        );
        if let Err(error) = self.state.app.run_on_main_thread(move || {
            #[cfg(windows)]
            let process = super::webview_host::profile_process(&view);
            if let Err(error) = view.close() {
                log::warn!("Could not close an interrupted browser tab: {error}");
            }
            #[cfg(windows)]
            {
                let release = ProfileRelease::start(process, preview);
                if let Ok(mut runtime) = state.inner.lock() {
                    if let Some(session) = runtime.sessions.get_mut(&session_id) {
                        session.track_release(release);
                    }
                }
            }
            drop(slot);
        }) {
            log::warn!("Could not dispatch browser tab cleanup: {error}");
        }
    }
}

impl InitializingSessionGuard {
    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for InitializingSessionGuard {
    fn drop(&mut self) {
        if self.armed {
            // Cancellation can race a successful native registration. Removing
            // only the Rust map entry would strand the webview on its window.
            let state = self.state.clone();
            let id = self.session_id.clone();
            // Keep a failed cleanup discoverable and prevent a replacement
            // from racing an interrupted session in this conversation.
            if let Ok(mut runtime) = state.inner.lock() {
                if let Some(session) = runtime.sessions.get_mut(&id) {
                    session.initializing = false;
                    session.phase = BrowserSessionPhase::Closing;
                }
            }
            tauri::async_runtime::spawn(async move {
                if let Err(error) = state.close_session(&id).await {
                    log::warn!("Failed to retire an interrupted browser session: {error}");
                }
            });
        }
    }
}

/// A tab can outlive its agent turn. Dispatch just the operation ID so a late
/// terminal event can neither revoke input nor remove a newer turn's cursor.
pub(crate) fn clear_finished_pointer(
    app: &AppHandle,
    conversation_id: &str,
    event: &nexa_core::agent_run::AgentRunEvent,
) {
    use nexa_core::agent_run::{AgentRunEventKind, AgentRunPhase};
    if !matches!(
        event.kind,
        AgentRunEventKind::Done | AgentRunEventKind::Error
    ) && !matches!(
        event.phase,
        AgentRunPhase::Paused | AgentRunPhase::AwaitingUserInput
    ) {
        return;
    }
    let Some(state) = app.try_state::<BrowserState>() else {
        return;
    };
    let state = state.inner().clone();
    let conversation_id = conversation_id.to_owned();
    let turn_id = event.turn_id.clone();
    let _ = app.run_on_main_thread(move || {
        let Ok(mut runtime) = state.inner.lock() else {
            return;
        };
        let mut cursors = Vec::new();
        for session in runtime.sessions.values_mut() {
            if session.conversation_id.as_deref() != Some(conversation_id.as_str()) {
                continue;
            }
            for tab in session.tabs.values_mut() {
                if let Some(pointer) = tab.pointer.take_if(|p| p.turn_id == turn_id) {
                    cursors.push((tab.webview.clone(), pointer.operation_id));
                }
            }
        }
        drop(runtime);
        for (webview, id) in cursors {
            drop(PresentationGuard::new(&webview, &id));
        }
    });
}

impl BrowserState {
    pub(crate) fn dismiss_guides(&self, conversation_id: Option<&str>) {
        let Ok(runtime) = self.inner.lock() else {
            return;
        };
        let targets = runtime
            .sessions
            .values()
            .filter(|session| session.conversation_id.as_deref() == conversation_id)
            .filter_map(|session| {
                session
                    .active_tab_id
                    .as_ref()
                    .and_then(|id| session.tabs.get(id))
            })
            .filter_map(|tab| {
                tab.pointer
                    .as_ref()
                    .map(|p| (tab.webview.clone(), p.operation_id.clone()))
            })
            .collect::<Vec<_>>();
        drop(runtime);
        for (webview, id) in targets {
            let _ = webview.eval(format!(
                "window.__NEXA_BROWSER_RUNTIME__?.dismissHighlight({})",
                serde_json::json!(id)
            ));
        }
    }

    pub fn refresh_pointer_appearance(&self) {
        let webviews = self
            .inner
            .lock()
            .map(|runtime| {
                runtime
                    .sessions
                    .values()
                    .flat_map(|session| session.tabs.values().map(|tab| tab.webview.clone()))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let expression = super::scripts::pointer_appearance_update_script();
        for webview in webviews {
            let _ = webview.eval(&expression);
        }
    }

    pub fn new(app: AppHandle, profile_root: PathBuf) -> Self {
        Self {
            event_sequence: Arc::new(AtomicU64::new(0)),
            app,
            profile_root: Arc::new(profile_root),
            inner: Arc::new(Mutex::new(BrowserRuntimeState {
                sessions: HashMap::new(),
            })),
            creation_locks: Arc::new(Mutex::new(HashMap::new())),
            html_previews: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    pub fn emit(&self, kind: &str, payload: serde_json::Value) {
        let sequence = self.event_sequence.fetch_add(1, Ordering::AcqRel) + 1;
        crate::app_events::emit_main_window_event(
            &self.app,
            BROWSER_EVENT,
            &serde_json::json!({ "kind": kind, "payload": payload, "sequence": sequence }),
        );
    }

    pub async fn prepare_html_preview(
        &self,
        path: String,
        conversation_id: String,
        resource_paths: Vec<String>,
    ) -> Result<super::local_html::HtmlPreview, String> {
        let path = tokio::fs::canonicalize(path)
            .await
            .map_err(|e| e.to_string())?
            .to_string_lossy()
            .into_owned();
        let files =
            super::local_html::selected_files(std::path::Path::new(&path), &resource_paths).await?;
        if let Some(mut preview) = self
            .html_previews
            .lock()
            .map_err(|_| "HTML previews are unavailable")?
            .values()
            .find(|server| {
                server.preview.path == path
                    && server.preview.conversation_id == conversation_id
                    && server.has_files(&files)
                    && server.permit.is_live()
            })
            .map(|server| server.preview.clone())
        {
            preview.reused = true;
            return Ok(preview);
        }
        let server = super::local_html::start(path, conversation_id, resource_paths).await?;
        let mut previews = self
            .html_previews
            .lock()
            .map_err(|_| "HTML previews are unavailable")?;
        if previews.len() >= 32 {
            return Err(
                "Close an existing browser workspace before opening more HTML previews".into(),
            );
        }
        let preview = server.preview.clone();
        previews.insert(preview.preview_id.clone(), server);
        Ok(preview)
    }

    pub fn release_html_preview(&self, preview_id: &str) {
        if let Ok(mut previews) = self.html_previews.lock() {
            previews.retain(|id, server| id != preview_id || server.has_tabs());
        }
    }

    #[cfg(windows)]
    fn registered_html_preview_origin(
        &self,
        conversation_id: Option<&str>,
        url: &Url,
    ) -> Option<String> {
        let previews = self.html_previews.lock().ok()?;
        super::local_html::registered_preview_origin(&previews, conversation_id, url)
    }

    #[cfg(all(test, windows))]
    pub(super) fn tab_profile_directory_for_test(
        &self,
        session_id: &str,
        tab_id: &str,
    ) -> Result<PathBuf, String> {
        let runtime = self
            .inner
            .lock()
            .map_err(|_| "Browser runtime is unavailable")?;
        let session = runtime.sessions.get(session_id).ok_or("Missing session")?;
        let tab = session.tabs.get(tab_id).ok_or("Missing tab")?;
        Ok(tab
            ._preview_profile
            .as_ref()
            .map(|profile| profile.path().to_path_buf())
            .unwrap_or_else(|| self.profile_root.join(&session.profile_id)))
    }

    pub(super) fn initial_navigation_approvals(
        &self,
        session_id: &str,
        url: &Url,
    ) -> HashSet<String> {
        let conversation = self
            .session_info(session_id)
            .ok()
            .and_then(|session| session.conversation_id);
        let mut approved = HashSet::from([url.to_string()]);
        if let Ok(previews) = self.html_previews.lock() {
            for server in previews.values() {
                if Some(server.preview.conversation_id.as_str()) == conversation.as_deref()
                    && server.preview.url == url.as_str()
                    && server.permit.is_live()
                {
                    // The cookie bootstrap redirects exactly once to the selected
                    // document. Do not authorize an origin or page-supplied URL.
                    approved.insert(server.preview.document_url.clone());
                }
            }
        }
        approved
    }

    /// Run an atomic native-input check/commit on the UI thread. Wry getters
    /// synchronously rendezvous with this thread, so a worker must never call
    /// them while holding `inner`: navigation callbacks also need that mutex.
    /// Wry executes this closure inline when already on the UI thread.
    async fn on_ui_commit<T: Send + 'static>(
        &self,
        action: impl FnOnce(&Self) -> Result<T, String> + Send + 'static,
    ) -> Result<T, String> {
        let state = self.clone();
        let (sender, receiver) = tokio::sync::oneshot::channel();
        self.app
            .run_on_main_thread(move || {
                if !sender.is_closed() {
                    let _ = sender.send(action(&state));
                }
            })
            .map_err(|error| format!("Could not dispatch browser UI operation: {error}"))?;
        tokio::time::timeout(Duration::from_secs(10), receiver)
            .await
            .map_err(|_| "Browser UI operation did not respond within 10 seconds".to_string())?
            .map_err(|_| "Browser UI operation was interrupted".to_string())?
    }

    // Sync command handlers may already run on Wry's main thread, where the
    // dispatcher runs inline. No runtime mutex is held while waiting.
    fn on_ui_sync<T: Send + 'static>(
        &self,
        action: impl FnOnce(&Self) -> Result<T, String> + Send + 'static,
    ) -> Result<T, String> {
        let (send, receive) = std::sync::mpsc::sync_channel(1);
        let state = self.clone();
        self.app
            .run_on_main_thread(move || {
                let _ = send.send(action(&state));
            })
            .map_err(|error| format!("Could not dispatch browser UI operation: {error}"))?;
        receive
            .recv()
            .map_err(|_| "Browser UI operation was interrupted".to_string())?
    }

    fn require_visible_focused_host_window(&self) -> Result<(), String> {
        let window = self
            .app
            .get_window("main")
            .ok_or_else(|| "Main application window is unavailable".to_string())?;
        let visible = window
            .is_visible()
            .map_err(|error| format!("Could not read main window visibility: {error}"))?;
        let minimized = window
            .is_minimized()
            .map_err(|error| format!("Could not read main window state: {error}"))?;
        let focused = window
            .is_focused()
            .map_err(|error| format!("Could not read main window focus: {error}"))?;
        if !browser_host_window_allows_agent_action(visible, minimized, focused) {
            return Err(FOREGROUND_REQUIRED.into());
        }
        Ok(())
    }

    pub fn update_page_load(&self, session_id: &str, tab_id: &str, url: &Url, loading: bool) {
        if let Ok(mut runtime) = self.inner.lock() {
            if let Some(session) = runtime.sessions.get_mut(session_id) {
                // The factory starts at about:blank while installing native
                // handlers. Its delayed callbacks must not replace the target.
                if session
                    .tabs
                    .get(tab_id)
                    .is_some_and(|tab| url.as_str() == "about:blank" && tab.url != "about:blank")
                {
                    return;
                }
                if loading {
                    session.observations.clear();
                    session.control_lease.invalidate();
                }
                if let Some(tab) = session.tabs.get_mut(tab_id) {
                    if loading {
                        tab.dialogs.navigation_started();
                        tab.network_proxy.retain_agent_loopback_permit_for_url(url);
                    }
                    tab.load_revision = tab.load_revision.wrapping_add(1);
                    tab.url = url.to_string();
                    tab.loading = loading;
                    tab.status = if loading { "loading" } else { "idle" }.to_string();
                    if let Ok(mut previews) = self.html_previews.lock() {
                        super::local_html::bind_preview_tab(
                            &mut previews,
                            session.conversation_id.as_deref(),
                            tab_id,
                            url,
                        );
                    }
                }
            }
        }
        self.emit(
            if loading {
                "pageLoadStarted"
            } else {
                "pageLoadFinished"
            },
            serde_json::json!({ "sessionId": session_id, "tabId": tab_id, "url": url }),
        );
    }

    pub fn handle_document_title(&self, session_id: &str, tab_id: &str, title: String) {
        if let Ok(mut runtime) = self.inner.lock() {
            if let Some(tab) = runtime
                .sessions
                .get_mut(session_id)
                .and_then(|session| session.tabs.get_mut(tab_id))
            {
                tab.title = title.clone();
            }
        }
        self.emit(
            "titleChanged",
            serde_json::json!({ "sessionId": session_id, "tabId": tab_id, "title": title }),
        );
    }

    pub(super) fn record_user_takeover(&self, session_id: &str, tab_id: &str) {
        let (owner, views) = if let Ok(mut runtime) = self.inner.lock() {
            let Some(session) = runtime.sessions.get_mut(session_id) else {
                return;
            };
            if matches!(session.control_lease.owner(), BrowserControlOwner::User) {
                return;
            }
            session.control_lease.acquire(BrowserControlOwner::User);
            session.observations.clear();
            for tab in session.tabs.values() {
                tab.network_proxy.revoke_agent_network_access();
                tab.downloads.cancel();
                tab.network_proxy.set_agent_restricted(false);
                if let Ok(mut approved) = tab.approved_agent_urls.lock() {
                    approved.clear();
                }
            }
            (
                session.control_lease.owner().clone(),
                session
                    .tabs
                    .values()
                    .map(|tab| (tab.webview.clone(), tab.agent_restricted.clone()))
                    .collect::<Vec<_>>(),
            )
        } else {
            return;
        };
        for (view, restricted) in views {
            super::dialogs::sync_mode(&view, restricted);
            invalidate_for_user_takeover(std::slice::from_ref(&view));
        }
        self.emit(
            "controlChanged",
            serde_json::json!({ "sessionId": session_id, "tabId": tab_id, "owner": owner, "reason": "directUserInput" }),
        );
    }

    pub fn session_info(&self, session_id: &str) -> Result<BrowserSessionInfo, String> {
        let runtime = self
            .inner
            .lock()
            .map_err(|_| "Browser runtime is unavailable".to_string())?;
        let session = runtime
            .sessions
            .get(session_id)
            .ok_or_else(|| format!("Unknown browser session '{session_id}'"))?;
        Ok(session_info(session))
    }

    /// Exact host lookup for a retained recovery target, never a filtered
    /// conversation inventory. Existing foreign-owned sessions remain private.
    pub fn target_is_absent(
        &self,
        session_id: &str,
        tab_id: &str,
        conversation_id: Option<&str>,
    ) -> Result<bool, String> {
        let runtime = self
            .inner
            .lock()
            .map_err(|_| "Browser runtime is unavailable".to_string())?;
        let Some(session) = runtime.sessions.get(session_id) else {
            return Ok(true);
        };
        if session.conversation_id.as_deref() != conversation_id {
            return Err("Browser session belongs to a different conversation".into());
        }
        Ok(!session.tabs.contains_key(tab_id))
    }

    pub fn list_sessions(&self) -> Result<Vec<BrowserSessionInfo>, String> {
        let runtime = self
            .inner
            .lock()
            .map_err(|_| "Browser runtime is unavailable".to_string())?;
        Ok(runtime
            .sessions
            .values()
            .filter(|session| !session.initializing)
            .map(session_info)
            .collect())
    }

    /// Host-initiated observation must not open, switch or reveal a workspace.
    pub(super) fn active_read_target(
        &self,
        conversation_id: &str,
    ) -> Option<(String, String, u64)> {
        self.require_visible_focused_host_window().ok()?;
        let runtime = self.inner.lock().ok()?;
        let mut owned = runtime
            .sessions
            .values()
            .filter(|s| s.conversation_id.as_deref() == Some(conversation_id));
        let session = owned.next()?;
        if owned.next().is_some()
            || session.initializing
            || session.opening_tabs() != 0
            || session.phase != BrowserSessionPhase::Active
            || session.visibility_requested
        {
            return None;
        }
        let id = session.active_tab_id.as_deref()?;
        let tab = require_agent_tab_surface(session, id).ok()?;
        if tab.loading || tab.dialogs.is_paused() {
            return None;
        }
        // Navigation, switching tabs, collapse and takeover invalidate this
        // generation. The first acquisition from None advances it once.
        let generation = session.control_lease.generation();
        let expected = match session.control_lease.owner() {
            BrowserControlOwner::User => return None,
            BrowserControlOwner::None => generation.checked_add(1)?,
            BrowserControlOwner::Agent { .. } => generation,
        };
        Some((session.id.clone(), id.to_owned(), expected))
    }

    pub fn active_session(
        &self,
        conversation_id: &str,
    ) -> Result<Option<BrowserSessionInfo>, String> {
        let runtime = self
            .inner
            .lock()
            .map_err(|_| "Browser runtime is unavailable".to_string())?;
        Ok(runtime
            .sessions
            .values()
            .find(|session| {
                !session.initializing && session.conversation_id.as_deref() == Some(conversation_id)
            })
            .map(session_info))
    }

    pub async fn create_session(
        &self,
        conversation_id: Option<String>,
        profile_id: Option<String>,
        initial_url: Option<&str>,
        open_initial_url_on_reuse: bool,
        actor: NavigationActor,
        bounds: Option<BrowserBounds>,
    ) -> Result<BrowserSessionInfo, String> {
        let creation_lock = conversation_id
            .as_deref()
            .map(|conversation_id| self.conversation_creation_lock(conversation_id))
            .transpose()?;
        let _creation_guard = if let Some(lock) = creation_lock.as_ref() {
            Some(lock.lock().await)
        } else {
            None
        };
        if let Some(conversation_id) = conversation_id.as_deref() {
            if let Some(existing) = self.active_session(conversation_id)? {
                let accepts_new_tabs = self
                    .inner
                    .lock()
                    .map_err(|_| "Browser runtime is unavailable".to_string())?
                    .sessions
                    .get(&existing.id)
                    .is_some_and(|session| session.phase.accepts_new_tabs());
                if !accepts_new_tabs {
                    return Err(
                        "Browser session is closing or awaiting cleanup; retry close_session before creating or opening another tab"
                            .to_string(),
                    );
                }
                if open_initial_url_on_reuse {
                    if let Some(initial_url) = initial_url {
                        self.open_tab(&existing.id, initial_url, actor, bounds)
                            .await?;
                    }
                }
                self.emit(
                    "sessionCreated",
                    serde_json::json!({
                        "sessionId": &existing.id,
                        "conversationId": conversation_id,
                        "requestVisible": actor == NavigationActor::Agent,
                    }),
                );
                return self.session_info(&existing.id);
            }
        }
        let event_conversation_id = conversation_id.clone();
        let session_id = format!("browser_{}", uuid::Uuid::new_v4().simple());
        let temporary_profile = profile_id.is_none();
        let profile_id = profile_id
            .as_deref()
            .map(safe_identifier)
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| format!("temporary-{session_id}"));
        {
            let mut runtime = self
                .inner
                .lock()
                .map_err(|_| "Browser runtime is unavailable".to_string())?;
            if runtime
                .sessions
                .values()
                .any(|session| session.profile_id == profile_id)
            {
                return Err(format!(
                    "Browser profile '{profile_id}' is already active in another workspace"
                ));
            }
            runtime.sessions.insert(
                session_id.clone(),
                BrowserSession {
                    id: session_id.clone(),
                    conversation_id,
                    profile_id,
                    temporary_profile,
                    active_tab_id: None,
                    tabs: HashMap::new(),
                    control_lease: ControlLease::default(),
                    observations: HashMap::new(),
                    initializing: true,
                    workspace_visible: bounds.is_some(),
                    visibility_revision: 0,
                    visibility_requested: false,
                    visibility_request_revision: None,
                    opening_slots: Arc::new(Semaphore::new(MAX_BROWSER_TABS_PER_SESSION)),
                    #[cfg(windows)]
                    profile_releases: Vec::new(),
                    phase: BrowserSessionPhase::Active,
                    surface_gate: BrowserSurfaceGate::default(),
                },
            );
        }
        let mut initialization_guard = InitializingSessionGuard {
            state: self.clone(),
            session_id: session_id.clone(),
            armed: true,
        };
        let target = initial_url.unwrap_or("about:blank");
        self.open_tab(&session_id, target, actor, bounds).await?;
        {
            let mut runtime = self
                .inner
                .lock()
                .map_err(|_| "Browser runtime is unavailable".to_string())?;
            let session = runtime
                .sessions
                .get_mut(&session_id)
                .ok_or_else(|| format!("Unknown browser session '{session_id}'"))?;
            session.initializing = false;
        }
        initialization_guard.disarm();
        self.emit(
            "sessionCreated",
            serde_json::json!({
                "sessionId": session_id,
                "conversationId": event_conversation_id,
                "requestVisible": actor == NavigationActor::Agent,
            }),
        );
        self.session_info(&session_id)
    }

    pub async fn open_tab(
        &self,
        session_id: &str,
        input: &str,
        actor: NavigationActor,
        bounds: Option<BrowserBounds>,
    ) -> Result<BrowserTabInfo, String> {
        let url = if actor == NavigationActor::Agent {
            normalize_browser_url_candidate(input)?
        } else {
            normalize_browser_url(input, actor)?
        };
        {
            let runtime = self
                .inner
                .lock()
                .map_err(|_| "Browser runtime is unavailable".to_string())?;
            let session = runtime
                .sessions
                .get(session_id)
                .ok_or_else(|| format!("Unknown browser session '{session_id}'"))?;
            if !session.phase.accepts_new_tabs() {
                return Err(
                    "Browser session is closing; retry close_session before opening another tab"
                        .to_string(),
                );
            }
        }
        if actor != NavigationActor::Agent {
            self.acquire_control(session_id, BrowserControlOwner::User)?;
        }
        let (
            profile_id,
            tab_id,
            conversation_id,
            effective_bounds,
            agent_open_fence,
            ordinary_profile_busy,
            opening,
        ) = {
            let mut runtime = self
                .inner
                .lock()
                .map_err(|_| "Browser runtime is unavailable".to_string())?;
            let session = runtime
                .sessions
                .get_mut(session_id)
                .ok_or_else(|| format!("Unknown browser session '{session_id}'"))?;
            if !session.phase.accepts_new_tabs() {
                return Err(
                    "Browser session is closing; retry close_session before opening another tab"
                        .to_string(),
                );
            }
            if actor == NavigationActor::Agent
                && matches!(session.control_lease.owner(), BrowserControlOwner::User)
            {
                return Err(
                    "Browser control belongs to the user; wait until they hand it back".to_string(),
                );
            }
            let agent_open_fence = if actor == NavigationActor::Agent && !session.initializing {
                require_agent_tab_surface(
                    session,
                    session.active_tab_id.as_deref().ok_or_else(|| {
                        "Browser Workspace has no active tab to anchor a new tab".to_string()
                    })?,
                )?;
                let BrowserControlOwner::Agent { call_id } = session.control_lease.owner() else {
                    return Err(
                        "Browser control changed before the Agent could open a tab".to_string()
                    );
                };
                Some((
                    session.visibility_revision,
                    session.control_lease.generation(),
                    call_id.clone(),
                    session.active_tab_id.clone(),
                ))
            } else {
                None
            };
            if !browser_tab_open_allowed(
                session.tabs.len(),
                session.opening_tabs(),
                session.initializing,
                session.workspace_visible,
            ) {
                return Err(
                    if session.tabs.len() + session.opening_tabs() >= MAX_BROWSER_TABS_PER_SESSION {
                        format!(
                            "Browser session reached the authoritative {MAX_BROWSER_TABS_PER_SESSION}-tab limit"
                        )
                    } else {
                        "Browser Workspace must be visible before opening another tab or popup"
                            .to_string()
                    },
                );
            }
            let opening = session
                .opening_slots
                .clone()
                .try_acquire_owned()
                .map_err(|_| "Browser session is closing")?;
            let inherited_bounds = if bounds.is_none() && session.workspace_visible {
                session
                    .active_tab_id
                    .as_deref()
                    .and_then(|tab_id| session.tabs.get(tab_id))
                    .map(|tab| tab.bounds)
            } else {
                None
            };
            (
                session.profile_id.clone(),
                format!("tab_{}", uuid::Uuid::new_v4().simple()),
                session.conversation_id.clone(),
                bounds.or(inherited_bounds),
                agent_open_fence,
                session
                    .tabs
                    .values()
                    .any(|tab| tab._preview_profile.is_none())
                    || session.opening_tabs() > 1,
                opening,
            )
        };
        let agent_restricted = Arc::new(AtomicBool::new(actor == NavigationActor::Agent));
        let network_proxy = Arc::new(BrowserNetworkProxy::start(Arc::clone(&agent_restricted))?);
        if actor == NavigationActor::Agent && matches!(url.scheme(), "http" | "https") {
            self.prepare_proxy_network_access(conversation_id.as_deref(), &network_proxy, &url)
                .await?;
        }
        let network_proxy_url = network_proxy.url().clone();
        let profile_dir = self.profile_root.join(&profile_id);
        std::fs::create_dir_all(&profile_dir)
            .map_err(|error| format!("Could not create browser profile: {error}"))?;
        // Only a registered, live HTML preview owns isolated temporary storage.
        // Ordinary pages keep the profile's cookies, localStorage and IndexedDB.
        #[cfg(windows)]
        let preview_origin = self.registered_html_preview_origin(conversation_id.as_deref(), &url);
        #[cfg(not(windows))]
        let preview_origin: Option<String> = None;
        #[cfg(not(windows))]
        let _ = ordinary_profile_busy;
        #[cfg(windows)]
        if preview_origin.is_none() && ordinary_profile_busy {
            return Err("Windows cannot open another ordinary tab in this profile with a separate network-policy proxy. Continue in the existing tab, or close it before reopening; the profile's sign-in state is preserved.".into());
        }
        let preview_profile = preview_origin
            .as_ref()
            .map(|_| {
                tempfile::Builder::new()
                    .prefix(".nexa-html-preview-")
                    .tempdir_in(&profile_dir)
                    .map_err(|error| format!("Could not create temporary HTML profile: {error}"))
            })
            .transpose()?;
        let profile_dir = preview_profile
            .as_ref()
            .map(|profile| profile.path().to_path_buf())
            .unwrap_or(profile_dir);
        let mut opening = OpeningTab {
            state: self.clone(),
            session_id: session_id.to_owned(),
            view: None,
            preview: preview_profile,
            slot: Some(opening),
        };
        let BrowserChildWebview {
            approved_agent_urls,
            trusted_input_guard,
            #[cfg(windows)]
            dialog_registration,
            dialogs,
            downloads,
        } = create_child_webview(
            &mut opening,
            &tab_id,
            url.clone(),
            profile_dir,
            &profile_id,
            Arc::clone(&agent_restricted),
            network_proxy_url,
            effective_bounds,
            preview_origin.clone(),
        )
        .await?;
        let navigation_webview = opening.view.as_ref().expect("created browser view").clone();
        let initial_bounds = effective_bounds
            .unwrap_or(BrowserBounds {
                x: 0.0,
                y: 0.0,
                width: 1.0,
                height: 1.0,
            })
            .sanitized();
        let session_id = session_id.to_owned();
        self.on_ui_commit(move |state| {
            let session_id = session_id.as_str();
            let mut hides = Vec::new();
            let info = {
                let mut runtime = state
                    .inner
                    .lock()
                    .map_err(|_| "Browser runtime is unavailable".to_string())?;
                {
                    let session = runtime
                        .sessions
                        .get_mut(session_id)
                        .ok_or_else(|| format!("Unknown browser session '{session_id}'"))?;
                    if let Some((
                        expected_visibility_revision,
                        expected_generation,
                        expected_call_id,
                        expected_active_tab_id,
                    )) = agent_open_fence.as_ref()
                    {
                        let fence_is_current = session.visibility_revision
                            == *expected_visibility_revision
                            && session.control_lease.generation() == *expected_generation
                            && session.active_tab_id.as_deref() == expected_active_tab_id.as_deref()
                            && matches!(
                                session.control_lease.owner(),
                                BrowserControlOwner::Agent { call_id } if call_id == expected_call_id
                            )
                            && expected_active_tab_id
                                .as_deref()
                                .is_some_and(|active_tab_id| {
                                    require_agent_tab_surface(session, active_tab_id).is_ok()
                                });
                        if !fence_is_current {
                            drop(runtime);
                            network_proxy.shutdown();
                            return Err(
                                "Browser Workspace changed while the Agent was opening the tab; retry while it is visible"
                                    .to_string(),
                            );
                        }
                    }
                    if actor == NavigationActor::Agent {
                        if matches!(session.control_lease.owner(), BrowserControlOwner::User) {
                            drop(runtime);
                            network_proxy.shutdown();
                            return Err(
                                "Browser control belongs to the user; wait until they hand it back"
                                    .to_string(),
                            );
                        }
                        if matches!(session.control_lease.owner(), BrowserControlOwner::None) {
                            session.control_lease.acquire(BrowserControlOwner::Agent {
                                call_id: "open_tab".to_string(),
                            });
                        }
                    }
                }
                if effective_bounds.is_some() {
                    for (other_session_id, other) in &mut runtime.sessions {
                        if other_session_id == session_id || !other.workspace_visible {
                            continue;
                        }
                        other.workspace_visible = false;
                        other.observations.clear();
                        other.control_lease.invalidate();
                        for tab in other.tabs.values() {
                            tab.network_proxy.revoke_agent_network_access();
                            hides.push(tab.webview.clone());
                        }
                    }
                }
                let session = runtime
                    .sessions
                    .get_mut(session_id)
                    .expect("validated browser session must remain present");
                for tab in session.tabs.values() {
                    hides.push(tab.webview.clone());
                    tab.network_proxy.revoke_agent_network_access();
                }
                if effective_bounds.is_some() {
                    session.workspace_visible = true;
                }
                session.active_tab_id = Some(tab_id.clone());
                let webview = opening.view.take().expect("register browser view once");
                let preview_profile = opening.preview.take();
                session.tabs.insert(
                    tab_id.clone(),
                    BrowserTab {
                        pointer: None,
                        load_revision: 0,
                        id: tab_id.clone(),
                        webview,
                        url: url.to_string(),
                        title: url.host_str().unwrap_or("New tab").to_string(),
                        loading: true,
                        status: "loading".to_string(),
                        bounds: initial_bounds,
                        approved_agent_urls,
                        agent_restricted,
                        network_proxy,
                        preview_origin,
                        _preview_profile: preview_profile,
                        trusted_input_guard,
                        #[cfg(windows)]
                        _dialog_registration: dialog_registration,
                        dialogs,
                        downloads,
                    },
                );
                if let Ok(mut previews) = state.html_previews.lock() {
                    super::local_html::bind_preview_tab(
                        &mut previews,
                        conversation_id.as_deref(),
                        &tab_id,
                        &url,
                    );
                }
                tab_info(session, session.tabs.get(&tab_id).expect("inserted browser tab must be visible"))
            };
            for view in hides { let _ = view.hide(); }
            state.emit(
                "tabOpened",
                serde_json::json!({ "sessionId": session_id, "tabId": tab_id }),
            );
            // Never hold the runtime mutex across a native call: page-load events
            // can run before navigate returns and must update the registered tab.
            if let Err(error) = navigation_webview.navigate(url) {
                let _ = state.close_tab(session_id, &tab_id);
                return Err(format!(
                    "Could not navigate the initialized browser tab: {error}"
                ));
            }
            // A final-tab close must see the result of navigation or its
            // rollback, never a provisional tab that is about to disappear.
            drop(opening);
            Ok(state.tab_info(session_id, &tab_id).unwrap_or(info))
        }).await
    }

    pub async fn navigate(
        &self,
        session_id: &str,
        tab_id: &str,
        input: &str,
        actor: NavigationActor,
        commit_tracker: Option<&BrowserActCommitTracker>,
    ) -> Result<BrowserTabInfo, String> {
        if actor == NavigationActor::Agent && commit_tracker.is_none() {
            return Err(
                "Agent browser navigation requires durable commit tracking before dispatch"
                    .to_string(),
            );
        }
        let url = if actor == NavigationActor::Agent {
            normalize_browser_url_candidate(input)?
        } else {
            normalize_browser_url(input, actor)?
        };
        {
            let runtime = self
                .inner
                .lock()
                .map_err(|_| "Browser runtime is unavailable".to_string())?;
            let tab = runtime
                .sessions
                .get(session_id)
                .and_then(|session| session.tabs.get(tab_id))
                .ok_or_else(|| format!("Unknown browser tab '{tab_id}'"))?;
            if tab
                .preview_origin
                .as_ref()
                .is_some_and(|origin| url.origin().ascii_serialization() != *origin)
            {
                return Err("This tab owns a temporary local HTML preview. Use open_tab for ordinary browsing so its sign-in profile is preserved.".into());
            }
        }
        let agent_fence = if actor == NavigationActor::Agent {
            let fence = {
                let runtime = self
                    .inner
                    .lock()
                    .map_err(|_| "Browser runtime is unavailable".to_string())?;
                let session = runtime
                    .sessions
                    .get(session_id)
                    .ok_or_else(|| format!("Unknown browser session '{session_id}'"))?;
                require_agent_tab_surface(session, tab_id)?;
                (
                    session.control_lease.generation(),
                    session.control_lease.owner().clone(),
                )
            };
            if matches!(url.scheme(), "http" | "https") {
                self.prepare_agent_network_access(session_id, tab_id, &url)
                    .await?;
            }
            Some(fence)
        } else {
            self.acquire_control(session_id, BrowserControlOwner::User)?;
            None
        };
        let session_id = session_id.to_owned();
        let tab_id = tab_id.to_owned();
        let commit_tracker = commit_tracker.cloned();
        self.on_ui_commit(move |state| {
            let session_id = session_id.as_str();
            let tab_id = tab_id.as_str();
            let commit_tracker = commit_tracker.as_ref();
            {
                let mut runtime = state
                    .inner
                    .lock()
                    .map_err(|_| "Browser runtime is unavailable".to_string())?;
                let session = runtime
                    .sessions
                    .get_mut(session_id)
                    .ok_or_else(|| format!("Unknown browser session '{session_id}'"))?;
                if agent_fence.as_ref().is_some_and(|(generation, owner)| {
                    session.control_lease.generation() != *generation
                        || session.control_lease.owner() != owner
                }) {
                    return Err("Browser control changed before navigation".into());
                }
                if actor == NavigationActor::Agent {
                    if matches!(session.control_lease.owner(), BrowserControlOwner::User) {
                        return Err(
                            "Browser control belongs to the user; wait until they hand it back"
                                .to_string(),
                        );
                    }
                    require_agent_tab_surface(session, tab_id)?;
                    if matches!(session.control_lease.owner(), BrowserControlOwner::None) {
                        session.control_lease.acquire(BrowserControlOwner::Agent {
                            call_id: "navigate".to_string(),
                        });
                    }
                }
                session.observations.clear();
                let tab = session
                    .tabs
                    .get_mut(tab_id)
                    .ok_or_else(|| format!("Unknown browser tab '{tab_id}'"))?;
                tab.downloads.cancel();
                tab.network_proxy
                    .set_agent_restricted(actor == NavigationActor::Agent);

                if actor != NavigationActor::Agent || !matches!(url.scheme(), "http" | "https") {
                    tab.network_proxy.revoke_agent_network_access();
                }
                if actor == NavigationActor::Agent {
                    tab.approved_agent_urls
                        .lock()
                        .map_err(|_| "Browser navigation policy is unavailable".to_string())?
                        .insert(url.to_string());
                }
                let load_revision = tab.load_revision;
                let view = tab.webview.clone();
                let restricted = tab.agent_restricted.clone();
                let approvals = tab.approved_agent_urls.clone();
                drop(runtime);
                super::dialogs::sync_mode(&view, restricted);
                if let Err(error) = dispatch_browser_navigation(commit_tracker, || {
                    view.navigate(url.clone())
                        .map_err(|error| error.to_string())
                }) {
                    if actor == NavigationActor::Agent {
                        if let Ok(mut approved) = approvals.lock() {
                            approved.remove(url.as_str());
                        }
                    }
                    return Err(format!("Browser navigation failed: {error}"));
                }
                // Some engines report a page-load event synchronously, including
                // redirects. Only publish a provisional URL until one is observed.
                let mut runtime = state
                    .inner
                    .lock()
                    .map_err(|_| "Browser runtime is unavailable")?;
                if let Some(tab) = runtime
                    .sessions
                    .get_mut(session_id)
                    .and_then(|session| session.tabs.get_mut(tab_id))
                {
                    if tab.load_revision == load_revision {
                        tab.url = url.to_string();
                        tab.loading = true;
                        tab.status = "loading".to_string();
                    }
                }
            }
            state.tab_info(session_id, tab_id)
        })
        .await
    }

    pub async fn open_popup(
        &self,
        session_id: &str,
        source_tab_id: &str,
        input: &str,
        bounds: Option<BrowserBounds>,
    ) -> Result<BrowserTabInfo, String> {
        let actor = {
            let runtime = self
                .inner
                .lock()
                .map_err(|_| "Browser runtime is unavailable".to_string())?;
            let session = runtime
                .sessions
                .get(session_id)
                .ok_or_else(|| format!("Unknown browser session '{session_id}'"))?;
            let source_tab = session
                .tabs
                .get(source_tab_id)
                .ok_or_else(|| format!("Unknown browser tab '{source_tab_id}'"))?;
            if source_tab.agent_restricted.load(Ordering::Relaxed) {
                NavigationActor::Agent
            } else {
                NavigationActor::User
            }
        };
        self.open_tab(session_id, input, actor, bounds).await
    }

    pub fn tab_info(&self, session_id: &str, tab_id: &str) -> Result<BrowserTabInfo, String> {
        let runtime = self
            .inner
            .lock()
            .map_err(|_| "Browser runtime is unavailable")?;
        let session = runtime
            .sessions
            .get(session_id)
            .ok_or_else(|| format!("Unknown browser session '{session_id}'"))?;
        let tab = session
            .tabs
            .get(tab_id)
            .ok_or_else(|| format!("Unknown browser tab '{tab_id}'"))?;
        Ok(tab_info(session, tab))
    }

    pub fn activate_tab(
        &self,
        session_id: &str,
        tab_id: &str,
    ) -> Result<BrowserSessionInfo, String> {
        self.activate_tab_checked(session_id, tab_id, None)
    }

    pub fn activate_tab_as_agent(
        &self,
        session_id: &str,
        tab_id: &str,
        call_id: &str,
    ) -> Result<BrowserSessionInfo, String> {
        self.activate_tab_checked(session_id, tab_id, Some(call_id))
    }

    fn activate_tab_checked(
        &self,
        session_id: &str,
        tab_id: &str,
        agent_call_id: Option<&str>,
    ) -> Result<BrowserSessionInfo, String> {
        let session_id = session_id.to_owned();
        let tab_id = tab_id.to_owned();
        let agent_call_id = agent_call_id.map(str::to_owned);
        self.on_ui_sync(move |state| {
            state.activate_tab_on_ui(&session_id, &tab_id, agent_call_id.as_deref())
        })
    }

    fn activate_tab_on_ui(
        &self,
        session_id: &str,
        tab_id: &str,
        agent_call_id: Option<&str>,
    ) -> Result<BrowserSessionInfo, String> {
        let mut runtime = self
            .inner
            .lock()
            .map_err(|_| "Browser runtime is unavailable".to_string())?;
        let session = runtime
            .sessions
            .get_mut(session_id)
            .ok_or_else(|| format!("Unknown browser session '{session_id}'"))?;
        if agent_call_id.is_some_and(|call_id| {
            !matches!(
                session.control_lease.owner(),
                BrowserControlOwner::Agent { call_id: owner_call_id } if owner_call_id == call_id
            )
        }) {
            return Err(
                "Browser control changed before the Agent could activate the tab".to_string(),
            );
        }
        let target_tab = session
            .tabs
            .get(tab_id)
            .ok_or_else(|| format!("Unknown browser tab '{tab_id}'"))?;
        if agent_call_id.is_some()
            && (!session.workspace_visible
                || target_tab.bounds.width < 64.0
                || target_tab.bounds.height < 64.0)
        {
            return Err(
                "Browser Workspace must be visible with valid bounds before the Agent activates a tab"
                    .to_string(),
            );
        }
        if session.active_tab_id.as_deref() != Some(tab_id) {
            session.control_lease.invalidate();
            session.observations.clear();
        }
        let show = session
            .workspace_visible
            .then(|| target_tab.webview.clone());
        let mut hides = Vec::new();
        for (id, tab) in &session.tabs {
            if id != tab_id || !session.workspace_visible {
                tab.network_proxy.revoke_agent_network_access();
                hides.push(tab.webview.clone());
            }
        }
        drop(runtime);
        for view in hides {
            view.hide().map_err(|error| error.to_string())?;
        }
        if let Some(view) = show {
            view.show().map_err(|error| error.to_string())?;
            if agent_call_id.is_none() {
                let _ = view.set_focus();
            }
        }
        let mut runtime = self
            .inner
            .lock()
            .map_err(|_| "Browser runtime is unavailable")?;
        let session = runtime
            .sessions
            .get_mut(session_id)
            .ok_or("Browser session closed")?;
        session.active_tab_id = Some(tab_id.to_owned());
        let info = session_info(session);
        drop(runtime);
        self.emit(
            "tabActivated",
            serde_json::json!({ "sessionId": session_id, "tabId": tab_id }),
        );
        Ok(info)
    }

    pub async fn set_bounds(
        &self,
        session_id: &str,
        bounds: BrowserBounds,
        visible: bool,
        visibility_revision: u64,
    ) -> Result<(), String> {
        let bounds = bounds.sanitized();
        let surface_gate = {
            let runtime = self
                .inner
                .lock()
                .map_err(|_| "Browser runtime is unavailable".to_string())?;
            runtime
                .sessions
                .get(session_id)
                .ok_or_else(|| format!("Unknown browser session '{session_id}'"))?
                .surface_gate
                .clone()
        };
        let _surface_flight = surface_gate.acquire().await?;
        let session_id = session_id.to_owned();
        self.on_ui_commit(move |state| {
            let session_id = session_id.as_str();
            let mut runtime = state
                .inner
                .lock()
                .map_err(|_| "Browser runtime is unavailable".to_string())?;
            {
                let session = runtime
                    .sessions
                    .get_mut(session_id)
                    .ok_or_else(|| format!("Unknown browser session '{session_id}'"))?;
                accept_visibility_revision(&mut session.visibility_revision, visibility_revision)?;
            }
            let mut hides = Vec::new();
            if visible {
                for (other_session_id, other) in &mut runtime.sessions {
                    if other_session_id == session_id || !other.workspace_visible {
                        continue;
                    }
                    other.workspace_visible = false;
                    other.observations.clear();
                    other.control_lease.invalidate();
                    for tab in other.tabs.values() {
                        tab.network_proxy.revoke_agent_network_access();
                        hides.push(tab.webview.clone());
                    }
                }
            }
            let session = runtime
                .sessions
                .get_mut(session_id)
                .expect("validated browser session must remain present");
            if visibility_request_is_satisfied(
                session.visibility_request_revision,
                visible,
                visibility_revision,
            ) {
                session.visibility_requested = false;
                session.visibility_request_revision = None;
            }
            session.observations.clear();
            session.control_lease.invalidate();
            session.workspace_visible = visible;
            let mut views = Vec::with_capacity(session.tabs.len());
            for (tab_id, tab) in &mut session.tabs {
                tab.bounds = bounds;
                let show = visible && session.active_tab_id.as_deref() == Some(tab_id);
                if !show {
                    tab.network_proxy.revoke_agent_network_access();
                }
                views.push((tab.webview.clone(), show));
            }
            drop(runtime);
            for view in hides {
                view.hide().map_err(|error| error.to_string())?;
            }
            for (view, show) in views {
                view.set_bounds(tauri::Rect {
                    position: tauri::LogicalPosition::new(bounds.x, bounds.y).into(),
                    size: tauri::LogicalSize::new(bounds.width, bounds.height).into(),
                })
                .map_err(|error| format!("Could not resize browser: {error}"))?;
                if show { view.show() } else { view.hide() }.map_err(|error| error.to_string())?;
            }
            Ok(())
        })
        .await
    }

    pub async fn eval_action(
        &self,
        session_id: &str,
        tab_id: &str,
        expression: &str,
    ) -> Result<serde_json::Value, String> {
        let webview = self.webview(session_id, tab_id)?;
        eval_json(&webview, expression).await
    }

    pub fn reload(&self, session_id: &str, tab_id: &str) -> Result<(), String> {
        self.webview(session_id, tab_id)?
            .reload()
            .map_err(|error| error.to_string())
    }

    pub fn stop(&self, session_id: &str, tab_id: &str) -> Result<(), String> {
        self.webview(session_id, tab_id)?
            .eval("window.stop()")
            .map_err(|error| error.to_string())
    }

    pub fn go_back(&self, session_id: &str, tab_id: &str) -> Result<(), String> {
        self.webview(session_id, tab_id)?
            .eval("history.back()")
            .map_err(|error| error.to_string())
    }

    pub fn go_forward(&self, session_id: &str, tab_id: &str) -> Result<(), String> {
        self.webview(session_id, tab_id)?
            .eval("history.forward()")
            .map_err(|error| error.to_string())
    }

    pub async fn go_back_as_agent(
        &self,
        session_id: &str,
        tab_id: &str,
        call_id: &str,
        commit_tracker: &BrowserActCommitTracker,
    ) -> Result<(), String> {
        self.traverse_history_as_agent(
            session_id,
            tab_id,
            call_id,
            BrowserHistoryDirection::Back,
            commit_tracker,
        )
        .await
    }

    pub async fn go_forward_as_agent(
        &self,
        session_id: &str,
        tab_id: &str,
        call_id: &str,
        commit_tracker: &BrowserActCommitTracker,
    ) -> Result<(), String> {
        self.traverse_history_as_agent(
            session_id,
            tab_id,
            call_id,
            BrowserHistoryDirection::Forward,
            commit_tracker,
        )
        .await
    }

    async fn traverse_history_as_agent(
        &self,
        session_id: &str,
        tab_id: &str,
        call_id: &str,
        direction: BrowserHistoryDirection,
        commit_tracker: &BrowserActCommitTracker,
    ) -> Result<(), String> {
        let (webview, lease_generation) = {
            let runtime = self
                .inner
                .lock()
                .map_err(|_| "Browser runtime is unavailable".to_string())?;
            let session = runtime
                .sessions
                .get(session_id)
                .ok_or_else(|| format!("Unknown browser session '{session_id}'"))?;
            if !matches!(
                session.control_lease.owner(),
                BrowserControlOwner::Agent { call_id: owner_call_id } if owner_call_id == call_id
            ) {
                return Err(format!(
                    "Browser control changed before the Agent could go {}",
                    direction.label()
                ));
            }
            let tab = require_agent_tab_surface(session, tab_id)?;
            (tab.webview.clone(), session.control_lease.generation())
        };

        let expression = browser_history_target_expression(direction);
        let value = eval_json(&webview, &expression).await?;
        if value.is_null() {
            return Err(format!(
                "No validated browser history entry is available to go {}",
                direction.label()
            ));
        }
        let target: BrowserHistoryTarget = serde_json::from_value(value)
            .map_err(|error| format!("Browser history target was invalid: {error}"))?;
        let target_url = Url::parse(&target.url)
            .map_err(|error| format!("Browser history URL was invalid: {error}"))?;
        self.prepare_agent_network_access(session_id, tab_id, &target_url)
            .await?;

        let session_id = session_id.to_owned();
        let tab_id = tab_id.to_owned();
        let call_id = call_id.to_owned();
        let commit_tracker = commit_tracker.clone();
        self.on_ui_commit(move |state| {
            let session_id = session_id.as_str();
            let tab_id = tab_id.as_str();
            let call_id = call_id.as_str();
            let commit_tracker = &commit_tracker;
            let runtime = state
                .inner
                .lock()
                .map_err(|_| "Browser runtime is unavailable".to_string())?;
            let session = runtime
                .sessions
                .get(session_id)
                .ok_or_else(|| format!("Unknown browser session '{session_id}'"))?;
            if session.control_lease.generation() != lease_generation
                || !matches!(
                    session.control_lease.owner(),
                    BrowserControlOwner::Agent { call_id: owner_call_id } if owner_call_id == call_id
                )
            {
                return Err(format!(
                    "Browser control changed before the Agent could go {}",
                    direction.label()
                ));
            }
            let tab = require_agent_tab_surface(session, tab_id)?;
            let approval = target_url.to_string();
            let target_key = serde_json::to_string(&target.key)
                .map_err(|error| format!("Browser history key was invalid: {error}"))?;
            let approvals = tab.approved_agent_urls.clone();
            let webview = tab.webview.clone();
            drop(runtime);
            with_agent_navigation_approval(&approvals, approval, || {
                dispatch_browser_navigation(Some(commit_tracker), || {
                    webview
                        .eval(format!("window.navigation.traverseTo({target_key})"))
                        .map_err(|error| error.to_string())
                })
        })
        }).await
    }

    pub fn acquire_control(
        &self,
        session_id: &str,
        owner: BrowserControlOwner,
    ) -> Result<BrowserSessionInfo, String> {
        let session_id = session_id.to_owned();
        self.on_ui_sync(move |state| {
            let session_id = session_id.as_str();
            let mut runtime = state
                .inner
                .lock()
                .map_err(|_| "Browser runtime is unavailable".to_string())?;
            let session = runtime
                .sessions
                .get_mut(session_id)
                .ok_or_else(|| format!("Unknown browser session '{session_id}'"))?;
            session.control_lease.acquire(owner);
            session.observations.clear();
            let agent_owned = matches!(
                session.control_lease.owner(),
                BrowserControlOwner::Agent { .. }
            );
            for tab in session.tabs.values() {
                if !agent_owned {
                    tab.network_proxy.revoke_agent_network_access();
                }
                if !agent_owned {
                    tab.downloads.cancel();
                }
                tab.network_proxy.set_agent_restricted(agent_owned);

                if matches!(session.control_lease.owner(), BrowserControlOwner::User) {
                    if let Ok(mut approved) = tab.approved_agent_urls.lock() {
                        approved.clear();
                    }
                }
            }
            let webviews = matches!(session.control_lease.owner(), BrowserControlOwner::User)
                .then(|| {
                    session
                        .tabs
                        .values()
                        .map(|tab| tab.webview.clone())
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            let dialogs = session
                .tabs
                .values()
                .map(|tab| (tab.webview.clone(), tab.agent_restricted.clone()))
                .collect::<Vec<_>>();
            let info = session_info(session);
            drop(runtime);
            for (webview, restricted) in dialogs {
                super::dialogs::sync_mode(&webview, restricted);
            }
            invalidate_for_user_takeover(&webviews);
            state.emit(
                "controlChanged",
                serde_json::json!({ "sessionId": session_id, "owner": info.control_owner }),
            );
            Ok(info)
        })
    }

    pub fn acquire_agent_control(
        &self,
        session_id: &str,
        call_id: &str,
    ) -> Result<BrowserSessionInfo, String> {
        self.acquire_observer(session_id, call_id, None)
    }

    fn acquire_observer(
        &self,
        session_id: &str,
        call_id: &str,
        expected: Option<BrowserControlOwner>,
    ) -> Result<BrowserSessionInfo, String> {
        let session_id = session_id.to_owned();
        let call_id = call_id.to_owned();
        self.on_ui_sync(move |state| {
            let session_id = session_id.as_str();
            let call_id = call_id.as_str();
            let mut runtime = state
                .inner
                .lock()
                .map_err(|_| "Browser runtime is unavailable".to_string())?;
            let session = runtime
                .sessions
                .get_mut(session_id)
                .ok_or_else(|| format!("Unknown browser session '{session_id}'"))?;
            if expected.as_ref().is_some_and(|owner| {
                owner != session.control_lease.owner()
                    && !matches!(session.control_lease.owner(),
                        BrowserControlOwner::Agent { call_id: current } if current == call_id)
            }) {
                return Err("Browser control changed before observation".into());
            }
            if !session.control_lease.try_acquire_agent(call_id.to_string()) {
                return Err(
                    "Browser control belongs to the user; wait until they hand it back".to_string(),
                );
            }
            session.observations.clear();
            for tab in session.tabs.values() {
                tab.network_proxy.set_agent_restricted(true);
            }
            let dialogs = session
                .tabs
                .values()
                .map(|tab| (tab.webview.clone(), tab.agent_restricted.clone()))
                .collect::<Vec<_>>();
            let info = session_info(session);
            drop(runtime);
            for (webview, restricted) in dialogs {
                super::dialogs::sync_mode(&webview, restricted);
            }
            state.emit(
                "controlChanged",
                serde_json::json!({ "sessionId": session_id, "owner": info.control_owner }),
            );
            Ok(info)
        })
    }

    pub fn release_control(&self, session_id: &str) -> Result<BrowserSessionInfo, String> {
        self.release_if_owned(session_id, None)
    }

    pub(crate) fn release_fast_control(
        &self,
        session_id: &str,
        owner: &str,
        last: Option<String>,
    ) -> Result<BrowserSessionInfo, String> {
        self.release_if_owned(session_id, Some((owner.to_string(), last)))
    }

    fn release_if_owned(
        &self,
        session_id: &str,
        expected: Option<(String, Option<String>)>,
    ) -> Result<BrowserSessionInfo, String> {
        let session_id = session_id.to_owned();
        self.on_ui_sync(move |state| {
            let session_id = session_id.as_str();
            let mut runtime = state
                .inner
                .lock()
                .map_err(|_| "Browser runtime is unavailable".to_string())?;
            let session = runtime
                .sessions
                .get_mut(session_id)
                .ok_or_else(|| format!("Unknown browser session '{session_id}'"))?;
            if let Some((owner,last))=expected{
                if !matches!(session.control_lease.owner(),BrowserControlOwner::Agent{call_id} if call_id==&owner || Some(call_id)==last.as_ref()){
                    return Ok(session_info(session));
                }
            }
            session.control_lease.release();
            session.observations.clear();
            for tab in session.tabs.values() {
                tab.network_proxy.revoke_agent_network_access();
                tab.downloads.cancel();
                tab.network_proxy.set_agent_restricted(false);
            }
            let dialogs = session
                .tabs
                .values()
                .map(|tab| (tab.webview.clone(), tab.agent_restricted.clone()))
                .collect::<Vec<_>>();
            let info = session_info(session);
            drop(runtime);
            for (webview, restricted) in dialogs {
                super::dialogs::sync_mode(&webview, restricted);
                invalidate_for_user_takeover(std::slice::from_ref(&webview));
            }
            state.emit(
                "controlChanged",
                serde_json::json!({ "sessionId": session_id, "owner": info.control_owner }),
            );
            Ok(info)
        })
    }

    async fn prepare_agent_network_access(
        &self,
        session_id: &str,
        tab_id: &str,
        url: &Url,
    ) -> Result<Option<ManagedLoopbackPermit>, String> {
        let (conversation_id, network_proxy, lease_generation, owner_call_id) = {
            let runtime = self
                .inner
                .lock()
                .map_err(|_| "Browser runtime is unavailable".to_string())?;
            let session = runtime
                .sessions
                .get(session_id)
                .ok_or_else(|| format!("Unknown browser session '{session_id}'"))?;
            let tab = require_agent_tab_surface(session, tab_id)?;
            let BrowserControlOwner::Agent { call_id } = session.control_lease.owner() else {
                return Err(
                    "Browser control changed before network access was authorized".to_string(),
                );
            };
            (
                session.conversation_id.clone(),
                Arc::clone(&tab.network_proxy),
                session.control_lease.generation(),
                call_id.clone(),
            )
        };
        let permit = self
            .validated_agent_network_permit(conversation_id.as_deref(), url)
            .await?;
        let runtime = self
            .inner
            .lock()
            .map_err(|_| "Browser runtime is unavailable".to_string())?;
        let session = runtime
            .sessions
            .get(session_id)
            .ok_or_else(|| format!("Unknown browser session '{session_id}'"))?;
        let tab = require_agent_tab_surface(session, tab_id)?;
        if session.control_lease.generation() != lease_generation
            || !matches!(
                session.control_lease.owner(),
                BrowserControlOwner::Agent { call_id } if call_id == &owner_call_id
            )
            || !Arc::ptr_eq(&network_proxy, &tab.network_proxy)
        {
            return Err(
                "Browser control or active surface changed before network access was authorized"
                    .to_string(),
            );
        }
        network_proxy.replace_agent_loopback_permits(permit.iter().cloned().collect());
        Ok(permit)
    }

    async fn prepare_proxy_network_access(
        &self,
        conversation_id: Option<&str>,
        network_proxy: &BrowserNetworkProxy,
        url: &Url,
    ) -> Result<Option<ManagedLoopbackPermit>, String> {
        let permit = self
            .validated_agent_network_permit(conversation_id, url)
            .await?;
        network_proxy.replace_agent_loopback_permits(permit.iter().cloned().collect());
        Ok(permit)
    }

    async fn validated_agent_network_permit(
        &self,
        conversation_id: Option<&str>,
        url: &Url,
    ) -> Result<Option<ManagedLoopbackPermit>, String> {
        let html_permit = self.html_previews.lock().ok().and_then(|previews| {
            previews
                .values()
                .find(|server| {
                    Some(server.preview.conversation_id.as_str()) == conversation_id
                        && managed_permit_matches_url(&server.permit, url)
                })
                .map(|server| server.permit.clone())
        });
        let permit = if html_permit.is_some() {
            html_permit
        } else if let Some(conversation_id) = conversation_id {
            managed_loopback_permits(conversation_id)
                .await
                .into_iter()
                .find(|permit| managed_permit_matches_url(permit, url))
        } else {
            None
        };
        validate_agent_network_url_with_permit(url, permit.as_ref()).await?;
        Ok(permit)
    }

    pub(crate) async fn present_workspace(
        &self,
        session_id: &str,
        call_id: &str,
        visible: bool,
    ) -> Result<BrowserSessionInfo, String> {
        let info = self.acquire_agent_control(session_id, call_id)?;
        if visible {
            let tab_id = info
                .active_tab_id
                .as_deref()
                .ok_or("No browser tab to show")?;
            self.wait_until_workspace_visible(session_id, tab_id)
                .await?;
            return self.session_info(session_id);
        }
        let collapsed = self.collapse_workspace_surface(session_id, call_id).await?;
        self.emit(
            "workspaceCollapsed",
            serde_json::json!({
                "sessionId": session_id, "conversationId": collapsed.conversation_id,
                "minimumVisibilityRevision": collapsed.visibility_revision,
            }),
        );
        if !info.workspace_visible {
            return Ok(collapsed);
        }
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            let current = self.session_info(session_id)?;
            if current.visibility_revision > collapsed.visibility_revision {
                return if current.workspace_visible {
                    Err(
                        "Browser presentation changed while collapsing; inspect current state"
                            .into(),
                    )
                } else {
                    Ok(current)
                };
            }
            if Instant::now() >= deadline {
                return Err(
                    "Browser surface was hidden, but the workspace UI did not acknowledge collapse"
                        .into(),
                );
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    async fn collapse_workspace_surface(
        &self,
        session_id: &str,
        call_id: &str,
    ) -> Result<BrowserSessionInfo, String> {
        let gate = {
            let runtime = self
                .inner
                .lock()
                .map_err(|_| "Browser runtime is unavailable")?;
            runtime
                .sessions
                .get(session_id)
                .ok_or("Browser session closed")?
                .surface_gate
                .clone()
        };
        let _flight = gate.acquire().await?;
        let session_id = session_id.to_owned();
        let call_id = call_id.to_owned();
        self.on_ui_commit(move |state| {
            let session_id = session_id.as_str();
            let call_id = call_id.as_str();
            let mut runtime = state
                .inner
                .lock()
                .map_err(|_| "Browser runtime is unavailable")?;
            let session = runtime
                .sessions
                .get_mut(session_id)
                .ok_or("Browser session closed")?;
            if !matches!(session.control_lease.owner(), BrowserControlOwner::Agent { call_id: owner } if owner == call_id)
            {
                return Err("Browser control changed before collapse".into());
            }
            session.visibility_revision = next_visibility_request_revision(
                session.visibility_revision,
                session.visibility_request_revision,
            );
            session.visibility_requested = false;
            session.visibility_request_revision = None;
            session.workspace_visible = false;
            session.observations.clear();
            session.control_lease.invalidate();
            let views = session.tabs.values().map(|tab| {
                tab.network_proxy.revoke_agent_network_access();
                tab.downloads.cancel();
                tab.webview.clone()
            }).collect::<Vec<_>>();
            let info = session_info(session);
            drop(runtime);
            invalidate_for_user_takeover(&views);
            for view in views { view.hide().map_err(|error| error.to_string())?; }
            Ok(info)
        }).await
    }

    fn request_workspace_visibility(&self, session_id: &str) -> Result<(), String> {
        let (conversation_id, minimum_visibility_revision) = {
            let mut runtime = self
                .inner
                .lock()
                .map_err(|_| "Browser runtime is unavailable".to_string())?;
            let session = runtime
                .sessions
                .get_mut(session_id)
                .ok_or_else(|| format!("Unknown browser session '{session_id}'"))?;
            let minimum = next_visibility_request_revision(
                session.visibility_revision,
                session.visibility_request_revision,
            );
            session.visibility_requested = true;
            session.visibility_request_revision = Some(minimum);
            (session.conversation_id.clone(), minimum)
        };
        self.emit(
            "workspaceVisibilityRequested",
            serde_json::json!({
                "sessionId": session_id,
                "conversationId": conversation_id,
                "requestVisible": true,
                "minimumVisibilityRevision": minimum_visibility_revision,
            }),
        );
        Ok(())
    }

    async fn wait_until_workspace_visible(
        &self,
        session_id: &str,
        tab_id: &str,
    ) -> Result<(), String> {
        let already_visible = {
            let runtime = self
                .inner
                .lock()
                .map_err(|_| "Browser runtime is unavailable".to_string())?;
            let session = runtime
                .sessions
                .get(session_id)
                .ok_or_else(|| format!("Unknown browser session '{session_id}'"))?;
            require_agent_tab_surface(session, tab_id).is_ok()
        };
        if already_visible {
            return Ok(());
        }
        self.request_workspace_visibility(session_id)?;
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            let ready = {
                let runtime = self
                    .inner
                    .lock()
                    .map_err(|_| "Browser runtime is unavailable".to_string())?;
                let session = runtime
                    .sessions
                    .get(session_id)
                    .ok_or_else(|| format!("Unknown browser session '{session_id}'"))?;
                if session.active_tab_id.as_deref() != Some(tab_id) {
                    return Err(
                        "The requested browser tab is not visible. Activate it before observing."
                            .to_string(),
                    );
                }
                require_agent_tab_surface(session, tab_id).is_ok()
            };
            if ready {
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err(
                    "Browser Workspace did not become visible. Keep the conversation open and retry the observation."
                        .to_string(),
                );
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    pub async fn observe(
        &self,
        session_id: &str,
        tab_id: &str,
        call_id: &str,
    ) -> Result<BrowserObservationPayload, String> {
        self.observe_with_options(
            session_id,
            tab_id,
            call_id,
            &BrowserObservationOptions::default(),
        )
        .await
    }

    pub async fn observe_with_options(
        &self,
        session_id: &str,
        tab_id: &str,
        call_id: &str,
        options: &BrowserObservationOptions,
    ) -> Result<BrowserObservationPayload, String> {
        observe_across_navigation(
            self.begin_observation(session_id, tab_id, call_id),
            || self.observe_once(session_id, tab_id, call_id, options, None),
            || self.agent_lease_generation(session_id, tab_id, call_id),
            BROWSER_FINAL_OBSERVATION_TIMEOUT,
        )
        .await
    }

    /// Internal condition probes carry no screenshot or consumable observation
    /// token. They use the same target, network policy and control lease checks
    /// as a full observation; only the final evidence becomes model-actionable.
    pub(super) async fn probe_condition(
        &self,
        session_id: &str,
        tab_id: &str,
        call_id: &str,
        options: &BrowserObservationOptions,
    ) -> Result<serde_json::Value, String> {
        observe_across_navigation(
            self.begin_observation(session_id, tab_id, call_id),
            || async {
                let (_, _, snapshot) = self
                    .read_page_snapshot(session_id, tab_id, call_id, options, false)
                    .await?;
                Ok(snapshot)
            },
            || self.agent_lease_generation(session_id, tab_id, call_id),
            BROWSER_FINAL_OBSERVATION_TIMEOUT,
        )
        .await
    }

    async fn read_page_snapshot(
        &self,
        session_id: &str,
        tab_id: &str,
        call_id: &str,
        options: &BrowserObservationOptions,
        capture_coordinates: bool,
    ) -> Result<(Webview, u64, serde_json::Value), String> {
        options.validate()?;
        {
            let runtime = self
                .inner
                .lock()
                .map_err(|_| "Browser runtime is unavailable")?;
            if runtime
                .sessions
                .get(session_id)
                .and_then(|session| session.tabs.get(tab_id))
                .is_some_and(|tab| tab.dialogs.is_paused())
            {
                return Err("Page paused after repeated dialogs. Close or reload the tab before observing again.".into());
            }
        }
        self.wait_until_workspace_visible(session_id, tab_id)
            .await?;
        self.require_visible_focused_host_window()?;
        let lease_generation = self.agent_lease_generation(session_id, tab_id, call_id)?;
        let webview = self.webview(session_id, tab_id)?;
        let deadline = Instant::now() + BROWSER_FINAL_OBSERVATION_TIMEOUT;
        let observation = format!(
            "window.__NEXA_BROWSER_RUNTIME__?.observe({}, {capture_coordinates}, {capture_coordinates})",
            serde_json::to_string(options).map_err(|error| error.to_string())?
        );
        // Before the screenshot only the freshness witness crosses IPC. The
        // confirmation after capture supplies the actual DOM and element refs.
        let observe_expression = if capture_coordinates {
            format!("(s => s && ({{url:s.url,readyState:s.readyState,privateInputVisible:s.privateInputVisible ?? s.viewport?.privateInputVisible,opaqueAreas:s.opaqueAreas ?? s.viewport?.opaqueAreas,interactionFingerprint:s.interactionFingerprint,coordinateFingerprint:s.coordinateFingerprint,userEpoch:s.userEpoch,textMatch:s.textMatch}}))({observation})")
        } else {
            observation
        };
        let value = loop {
            self.revalidate_agent_lease(session_id, tab_id, call_id, lease_generation)?;
            let tab = self.tab_info(session_id, tab_id)?;
            let current_url = webview
                .url()
                .map_err(|error| format!("Could not read browser address: {error}"))?;
            if current_url.as_str() == "about:blank" && tab.url != "about:blank" {
                if Instant::now() >= deadline {
                    return Err(
                        "The browser navigation did not leave its initial blank document".into(),
                    );
                }
                tokio::time::sleep(Duration::from_millis(75)).await;
                continue;
            }
            if current_url.as_str() != "about:blank" {
                self.prepare_agent_network_access(session_id, tab_id, &current_url)
                    .await?;
            }
            if let Ok(value) = eval_json(&webview, &observe_expression).await {
                if snapshot_document_ready(&value, &tab.url, tab.loading) {
                    break value;
                }
            }
            if Instant::now() >= deadline {
                return Err("Browser page did not become observable within 20 seconds".to_string());
            }
            tokio::time::sleep(Duration::from_millis(75)).await;
        };
        let snapshot_url = Url::parse(value["url"].as_str().unwrap_or_default())
            .map_err(|_| "Browser observation returned an invalid URL".to_string())?;
        if snapshot_url.as_str() != "about:blank" {
            self.prepare_agent_network_access(session_id, tab_id, &snapshot_url)
                .await?;
        }
        self.revalidate_agent_lease(session_id, tab_id, call_id, lease_generation)?;
        self.require_visible_focused_host_window()?;
        if webview.url().map_err(|error| error.to_string())? != snapshot_url {
            return Err("stale observation: page navigated during observation".into());
        }
        Ok((webview, lease_generation, value))
    }

    async fn begin_observation(
        &self,
        session_id: &str,
        tab_id: &str,
        call_id: &str,
    ) -> Result<(), String> {
        self.acquire_agent_control(session_id, call_id)?;
        self.wait_until_workspace_visible(session_id, tab_id)
            .await?;
        self.agent_lease_generation(session_id, tab_id, call_id)?;
        Ok(())
    }

    async fn observe_once(
        &self,
        session_id: &str,
        tab_id: &str,
        call_id: &str,
        options: &BrowserObservationOptions,
        reuse: Option<&str>,
    ) -> Result<BrowserObservationPayload, String> {
        #[cfg(windows)]
        let pointer_focus = super::system_pointer::ObservedPointerFocus::observe(
            &self.webview(session_id, tab_id)?,
        );
        let captured_at_ms = chrono::Utc::now().timestamp_millis();
        let (webview, lease_generation, snapshot) = self
            .read_page_snapshot(session_id, tab_id, call_id, options, true)
            .await?;
        let snapshot: BrowserVisualWitness = serde_json::from_value(snapshot)
            .map_err(|error| format!("Could not decode browser visual witness: {error}"))?;
        let snapshot_url = Url::parse(&snapshot.url)
            .map_err(|_| "Browser observation returned an invalid URL".to_string())?;
        let screenshot = self.capture_screenshot(session_id, tab_id).await?;
        self.revalidate_agent_lease(session_id, tab_id, call_id, lease_generation)?;
        let observe_expression = format!(
            "window.__NEXA_BROWSER_RUNTIME__?.observe({})",
            serde_json::to_string(options).map_err(|error| error.to_string())?
        );
        let confirmation: BrowserPageSnapshot =
            serde_json::from_value(eval_json(&webview, &observe_expression).await.map_err(
                |error| format!("Could not confirm browser visual observation: {error}"),
            )?)
            .map_err(|error| format!("Could not decode browser visual confirmation: {error}"))?;
        let coordinate_fingerprint = confirmed_coordinate_cells(
            &snapshot.coordinate_fingerprint,
            &confirmation.coordinate_fingerprint,
        );
        let refs_stable = confirmation.interaction_fingerprint == snapshot.interaction_fingerprint;
        if confirmation.url != snapshot.url
            || (!refs_stable && coordinate_fingerprint.is_none())
            || confirmation.user_epoch != snapshot.user_epoch
            || confirmation.text_match != snapshot.text_match
        {
            return Err(UNSTABLE_CAPTURE.into());
        }
        let private_before = snapshot.private_input_visible
            || snapshot.opaque_areas != confirmation.viewport["opaqueAreas"];
        let mut snapshot = confirmation;
        if private_before {
            snapshot.viewport["privateInputVisible"] = serde_json::Value::Bool(true);
        }
        snapshot.viewport["elementRefInputAvailable"] = serde_json::json!(refs_stable);
        snapshot.viewport["coordinateInputAvailable"] =
            serde_json::json!(coordinate_fingerprint.is_some());
        self.require_visible_focused_host_window()?;
        self.revalidate_agent_lease(session_id, tab_id, call_id, lease_generation)?;
        let content_hash = blake3::hash(snapshot.dom_fingerprint.as_bytes())
            .to_hex()
            .to_string();
        let mut observation_id = format!("obs_{}", uuid::Uuid::new_v4().simple());
        let dispatched_url = webview
            .url()
            .map_err(|error| format!("Could not read browser address: {error}"))?;
        let elements: Arc<[BrowserElement]> = snapshot.elements.into();
        let owner = {
            let mut runtime = self
                .inner
                .lock()
                .map_err(|_| "Browser runtime is unavailable".to_string())?;
            let session = runtime
                .sessions
                .get_mut(session_id)
                .ok_or_else(|| format!("Unknown browser session '{session_id}'"))?;
            if session.control_lease.generation() != lease_generation
                || !matches!(
                    session.control_lease.owner(),
                    BrowserControlOwner::Agent { call_id: owner_call_id } if owner_call_id == call_id
                )
            {
                return Err("stale observation: browser control owner changed".to_string());
            }
            require_agent_tab_surface(session, tab_id)?;
            let tab = session
                .tabs
                .get_mut(tab_id)
                .ok_or_else(|| format!("Unknown browser tab '{tab_id}'"))?;
            if dispatched_url != snapshot_url {
                return Err("stale observation: page navigated during observation".to_string());
            }
            tab.url = snapshot.url.clone();
            tab.title = snapshot.title.clone();
            let stored = StoredObservation {
                #[cfg(windows)]
                pointer_focus,
                #[cfg(windows)]
                delivery: BrowserInputDelivery::default(),
                created_at: Instant::now(),
                tab_id: tab_id.to_string(),
                url: snapshot.url.clone(),
                dom_fingerprint: snapshot.dom_fingerprint.clone(),
                screenshot_hash: screenshot.content_hash.clone(),
                screenshot_size: (screenshot.width, screenshot.height),
                interaction_fingerprint: snapshot.interaction_fingerprint.clone(),
                coordinate_fingerprint,
                user_epoch: snapshot.user_epoch,
                lease_generation,
                elements: Arc::clone(&elements),
                viewport: snapshot.viewport.clone(),
                options: options.clone(),
                claimed_for_action: false,
                fast_pointer: None,
            };
            if let Some(id) = reuse.filter(|id| {
                session
                    .observations
                    .get(*id)
                    .is_some_and(|old| old.reusable_for(&stored))
            }) {
                // The original receipt, including its timestamp, stays intact.
                observation_id = id.to_owned();
            } else {
                if let Some(id) = reuse {
                    session.observations.remove(id);
                }
                session.observations.insert(observation_id.clone(), stored);
            }
            if session.observations.len() > MAX_OBSERVATIONS {
                if let Some(oldest) = session
                    .observations
                    .iter()
                    .min_by_key(|(_, observation)| observation.created_at)
                    .map(|(id, _)| id.clone())
                {
                    session.observations.remove(&oldest);
                }
            }
            session.control_lease.owner().clone()
        };
        let _ = snapshot.history_length;
        Ok(BrowserObservationPayload {
            observation_id,
            captured_at_ms,
            session_id: session_id.to_string(),
            tab_id: tab_id.to_string(),
            url: snapshot.url,
            title: snapshot.title,
            ready_state: snapshot.ready_state,
            text: snapshot.text,
            text_match: snapshot.text_match,
            viewport: snapshot.viewport,
            content_hash,
            elements: Arc::clone(&elements),
            observation_coverage: snapshot.observation_coverage,
            frame_limitations: snapshot.frame_limitations,
            accessibility_tree: elements,
            control_owner: owner,
            screenshot: Some(screenshot),
        })
    }

    async fn capture_screenshot(
        &self,
        session_id: &str,
        tab_id: &str,
    ) -> Result<BrowserScreenshot, String> {
        let webview = self.webview(session_id, tab_id)?;
        let (capture_plan, surface_flight) = self.capture_context(session_id, tab_id)?;
        let feedback = super::presentation::CaptureFeedbackGuard::begin(&webview).await?;
        let capture = capture_webview_image(&webview, capture_plan, surface_flight).await?;
        drop(feedback);
        self.require_visible_focused_host_window()?;
        Ok(BrowserScreenshot {
            mime_type: capture.mime_type,
            content_hash: blake3::hash(&capture.image_bytes).to_hex().to_string(),
            width: capture.width,
            height: capture.height,
            byte_length: capture.image_bytes.len(),
            image_bytes: capture.image_bytes,
        })
    }

    pub async fn act(&self, request: BrowserActRequest<'_>) -> Result<BrowserActOutcome, String> {
        let emit = |payload| self.emit("agentAction", payload);
        let mut progress = BrowserOperationProgress::new(
            request.session_id,
            request.tab_id,
            request.call_id,
            request.action,
            &emit,
        );
        let presentation = PresentationGuard::new(
            &self.webview(request.session_id, request.tab_id)?,
            progress.operation_id(),
        );
        let result = self.act_inner(&request, &mut progress, &presentation).await;
        if result.is_err() {
            progress.update(BrowserOperationPhase::Failed, serde_json::json!({}));
        } else if !request.system_pointer()
            && self.retain_pointer(&request, progress.operation_id())
        {
            presentation.finish();
        }
        result
    }

    fn retain_pointer(&self, request: &BrowserActRequest<'_>, operation_id: &str) -> bool {
        let Ok(mut runtime) = self.inner.lock() else {
            return false;
        };
        let Some(session) = runtime.sessions.get_mut(request.session_id) else {
            return false;
        };
        if !session.workspace_visible
            || session.active_tab_id.as_deref() != Some(request.tab_id)
            || !matches!(session.control_lease.owner(), BrowserControlOwner::Agent { call_id } if call_id == request.call_id)
        {
            return false;
        }
        let Some(tab) = session.tabs.get_mut(request.tab_id) else {
            return false;
        };
        tab.pointer = Some(PointerOwner {
            turn_id: request.turn_id.unwrap_or_default().to_owned(),
            operation_id: operation_id.to_owned(),
        });
        true
    }

    async fn act_inner(
        &self,
        request: &BrowserActRequest<'_>,
        progress: &mut BrowserOperationProgress<'_>,
        presentation: &PresentationGuard,
    ) -> Result<BrowserActOutcome, String> {
        self.require_visible_focused_host_window()?;
        let session_id = request.session_id.to_owned();
        let tab_id = request.tab_id.to_owned();
        let observation_id = request.observation_id.to_owned();
        let call_id = request.call_id.to_owned();
        let target_ref = request.target_ref.map(str::to_owned);
        let action = request.action.to_owned();
        let end_ref = request.end_ref.map(str::to_owned);
        let button = request.button.map(str::to_owned);
        let scroll = (request.scroll_x, request.scroll_y);
        let modified = !request.modifiers.is_empty();
        let delivery = request.delivery;
        let commit_tracker = request.commit_tracker.clone();
        let (point, end_point, units) =
            (request.point, request.end_point, request.coordinate_space);
        let (observation, mut expected, mut expected_end, point, end_point) = self
            .on_ui_commit(move |state| {
                let current_url = state
                    .webview(&session_id, &tab_id)?
                    .url()
                    .map_err(|error| format!("Could not read browser address: {error}"))?
                    .to_string();
                let mut runtime = state
                    .inner
                    .lock()
                    .map_err(|_| "Browser runtime is unavailable".to_string())?;
                let session = runtime
                    .sessions
                    .get_mut(&session_id)
                    .ok_or_else(|| format!("Unknown browser session '{}'", session_id))?;
                require_agent_tab_surface(session, &tab_id)?;
                if matches!(session.control_lease.owner(), BrowserControlOwner::User) {
                    return Err(
                        "Browser control belongs to the user; wait until they hand it back"
                            .to_string(),
                    );
                }
                session.control_lease.acquire(BrowserControlOwner::Agent {
                    call_id: call_id.clone(),
                });
                let generation = session.control_lease.generation();
                let observation = session
                    .observations
                    .get_mut(&observation_id)
                    .ok_or_else(|| "stale observation: observe the tab again".to_string())?;
                if observation.claimed_for_action {
                    return Err(
                    "stale observation: this browser observation was already consumed by an action"
                        .to_string(),
                );
                }
                if observation.created_at.elapsed() > Duration::from_secs(120)
                    || observation.tab_id != tab_id
                    || observation.lease_generation != generation
                {
                    return Err(
                        "stale observation: browser state or control owner changed".to_string()
                    );
                }
                if current_url != observation.url {
                    return Err("stale observation: page navigated".to_string());
                }
                if let Some(bound) = &observation.fast_pointer {
                    if !bound.matches(
                        &call_id,
                        &action,
                        target_ref.as_deref(),
                        button.as_deref(),
                        scroll,
                    ) || modified
                        || point.is_some()
                        || end_point.is_some()
                        || end_ref.is_some()
                        || delivery != BrowserInputDelivery::Webview
                        || observation.created_at.elapsed() >= fast::INPUT_TTL
                    {
                        return Err("stale observation: browser point binding expired".into());
                    }
                }
                // Transform both endpoints against one immutable capture, before
                // consuming its token. Never consult the current monitor DPI.
                let project = |point| {
                    units.project(point, &observation.viewport, observation.screenshot_size)
                };
                let point = point.map(project).transpose()?;
                let end_point = end_point.map(project).transpose()?;
                let expected = target_ref.as_deref().and_then(|target_ref| {
                    observation
                        .elements
                        .iter()
                        .find(|element| element.element_ref == target_ref)
                        .cloned()
                });
                if target_ref.is_some() && expected.is_none() {
                    return Err(
                        "stale observation: target is not part of this observation".to_string()
                    );
                }
                let expected_end = end_ref.as_deref().and_then(|end_ref| {
                    observation
                        .elements
                        .iter()
                        .find(|element| element.element_ref == end_ref)
                        .cloned()
                });
                if end_ref.is_some() && expected_end.is_none() {
                    return Err(
                        "stale observation: drag destination is not part of this observation"
                            .to_string(),
                    );
                }
                #[cfg(windows)]
                observation.pointer_focus.check_delivery(delivery)?;
                #[cfg(not(windows))]
                if delivery == BrowserInputDelivery::Background {
                    return Err("Background tab input requires Windows WebView2.".into());
                }
                // Claim while holding the session mutex, before the first await or
                // WebView/native side effect. A dropped callback or aborted turn
                // can no longer reuse the same pre-action state.
                observation.claimed_for_action = true;
                #[cfg(windows)]
                {
                    observation.delivery = delivery;
                }
                // The exact two action targets were copied above. Retain only the
                // freshness witness in the cache until the native dispatch finishes.
                observation.elements = Arc::default();
                let observation = observation.clone();
                commit_tracker.mark_observation_consumed();
                Ok((observation, expected, expected_end, point, end_point))
            })
            .await?;
        // Resolve screenshot pixels against the claimed observation before any
        // navigation authorization. A hit inside a link retains its real href.
        let default_scroll_point = (cfg!(windows)
            && request.action == "scroll"
            && request.point.is_none()
            && request.target_ref.is_none())
        .then_some(BrowserViewportPoint {
            x: observation.viewport["width"].as_f64().unwrap_or(0.0) / 2.0,
            y: observation.viewport["height"].as_f64().unwrap_or(0.0) / 2.0,
        });
        let point = point.or(default_scroll_point);
        let coordinate_only = point.is_some() && (request.action != "drag" || end_point.is_some());
        if !coordinate_only && observation.viewport["elementRefInputAvailable"] == false {
            return Err("stale observation: controls changed during screenshot capture; use a stable screenshot point or observe again".into());
        }
        if (point.is_some() || end_point.is_some()) && observation.coordinate_fingerprint.is_none()
        {
            return Err("stale observation: screenshot coordinate geometry changed during capture; use targetRef or observe again".into());
        }
        for (coordinates, target) in [(point, &mut expected), (end_point, &mut expected_end)] {
            if let Some(coordinates) = coordinates {
                let input = serde_json::json!({
                    "action": request.action,
                    "userEpoch": observation.user_epoch,
                    "domFingerprint": observation.dom_fingerprint,
                    "interactionFingerprint": observation.interaction_fingerprint,
                    "coordinateFingerprint": observation.coordinate_fingerprint,
                });
                let coordinates =
                    serde_json::to_string(&coordinates).map_err(|error| error.to_string())?;
                let expression = format!(
                    "window.__NEXA_BROWSER_RUNTIME__.resolvePointerTarget({input}, {coordinates})"
                );
                let pending = self.dispatch_agent_action(
                    request.session_id,
                    request.tab_id,
                    request.observation_id,
                    request.call_id,
                    &expression,
                )?;
                *target = Some(
                    serde_json::from_value(pending.resolve().await?)
                        .map_err(|error| format!("Invalid browser coordinate target: {error}"))?,
                );
            }
        }
        // Fast resolved a real *observed* ref before approval. Keep that
        // identity (including href/role), and preserve the exact indicated
        // pixel through preview, hit revalidation and input delivery.
        let point = observation.fast_pointer.as_ref().map(|p| p.point).or(point);
        let is_form_submitter = expected.as_ref().is_some_and(|element| {
            element.tag == "button"
                || (element.tag == "input"
                    && element
                        .input_type
                        .as_deref()
                        .is_some_and(|kind| matches!(kind, "submit" | "image")))
        });
        let presses_activation_key = request.action == "press"
            && request
                .key
                .is_some_and(|key| matches!(key, "Enter" | " " | "Space" | "Spacebar"));
        let implicit_form_submit = request.action == "press"
            && request.key == Some("Enter")
            && expected.as_ref().is_some_and(|element| {
                element.tag == "input"
                    && !element.input_type.as_deref().is_some_and(|kind| {
                        matches!(kind, "button" | "reset" | "file" | "checkbox" | "radio")
                    })
            });
        let click_may_navigate = matches!(request.action, "click" | "double_click")
            && expected
                .as_ref()
                .is_some_and(|element| element.tag == "a" || is_form_submitter);
        let mut navigation_approval = None;
        if click_may_navigate || presses_activation_key {
            if let Some(href) = expected
                .as_ref()
                .and_then(|element| element.href.as_deref())
            {
                let target =
                    Url::parse(href).map_err(|_| "Browser link target is invalid".to_string())?;
                self.prepare_agent_network_access(request.session_id, request.tab_id, &target)
                    .await?;
                navigation_approval = Some((target, is_form_submitter || implicit_form_submit));
            }
        }
        if request.guide_label.is_some()
            && (request.action != "highlight"
                || expected
                    .as_ref()
                    .and_then(|element| element.input_type.as_deref())
                    .is_some_and(|kind| kind.eq_ignore_ascii_case("password")))
        {
            return Err("Guide labels require a visible, non-password highlight target.".into());
        }
        // Only shorten ordinary WebView feedback. An explicit demonstration,
        // hover, drag or physical pointer retains its original presentation.
        let short_glide = request.allow_short_feedback
            && !request.mode.is_fast()
            && request.delivery == BrowserInputDelivery::Webview
            && matches!(
                request.action,
                "click" | "double_click" | "scroll" | "type" | "press" | "set_checked" | "select"
            );
        let check_form = short_glide
            && request.target_ref.is_some()
            && matches!(request.action, "set_checked" | "select");
        let action_input = serde_json::to_string(&serde_json::json!({
            "action": request.action,
            "presentationId": progress.operation_id(),
            "showCursor": !request.system_pointer(),
            "systemPointer": request.system_pointer(),
            "fastFeedback": request.mode.is_fast(),
            "shortGlide": short_glide,
            "highlightStyle": request.highlight_style,
            "guideLabel": request.guide_label.map(|label| label.as_str()),
            "pointerAppearance": nexa_core::agent_pointer::browser_appearance(),
            "callId": request.call_id,
            "targetRef": expected.as_ref().map(|element| &element.element_ref),
            "endRef": expected_end.as_ref().map(|element| &element.element_ref),
            "point": point,
            "endPoint": end_point,
            "text": request.text,
            "value": request.value,
            "values": request.values,
            "checked": request.checked,
            "files": request.upload.map(|upload| &upload.files),
            "key": request.key,
            "button": request.button.unwrap_or("left"),
            "modifiers": request.modifiers,
            "scrollX": request.scroll_x,
            "scrollY": request.scroll_y,
            "userEpoch": observation.user_epoch,
            "domFingerprint": observation.dom_fingerprint,
            "interactionFingerprint": observation.interaction_fingerprint,
            "coordinateFingerprint": observation.coordinate_fingerprint,
            "coordinateOnly": coordinate_only,
            "observedPoint": observation.fast_pointer.is_some(),
            "expected": expected,
            "expectedEnd": expected_end,
        }))
        .map_err(|error| error.to_string())?;
        let preview_expression = format!(
            "(() => {{ const bridge = window.__NEXA_BROWSER_RUNTIME__; if (!bridge) throw new Error('Browser interaction runtime is unavailable'); return bridge.previewAction({action_input}); }})()"
        );
        progress.update(
            BrowserOperationPhase::Moving,
            serde_json::json!({
                "targetRef": request.target_ref,
                "endRef": request.end_ref,
                // The practice author can recognize the control without capturing form values.
                "controlLabel": expected.as_ref().filter(|e| {
                    e.input_type.as_deref() != Some("password") && matches!(e.role.as_str(), "button"|"checkbox"|"combobox"|"radio"|"tab"|"menuitem")
                }).map(|e| e.name.chars().take(80).collect::<String>()),
            }),
        );
        let preview = self.dispatch_agent_action(
            request.session_id,
            request.tab_id,
            request.observation_id,
            request.call_id,
            &preview_expression,
        )?;
        let feedback = preview.resolve().await?;
        // A visible WebView pointer glides even in Fast mode. Only skip
        // polling for this exact presentation if it arrived synchronously
        // (system pointer, reduced motion, hidden tab or no displacement).
        let short_feedback = request.mode.is_fast() || short_glide;
        let arrived = short_feedback
            && feedback["presentationId"].as_str() == Some(progress.operation_id())
            && feedback["status"] == "arrived"
            && feedback["durationMs"] == 0;
        let glide = short_feedback.then(|| feedback["durationMs"].as_u64().unwrap_or(0));
        let presentation_arrived = arrived || presentation.wait_for_arrival(glide).await;
        if !presentation_arrived {
            log::debug!(
                "Browser operation {} continuing without presentation after host revalidation",
                progress.operation_id()
            );
        }
        // Revalidate host ownership after the presentation wait. Page-side ACKs
        // only describe animation and never grant input authority.
        self.revalidate_agent_lease(
            request.session_id,
            request.tab_id,
            request.call_id,
            observation.lease_generation,
        )?;
        if request.action == "highlight" {
            if !presentation_arrived || request.delivery != BrowserInputDelivery::Webview {
                return Err(
                    "Could not display the guide in the selected tab. No input sent.".into(),
                );
            }
            let confirmation = self.dispatch_agent_action(
                request.session_id,
                request.tab_id,
                request.observation_id,
                request.call_id,
                &format!("window.__NEXA_BROWSER_RUNTIME__.confirmHighlight({action_input})"),
            )?;
            if confirmation.resolve().await? != serde_json::Value::Bool(true) {
                return Err("Could not confirm the guide. No input sent.".into());
            }
            let fresh = self
                .observe_with_options(
                    request.session_id,
                    request.tab_id,
                    request.call_id,
                    &observation.options,
                )
                .await?;
            progress.update(
                BrowserOperationPhase::ConditionMatched,
                serde_json::json!({
                    "observationId": fresh.observation_id, "inputSent": false,
                }),
            );
            return Ok(BrowserActOutcome {
                pointer_delivery: Some("overlay"),
                observation: fresh,
                effect_observed: false,
                interaction: request.commit_tracker.completed(false, request.action),
            });
        }
        #[cfg(windows)]
        if matches!(request.action, "move" | "hover") {
            let prepare_expression = format!(
                "(() => {{ const bridge = window.__NEXA_BROWSER_RUNTIME__; if (!bridge) throw new Error('Browser interaction runtime is unavailable'); return bridge.prepareNativePointer({action_input}); }})()"
            );
            progress.update(
                BrowserOperationPhase::Committing,
                serde_json::json!({
                    "targetRef": request.target_ref,
                }),
            );
            let preparation = self.dispatch_agent_action(
                request.session_id,
                request.tab_id,
                request.observation_id,
                request.call_id,
                &prepare_expression,
            )?;
            let prepared = preparation.resolve().await?;
            let target_bounds = prepared.get("bounds").cloned().ok_or_else(|| {
                "Browser pointer preparation returned no target bounds".to_string()
            })?;
            let target_bounds: BrowserElementBounds = serde_json::from_value(target_bounds)
                .map_err(|error| {
                    format!("Browser pointer preparation returned invalid bounds: {error}")
                })?;
            let mut verification_baseline =
                action_verification_baseline_from_preparation(&prepared, "pointer")?;
            verification_baseline.observation_options = observation.options.clone();
            verification_baseline.screenshot_hash = Some(
                self.capture_screenshot(request.session_id, request.tab_id)
                    .await?
                    .content_hash,
            );
            // Capturing the preparation baseline crosses the WebView boundary.
            // Reuse pointer preparation's target/context/hit checks before
            // sending a hover to the previously prepared coordinates.
            let revalidate_expression = format!(
                "window.__NEXA_BROWSER_RUNTIME__.prepareNativePointer({action_input}, {prepared})"
            );
            self.dispatch_agent_action(
                request.session_id,
                request.tab_id,
                request.observation_id,
                request.call_id,
                &revalidate_expression,
            )?
            .resolve()
            .await?;
            self.require_visible_focused_host_window()?;
            let pointer_delivery = {
                self.revalidate_agent_lease(
                    request.session_id,
                    request.tab_id,
                    request.call_id,
                    observation.lease_generation,
                )?;
                let webview = self.webview(request.session_id, request.tab_id)?;
                let point = (
                    target_bounds.x + target_bounds.width / 2.,
                    target_bounds.y + target_bounds.height / 2.,
                );
                let pointer = super::system_pointer::SystemPointer::for_action(
                    &webview,
                    observation.pointer_focus,
                    &observation.viewport,
                    &prepared,
                    request.delivery,
                )
                .await?;
                if let Some(mut pointer) = pointer {
                    if !request.modifiers.is_empty() {
                        return Err(
                            "Modified system hover is unavailable. No pointer movement was sent."
                                .into(),
                        );
                    }
                    pointer
                        .approach(
                            point,
                            request.mode,
                            || {
                                self.revalidate_agent_lease(
                                    request.session_id,
                                    request.tab_id,
                                    request.call_id,
                                    observation.lease_generation,
                                )
                            },
                            || request.commit_tracker.mark_committed(),
                        )
                        .await?;
                    "system_pointer"
                } else {
                    let point = cdp_point(&target_bounds, &prepared["systemViewport"]);
                    super::webview_host::dispatch_webview_pointer_move(
                        &webview,
                        point.0,
                        point.1,
                        request.modifiers,
                        || {
                            self.revalidate_agent_lease(
                                request.session_id,
                                request.tab_id,
                                request.call_id,
                                observation.lease_generation,
                            )?;
                            observation.pointer_focus.check_delivery(request.delivery)?;
                            request.commit_tracker.mark_committed();
                            Ok(())
                        },
                    )
                    .await?;
                    "webview_input"
                }
            };
            request.commit_tracker.confirm_input_sent();
            let effect_observed = self
                .settle_after_agent_action(
                    request.session_id,
                    request.tab_id,
                    request.call_id,
                    &verification_baseline,
                    request.mode,
                    None,
                )
                .await?;
            let fresh_observation = self
                .observe_with_options(
                    request.session_id,
                    request.tab_id,
                    request.call_id,
                    &observation.options,
                )
                .await?;
            let effect_observed =
                verification_baseline.observed_change(effect_observed, &fresh_observation);
            progress.update(
                if matches!(request.action, "set_checked" | "select" | "upload_files") {
                    BrowserOperationPhase::ConditionMatched
                } else if effect_observed {
                    BrowserOperationPhase::ObservedChanged
                } else {
                    BrowserOperationPhase::ObservedUnchanged
                },
                serde_json::json!({
                    "effectObserved": effect_observed,
                    "observationId": fresh_observation.observation_id,
                }),
            );
            return Ok(BrowserActOutcome {
                pointer_delivery: Some(pointer_delivery),
                observation: fresh_observation,
                effect_observed,
                interaction: request
                    .commit_tracker
                    .completed(effect_observed, request.action),
            });
        }
        let mut navigation_permit_guard = None;
        if let Some((target, form_navigation)) = navigation_approval.as_ref() {
            self.approve_agent_action_url(
                request.session_id,
                request.tab_id,
                request.observation_id,
                request.call_id,
                target,
                *form_navigation,
            )?;
            navigation_permit_guard = Some(AgentNavigationPermitGuard {
                state: self.clone(),
                session_id: request.session_id.to_string(),
                tab_id: request.tab_id.to_string(),
                url: target.clone(),
                form_navigation: *form_navigation,
            });
        }
        let expression = format!(
            "(() => {{ const bridge = window.__NEXA_BROWSER_RUNTIME__; if (!bridge) throw new Error('Browser interaction runtime is unavailable'); return bridge.act({action_input}); }})()"
        );
        progress.update(
            BrowserOperationPhase::Committing,
            serde_json::json!({
                "targetRef": request.target_ref,
                "endRef": request.end_ref,
            }),
        );
        #[cfg(windows)]
        if matches!(
            request.action,
            "click"
                | "double_click"
                | "drag"
                | "scroll"
                | "type"
                | "press"
                | "set_checked"
                | "upload_files"
        ) {
            let verification_baseline = match self
                .commit_trusted_webview_action(
                    request,
                    &observation,
                    expected.as_ref(),
                    &action_input,
                    &request.commit_tracker,
                )
                .await
            {
                Ok(verification_baseline) => verification_baseline,
                Err(error) => {
                    if let Some((target, form_navigation)) = navigation_approval.as_ref() {
                        self.revoke_agent_action_url(
                            request.session_id,
                            request.tab_id,
                            target,
                            *form_navigation,
                        );
                    }
                    return Err(error);
                }
            };
            let pointer_delivery = verification_baseline.pointer_delivery;
            let effect_observed = self
                .settle_after_agent_action(
                    request.session_id,
                    request.tab_id,
                    request.call_id,
                    &verification_baseline,
                    request.mode,
                    check_form.then(|| progress.operation_id()),
                )
                .await?;
            let fresh_observation = self
                .observe_with_options(
                    request.session_id,
                    request.tab_id,
                    request.call_id,
                    &observation.options,
                )
                .await?;
            verify_requested_form_state(request, &fresh_observation)?;
            let effect_observed =
                verification_baseline.observed_change(effect_observed, &fresh_observation);
            drop(navigation_permit_guard);
            progress.update(
                if matches!(request.action, "set_checked" | "select" | "upload_files") {
                    BrowserOperationPhase::ConditionMatched
                } else if effect_observed {
                    BrowserOperationPhase::ObservedChanged
                } else {
                    BrowserOperationPhase::ObservedUnchanged
                },
                serde_json::json!({
                    "effectObserved": effect_observed,
                    "observationId": fresh_observation.observation_id,
                }),
            );
            return Ok(BrowserActOutcome {
                pointer_delivery,
                observation: fresh_observation,
                effect_observed,
                interaction: request
                    .commit_tracker
                    .completed(effect_observed, request.action),
            });
        }
        self.require_visible_focused_host_window()?;
        request.commit_tracker.mark_committed();
        let pending = match self.dispatch_agent_action(
            request.session_id,
            request.tab_id,
            request.observation_id,
            request.call_id,
            &expression,
        ) {
            Ok(pending) => pending,
            Err(error) => {
                if let Some((target, form_navigation)) = navigation_approval.as_ref() {
                    self.revoke_agent_action_url(
                        request.session_id,
                        request.tab_id,
                        target,
                        *form_navigation,
                    );
                }
                return Err(error);
            }
        };
        match pending.resolve().await {
            Ok(result) => {
                let input_sent = result
                    .get("inputSent")
                    .and_then(serde_json::Value::as_bool)
                    .ok_or(
                        "Browser action returned no input delivery receipt; effect is uncertain",
                    )?;
                if input_sent {
                    request.commit_tracker.confirm_input_sent();
                }
            }
            Err(error) => {
                if let Some((target, form_navigation)) = navigation_approval.as_ref() {
                    self.revoke_agent_action_url(
                        request.session_id,
                        request.tab_id,
                        target,
                        *form_navigation,
                    );
                }
                return Err(error);
            }
        }
        let effect_observed = self
            .settle_after_agent_action(
                request.session_id,
                request.tab_id,
                request.call_id,
                &observation.verification_baseline(),
                request.mode,
                check_form.then(|| progress.operation_id()),
            )
            .await?;
        let fresh_observation = self
            .observe_with_options(
                request.session_id,
                request.tab_id,
                request.call_id,
                &observation.options,
            )
            .await?;
        verify_requested_form_state(request, &fresh_observation)?;
        let effect_observed = observation
            .verification_baseline()
            .observed_change(effect_observed, &fresh_observation);
        drop(navigation_permit_guard);
        progress.update(
            if matches!(request.action, "set_checked" | "select" | "upload_files") {
                BrowserOperationPhase::ConditionMatched
            } else if effect_observed {
                BrowserOperationPhase::ObservedChanged
            } else {
                BrowserOperationPhase::ObservedUnchanged
            },
            serde_json::json!({
                "effectObserved": effect_observed,
                "observationId": fresh_observation.observation_id,
            }),
        );
        Ok(BrowserActOutcome {
            pointer_delivery: matches!(
                request.action,
                "move" | "hover" | "click" | "double_click" | "drag" | "scroll"
            )
            .then_some("webview_dom"),
            observation: fresh_observation,
            effect_observed,
            interaction: request
                .commit_tracker
                .completed(effect_observed, request.action),
        })
    }

    #[cfg(windows)]
    async fn commit_trusted_webview_action(
        &self,
        request: &BrowserActRequest<'_>,
        observation: &StoredObservation,
        expected: Option<&BrowserElement>,
        action_input: &str,
        commit_tracker: &BrowserActCommitTracker,
    ) -> Result<ActionVerificationBaseline, String> {
        let input_action = if request.action == "set_checked" {
            "click"
        } else {
            request.action
        };
        let (preparation_method, preparation_label) = match input_action {
            "click" | "double_click" | "scroll" => ("prepareNativePointer", "pointer"),
            "drag" => ("prepareTrustedDrag", "drag"),
            "type" => ("prepareTrustedText", "text"),
            "press" => ("prepareTrustedKey", "key"),
            "upload_files" => ("prepareTrustedUpload", "upload"),
            action => return Err(format!("Unsupported trusted browser action '{action}'")),
        };
        let budget = trusted_action_budget(input_action, expected, request.key)?;
        let prepare_expression = format!(
            "(() => {{ const bridge = window.__NEXA_BROWSER_RUNTIME__; if (!bridge) throw new Error('Browser interaction runtime is unavailable'); return bridge.{preparation_method}({action_input}); }})()"
        );
        self.require_visible_focused_host_window()?;
        let preparation = self.dispatch_agent_action(
            request.session_id,
            request.tab_id,
            request.observation_id,
            request.call_id,
            &prepare_expression,
        )?;
        let prepared = preparation.resolve().await.map_err(|error| {
            format!("Trusted browser {preparation_label} preparation failed: {error}")
        })?;
        let mut verification_baseline =
            action_verification_baseline_from_preparation(&prepared, preparation_label)?;
        verification_baseline.observation_options = observation.options.clone();
        if request.action == "set_checked"
            && prepared
                .get("stateMatched")
                .and_then(serde_json::Value::as_bool)
                == Some(true)
        {
            verification_baseline.screenshot_hash = Some(observation.screenshot_hash.clone());
            return Ok(verification_baseline);
        }
        // Preparation may focus or scroll the page. Capture its visual baseline
        // before input so those effects are not attributed to the action, while
        // canvas/WebGL updates remain observable in the final screenshot.
        verification_baseline.screenshot_hash = Some(
            self.capture_screenshot(request.session_id, request.tab_id)
                .await?
                .content_hash,
        );
        let pointer_bounds = if matches!(input_action, "click" | "double_click" | "drag" | "scroll")
        {
            Some(
                serde_json::from_value::<BrowserElementBounds>(
                    prepared.get("bounds").cloned().ok_or_else(|| {
                        "Trusted browser pointer preparation returned no target bounds".to_string()
                    })?,
                )
                .map_err(|error| {
                    format!("Trusted browser pointer preparation returned invalid bounds: {error}")
                })?,
            )
        } else {
            if input_action != "upload_files"
                && prepared.get("focused").and_then(serde_json::Value::as_bool) != Some(true)
            {
                return Err(format!(
                    "Trusted browser {preparation_label} preparation could not focus the target"
                ));
            }
            None
        };
        let end_bounds = if input_action == "drag" {
            Some(
                serde_json::from_value::<BrowserElementBounds>(
                    prepared
                        .get("endBounds")
                        .cloned()
                        .ok_or("Missing drag destination bounds")?,
                )
                .map_err(|error| format!("Invalid drag destination bounds: {error}"))?,
            )
        } else {
            None
        };
        let mut system_pointer = if let Some(bounds) = pointer_bounds.as_ref() {
            let webview = self.webview(request.session_id, request.tab_id)?;
            let mut pointer = super::system_pointer::SystemPointer::for_action(
                &webview,
                observation.pointer_focus,
                &observation.viewport,
                &prepared,
                request.delivery,
            )
            .await?;
            if let Some(pointer) = &mut pointer {
                pointer
                    .approach(
                        (bounds.x + bounds.width / 2., bounds.y + bounds.height / 2.),
                        request.mode,
                        || {
                            self.revalidate_agent_lease(
                                request.session_id,
                                request.tab_id,
                                request.call_id,
                                observation.lease_generation,
                            )
                        },
                        || {},
                    )
                    .await?;
                // Hovering can reveal another element or displace the observed target.
                let recheck = if input_action == "drag" {
                    prepare_expression.clone()
                } else {
                    format!(
                        "window.__NEXA_BROWSER_RUNTIME__.prepareNativePointer({action_input},{prepared})"
                    )
                };
                let live = self
                    .dispatch_agent_action(
                        request.session_id,
                        request.tab_id,
                        request.observation_id,
                        request.call_id,
                        &recheck,
                    )?
                    .resolve()
                    .await?;
                for field in [
                    "bounds",
                    "targetRef",
                    "targetContext",
                    "endRef",
                    "endBounds",
                    "endContext",
                    "systemViewport",
                ] {
                    if live.get(field) != prepared.get(field) {
                        return Err("Browser pointer target changed after moving the system cursor. Observe again.".into());
                    }
                }
            }
            pointer
        } else {
            None
        };
        verification_baseline.pointer_delivery = pointer_bounds.as_ref().map(|_| {
            if system_pointer.is_some() {
                "system_pointer"
            } else {
                "webview_input"
            }
        });
        let expected_input = match input_action {
            "click" | "double_click" => {
                let bounds = pointer_bounds
                    .as_ref()
                    .expect("pointer actions always parse prepared target bounds");
                TrustedInputMatch::Pointer {
                    x: bounds.x + bounds.width / 2.0,
                    y: bounds.y + bounds.height / 2.0,
                    button: request.button.unwrap_or("left").to_string(),
                }
            }
            "drag" => {
                let bounds = pointer_bounds.as_ref().expect("parsed pointer bounds");
                let end = end_bounds.as_ref().expect("parsed drag destination");
                TrustedInputMatch::Drag {
                    x: bounds.x + bounds.width / 2.0,
                    y: bounds.y + bounds.height / 2.0,
                    end_x: end.x + end.width / 2.0,
                    end_y: end.y + end.height / 2.0,
                    end_ref: prepared["endRef"]
                        .as_str()
                        .ok_or("Missing drag destination reference")?
                        .to_string(),
                    end_context: prepared["endContext"]
                        .as_str()
                        .ok_or("Missing drag destination context")?
                        .to_string(),
                }
            }
            "scroll" => {
                let bounds = pointer_bounds.as_ref().expect("parsed pointer bounds");
                TrustedInputMatch::Wheel {
                    x: bounds.x + bounds.width / 2.0,
                    y: bounds.y + bounds.height / 2.0,
                    delta_x: request.scroll_x,
                    delta_y: request.scroll_y,
                }
            }
            "type" => TrustedInputMatch::Text {
                data: request.text.unwrap_or_default().to_string(),
            },
            "upload_files" => TrustedInputMatch::Files {
                files: request
                    .upload
                    .ok_or("Missing prepared upload")?
                    .files
                    .clone(),
            },
            "press" => trusted_key_input_match(
                request
                    .key
                    .expect("trusted action budget validates a press key"),
                request.modifiers,
            )?,
            _ => unreachable!("trusted action kind was validated before preparation"),
        };

        let expected_input = if system_pointer.is_some() {
            expected_input.with_system_modifiers(request.modifiers)?
        } else {
            expected_input
        };
        self.require_visible_focused_host_window()?;

        // Validate the exact claimed observation, surface and lease immediately
        // before arming. The returned guard is cloned out of the runtime lock so
        // no synchronous mutex is held across a WebView await.
        let trusted_guard = self
            .trusted_input_guard_for_action(
                request.session_id,
                request.tab_id,
                request.observation_id,
                request.call_id,
                observation.lease_generation,
            )
            .await?;
        let armed_guard = trusted_guard
            .with_pointer_focus(observation.pointer_focus, request.delivery)
            .arm(
                budget,
                expected_input,
                prepared
                    .get("targetRef")
                    .and_then(serde_json::Value::as_str)
                    .ok_or_else(|| {
                        "Trusted input preparation omitted its target reference".to_string()
                    })?,
                prepared
                    .get("targetContext")
                    .and_then(serde_json::Value::as_str)
                    .ok_or_else(|| {
                        "Trusted input preparation omitted its target context".to_string()
                    })?,
            )
            .await
            .map_err(|error| {
                format!(
                    "Trusted browser input could not be armed; no input was dispatched: {error}"
                )
            })?;

        self.require_visible_focused_host_window()?;

        // Arming itself crosses the WebView boundary. Re-run the complete fence
        // before dispatch so a hide, resize, tab switch, takeover or navigation
        // that won that race cancels the action without a synthetic fallback.
        if let Err(fence_error) = self
            .trusted_input_guard_for_action(
                request.session_id,
                request.tab_id,
                request.observation_id,
                request.call_id,
                observation.lease_generation,
            )
            .await
        {
            let disarm_result = armed_guard.disarm().await;
            return Err(match disarm_result {
                Ok(()) => format!(
                    "Trusted browser input was cancelled before dispatch because its state changed: {fence_error}"
                ),
                Err(disarm_error) => format!(
                    "Trusted browser input was cancelled before dispatch, but disarm failed and control state is uncertain: {fence_error}; {disarm_error}"
                ),
            });
        }

        let dispatch_result = match (input_action, system_pointer.as_mut()) {
            ("click" | "double_click" | "drag", Some(pointer)) => {
                let start = pointer_bounds.as_ref().expect("validated pointer bounds");
                let start = (start.x + start.width / 2., start.y + start.height / 2.);
                let end = end_bounds
                    .as_ref()
                    .map(|b| (b.x + b.width / 2., b.y + b.height / 2.));
                pointer
                    .gesture(
                        &armed_guard,
                        &url::Url::parse(&observation.url).map_err(|e| e.to_string())?,
                        input_action,
                        request.button.unwrap_or("left"),
                        request.modifiers,
                        start,
                        end,
                        || {
                            self.revalidate_agent_lease(
                                request.session_id,
                                request.tab_id,
                                request.call_id,
                                observation.lease_generation,
                            )
                        },
                    )
                    .await
            }
            ("drag", None) => {
                let start = pointer_bounds.as_ref().expect("parsed pointer bounds");
                let end = end_bounds.as_ref().expect("parsed drag destination");
                super::webview_host::dispatch_trusted_drag(
                    &armed_guard,
                    cdp_point(start, &prepared["systemViewport"]),
                    cdp_point(end, &prepared["systemViewport"]),
                    request.modifiers,
                )
                .await
            }
            ("scroll", Some(pointer)) => {
                let bounds = pointer_bounds.as_ref().expect("parsed pointer bounds");
                let center = (bounds.x + bounds.width / 2., bounds.y + bounds.height / 2.);
                armed_guard
                    .check_system_target(&prepared["systemViewport"], false)
                    .await?;
                self.revalidate_agent_lease(
                    request.session_id,
                    request.tab_id,
                    request.call_id,
                    observation.lease_generation,
                )?;
                pointer.wheel(
                    center,
                    request.scroll_x,
                    request.scroll_y,
                    request.modifiers,
                )?;
                armed_guard
                    .await_system_wheel(&prepared["systemViewport"], request.modifiers)
                    .await
            }
            ("scroll", None) => {
                let bounds = pointer_bounds.as_ref().expect("parsed pointer bounds");
                let (x, y) = cdp_point(bounds, &prepared["systemViewport"]);
                super::webview_host::dispatch_trusted_wheel(
                    &armed_guard,
                    x,
                    y,
                    request.scroll_x,
                    request.scroll_y,
                    request.modifiers,
                )
                .await
            }
            ("click" | "double_click", None) => {
                let bounds = pointer_bounds
                    .as_ref()
                    .expect("pointer actions always parse prepared target bounds");
                let (x, y) = cdp_point(bounds, &prepared["systemViewport"]);
                dispatch_trusted_pointer_click(
                    &armed_guard,
                    x,
                    y,
                    request.button.unwrap_or("left"),
                    request.modifiers,
                    if request.action == "double_click" {
                        2
                    } else {
                        1
                    },
                )
                .await
            }
            ("type", _) => {
                insert_trusted_text(&armed_guard, request.text.unwrap_or_default()).await
            }
            ("upload_files", _) => {
                super::webview_host::set_trusted_files(
                    &armed_guard,
                    request.target_ref.ok_or("Upload requires targetRef")?,
                    prepared
                        .get("targetContext")
                        .and_then(serde_json::Value::as_str)
                        .ok_or("Missing upload context")?,
                    request.upload.ok_or("Missing prepared upload")?,
                )
                .await
            }
            ("press", _) => {
                dispatch_trusted_key(
                    &armed_guard,
                    request
                        .key
                        .expect("trusted action budget validates a press key"),
                    request.modifiers,
                )
                .await
            }
            _ => unreachable!("trusted action kind was validated before preparation"),
        };
        if dispatch_result.is_ok() {
            commit_tracker.confirm_input_sent();
        }
        let disarm_result = armed_guard.disarm().await;
        match (dispatch_result, disarm_result) {
            (Ok(()), Ok(())) => Ok(verification_baseline),
            (Err(dispatch_error), Ok(())) => Err(format!(
                "Trusted browser {} dispatch failed at its commit boundary; effect is uncertain and a fresh observation is required: {dispatch_error}",
                request.action
            )),
            (Ok(()), Err(disarm_error)) => Err(format!(
                "Trusted browser {} was dispatched, but disarm failed; effect and control state are uncertain and a fresh observation is required: {disarm_error}",
                request.action
            )),
            (Err(dispatch_error), Err(disarm_error)) => Err(format!(
                "Trusted browser {} dispatch and disarm both failed; effect and control state are uncertain and a fresh observation is required: {dispatch_error}; {disarm_error}",
                request.action
            )),
        }
    }

    async fn settle_after_agent_action(
        &self,
        session_id: &str,
        tab_id: &str,
        call_id: &str,
        before: &ActionVerificationBaseline,
        mode: nexa_core::app_settings::ComputerUseMode,
        form_id: Option<&str>,
    ) -> Result<bool, String> {
        const SETTLE_LIMIT: Duration = Duration::from_millis(1_500);
        let started = Instant::now();
        let deadline = started + SETTLE_LIMIT;
        let mut effect_observed = false;
        let mut last_signature = None;
        let mut stable_since = started;
        let mut form_candidate = form_id.is_some();
        let observe_expression = format!(
            "window.__NEXA_BROWSER_RUNTIME__?.probeAction({}, {})",
            serde_json::to_string(&before.observation_options).map_err(|error| error.to_string())?,
            serde_json::to_string(&form_id).map_err(|error| error.to_string())?
        );
        loop {
            let _ = self.agent_lease_generation(session_id, tab_id, call_id)?;
            let (webview, loading) = {
                let runtime = self
                    .inner
                    .lock()
                    .map_err(|_| "Browser runtime is unavailable".to_string())?;
                let session = runtime
                    .sessions
                    .get(session_id)
                    .ok_or_else(|| format!("Unknown browser session '{session_id}'"))?;
                let tab = require_agent_tab_surface(session, tab_id)?;
                (tab.webview.clone(), tab.loading)
            };
            let now = Instant::now();
            let mut matched = false;
            if loading {
                form_candidate = false;
                effect_observed = true;
                last_signature = None;
                stable_since = now;
            } else if let Ok(snapshot) =
                eval_json(&webview, &observe_expression)
                    .await
                    .and_then(|value| {
                        serde_json::from_value::<ActionVerificationBaseline>(value).map_err(
                            |error| format!("Could not decode browser settle state: {error}"),
                        )
                    })
            {
                // A form match only advances the next full observation. The
                // same final screenshot and verify_requested_form_state decide
                // the outcome, including when the requested state was a no-op.
                form_candidate &=
                    snapshot.url == before.url && snapshot.user_epoch == before.user_epoch;
                matched = form_candidate && snapshot.form_matched;
                let signature = (
                    snapshot.url.clone(),
                    snapshot.dom_fingerprint.clone(),
                    snapshot.user_epoch,
                    matched,
                );
                if last_signature.as_ref() != Some(&signature) {
                    stable_since = Instant::now();
                    last_signature = Some(signature);
                }
                effect_observed |= action_snapshot_changed(
                    &before.url,
                    &before.dom_fingerprint,
                    before.user_epoch,
                    &snapshot.url,
                    &snapshot.dom_fingerprint,
                    snapshot.user_epoch,
                );
            } else {
                // Loss of the page bridge during navigation is not stability.
                last_signature = None;
                form_candidate = false;
            }
            let next_probe = settle::probe_delay(
                mode.is_fast(),
                matched,
                effect_observed,
                started.elapsed(),
                last_signature.as_ref().map(|_| stable_since.elapsed()),
            );
            let remaining = deadline.saturating_duration_since(Instant::now());
            if next_probe.is_zero() || remaining.is_zero() {
                return Ok(effect_observed);
            }
            tokio::time::sleep(next_probe.min(remaining)).await;
        }
    }

    pub(super) fn download_gate(
        &self,
        session_id: &str,
        tab_id: &str,
    ) -> Result<Arc<super::downloads::DownloadGate>, String> {
        let runtime = self
            .inner
            .lock()
            .map_err(|_| "Browser runtime is unavailable")?;
        let session = runtime
            .sessions
            .get(session_id)
            .ok_or("Unknown browser session")?;
        // File checks and ticket preparation happen after releasing this lock.
        Ok(Arc::clone(
            &require_agent_tab_surface(session, tab_id)?.downloads,
        ))
    }

    pub(super) fn arm_dialogs(
        &self,
        session_id: &str,
        tab_id: &str,
        responses: &[super::dialogs::DialogResponse],
    ) -> Result<super::dialogs::DialogAction, String> {
        let runtime = self
            .inner
            .lock()
            .map_err(|_| "Browser runtime is unavailable")?;
        let session = runtime
            .sessions
            .get(session_id)
            .ok_or("Unknown browser session")?;
        let tab = require_agent_tab_surface(session, tab_id)?;
        tab.dialogs.arm(&tab.url, responses)
    }

    pub fn action_risk(&self, args: &serde_json::Value) -> BrowserActionRisk {
        if args.get("downloadTo").is_some() || args.get("guideLabel").is_some() {
            return BrowserActionRisk::Consequential;
        }
        if args
            .get("dialogResponses")
            .and_then(serde_json::Value::as_array)
            .is_some_and(|values| !values.is_empty())
        {
            return BrowserActionRisk::Consequential;
        }
        let action = args
            .get("action")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default();
        let target_ref = args.get("targetRef").and_then(serde_json::Value::as_str);
        let element = args
            .get("sessionId")
            .and_then(serde_json::Value::as_str)
            .zip(
                args.get("observationId")
                    .and_then(serde_json::Value::as_str),
            )
            .and_then(|(session_id, observation_id)| {
                self.inner.lock().ok().and_then(|runtime| {
                    runtime
                        .sessions
                        .get(session_id)
                        .and_then(|session| session.observations.get(observation_id))
                        .and_then(|observation| {
                            target_ref.and_then(|target_ref| {
                                observation
                                    .elements
                                    .iter()
                                    .find(|element| element.element_ref == target_ref)
                                    .cloned()
                            })
                        })
                })
            });
        classify_agent_action(
            action,
            element.as_ref().map(|element| element.role.as_str()),
            element.as_ref().map(|element| element.name.as_str()),
            element.as_ref().and_then(|element| element.href.as_deref()),
            element
                .as_ref()
                .and_then(|element| element.input_type.as_deref()),
        )
    }

    pub async fn reload_as_agent(
        &self,
        session_id: &str,
        tab_id: &str,
        call_id: &str,
        commit_tracker: &BrowserActCommitTracker,
    ) -> Result<(), String> {
        let current_url = self
            .webview(session_id, tab_id)?
            .url()
            .map_err(|error| format!("Could not read browser address: {error}"))?;
        let (current_url, lease_generation) = {
            let runtime = self
                .inner
                .lock()
                .map_err(|_| "Browser runtime is unavailable".to_string())?;
            let session = runtime
                .sessions
                .get(session_id)
                .ok_or_else(|| format!("Unknown browser session '{session_id}'"))?;
            if !matches!(
                session.control_lease.owner(),
                BrowserControlOwner::Agent { call_id: owner_call_id } if owner_call_id == call_id
            ) {
                return Err("Browser control changed before the Agent could reload".to_string());
            }
            require_agent_tab_surface(session, tab_id)?;
            (current_url, session.control_lease.generation())
        };
        self.prepare_agent_network_access(session_id, tab_id, &current_url)
            .await?;
        let session_id = session_id.to_owned();
        let tab_id = tab_id.to_owned();
        let call_id = call_id.to_owned();
        let commit_tracker = commit_tracker.clone();
        self.on_ui_commit(move |state| {
            let session_id = session_id.as_str();
            let tab_id = tab_id.as_str();
            let call_id = call_id.as_str();
            let commit_tracker = &commit_tracker;
            let runtime = state
                .inner
                .lock()
                .map_err(|_| "Browser runtime is unavailable".to_string())?;
            let session = runtime
                .sessions
                .get(session_id)
                .ok_or_else(|| format!("Unknown browser session '{session_id}'"))?;
            if session.control_lease.generation() != lease_generation
                || !matches!(
                    session.control_lease.owner(),
                    BrowserControlOwner::Agent { call_id: owner_call_id } if owner_call_id == call_id
                )
            {
                return Err("Browser control changed before the Agent could reload".to_string());
            }
            let tab = require_agent_tab_surface(session, tab_id)?;
            let approval = current_url.to_string();
            let approvals = tab.approved_agent_urls.clone();
            let webview = tab.webview.clone();
            drop(runtime);
            with_agent_navigation_approval(&approvals, approval, || {
                dispatch_browser_navigation(Some(commit_tracker), || {
                    webview.reload().map_err(|error| error.to_string())
                })
        })
        }).await
    }

    fn close_tab(&self, session_id: &str, tab_id: &str) -> Result<BrowserSessionInfo, String> {
        self.close_tab_checked(session_id, tab_id, None, None)
    }

    /// The UI may be unmounted or on another conversation by the time the
    /// native close returns. Own final-tab cleanup here and reserve the
    /// empty session under the same lock that admits new tabs.
    pub async fn close_user_tab(
        &self,
        session_id: &str,
        tab_id: &str,
    ) -> Result<Option<BrowserSessionInfo>, String> {
        self.acquire_control(session_id, BrowserControlOwner::User)?;
        let next = self.close_tab(session_id, tab_id)?;
        let retained = if next.tabs.is_empty() {
            // A popup or Agent tab may still fail its native setup, especially
            // after the user took control. Decide ownership after it settles.
            let Some(slots) = self.opening_slots(session_id)? else {
                return Ok(None);
            };
            let _drained = slots
                .acquire_many_owned(MAX_BROWSER_TABS_PER_SESSION as u32)
                .await
                .map_err(|_| "Browser session closed")?;
            let mut runtime = self
                .inner
                .lock()
                .map_err(|_| "Browser runtime is unavailable")?;
            let Some(session) = runtime.sessions.get_mut(session_id) else {
                return Ok(None);
            };
            if session.phase != BrowserSessionPhase::Active {
                return Ok(None);
            }
            if session.tabs.is_empty() {
                session.phase = BrowserSessionPhase::Closing;
                None
            } else {
                Some(session_info(session))
            }
        } else {
            Some(next)
        };
        if retained.is_none() {
            self.finish_session_close(session_id, None, None).await?;
        } else {
            #[cfg(windows)]
            self.wait_for_profile_releases(session_id).await?;
        }
        Ok(retained)
    }

    pub(super) fn opening_slots(&self, session_id: &str) -> Result<Option<Arc<Semaphore>>, String> {
        Ok(self
            .inner
            .lock()
            .map_err(|_| "Browser runtime is unavailable")?
            .sessions
            .get(session_id)
            .map(|session| session.opening_slots.clone()))
    }

    pub fn close_tab_as_agent(
        &self,
        session_id: &str,
        tab_id: &str,
        call_id: &str,
        commit_tracker: &BrowserActCommitTracker,
    ) -> Result<BrowserSessionInfo, String> {
        self.close_tab_checked(session_id, tab_id, Some(call_id), Some(commit_tracker))
    }

    fn close_tab_checked(
        &self,
        session_id: &str,
        tab_id: &str,
        agent_call_id: Option<&str>,
        commit_tracker: Option<&BrowserActCommitTracker>,
    ) -> Result<BrowserSessionInfo, String> {
        let session_id = session_id.to_owned();
        let tab_id = tab_id.to_owned();
        let agent_call_id = agent_call_id.map(str::to_owned);
        let commit_tracker = commit_tracker.cloned();
        self.on_ui_sync(move |state| {
            state.close_tab_on_ui(
                &session_id,
                &tab_id,
                agent_call_id.as_deref(),
                commit_tracker.as_ref(),
            )
        })
    }

    fn close_tab_on_ui(
        &self,
        session_id: &str,
        tab_id: &str,
        agent_call_id: Option<&str>,
        commit_tracker: Option<&BrowserActCommitTracker>,
    ) -> Result<BrowserSessionInfo, String> {
        let view = {
            let runtime = self
                .inner
                .lock()
                .map_err(|_| "Browser runtime is unavailable")?;
            let session = runtime
                .sessions
                .get(session_id)
                .ok_or("Browser session closed")?;
            if agent_call_id.is_some_and(|call_id| {
                !matches!(session.control_lease.owner(), BrowserControlOwner::Agent { call_id: owner } if owner == call_id)
            }) { return Err("Browser control changed before the Agent could close the tab".into()); }
            let tab = session
                .tabs
                .get(tab_id)
                .ok_or_else(|| format!("Unknown browser tab '{tab_id}'"))?;
            tab.downloads.cancel();
            tab.webview.clone()
        };
        #[cfg(windows)]
        let process = super::webview_host::profile_process(&view);
        dispatch_terminal_browser_mutation(commit_tracker, || {
            view.close()
                .map_err(|error| format!("Could not close browser tab: {error}"))
        })?;
        let (tab, show, info) = {
            let mut runtime = self
                .inner
                .lock()
                .map_err(|_| "Browser runtime is unavailable")?;
            let session = runtime
                .sessions
                .get_mut(session_id)
                .ok_or("Browser session closed")?;
            let tab = session
                .tabs
                .remove(tab_id)
                .ok_or("Browser tab already closed")?;
            #[cfg(windows)]
            let tab = {
                let mut tab = tab;
                session.track_release(ProfileRelease::start(process, tab._preview_profile.take()));
                tab
            };
            let mut show = None;
            if session.active_tab_id.as_deref() == Some(tab_id) {
                session.active_tab_id = session.tabs.keys().next().cloned();
                if session.workspace_visible {
                    show = session
                        .active_tab_id
                        .as_ref()
                        .and_then(|id| session.tabs.get(id))
                        .map(|tab| tab.webview.clone());
                }
            }
            session
                .observations
                .retain(|_, observation| observation.tab_id != tab_id);
            (tab, show, session_info(session))
        };
        tab.network_proxy.shutdown();
        if let Ok(mut previews) = self.html_previews.lock() {
            super::local_html::release_preview_tab(&mut previews, tab_id);
        }
        if let Some(bridge) = self
            .app
            .try_state::<crate::preview_tool::PreviewBridgeState>()
        {
            bridge.forget_closed_tab(session_id, tab_id);
        }
        self.emit(
            "tabClosed",
            serde_json::json!({ "sessionId": session_id, "tabId": tab_id }),
        );
        if let Some(view) = show {
            view.show()
                .map_err(|error| format!("Could not show the next browser tab: {error}"))?;
        }
        Ok(info)
    }

    pub async fn close_session(&self, session_id: &str) -> Result<(), String> {
        self.close_session_checked(session_id, None).await
    }

    pub async fn close_session_as_agent(
        &self,
        session_id: &str,
        call_id: &str,
        commit_tracker: &BrowserActCommitTracker,
    ) -> Result<(), String> {
        self.close_session_checked(session_id, Some((call_id, commit_tracker)))
            .await
    }

    async fn close_session_checked(
        &self,
        session_id: &str,
        agent_context: Option<(&str, &BrowserActCommitTracker)>,
    ) -> Result<(), String> {
        let call_id = agent_context.map(|context| context.0);
        let tracker = agent_context.map(|context| context.1);
        let id = session_id.to_owned();
        let owner = call_id.map(str::to_owned);
        let commit = tracker.cloned();
        // A user can press X while a popup is still installing native handlers.
        // Drain those operations without polling or holding the UI thread. An
        // agent still needs a fresh observation if the tab inventory changes.
        let drained = if call_id.is_none() {
            let Some(slots) = self.opening_slots(session_id)? else {
                return Ok(());
            };
            Some(
                tokio::time::timeout(
                    Duration::from_secs(10),
                    slots.acquire_many_owned(MAX_BROWSER_TABS_PER_SESSION as u32),
                )
                .await
                .map_err(|_| "A browser tab is still opening; retry close")?
                .map_err(|_| "Browser session closed")?,
            )
        } else {
            None
        };
        self.on_ui_sync(move |state| {
            state.begin_session_close(&id, owner.as_deref(), commit.as_ref(), drained)
        })?;
        loop {
            let id = session_id.to_owned();
            let owner = call_id.map(str::to_owned);
            let commit = tracker.cloned();
            let closed_tab = self.on_ui_sync(move |state| {
                let (target, clear_data) = {
                    let runtime = state.inner.lock().map_err(|_| "Browser runtime is unavailable")?;
                    let session = runtime.sessions.get(&id).ok_or("Browser session closed")?;
                    if owner.as_deref().is_some_and(|call_id| {
                        !matches!(session.control_lease.owner(), BrowserControlOwner::Agent { call_id: current } if current == call_id)
                    }) { return Err("Browser control changed before temporary browser data could be cleared".into()); }
                    let ids = session.tabs.keys().cloned().collect::<Vec<_>>();
                    let target = next_active_tab_for_terminal_close(session.active_tab_id.as_deref(), &ids)?;
                    let clear = target.as_ref().and_then(|id| session.tabs.get(id)).filter(|_| session.temporary_profile)
                        .map(|tab| tab.webview.clone());
                    (target, clear)
                };
                let Some(tab_id) = target else { return Ok(false); };
                if let Some(view) = clear_data {
                    dispatch_terminal_browser_mutation(commit.as_ref(), || {
                        view.clear_all_browsing_data().map_err(|error| format!("Could not clear temporary browser data before closing: {error}"))
                    })?;
                }
                state.close_tab_on_ui(&id, &tab_id, owner.as_deref(), commit.as_ref())?;
                Ok(true)
            })?;
            if !closed_tab {
                break;
            }
        }
        self.finish_session_close(session_id, call_id, tracker)
            .await
    }

    #[cfg(windows)]
    async fn wait_for_profile_releases(&self, session_id: &str) -> Result<(), String> {
        let releases = self
            .inner
            .lock()
            .map_err(|_| "Browser runtime is unavailable")?
            .sessions
            .get(session_id)
            .map(|session| session.profile_releases.clone())
            .unwrap_or_default();
        for release in releases {
            release.wait().await?;
        }
        Ok(())
    }

    async fn finish_session_close(
        &self,
        session_id: &str,
        call_id: Option<&str>,
        tracker: Option<&BrowserActCommitTracker>,
    ) -> Result<(), String> {
        // A tab-close event may already have been emitted by the other X.
        // All closers wait for the same profile owners, outside the runtime
        // mutex and the UI thread. A session in Closing cannot admit new tabs.
        #[cfg(windows)]
        if let Err(error) = self.wait_for_profile_releases(session_id).await {
            let mut runtime = self
                .inner
                .lock()
                .map_err(|_| "Browser runtime is unavailable")?;
            if let Some(session) = runtime.sessions.get_mut(session_id) {
                session.phase = BrowserSessionPhase::CleanupPending;
            }
            return Err(error);
        }
        let state = self.clone();
        let id = session_id.to_owned();
        let owner = call_id.map(str::to_owned);
        let commit = tracker.cloned();
        tauri::async_runtime::spawn_blocking(move || {
            state.finalize_empty_session_close(&id, owner.as_deref(), commit.as_ref())
        })
        .await
        .map_err(|error| error.to_string())?
    }

    fn begin_session_close(
        &self,
        session_id: &str,
        agent_call_id: Option<&str>,
        commit_tracker: Option<&BrowserActCommitTracker>,
        drained: Option<OwnedSemaphorePermit>,
    ) -> Result<(), String> {
        let mut runtime = self
            .inner
            .lock()
            .map_err(|_| "Browser runtime is unavailable".to_string())?;
        let session = runtime
            .sessions
            .get_mut(session_id)
            .ok_or_else(|| format!("Unknown browser session '{session_id}'"))?;
        if agent_call_id.is_some_and(|call_id| {
            !matches!(
                session.control_lease.owner(),
                BrowserControlOwner::Agent { call_id: owner_call_id } if owner_call_id == call_id
            )
        }) {
            return Err(
                "Browser control changed before the Agent could close the session".to_string(),
            );
        }
        let opening_tabs = if drained.is_some() {
            0
        } else {
            session.opening_tabs()
        };
        session.phase = session.phase.begin_close(opening_tabs)?;
        #[cfg(windows)]
        for release in &mut session.profile_releases {
            release.retry_failed();
        }
        drop(drained);
        if let Some(commit_tracker) = commit_tracker {
            commit_tracker.mark_committed();
        }
        Ok(())
    }

    fn finalize_empty_session_close(
        &self,
        session_id: &str,
        agent_call_id: Option<&str>,
        commit_tracker: Option<&BrowserActCommitTracker>,
    ) -> Result<(), String> {
        let mut runtime = self
            .inner
            .lock()
            .map_err(|_| "Browser runtime is unavailable".to_string())?;
        let session = runtime
            .sessions
            .get(session_id)
            .ok_or_else(|| format!("Unknown browser session '{session_id}'"))?;
        if agent_call_id.is_some_and(|call_id| {
            !matches!(
                session.control_lease.owner(),
                BrowserControlOwner::Agent { call_id: owner_call_id } if owner_call_id == call_id
            )
        }) {
            return Err(
                "Browser control changed before the session close could be finalized".to_string(),
            );
        }
        if !session.tabs.is_empty() {
            return Err(
                "Browser tabs changed while the session was closing; inspect the remaining tabs before retrying"
                    .to_string(),
            );
        }
        if session.opening_tabs() != 0 {
            return Err(
                "A browser tab began opening while the session was closing; retry after it finishes"
                    .to_string(),
            );
        }
        if session.phase != BrowserSessionPhase::Closing {
            return Err(
                "Browser session close lost its terminal state before cleanup; retry close_session"
                    .to_string(),
            );
        }
        let temporary_profile = session.temporary_profile;
        let closed_conversation_id = session.conversation_id.clone();
        let profile_id = session.profile_id.clone();
        session.surface_gate.close();
        if temporary_profile {
            runtime
                .sessions
                .get_mut(session_id)
                .expect("validated empty browser session must remain registered")
                .phase = BrowserSessionPhase::CleanupPending;
            let profile_dir =
                validated_temporary_profile_dir(self.profile_root.as_path(), profile_id.as_str())?;
            // CleanupPending rejects new tabs while filesystem cleanup runs.
            // Other sessions and the workspace UI can continue using the runtime.
            drop(runtime);
            dispatch_terminal_browser_mutation(commit_tracker, || {
                match std::fs::remove_dir_all(&profile_dir) {
                    Ok(()) => Ok(()),
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
                    Err(error) => Err(format!(
                        "Temporary browser profile cleanup failed for '{}': {error}; the empty session remains available for retry",
                        profile_dir.display()
                    )),
                }
            })?;
            runtime = self
                .inner
                .lock()
                .map_err(|_| "Browser runtime is unavailable".to_string())?;
            let Some(session) = runtime.sessions.get(session_id) else {
                // A concurrent close already finalized the same empty session.
                return Ok(());
            };
            if !session.tabs.is_empty()
                || session.opening_tabs() != 0
                || session.profile_id != profile_id
                || session.phase.accepts_new_tabs()
            {
                return Err("Browser session changed while profile cleanup was in progress".into());
            }
        }
        if let Some(commit_tracker) = commit_tracker {
            commit_tracker.mark_committed();
        }
        runtime
            .sessions
            .remove(session_id)
            .expect("validated empty browser session must remain registered until commit");
        drop(runtime);
        if let Ok(mut previews) = self.html_previews.lock() {
            previews.retain(|_, server| {
                Some(&server.preview.conversation_id) != closed_conversation_id.as_ref()
                    || server.has_tabs()
            });
        }
        self.emit(
            "sessionClosed",
            serde_json::json!({ "sessionId": session_id }),
        );
        Ok(())
    }

    pub async fn close_all_sessions(&self) {
        if let Ok(mut previews) = self.html_previews.lock() {
            previews.clear();
        }
        let session_ids = self
            .inner
            .lock()
            .map(|runtime| runtime.sessions.keys().cloned().collect::<Vec<_>>())
            .unwrap_or_default();
        futures::future::join_all(session_ids.iter().map(|id| self.close_session(id))).await;
    }

    fn dispatch_agent_action(
        &self,
        session_id: &str,
        tab_id: &str,
        observation_id: &str,
        call_id: &str,
        expression: &str,
    ) -> Result<PendingEvalJson, String> {
        let session_id = session_id.to_owned();
        let tab_id = tab_id.to_owned();
        let observation_id = observation_id.to_owned();
        let call_id = call_id.to_owned();
        let expression = expression.to_owned();
        self.on_ui_sync(move |state| {
            state.dispatch_agent_action_on_ui(
                &session_id,
                &tab_id,
                &observation_id,
                &call_id,
                &expression,
            )
        })
    }

    fn dispatch_agent_action_on_ui(
        &self,
        session_id: &str,
        tab_id: &str,
        observation_id: &str,
        call_id: &str,
        expression: &str,
    ) -> Result<PendingEvalJson, String> {
        let runtime = self
            .inner
            .lock()
            .map_err(|_| "Browser runtime is unavailable".to_string())?;
        let session = runtime
            .sessions
            .get(session_id)
            .ok_or_else(|| format!("Unknown browser session '{session_id}'"))?;
        let tab = require_agent_tab_surface(session, tab_id)?;
        if !matches!(
            session.control_lease.owner(),
            BrowserControlOwner::Agent { call_id: owner_call_id } if owner_call_id == call_id
        ) {
            return Err("stale observation: browser control owner changed".to_string());
        }
        let observation = session
            .observations
            .get(observation_id)
            .ok_or_else(|| "stale observation: observe the tab again".to_string())?;
        if observation.tab_id != tab_id
            || observation.lease_generation != session.control_lease.generation()
        {
            return Err("stale observation: browser state or control owner changed".to_string());
        }
        #[cfg(windows)]
        observation
            .pointer_focus
            .check_delivery(observation.delivery)?;
        let view = tab.webview.clone();
        drop(runtime);
        dispatch_eval_json(&view, expression)
    }

    #[cfg(windows)]
    async fn trusted_input_guard_for_action(
        &self,
        session_id: &str,
        tab_id: &str,
        observation_id: &str,
        call_id: &str,
        lease_generation: u64,
    ) -> Result<BrowserTrustedInputGuard, String> {
        let (session_id, tab_id, observation_id, call_id) = (
            session_id.to_string(),
            tab_id.to_string(),
            observation_id.to_string(),
            call_id.to_string(),
        );
        self.on_ui_commit(move |state| {
            state.trusted_input_guard_on_ui(
                &session_id,
                &tab_id,
                &observation_id,
                &call_id,
                lease_generation,
            )
        })
        .await
    }

    fn trusted_input_guard_on_ui(
        &self,
        session_id: &str,
        tab_id: &str,
        observation_id: &str,
        call_id: &str,
        lease_generation: u64,
    ) -> Result<BrowserTrustedInputGuard, String> {
        let runtime = self
            .inner
            .lock()
            .map_err(|_| "Browser runtime is unavailable".to_string())?;
        let session = runtime
            .sessions
            .get(session_id)
            .ok_or_else(|| format!("Unknown browser session '{session_id}'"))?;
        let tab = require_agent_tab_surface(session, tab_id)?;
        if session.control_lease.generation() != lease_generation
            || !matches!(
                session.control_lease.owner(),
                BrowserControlOwner::Agent { call_id: owner_call_id } if owner_call_id == call_id
            )
        {
            return Err(
                "Trusted browser input was cancelled because control or the active tab changed"
                    .to_string(),
            );
        }
        let observation = session
            .observations
            .get(observation_id)
            .filter(|observation| {
                observation.claimed_for_action
                    && observation.created_at.elapsed() <= Duration::from_secs(120)
                    && observation.tab_id == tab_id
                    && observation.lease_generation == lease_generation
            })
            .ok_or_else(|| {
                "Trusted browser input lost its exact claimed observation".to_string()
            })?;
        let expected_url = observation.url.clone();
        let guard = tab.trusted_input_guard.clone();
        let view = tab.webview.clone();
        drop(runtime);
        let current_url = view
            .url()
            .map_err(|error| format!("Could not read browser address: {error}"))?;
        if current_url.as_str() != expected_url {
            return Err(
                "Trusted browser input was cancelled because the observed page changed".to_string(),
            );
        }
        Ok(guard)
    }

    fn agent_lease_generation(
        &self,
        session_id: &str,
        tab_id: &str,
        call_id: &str,
    ) -> Result<u64, String> {
        let runtime = self
            .inner
            .lock()
            .map_err(|_| "Browser runtime is unavailable".to_string())?;
        let session = runtime
            .sessions
            .get(session_id)
            .ok_or_else(|| format!("Unknown browser session '{session_id}'"))?;
        require_agent_tab_surface(session, tab_id)?;
        if !matches!(
            session.control_lease.owner(),
            BrowserControlOwner::Agent { call_id: owner_call_id } if owner_call_id == call_id
        ) {
            return Err("Browser control changed before the Agent operation began".to_string());
        }
        Ok(session.control_lease.generation())
    }

    fn revalidate_agent_lease(
        &self,
        session_id: &str,
        tab_id: &str,
        call_id: &str,
        lease_generation: u64,
    ) -> Result<(), String> {
        let current_generation = self.agent_lease_generation(session_id, tab_id, call_id)?;
        if current_generation != lease_generation {
            return Err("Browser control changed during the Agent operation".to_string());
        }
        Ok(())
    }

    fn approve_agent_action_url(
        &self,
        session_id: &str,
        tab_id: &str,
        observation_id: &str,
        call_id: &str,
        url: &Url,
        form_navigation: bool,
    ) -> Result<(), String> {
        let runtime = self
            .inner
            .lock()
            .map_err(|_| "Browser runtime is unavailable".to_string())?;
        let session = runtime
            .sessions
            .get(session_id)
            .ok_or_else(|| format!("Unknown browser session '{session_id}'"))?;
        let tab = require_agent_tab_surface(session, tab_id)?;
        if !matches!(
            session.control_lease.owner(),
            BrowserControlOwner::Agent { call_id: owner_call_id } if owner_call_id == call_id
        ) {
            return Err("stale observation: browser control owner changed".to_string());
        }
        let observation = session
            .observations
            .get(observation_id)
            .ok_or_else(|| "stale observation: observe the tab again".to_string())?;
        if observation.tab_id != tab_id
            || observation.lease_generation != session.control_lease.generation()
        {
            return Err("stale observation: browser state or control owner changed".to_string());
        }
        let approval = if form_navigation {
            form_navigation_approval_key(url)
        } else {
            url.to_string()
        };
        tab.approved_agent_urls
            .lock()
            .map_err(|_| "Browser navigation policy is unavailable".to_string())?
            .insert(approval);
        Ok(())
    }

    fn revoke_agent_action_url(
        &self,
        session_id: &str,
        tab_id: &str,
        url: &Url,
        form_navigation: bool,
    ) {
        let approval = if form_navigation {
            form_navigation_approval_key(url)
        } else {
            url.to_string()
        };
        if let Ok(runtime) = self.inner.lock() {
            if let Some(tab) = runtime
                .sessions
                .get(session_id)
                .and_then(|session| session.tabs.get(tab_id))
            {
                if let Ok(mut approved) = tab.approved_agent_urls.lock() {
                    approved.remove(&approval);
                }
            }
        }
    }

    #[cfg(all(windows, test))]
    pub(super) async fn verify_fixture_cursor(
        &self,
        session: &str,
        tab: &str,
        viewport: &serde_json::Value,
        point: (f64, f64),
    ) -> Result<(), String> {
        let webview = self.webview(session, tab)?;
        super::system_pointer::SystemPointer::for_action(
            &webview,
            super::system_pointer::ObservedPointerFocus::observe(&webview),
            viewport,
            &serde_json::json!({"systemViewport":viewport}),
            BrowserInputDelivery::Foreground,
        )
        .await?
        .ok_or("The isolated fixture lost foreground ownership.")?
        .verify_cursor(point)
    }

    fn webview(&self, session_id: &str, tab_id: &str) -> Result<Webview, String> {
        self.inner
            .lock()
            .map_err(|_| "Browser runtime is unavailable".to_string())?
            .sessions
            .get(session_id)
            .and_then(|session| session.tabs.get(tab_id))
            .map(|tab| tab.webview.clone())
            .ok_or_else(|| format!("Unknown browser tab '{tab_id}'"))
    }

    fn capture_context(
        &self,
        session_id: &str,
        tab_id: &str,
    ) -> Result<(BrowserCapturePlan, BrowserSurfaceFlight), String> {
        let (bounds, surface_flight) = {
            let runtime = self
                .inner
                .lock()
                .map_err(|_| "Browser runtime is unavailable".to_string())?;
            let session = runtime
                .sessions
                .get(session_id)
                .ok_or_else(|| format!("Unknown browser session '{session_id}'"))?;
            let tab = require_agent_tab_surface(session, tab_id)?;
            let surface_flight = session.surface_gate.try_acquire()?;
            (tab.bounds, surface_flight)
        };
        let scale_factor = self
            .app
            .get_window("main")
            .ok_or_else(|| "Main application window is unavailable".to_string())?
            .scale_factor()
            .map_err(|error| format!("Could not read main window scale: {error}"))?;
        let plan = BrowserCapturePlan::new(bounds, scale_factor)?;
        Ok((plan, surface_flight))
    }

    pub fn app(&self) -> &AppHandle {
        &self.app
    }

    fn conversation_creation_lock(
        &self,
        conversation_id: &str,
    ) -> Result<Arc<AsyncMutex<()>>, String> {
        let mut locks = self
            .creation_locks
            .lock()
            .map_err(|_| "Browser session creation coordinator is unavailable".to_string())?;
        locks.retain(|_, lock| lock.strong_count() > 0);
        if let Some(lock) = locks.get(conversation_id).and_then(Weak::upgrade) {
            return Ok(lock);
        }
        let lock = Arc::new(AsyncMutex::new(()));
        locks.insert(conversation_id.to_string(), Arc::downgrade(&lock));
        Ok(lock)
    }
}

pub(super) fn accept_visibility_revision(current: &mut u64, incoming: u64) -> Result<(), String> {
    if incoming <= *current {
        return Err(format!(
            "Stale Browser Workspace visibility revision {incoming}; current revision is {current}"
        ));
    }
    *current = incoming;
    Ok(())
}

pub(super) fn next_visibility_request_revision(
    current_revision: u64,
    outstanding_request: Option<u64>,
) -> u64 {
    outstanding_request
        .filter(|revision| *revision > current_revision)
        .unwrap_or_else(|| current_revision.saturating_add(1))
}

pub(super) fn visibility_request_is_satisfied(
    outstanding_request: Option<u64>,
    visible: bool,
    incoming_revision: u64,
) -> bool {
    visible && outstanding_request.is_some_and(|required| incoming_revision >= required)
}

fn action_verification_baseline_from_preparation(
    prepared: &serde_json::Value,
    preparation_label: &str,
) -> Result<ActionVerificationBaseline, String> {
    serde_json::from_value(
        prepared
            .get("verificationBaseline")
            .cloned()
            .ok_or_else(|| {
                format!("Browser {preparation_label} preparation returned no verification baseline")
            })?,
    )
    .map_err(|error| {
        format!("Browser {preparation_label} preparation returned an invalid baseline: {error}")
    })
}

pub(super) fn action_snapshot_changed(
    before_url: &str,
    before_dom_fingerprint: &str,
    before_user_epoch: u64,
    after_url: &str,
    after_dom_fingerprint: &str,
    after_user_epoch: u64,
) -> bool {
    before_url != after_url
        || before_dom_fingerprint != after_dom_fingerprint
        || before_user_epoch != after_user_epoch
}

pub(super) fn trusted_action_budget(
    action: &str,
    target: Option<&BrowserElement>,
    key: Option<&str>,
) -> Result<TrustedInputEventBudget, String> {
    let target = target
        .ok_or_else(|| format!("Trusted browser {action} requires an observation-scoped target"))?;
    match action {
        "drag" => TrustedInputEventBudget::pointer_click(1, 0),
        "scroll" => Ok(TrustedInputEventBudget::wheel()),
        "click" | "double_click" => {
            let click_count = if action == "double_click" { 2 } else { 1 };
            let expected_input_events = u8::from(
                target.tag.eq_ignore_ascii_case("input")
                    && target.input_type.as_deref().is_some_and(|input_type| {
                        input_type.eq_ignore_ascii_case("checkbox")
                            || input_type.eq_ignore_ascii_case("radio")
                    }),
            ) * click_count;
            TrustedInputEventBudget::pointer_click(click_count, expected_input_events)
        }
        "type" | "upload_files" => Ok(TrustedInputEventBudget::text_insert()),
        "press" => {
            let key = key.ok_or_else(|| "Trusted browser press requires a key".to_string())?;
            if !matches!(
                key,
                "Enter"
                    | "Tab"
                    | "Escape"
                    | "Esc"
                    | " "
                    | "Space"
                    | "Spacebar"
                    | "ArrowLeft"
                    | "ArrowUp"
                    | "ArrowRight"
                    | "ArrowDown"
                    | "Home"
                    | "End"
                    | "PageUp"
                    | "PageDown"
                    | "Backspace"
                    | "Delete"
            ) && !(key.len() == 1 && key.as_bytes()[0].is_ascii_alphabetic())
            {
                return Err(format!("Unsupported trusted browser key '{key}'"));
            }
            let tag = target.tag.as_str();
            let input_type = target.input_type.as_deref().unwrap_or_default();
            let is_checkable = tag.eq_ignore_ascii_case("input")
                && (input_type.eq_ignore_ascii_case("checkbox")
                    || input_type.eq_ignore_ascii_case("radio"));
            let is_editable_input = tag.eq_ignore_ascii_case("input")
                && !matches!(
                    input_type.to_ascii_lowercase().as_str(),
                    "button"
                        | "checkbox"
                        | "color"
                        | "file"
                        | "hidden"
                        | "image"
                        | "radio"
                        | "range"
                        | "reset"
                        | "submit"
                );
            let is_editable = is_editable_input
                || tag.eq_ignore_ascii_case("textarea")
                || matches!(target.role.as_str(), "textbox" | "searchbox");
            let is_select =
                tag.eq_ignore_ascii_case("select") || target.role.eq_ignore_ascii_case("combobox");
            let is_value_stepper = tag.eq_ignore_ascii_case("input")
                && matches!(input_type.to_ascii_lowercase().as_str(), "number" | "range");
            let expected_input_events = u8::from(
                (matches!(key, " " | "Space" | "Spacebar") && (is_checkable || is_editable))
                    || (matches!(key, "ArrowUp" | "ArrowDown") && (is_select || is_value_stepper))
                    || (matches!(key, "Home" | "End") && is_value_stepper)
                    || (matches!(key, "Backspace" | "Delete") && is_editable)
                    || (key.len() == 1 && key.as_bytes()[0].is_ascii_alphabetic() && is_editable)
                    || (key == "Enter"
                        && (tag.eq_ignore_ascii_case("textarea")
                            || (!tag.eq_ignore_ascii_case("input")
                                && target.role.eq_ignore_ascii_case("textbox")))),
            );
            TrustedInputEventBudget::key_press(expected_input_events)
        }
        _ => Err(format!("Unsupported trusted browser action '{action}'")),
    }
}

pub(super) fn agent_tab_surface_is_valid(
    workspace_visible: bool,
    active: bool,
    bounds: BrowserBounds,
) -> bool {
    workspace_visible && active && bounds.width >= 64.0 && bounds.height >= 64.0
}

pub(super) fn browser_tab_open_allowed(
    existing_tabs: usize,
    opening_tabs: usize,
    initializing: bool,
    workspace_visible: bool,
) -> bool {
    let below_limit = existing_tabs.saturating_add(opening_tabs) < MAX_BROWSER_TABS_PER_SESSION;
    let initial_tab = initializing && existing_tabs == 0 && opening_tabs == 0;
    below_limit && (workspace_visible || initial_tab)
}

pub(super) fn next_active_tab_for_terminal_close(
    active_tab_id: Option<&str>,
    tab_ids: &[String],
) -> Result<Option<String>, String> {
    if tab_ids.is_empty() {
        return if active_tab_id.is_none() {
            Ok(None)
        } else {
            Err("Browser session retained an active tab id after all tabs were closed".to_string())
        };
    }
    let active_tab_id = active_tab_id
        .ok_or_else(|| "Browser session has tabs but no active tab to close safely".to_string())?;
    if !tab_ids.iter().any(|tab_id| tab_id == active_tab_id) {
        return Err("Browser session active tab is not registered".to_string());
    }
    Ok(Some(active_tab_id.to_string()))
}

pub(super) fn validated_temporary_profile_dir(
    profile_root: &Path,
    profile_id: &str,
) -> Result<PathBuf, String> {
    if !profile_root.is_absolute() {
        return Err("Browser profile root must be absolute".to_string());
    }
    let mut components = Path::new(profile_id).components();
    let Some(Component::Normal(profile_name)) = components.next() else {
        return Err("Temporary browser profile id is not a safe path segment".to_string());
    };
    if components.next().is_some() {
        return Err("Temporary browser profile id must be one safe path segment".to_string());
    }
    let profile_dir = profile_root.join(profile_name);
    if profile_dir == profile_root || !profile_dir.starts_with(profile_root) {
        return Err("Temporary browser profile escaped its configured root".to_string());
    }
    Ok(profile_dir)
}

fn require_agent_tab_surface<'a>(
    session: &'a BrowserSession,
    tab_id: &str,
) -> Result<&'a BrowserTab, String> {
    let tab = session
        .tabs
        .get(tab_id)
        .ok_or_else(|| format!("Unknown browser tab '{tab_id}'"))?;
    if !agent_tab_surface_is_valid(
        session.workspace_visible,
        session.active_tab_id.as_deref() == Some(tab_id),
        tab.bounds,
    ) {
        return Err(
            "Browser Workspace must be visible with the target tab active and valid bounds"
                .to_string(),
        );
    }
    Ok(tab)
}

fn invalidate_for_user_takeover(webviews: &[Webview]) {
    for webview in webviews {
        let _ = webview.eval("window.__NEXA_BROWSER_RUNTIME__?.invalidateForUserTakeover()");
    }
}

#[derive(Debug, Clone, Copy, serde::Deserialize, serde::Serialize)]
pub struct BrowserViewportPoint {
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, Copy, Default, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BrowserCoordinateSpace {
    #[default]
    ViewportCssPixels,
    CapturedImagePixels,
    #[serde(rename = "normalized_0_1")]
    Unit,
    #[serde(rename = "normalized_0_1000")]
    Thousand,
}

impl BrowserCoordinateSpace {
    pub(super) fn project(
        self,
        point: BrowserViewportPoint,
        viewport: &serde_json::Value,
        size: (u32, u32),
    ) -> Result<BrowserViewportPoint, String> {
        let scale = viewport["visualScale"].as_f64().unwrap_or(1.);
        let axis = |value: f64, pixels: u32, extent: &str, offset: &str| {
            let css = viewport[extent].as_f64().unwrap_or_default();
            let origin = viewport[offset].as_f64().unwrap_or_default();
            if !value.is_finite() || value < 0. || css <= 0. || scale <= 0. || pixels == 0 {
                return Err("Invalid observed browser coordinates or image dimensions");
            }
            let ratio = match self {
                Self::ViewportCssPixels if value < css => return Ok(value),
                Self::CapturedImagePixels if value < f64::from(pixels) => value / f64::from(pixels),
                Self::Unit if value <= 1. => value,
                Self::Thousand if value <= 1000. => value / 1000.,
                _ => return Err("Browser point is outside the selected coordinate space"),
            };
            // A normalized endpoint of one refers to the last visible sample.
            let fraction = if ratio == 1. {
                1. - 1. / f64::from(pixels)
            } else {
                ratio
            };
            let projected = origin + fraction * css / scale;
            (0.0..css)
                .contains(&projected)
                .then_some(projected)
                .ok_or("Browser image point is outside the observed viewport")
        };
        Ok(BrowserViewportPoint {
            x: axis(point.x, size.0, "width", "visualOffsetX")?,
            y: axis(point.y, size.1, "height", "visualOffsetY")?,
        })
    }
}

pub(super) const FOREGROUND_REQUIRED: &str = "Browser control paused. Restore the Nexa window and return to it before observing the tab again.";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BrowserInputDelivery {
    #[default]
    #[serde(alias = "auto")]
    Webview,
    Foreground,
    Background,
}

pub struct BrowserActRequest<'a> {
    pub mode: nexa_core::app_settings::ComputerUseMode,
    pub allow_short_feedback: bool,
    pub highlight_style: Option<&'a str>,
    pub guide_label: Option<&'a nexa_core::tools::computer_use_tool::GuideLabel>,
    pub coordinate_space: BrowserCoordinateSpace,
    pub turn_id: Option<&'a str>,
    pub delivery: BrowserInputDelivery,
    pub call_id: &'a str,
    pub session_id: &'a str,
    pub tab_id: &'a str,
    pub observation_id: &'a str,
    pub action: &'a str,
    pub target_ref: Option<&'a str>,
    pub end_ref: Option<&'a str>,
    pub point: Option<BrowserViewportPoint>,
    pub end_point: Option<BrowserViewportPoint>,
    pub text: Option<&'a str>,
    pub value: Option<&'a str>,
    pub values: Option<&'a [String]>,
    pub checked: Option<bool>,
    pub(super) upload: Option<&'a super::file_upload::PreparedUpload>,
    pub key: Option<&'a str>,
    pub button: Option<&'a str>,
    pub modifiers: &'a [String],
    pub scroll_x: i64,
    pub scroll_y: i64,
    pub commit_tracker: BrowserActCommitTracker,
}

impl BrowserActRequest<'_> {
    fn system_pointer(&self) -> bool {
        cfg!(windows) && self.delivery == BrowserInputDelivery::Foreground
    }
}

fn verify_requested_form_state(
    request: &BrowserActRequest<'_>,
    observation: &CoreBrowserObservation,
) -> Result<(), String> {
    if request.action == "upload_files" {
        let upload = request.upload.ok_or("Missing prepared upload")?;
        let actual = observation
            .elements
            .iter()
            .find(|element| Some(element.element_ref.as_str()) == request.target_ref);
        if actual.is_some_and(|element| {
            element.file_count == Some(upload.files.len())
                && element.files.as_ref() == Some(&upload.files)
        }) {
            return Ok(());
        }
        return Err("The selected files were not confirmed in the refreshed input. Inspect the page before retrying; it may already have uploaded or cleared the selection.".into());
    }
    if request.action == "select" {
        let mut desired = request.values.map(<[String]>::to_vec).unwrap_or_else(|| {
            request
                .value
                .map(|value| vec![value.to_string()])
                .unwrap_or_default()
        });
        let actual = observation
            .elements
            .iter()
            .find(|element| Some(element.element_ref.as_str()) == request.target_ref)
            .and_then(|element| element.selected_values.clone());
        if let Some(mut actual) = actual {
            desired.sort();
            actual.sort();
            if actual == desired {
                return Ok(());
            }
        }
        return Err("The requested select values were not observed after the action. Capture again before retrying; the page may have changed or rejected the selection.".into());
    }
    if request.action != "set_checked" {
        return Ok(());
    }
    let state = observation
        .elements
        .iter()
        .find(|element| Some(element.element_ref.as_str()) == request.target_ref)
        .and_then(|element| element.checked.as_ref())
        .and_then(serde_json::Value::as_bool);
    if state.is_some() && state == request.checked {
        return Ok(());
    }
    Err("The requested checked state was not observed after the action. Capture again before deciding whether to retry; the page may have changed or rejected the action.".into())
}

pub(super) fn browser_host_window_allows_agent_action(
    visible: bool,
    minimized: bool,
    focused: bool,
) -> bool {
    // Visible Windows tabs can be observed without focus. Input separately
    // checks the requested delivery and the focus captured by that observation.
    visible && !minimized && (cfg!(windows) || focused)
}

fn safe_identifier(input: &str) -> String {
    input
        .chars()
        .filter(|character| character.is_ascii_alphanumeric() || matches!(character, '-' | '_'))
        .take(80)
        .collect()
}

pub(super) fn browser_history_target_expression(direction: BrowserHistoryDirection) -> String {
    format!(
        "(() => {{ const api = window.navigation; if (!api || typeof api.entries !== 'function' || typeof api.traverseTo !== 'function' || !api.currentEntry) return null; const targetIndex = api.currentEntry.index + ({}); const target = api.entries().find((entry) => entry.index === targetIndex); return target && typeof target.url === 'string' && typeof target.key === 'string' ? {{ key: target.key, url: target.url }} : null; }})()",
        direction.offset()
    )
}

pub(super) fn with_agent_navigation_approval(
    approved_urls: &Mutex<HashSet<String>>,
    approval: String,
    navigate: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    approved_urls
        .lock()
        .map_err(|_| "Browser navigation policy is unavailable".to_string())?
        .insert(approval.clone());
    if let Err(error) = navigate() {
        if let Ok(mut approved) = approved_urls.lock() {
            approved.remove(&approval);
        }
        return Err(error);
    }
    Ok(())
}

pub(super) fn dispatch_browser_navigation<T>(
    commit_tracker: Option<&BrowserActCommitTracker>,
    navigate: impl FnOnce() -> Result<T, String>,
) -> Result<T, String> {
    let result = navigate();
    if result.is_ok() {
        if let Some(commit_tracker) = commit_tracker {
            commit_tracker.mark_committed();
        }
    }
    result
}

pub(super) fn dispatch_terminal_browser_mutation<T>(
    commit_tracker: Option<&BrowserActCommitTracker>,
    mutate: impl FnOnce() -> Result<T, String>,
) -> Result<T, String> {
    if let Some(commit_tracker) = commit_tracker {
        commit_tracker.mark_committed();
    }
    mutate()
}

fn tab_info(session: &BrowserSession, tab: &BrowserTab) -> BrowserTabInfo {
    BrowserTabInfo {
        id: tab.id.clone(),
        session_id: session.id.clone(),
        url: tab.url.clone(),
        title: tab.title.clone(),
        active: session.active_tab_id.as_deref() == Some(tab.id.as_str()),
        loading: tab.loading,
        status: tab.status.clone(),
    }
}

fn session_info(session: &BrowserSession) -> BrowserSessionInfo {
    let mut tabs: Vec<_> = session
        .tabs
        .values()
        .map(|tab| tab_info(session, tab))
        .collect();
    tabs.sort_by(|left, right| left.id.cmp(&right.id));
    BrowserSessionInfo {
        id: session.id.clone(),
        conversation_id: session.conversation_id.clone(),
        profile_id: session.profile_id.clone(),
        active_tab_id: session.active_tab_id.clone(),
        tabs,
        control_owner: session.control_lease.owner().clone(),
        workspace_visible: session.workspace_visible,
        cleanup_pending: session.phase == BrowserSessionPhase::CleanupPending,
        visibility_revision: session.visibility_revision,
        visibility_requested: session.visibility_requested,
        visibility_request_revision: session.visibility_request_revision,
    }
}
