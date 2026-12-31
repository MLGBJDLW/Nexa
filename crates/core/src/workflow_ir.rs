//! Versioned workflow intermediate representation for deterministic orchestration.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::intelligence::{AgentTaskPlan, DelegationMode, EvidenceMode, PlanStepStatus};
use crate::quality_profile::{OrchestrationProfile, ResolvedOrchestrationProfile};
use crate::tool_visibility_policy::{
    BrowserTerminalClosureRequirement, DesktopObservationRequirement,
};

pub const WORKFLOW_IR_VERSION: u8 = 1;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum WorkflowNodeStatus {
    Pending,
    Running,
    Succeeded,
    Failed,
    Blocked,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum WorkflowIsolation {
    SharedReadOnly,
    ParentOwnedWrite,
    IsolatedPatchWorkspace,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ModelRoutingClass {
    Fast,
    Strong,
    IndependentReviewer,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum VerificationGateKind {
    EvidenceSufficiency,
    CitationIntegrity,
    Tests,
    Lint,
    Typecheck,
    Build,
    WriteIsolation,
    IndependentReview,
    BrowserVisualObservation,
    BrowserSessionObservation,
    BrowserTerminalClosure,
    DesktopOverview,
    DesktopObservation,
    DesktopTerminalClosure,
}

impl VerificationGateKind {
    fn depends_on_workspace_source(&self) -> bool {
        matches!(
            self,
            Self::Tests
                | Self::Lint
                | Self::Typecheck
                | Self::Build
                | Self::IndependentReview
                | Self::WriteIsolation
                | Self::BrowserVisualObservation
                | Self::BrowserSessionObservation
        )
    }

    fn is_interaction_observation(&self) -> bool {
        matches!(
            self,
            Self::BrowserVisualObservation
                | Self::BrowserSessionObservation
                | Self::BrowserTerminalClosure
                | Self::DesktopOverview
                | Self::DesktopObservation
                | Self::DesktopTerminalClosure
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct VerificationGate {
    pub id: String,
    pub kind: VerificationGateKind,
    pub required: bool,
    pub passed: Option<bool>,
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowRetryPolicy {
    pub max_attempts: u8,
    pub retry_affected_nodes_only: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowArtifactContract {
    pub required_sections: Vec<String>,
    pub structured: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowDeliverable {
    pub claims: Vec<String>,
    pub evidence: Vec<String>,
    pub files_touched: Vec<String>,
    pub tests: Vec<String>,
    pub uncertainties: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum WorkflowNodeOrigin {
    #[default]
    TaskPlan,
    RuntimeReconnaissance,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum WorkflowNodeRequirement {
    #[default]
    Required,
    Advisory,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowNode {
    #[serde(default)]
    pub origin: WorkflowNodeOrigin,
    #[serde(default)]
    pub requirement: WorkflowNodeRequirement,
    pub id: String,
    pub phase: String,
    pub title: String,
    pub dependencies: Vec<String>,
    pub parallel_group: Option<String>,
    pub model_policy: ModelRoutingClass,
    pub allowed_tools: Vec<String>,
    pub isolation: WorkflowIsolation,
    pub write_scope: Vec<String>,
    pub retry_policy: WorkflowRetryPolicy,
    pub artifact_contract: WorkflowArtifactContract,
    pub status: WorkflowNodeStatus,
    pub attempts: u8,
    pub deliverable: Option<WorkflowDeliverable>,
}

impl WorkflowNode {
    fn dependency_settled(&self) -> bool {
        self.status == WorkflowNodeStatus::Succeeded
            || (self.origin == WorkflowNodeOrigin::RuntimeReconnaissance
                && self.requirement == WorkflowNodeRequirement::Advisory
                && self.isolation == WorkflowIsolation::SharedReadOnly
                && self.status == WorkflowNodeStatus::Failed)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowEvidenceEntry {
    pub claim: String,
    pub status: String,
    pub source_ids: Vec<String>,
    pub node_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowCheckpoint {
    pub revision: u32,
    pub completed_node_ids: Vec<String>,
    pub active_node_ids: Vec<String>,
    pub failed_node_ids: Vec<String>,
    pub remaining_delegated_tokens: u32,
    /// Outstanding native control targets survive a durable task suspension.
    /// Only opaque target identity and observation tokens are retained.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub desktop_observation_targets: Vec<DesktopObservationTarget>,
    /// The original window for an explicit close request survives modal handoffs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub desktop_closure_target: Option<DesktopWindowIdentity>,
    /// Dismissing a dialog opened during this workflow does not close its owner.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub desktop_opened_dialogs: Vec<DesktopWindowIdentity>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub browser_observation_targets: Vec<BrowserObservationTarget>,
    #[serde(default)]
    pub browser_recovery_active: bool,
    /// Distinct host-verified target identities are progress even while other
    /// windows remain pending and no workspace file changed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub verified_desktop_target_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub verified_browser_target_ids: Vec<String>,
    /// Worker recovery receipts already imported into this workflow. Retain
    /// this identity after verification so reopening cannot resurrect old debt.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub imported_desktop_recovery_ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DesktopWindowIdentity {
    pub window_id: u64,
    pub target_identity: String,
}

impl DesktopWindowIdentity {
    fn from_observation(target: &DesktopObservationTarget) -> Option<Self> {
        Some(Self {
            window_id: target.window_id,
            target_identity: target.target_identity.clone()?,
        })
    }

    fn matches(&self, target: &DesktopObservationTarget) -> bool {
        self.window_id == target.window_id
            && Some(self.target_identity.as_str()) == target.target_identity.as_deref()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DesktopObservationTarget {
    pub window_id: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_identity: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub consumed_observation_id: Option<String>,
    /// A modal handoff needs pixels captured after the host verified the owner
    /// became available. The source dialog's token is not an owner freshness fence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub observation_not_before_ms: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BrowserObservationTarget {
    pub session_id: String,
    pub tab_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub consumed_observation_id: Option<String>,
    /// A successful open creates a fresh opaque tab identity before the first
    /// observation exists. Other mutations must retain their consumed token.
    #[serde(default)]
    pub opened_without_observation: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub observation_not_before_ms: Option<i64>,
}

impl BrowserObservationTarget {
    pub fn is_bound(&self) -> bool {
        !self.session_id.trim().is_empty()
            && !self.tab_id.trim().is_empty()
            && (self.opened_without_observation
                || self
                    .consumed_observation_id
                    .as_deref()
                    .is_some_and(|id| !id.is_empty() && id != "<observation-token-redacted>"))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowCompletionContract {
    #[serde(default)]
    pub controller_owned_review: bool,
    pub require_all_nodes_succeeded: bool,
    pub require_verification_gates: bool,
    pub require_evidence_ledger: bool,
    #[serde(default)]
    pub require_interaction_gates: bool,
    /// Only an explicitly requested browser-close workflow may use a bound
    /// terminal closure receipt instead of pixels from a target that no longer
    /// exists. Ordinary browser mutations still require a fresh observation.
    #[serde(default)]
    pub browser_terminal_closure_evidence: BrowserTerminalClosureRequirement,
    /// Only an explicit desktop-window close task may accept a host-verified
    /// disappearance receipt instead of a screenshot of a now-closed target.
    #[serde(default)]
    pub desktop_terminal_closure_evidence: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ProjectVerificationSupport {
    pub tests: bool,
    pub lint: bool,
    pub typecheck: bool,
    pub build: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowIr {
    #[serde(default)]
    pub verification_source: Option<crate::workflow_verification::VerificationSourceState>,
    /// Balanced code inspection does not require project commands until the
    /// host observes a source change. Legacy and strict workflows stay enforced.
    #[serde(default)]
    pub project_verification_pending_mutation: bool,
    pub version: u8,
    pub id: String,
    pub route_kind: String,
    pub orchestration_profile: String,
    pub nexus_enabled: bool,
    pub max_parallel: u32,
    pub min_evidence_sources: u8,
    pub nodes: Vec<WorkflowNode>,
    pub verification_gates: Vec<VerificationGate>,
    pub evidence_ledger: Vec<WorkflowEvidenceEntry>,
    pub checkpoint: WorkflowCheckpoint,
    pub completion_contract: WorkflowCompletionContract,
}

impl WorkflowIr {
    pub(crate) fn needs_workspace_verification(&self) -> bool {
        self.verification_gates
            .iter()
            .any(|gate| gate.required && gate.kind.depends_on_workspace_source())
    }

    /// A receipt is valid only while the host-observed source state is stable.
    pub fn reconcile_verification_source(
        &mut self,
        state: crate::workflow_verification::VerificationSourceState,
    ) -> bool {
        // Legacy checkpoints have no source attestation. Their green gates
        // cannot be adopted as verification of whatever is on disk now.
        let changed = self.verification_source.as_ref() != Some(&state);
        if state.pending || (changed && self.verification_source.is_some()) {
            self.project_verification_pending_mutation = false;
        }
        if changed || state.pending {
            for gate in &mut self.verification_gates {
                if gate.required && gate.kind.depends_on_workspace_source() {
                    gate.passed = None;
                    gate.detail = Some("Source files changed or have unsettled effects; obtain fresh verification for the current state.".into());
                }
            }
        }
        let stable = !changed && !state.pending;
        self.verification_source = Some(state);
        if !stable {
            self.refresh_checkpoint();
        }
        stable
    }
    pub(crate) fn desktop_evidence_pending(&self) -> bool {
        self.window_evidence_pending()
            || self.verification_gates.iter().any(|gate| {
                gate.kind == VerificationGateKind::DesktopOverview
                    && gate.required
                    && gate.passed != Some(true)
            })
    }

    fn window_evidence_pending(&self) -> bool {
        !self.checkpoint.desktop_observation_targets.is_empty()
            || self.verification_gates.iter().any(|gate| {
                matches!(
                    gate.kind,
                    VerificationGateKind::DesktopObservation
                        | VerificationGateKind::DesktopTerminalClosure
                ) && gate.required
                    && gate.passed != Some(true)
            })
    }

    pub(crate) fn configure_desktop_overview_availability(
        &mut self,
        tools: &crate::tools::ToolRegistry,
    ) {
        if let Some(gate) = self
            .verification_gates
            .iter_mut()
            .find(|gate| gate.kind == VerificationGateKind::DesktopOverview)
        {
            gate.required = tools.get("nexa_desktop").is_some_and(|tool| {
                tool.parameters_schema()
                    .pointer("/properties/view/enum")
                    .and_then(serde_json::Value::as_array)
                    .is_some_and(|views| views.iter().any(|view| view == "desktop"))
            }) || tools.get("computer_observe").is_some_and(|tool| {
                tool.parameters_schema()
                    .pointer("/properties/action/enum")
                    .and_then(serde_json::Value::as_array)
                    .is_some_and(|actions| actions.iter().any(|action| action == "capture_desktop"))
            });
            self.completion_contract.require_interaction_gates |= gate.required;
            if gate.passed != Some(true) {
                gate.detail = Some(if gate.required {
                    "Capture the requested overview using the available full-desktop adapter."
                } else {
                    "The active host has no full-desktop capture adapter. Report that the requested screenshot is unavailable."
                }.into());
            }
        }
    }

    /// The prompt may require a desktop observation even though a Fast bar
    /// has only a numbered-frame adapter. Consume that adapter's *own* host
    /// receipt, without releasing any pending ordinary window or closure.
    pub(crate) fn observe_fast_desktop(
        &mut self,
        arguments: &str,
        error: bool,
        artifacts: Option<&serde_json::Value>,
    ) {
        use crate::live_analysis::control_session::{matched_view, REUSED};
        use serde_json::Value;
        if !self.checkpoint.desktop_observation_targets.is_empty()
            || !self.checkpoint.imported_desktop_recovery_ids.is_empty()
            || self.checkpoint.desktop_closure_target.is_some()
            || !self.checkpoint.desktop_opened_dialogs.is_empty()
        {
            return;
        }
        let Ok(args) = serde_json::from_str::<Value>(arguments) else {
            return;
        };
        let Some(action) = args["action"].as_str() else {
            return;
        };
        if matches!(action, "list_windows" | "highlight") {
            return;
        }
        let data = artifacts
            .and_then(|a| a.get("data"))
            .unwrap_or(&Value::Null);
        let evidence = &data["evidence"];
        let frame = data["frame"].as_u64().filter(|n| *n > 0);
        let observed = !error && frame.is_some() && data["captureMs"].is_u64();
        if matches!(action, "observe" | "look") {
            if observed && data["status"] == "inspection" && evidence["delivery"] == "not_sent" {
                if data["fullDesktop"] == true {
                    self.record_gate(
                        "desktop-overview",
                        true,
                        "The control bar returned a fresh full-desktop view.",
                    );
                }
                // A different, unrelated inspection cannot turn an unresolved
                // input into a verified effect.
                if !self.verification_gates.iter().any(|g| {
                    g.kind == VerificationGateKind::DesktopObservation && g.passed == Some(false)
                }) {
                    self.record_gate(
                        "desktop-observation",
                        true,
                        "The control bar returned a fresh numbered desktop view.",
                    );
                }
            }
            return;
        }
        if evidence["delivery"] == "not_sent"
            || artifacts.is_some_and(|a| a["sideEffect"] == "not_started")
        {
            return;
        }
        let status = data["status"].as_str().unwrap_or_default();
        let switched = matches!(status, REUSED | "window_switched");
        let native_activation = match action {
            "switch_app" => Some("existing_window"),
            "activate_installed" => Some("installed_application"),
            _ => None,
        };
        // A verified compound search takes a new baseline after focusing
        // the field or typing. It still has to start at the exact source
        // frame and end at a strictly newer, receiver-bound observation.
        let search = status == "submitted"
            && data["browserSearchVerified"] == true
            && crate::live_analysis::control_session::combined_query(&args)
            && args["frame"].as_u64().is_some_and(|source| {
                source > 0
                    && data["baselineFrame"]
                        .as_u64()
                        .zip(frame)
                        .is_some_and(|(baseline, next)| source <= baseline && baseline < next)
            });
        let bound = observed
            && evidence["delivery"] == "delivered"
            && evidence["effectObserved"] == true
            && evidence["uncertain"] == false
            && data["inputEpochMatched"] == true
            && frame.is_some_and(|n| matched_view(status, n, data))
            && if let Some(path) = native_activation {
                // The typed Windows adapter does not dispatch open_app. It
                // consumes one bound source frame and verifies a distinct
                // foreground receiver after the switch or registered launch.
                // An observation-only control bar has no input receiver, so
                // sameReceiver can be null. foregroundChanged must still be true.
                status == REUSED
                    && args.as_object().is_some_and(|fields| fields.len() == 2)
                    && data["activationPath"] == path
                    && data["appForegroundVerified"] == true
                    && data["foregroundVerified"] == true
                    && data["foregroundChanged"] == true
                    && matches!(
                        data.get("sameReceiver"),
                        Some(Value::Bool(false) | Value::Null)
                    )
                    && data["fullDesktop"] == true
                    && data["cropped"] == false
                    && data["sameView"] == true
                    && args["frame"]
                        .as_u64()
                        .zip(frame)
                        .is_some_and(|(source, next)| {
                            source > 0
                                && source < next
                                && data["sourceFrame"] == source
                                && data["baselineFrame"] == source
                        })
                    && evidence["effectVerified"] == true
                    && evidence["verifiedEffect"] == "foreground_changed_or_activated"
                    && evidence["viewCheck"] == "verified_foreground"
                    && !tool_result_effect_may_have_occurred(artifacts)
                    && !artifacts.is_some_and(|a| a["actionOutcomeUnknown"] == true)
            } else if switched {
                evidence["effectVerified"] == true
                    && ((status == REUSED && action == "open_app")
                        || (status == "window_switched"
                            && crate::live_analysis::control_session::switches_window(&args)))
            } else {
                args["frame"].is_u64()
                    && data["sourceFrame"] == args["frame"]
                    && (data["baselineFrame"] == args["frame"] || search)
            };
        self.record_gate("desktop-observation",bound,if bound{
            "The post-input view is bound to the Fast action, receiver and physical input epoch."
        }else{
            "The Fast action has no matching post-input evidence. Stop without repeating it."
        });
    }

    /// A scoped worker cannot satisfy a prompt-derived shared-surface check.
    /// Keep it visible as parent-owned pending work, not a passed verification.
    /// Real action targets and reconciliation receipts always retain their gate.
    pub(crate) fn defer_unavailable_worker_interactions(
        &mut self,
        tools: &crate::tools::ToolRegistry,
    ) {
        let desktop = !tools.contains("computer_observe")
            && !tools.contains("computer_control")
            && self.checkpoint.desktop_observation_targets.is_empty()
            && self.checkpoint.verified_desktop_target_ids.is_empty()
            && self.checkpoint.desktop_closure_target.is_none()
            && self.checkpoint.desktop_opened_dialogs.is_empty();
        let browser = !tools.contains("browser_session")
            && self.checkpoint.browser_observation_targets.is_empty()
            && self.checkpoint.verified_browser_target_ids.is_empty()
            && !self.checkpoint.browser_recovery_active;
        for gate in &mut self.verification_gates {
            let unavailable = match gate.kind {
                VerificationGateKind::DesktopOverview
                | VerificationGateKind::DesktopObservation
                | VerificationGateKind::DesktopTerminalClosure => desktop,
                VerificationGateKind::BrowserVisualObservation => {
                    browser && !tools.contains("browser_evidence_capture")
                }
                VerificationGateKind::BrowserSessionObservation
                | VerificationGateKind::BrowserTerminalClosure => browser,
                _ => false,
            };
            if unavailable && gate.passed != Some(true) {
                gate.required = false;
                gate.passed = None;
                gate.detail = Some("Pending parent verification: this worker has no shared-surface capability and has not performed a target-bound interaction. Its result covers only work within its tool scope; the parent must perform the interactive check before claiming the overall task is verified.".into());
            }
        }
        if desktop {
            self.completion_contract.desktop_terminal_closure_evidence = false;
        }
        if browser {
            self.completion_contract.browser_terminal_closure_evidence = Default::default();
        }
        self.completion_contract.require_interaction_gates = self
            .verification_gates
            .iter()
            .any(|gate| gate.required && gate.kind.is_interaction_observation());
    }

    pub(crate) fn local_evidence_pending(&self) -> bool {
        self.desktop_evidence_pending() || self.browser_evidence_pending()
    }

    pub(crate) fn browser_evidence_pending(&self) -> bool {
        !self.checkpoint.browser_observation_targets.is_empty()
            || (self.checkpoint.browser_recovery_active
                && self.verification_gates.iter().any(|gate| {
                    gate.kind == VerificationGateKind::BrowserSessionObservation
                        && gate.required
                        && gate.passed != Some(true)
                }))
    }

    /// An ordinary tab needs a separate, pixel-bearing observation after an
    /// interaction. Recovery, terminal closure and multi-target reconciliation
    /// have their own evidence requirements and cannot use this shortcut.
    pub(crate) fn browser_session_gate_passed(&self) -> Option<bool> {
        if self.has_pending_local_targets()
            || self.checkpoint.browser_recovery_active
            || self
                .completion_contract
                .browser_terminal_closure_evidence
                .is_required()
        {
            return None;
        }
        self.verification_gates
            .iter()
            .find(|gate| {
                gate.kind == VerificationGateKind::BrowserSessionObservation
                    && self.completion_gate_is_enforced(gate)
            })?
            .passed
    }

    pub(crate) fn has_pending_local_targets(&self) -> bool {
        !self.checkpoint.desktop_observation_targets.is_empty()
            || !self.checkpoint.browser_observation_targets.is_empty()
    }

    /// Preserve only the runtime-owned desktop obligation. Prompt-derived plans
    /// cannot broaden a resumed task's terminal-close acceptance contract.
    pub(crate) fn restore_desktop_checkpoint(&mut self, saved: &WorkflowIr) {
        self.checkpoint.imported_desktop_recovery_ids =
            saved.checkpoint.imported_desktop_recovery_ids.clone();
        self.completion_contract.desktop_terminal_closure_evidence =
            saved.completion_contract.desktop_terminal_closure_evidence;
        self.checkpoint.desktop_closure_target = saved.checkpoint.desktop_closure_target.clone();
        self.checkpoint.desktop_opened_dialogs = saved.checkpoint.desktop_opened_dialogs.clone();
        self.checkpoint.revision = self.checkpoint.revision.max(saved.checkpoint.revision);
        self.checkpoint.verified_desktop_target_ids =
            saved.checkpoint.verified_desktop_target_ids.clone();
        self.checkpoint.verified_browser_target_ids =
            saved.checkpoint.verified_browser_target_ids.clone();
        self.checkpoint.browser_observation_targets =
            saved.checkpoint.browser_observation_targets.clone();
        self.checkpoint.browser_recovery_active = saved.checkpoint.browser_recovery_active;
        if saved.browser_evidence_pending() {
            self.completion_contract.require_interaction_gates = true;
            self.verification_gates
                .retain(|gate| gate.kind != VerificationGateKind::BrowserSessionObservation);
            self.verification_gates.extend(
                saved
                    .verification_gates
                    .iter()
                    .filter(|gate| gate.kind == VerificationGateKind::BrowserSessionObservation)
                    .cloned(),
            );
        }
        if !self.checkpoint.browser_observation_targets.is_empty() {
            self.require_fresh_browser_observation("Resumed task retains exact browser tabs; observe those existing tabs without replaying the actions.");
        }
        self.verification_gates
            .retain(|gate| gate.kind != VerificationGateKind::DesktopTerminalClosure);
        self.verification_gates.extend(
            saved
                .verification_gates
                .iter()
                .filter(|gate| gate.kind == VerificationGateKind::DesktopTerminalClosure)
                .cloned(),
        );
        if let Some(overview) = saved
            .verification_gates
            .iter()
            .find(|gate| gate.kind == VerificationGateKind::DesktopOverview)
        {
            self.verification_gates
                .retain(|gate| gate.kind != VerificationGateKind::DesktopOverview);
            self.verification_gates.push(overview.clone());
            self.completion_contract.require_interaction_gates |= overview.required;
        }
        if saved.window_evidence_pending() {
            self.checkpoint.desktop_observation_targets =
                saved.checkpoint.desktop_observation_targets.clone();
            self.require_fresh_desktop_observation("Resumed task retains unverified desktop targets; observe each exact target before completion.");
        } else if saved.completion_contract.desktop_terminal_closure_evidence
            && saved.verification_gates.iter().any(|gate| {
                gate.kind == VerificationGateKind::DesktopTerminalClosure
                    && gate.passed == Some(true)
            })
            && saved.verification_gates.iter().any(|gate| {
                gate.kind == VerificationGateKind::DesktopObservation && gate.passed == Some(true)
            })
        {
            self.checkpoint.desktop_observation_targets.clear();
            self.record_gate("desktop-observation", true,
                "The saved task's host-owned terminal closure receipt verified its final desktop target.");
        }
    }

    pub(crate) fn import_desktop_recovery(
        &mut self,
        receipt_id: &str,
        targets: &[DesktopObservationTarget],
        browser_targets: &[BrowserObservationTarget],
    ) {
        if self
            .checkpoint
            .imported_desktop_recovery_ids
            .iter()
            .any(|id| id == receipt_id)
        {
            return;
        }
        for target in targets {
            if !self.checkpoint.desktop_observation_targets.contains(target) {
                self.checkpoint
                    .desktop_observation_targets
                    .push(target.clone());
            }
        }
        for target in browser_targets {
            if !self.checkpoint.browser_observation_targets.contains(target) {
                self.checkpoint
                    .browser_observation_targets
                    .push(target.clone());
            }
        }
        self.checkpoint
            .imported_desktop_recovery_ids
            .push(receipt_id.to_string());
        if !targets.is_empty() {
            self.require_fresh_desktop_observation("A delegated worker left exact native targets unverified. Capture these targets before further input or completion; do not repeat their actions.");
        }
        if !browser_targets.is_empty() {
            self.require_fresh_browser_observation("A prior action left exact browser tabs unverified. Observe these existing tabs before further input or completion; do not repeat their actions.");
        }
    }

    fn require_fresh_browser_observation(&mut self, detail: &str) {
        self.checkpoint.browser_recovery_active = true;
        self.completion_contract.require_interaction_gates = true;
        ensure_required_gate(
            &mut self.verification_gates,
            "browser-session-observation",
            VerificationGateKind::BrowserSessionObservation,
            detail,
        );
        self.refresh_checkpoint();
    }

    fn require_fresh_desktop_observation(&mut self, detail: &str) {
        self.completion_contract.require_interaction_gates = true;
        ensure_required_gate(
            &mut self.verification_gates,
            "desktop-observation",
            VerificationGateKind::DesktopObservation,
            detail,
        );
        self.refresh_checkpoint();
    }

    pub fn task_plan_checkpoint(&self, plan: &AgentTaskPlan) -> serde_json::Value {
        let mut value = serde_json::to_value(plan)
            .unwrap_or_else(|_| serde_json::json!({ "error": "serializeTaskPlan" }));
        if let Some(object) = value.as_object_mut() {
            object.insert(
                "workflowIr".to_string(),
                serde_json::to_value(self)
                    .unwrap_or_else(|_| serde_json::json!({ "error": "serializeWorkflowIr" })),
            );
        }
        value
    }

    pub fn validate(&self) -> Result<(), String> {
        if self
            .checkpoint
            .desktop_closure_target
            .iter()
            .chain(&self.checkpoint.desktop_opened_dialogs)
            .any(|target| {
                target.window_id == 0
                    || target.target_identity.trim().is_empty()
                    || !self.completion_contract.desktop_terminal_closure_evidence
            })
        {
            return Err("Invalid native terminal closure target.".into());
        }
        if self.version != WORKFLOW_IR_VERSION {
            return Err(format!("Unsupported workflow IR version {}.", self.version));
        }
        if self.nodes.is_empty() {
            return Err("Workflow IR must contain at least one node.".to_string());
        }
        let ids = self
            .nodes
            .iter()
            .map(|node| node.id.as_str())
            .collect::<HashSet<_>>();
        if ids.len() != self.nodes.len() {
            return Err("Workflow IR node identifiers must be unique.".to_string());
        }
        for node in &self.nodes {
            if node.requirement == WorkflowNodeRequirement::Advisory
                && (node.origin != WorkflowNodeOrigin::RuntimeReconnaissance
                    || node.isolation != WorkflowIsolation::SharedReadOnly
                    || !node.write_scope.is_empty()
                    || node
                        .allowed_tools
                        .iter()
                        .any(|tool| tool_may_mutate_workspace(tool)))
            {
                return Err(
                    "Only controller-owned read-only reconnaissance can be advisory".into(),
                );
            }
            if node
                .dependencies
                .iter()
                .any(|dependency| dependency == &node.id)
            {
                return Err(format!("Workflow node '{}' depends on itself.", node.id));
            }
            if let Some(missing) = node
                .dependencies
                .iter()
                .find(|dependency| !ids.contains(dependency.as_str()))
            {
                return Err(format!(
                    "Workflow node '{}' has missing dependency '{}'.",
                    node.id, missing
                ));
            }
        }

        let mut indegree = self
            .nodes
            .iter()
            .map(|node| (node.id.as_str(), node.dependencies.len()))
            .collect::<HashMap<_, _>>();
        let mut queue = indegree
            .iter()
            .filter_map(|(id, degree)| (*degree == 0).then_some(*id))
            .collect::<VecDeque<_>>();
        let mut visited = 0usize;
        while let Some(id) = queue.pop_front() {
            visited += 1;
            for node in self
                .nodes
                .iter()
                .filter(|node| node.dependencies.iter().any(|dependency| dependency == id))
            {
                let degree = indegree
                    .get_mut(node.id.as_str())
                    .expect("validated workflow node is indexed");
                *degree -= 1;
                if *degree == 0 {
                    queue.push_back(&node.id);
                }
            }
        }
        if visited != self.nodes.len() {
            return Err("Workflow IR dependencies contain a cycle.".to_string());
        }
        Ok(())
    }

    pub fn ready_node_ids(&self) -> Vec<String> {
        let succeeded = self
            .nodes
            .iter()
            .filter(|node| node.dependency_settled())
            .map(|node| node.id.as_str())
            .collect::<HashSet<_>>();
        self.nodes
            .iter()
            .filter(|node| {
                node.status == WorkflowNodeStatus::Pending
                    && node
                        .dependencies
                        .iter()
                        .all(|dependency| succeeded.contains(dependency.as_str()))
            })
            .take(self.max_parallel as usize)
            .map(|node| node.id.clone())
            .collect()
    }

    /// Build the first Nexus reconnaissance wave from the validated DAG.
    /// Workers are deliberately read-only: file mutations remain owned by the
    /// parent agent or an explicitly isolated patch workspace.
    /// Scope only the host-generated wave to the worker registry. Explicit
    /// model requests still go through strict preflight and may not widen
    /// the user's allowlist. An empty intersection stays explicitly empty.
    pub fn scoped_reconnaissance_batch(
        &self,
        user_objective: &str,
        batch_schema: &serde_json::Value,
    ) -> Option<serde_json::Value> {
        let mut args = self.reconnaissance_batch_arguments(user_objective)?;
        let scope = batch_schema
            .pointer("/properties/tasks/items/properties/allowed_tools")
            .unwrap_or(&serde_json::Value::Null);
        let offered = scope
            .pointer("/items/enum")
            .and_then(serde_json::Value::as_array);
        let maximum = scope["maxItems"].as_u64().unwrap_or(u64::MAX);
        let supports_name = batch_schema
            .pointer("/properties/tasks/items/properties/name")
            .is_some();
        for task in args["tasks"].as_array_mut()? {
            if !supports_name {
                task.as_object_mut()?.remove("name");
            }
            let tools = task["allowed_tools"].as_array_mut()?;
            tools.retain(|name| offered.is_some_and(|names| names.contains(name)));
            tools.truncate(usize::try_from(maximum).unwrap_or(usize::MAX));
        }
        Some(args)
    }

    pub fn reconnaissance_batch_arguments(
        &self,
        user_objective: &str,
    ) -> Option<serde_json::Value> {
        let ready = self.ready_node_ids().into_iter().collect::<HashSet<_>>();
        let nodes = self
            .nodes
            .iter()
            .filter(|node| node.phase == "reconnaissance" && ready.contains(&node.id))
            .collect::<Vec<_>>();
        if nodes.is_empty() {
            return None;
        }

        const READ_ONLY_TOOLS: &[&str] = &[
            "list_dir",
            "get_document_info",
            "compare_documents",
            "code_intelligence",
            "glob_files",
            "search_files",
            "read_file",
            "read_files",
            "search_knowledge_base",
            "retrieve_evidence",
            "web_search",
            "fetch_url",
            "tool_search",
        ];
        let tasks = nodes
            .iter()
            .map(|node| {
                let allowed_tools = node
                    .allowed_tools
                    .iter()
                    .filter(|tool| READ_ONLY_TOOLS.contains(&tool.as_str()))
                    .cloned()
                    .collect::<Vec<_>>();
                serde_json::json!({
                    "id": node.id,
                    "name": reconnaissance_name(&self.route_kind, user_objective, node.model_policy == ModelRoutingClass::IndependentReviewer),
                    "task": format!("{} Do not edit files; return independent findings for the parent agent.", node.title),
                    "role_id": if node.model_policy == ModelRoutingClass::IndependentReviewer { "critic" } else { "researcher" },
                    "model_policy": &node.model_policy,
                    "context": format!("Parent objective: {user_objective}"),
                    "expected_output": "Return the strongest evidence for this assignment, its concrete source, uncertainties and the next check for the parent. Do not duplicate the sibling's assignment.",
                    "acceptance_criteria": [
                        "Separate verified observations from inference.",
                        "Cite concrete files, symbols, commands, or sources.",
                        "Call out uncertainty and suggested verification."
                    ],
                    "allowed_tools": allowed_tools,
                    "parallel_group": node.parallel_group,
                    "deliverable_style": "structured evidence report",
                    "return_sections": node.artifact_contract.required_sections
                })
            })
            .collect::<Vec<_>>();
        Some(serde_json::json!({
            "tasks": tasks,
            "batch_goal": format!("Independently investigate the first parallel wave for: {user_objective}"),
            "parallel_group": "workflow-ir-reconnaissance",
            "max_parallel": self.max_parallel.min(nodes.len() as u32)
        }))
    }

    /// Merge a `spawn_subagent_batch` artifact into the workflow checkpoint.
    /// Each worker maps back to a node by its stable task id so one failed
    /// branch can be retried without invalidating successful siblings.
    pub fn apply_reconnaissance_batch_result(
        &mut self,
        node_ids: &[String],
        artifacts: Option<&serde_json::Value>,
        batch_failed: bool,
        fallback_summary: &str,
    ) {
        let source = self.verification_source.clone();
        self.apply_reconnaissance_batch_result_at_source(
            node_ids,
            artifacts,
            batch_failed,
            fallback_summary,
            source.as_ref(),
        );
    }

    pub fn apply_reconnaissance_batch_result_at_source(
        &mut self,
        node_ids: &[String],
        artifacts: Option<&serde_json::Value>,
        batch_failed: bool,
        fallback_summary: &str,
        source: Option<&crate::workflow_verification::VerificationSourceState>,
    ) {
        if let Some(remaining) = artifacts
            .and_then(|value| value.pointer("/budgetAfter/remainingTokens"))
            .and_then(serde_json::Value::as_u64)
        {
            self.checkpoint.remaining_delegated_tokens = remaining.min(u32::MAX as u64) as u32;
        }
        let runs = artifacts
            .and_then(|value| value.get("runs"))
            .and_then(serde_json::Value::as_array);
        for node_id in node_ids {
            let run = runs.and_then(|runs| {
                runs.iter()
                    .find(|run| run.get("id").and_then(serde_json::Value::as_str) == Some(node_id))
            });
            let failed = batch_failed
                || run
                    .and_then(|run| run.get("isError"))
                    .and_then(serde_json::Value::as_bool)
                    .unwrap_or(run.is_none());
            if failed {
                let detail = run
                    .and_then(|run| run.get("errorMessage").or_else(|| run.get("result")))
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or(fallback_summary);
                let _ = self.fail_node(node_id, detail);
                continue;
            }

            let receipt_source =
                run.and_then(|run| run.get("verificationSource"))
                    .and_then(|value| {
                        serde_json::from_value::<
                            crate::workflow_verification::VerificationSourceState,
                        >(value.clone())
                        .ok()
                    });
            if source.is_none_or(|source| source.pending || receipt_source.as_ref() != Some(source))
            {
                if let Some(node) = self.nodes.iter_mut().find(|node| node.id == *node_id) {
                    node.status = WorkflowNodeStatus::Failed;
                    node.deliverable = Some(WorkflowDeliverable {
                        claims: Vec::new(), evidence: Vec::new(), files_touched: Vec::new(), tests: Vec::new(),
                        uncertainties: vec!["Reconnaissance has no stable receipt for the current source. Its claims were not adopted or replayed; the parent must investigate.".into()],
                    });
                }
                self.evidence_ledger
                    .retain(|entry| entry.node_id != *node_id);
                self.refresh_checkpoint();
                continue;
            }

            let result = run
                .and_then(|run| run.get("result"))
                .and_then(serde_json::Value::as_str)
                .unwrap_or(fallback_summary);
            let evidence = run
                .and_then(|run| run.get("evidenceHandoff"))
                .and_then(serde_json::Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|item| {
                    item.get("chunkId")
                        .or_else(|| item.get("path"))
                        .and_then(serde_json::Value::as_str)
                        .map(str::to_string)
                })
                .collect::<Vec<_>>();
            let claim = result
                .lines()
                .find(|line| !line.trim().is_empty())
                .unwrap_or("Reconnaissance completed")
                .chars()
                .take(500)
                .collect::<String>();
            let _ = self.complete_node(
                node_id,
                WorkflowDeliverable {
                    claims: vec![claim],
                    evidence,
                    files_touched: Vec::new(),
                    tests: Vec::new(),
                    uncertainties: Vec::new(),
                },
            );
        }
    }

    pub fn apply_checkpoint_to_task_plan(&self, plan: &mut AgentTaskPlan) {
        for step in &mut plan.steps {
            if self.checkpoint.completed_node_ids.contains(&step.id) {
                step.status = PlanStepStatus::Completed;
            }
        }
        if !plan
            .steps
            .iter()
            .any(|step| step.status == PlanStepStatus::InProgress)
        {
            if let Some(next) = plan
                .steps
                .iter_mut()
                .find(|step| step.status == PlanStepStatus::Pending)
            {
                next.status = PlanStepStatus::InProgress;
            }
        }
    }

    pub fn sync_from_task_plan(&mut self, plan: &AgentTaskPlan) {
        let mut changed = false;
        for step in &plan.steps {
            if step.status != PlanStepStatus::Completed {
                continue;
            }
            let Some(node) = self.nodes.iter_mut().find(|node| node.id == step.id) else {
                continue;
            };
            if node.status == WorkflowNodeStatus::Succeeded {
                continue;
            }
            node.status = WorkflowNodeStatus::Succeeded;
            node.attempts = node.attempts.max(1);
            node.deliverable.get_or_insert_with(|| WorkflowDeliverable {
                claims: vec![format!("Completed task-plan step: {}", step.title)],
                evidence: Vec::new(),
                files_touched: Vec::new(),
                tests: Vec::new(),
                uncertainties: Vec::new(),
            });
            changed = true;
        }
        if changed {
            self.refresh_checkpoint();
        }
    }

    pub fn observe_tool_result(
        &mut self,
        call_id: &str,
        tool_name: &str,
        is_error: bool,
        artifacts: Option<&serde_json::Value>,
        content: &str,
    ) {
        self.observe_tool_result_with_arguments(
            call_id, tool_name, None, is_error, artifacts, content,
        );
    }

    /// Replay a host-committed tool result with its original arguments. Callers
    /// must obtain receipts from the execution ledger, never model/page claims.
    pub fn observe_tool_result_with_arguments(
        &mut self,
        _call_id: &str,
        tool_name: &str,
        tool_arguments: Option<&str>,
        is_error: bool,
        artifacts: Option<&serde_json::Value>,
        content: &str,
    ) {
        self.observe_tool_result_at_source(
            _call_id,
            tool_name,
            tool_arguments,
            is_error,
            artifacts,
            content,
            true,
        );
    }

    /// Mixed edit/observation batches cannot issue source-bound receipts, but
    /// their action effects and terminal-closure obligations still reconcile.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn observe_tool_result_at_source(
        &mut self,
        _call_id: &str,
        tool_name: &str,
        tool_arguments: Option<&str>,
        is_error: bool,
        artifacts: Option<&serde_json::Value>,
        content: &str,
        source_stable: bool,
    ) {
        if let Some(route) =
            crate::tools::unified_control::route_receipt_str(tool_name, tool_arguments)
        {
            return self.observe_tool_result_at_source(
                _call_id,
                route.tool_name,
                Some(&route.arguments.to_string()),
                is_error,
                artifacts,
                content,
                source_stable,
            );
        }
        if tool_name == "code_review" && !is_error {
            if let Some(checks) = artifacts
                .and_then(|a| a.pointer("/codeReview/integrationChecks"))
                .and_then(serde_json::Value::as_array)
            {
                self.project_verification_pending_mutation = false;
                for check in checks.iter().filter_map(serde_json::Value::as_str) {
                    let kind = match check {
                        "tests" => VerificationGateKind::Tests,
                        "lint" => VerificationGateKind::Lint,
                        "typecheck" => VerificationGateKind::Typecheck,
                        "build" => VerificationGateKind::Build,
                        _ => continue,
                    };
                    ensure_required_gate(
                        &mut self.verification_gates,
                        check,
                        kind,
                        "Run this check against the combined workspace after candidate promotion.",
                    );
                    self.completion_contract.require_verification_gates = true;
                }
                self.refresh_checkpoint();
            }
        }
        if tool_name == "run_shell" && source_stable {
            self.record_executed_verification(is_error, artifacts);
        }
        let requires_desktop_observation =
            tool_result_requires_desktop_observation(tool_name, is_error, artifacts);
        if requires_desktop_observation {
            if let Some(target) = desktop_control_target(tool_arguments, artifacts) {
                if self.completion_contract.desktop_terminal_closure_evidence
                    && self.checkpoint.desktop_closure_target.is_none()
                    && tool_arguments
                        .and_then(|args| serde_json::from_str::<serde_json::Value>(args).ok())
                        .is_some_and(|args| {
                            args.get("action").and_then(serde_json::Value::as_str) == Some("key")
                                && args.get("key_sequence").is_some_and(
                                    crate::tool_argument_projection::window_close_shortcut,
                                )
                        })
                    && !self
                        .checkpoint
                        .desktop_opened_dialogs
                        .iter()
                        .any(|dialog| dialog.matches(&target))
                {
                    self.checkpoint.desktop_closure_target =
                        DesktopWindowIdentity::from_observation(&target);
                }
                self.checkpoint
                    .desktop_observation_targets
                    .retain(|pending| {
                        pending.window_id != target.window_id
                            || pending.target_identity != target.target_identity
                    });
                self.checkpoint.desktop_observation_targets.push(target);
            }
            self.require_fresh_desktop_observation(if is_error {
                "Computer control may have crossed its commit boundary; a fresh computer_observe screenshot is required before completion."
            } else {
                "Computer control requires fresh evidence from the same verified target, either its post-action capture or a subsequent computer_observe."
            });
        }
        if is_error {
            let browser_error_may_have_changed_state = tool_name == "browser_session"
                && browser_session_action_invalidates_observation(tool_arguments)
                && (tool_result_effect_may_have_occurred(artifacts)
                    || matches!(
                        artifacts
                            .and_then(|artifacts| artifacts.get("code"))
                            .and_then(serde_json::Value::as_str),
                        Some(
                            "browser_action_uncertain"
                                | "browser_action_timeout_uncertain"
                                | "browser_cleanup_pending"
                        )
                    ));
            if browser_error_may_have_changed_state {
                if let Some(target) = browser_control_target(tool_arguments, artifacts) {
                    self.checkpoint.browser_observation_targets.retain(|prior| {
                        prior.session_id != target.session_id || prior.tab_id != target.tab_id
                    });
                    self.checkpoint.browser_observation_targets.push(target);
                    self.require_fresh_browser_observation("Browser action requires a fresh observation of its exact existing session and tab; do not repeat the mutation.");
                }
                self.record_gate(
                    "browser-visual-observation",
                    false,
                    "Browser mutation failed after its state may have changed; previous rendered evidence is stale.",
                );
                self.record_gate(
                    "browser-session-observation",
                    false,
                    "Browser mutation did not reach a verified terminal receipt; previous session evidence is stale.",
                );
            }
            self.refresh_checkpoint();
            return;
        }
        let preview_target = (tool_name == "open_in_nexa"
            && self.verification_gates.iter().any(|gate| {
                gate.required
                    && matches!(
                        gate.kind,
                        VerificationGateKind::BrowserSessionObservation
                            | VerificationGateKind::BrowserVisualObservation
                    )
            }))
        .then(|| artifacts.and_then(presented_preview_target))
        .flatten();
        if let Some(target) = &preview_target {
            self.checkpoint.browser_observation_targets.retain(|prior| {
                prior.session_id != target.session_id || prior.tab_id != target.tab_id
            });
            self.checkpoint
                .browser_observation_targets
                .push(target.clone());
            self.require_fresh_browser_observation("Observe the HTML preview's exact browser session and tab before completing this browser task.");
        }
        if tool_name == "browser_session" {
            let before = self.checkpoint.browser_observation_targets.len();
            self.checkpoint
                .browser_observation_targets
                .retain(|target| !browser_absence_matches(target, tool_arguments, artifacts));
            if before != self.checkpoint.browser_observation_targets.len() {
                self.record_gate("browser-session-observation", false,
                    "The host confirmed an exact prior tab is absent. Its action effect and the requested goal remain unverified. Re-plan from current state and obtain a new screenshot-bearing observation; do not report the old action as successful.");
            }
        }
        if preview_target.is_some()
            || tool_may_mutate_workspace(tool_name)
            || (tool_name == "browser_session"
                && browser_session_action_invalidates_observation(tool_arguments))
        {
            self.record_gate(
                "browser-visual-observation",
                false,
                format!(
                    "Successful `{tool_name}` invalidated the previous rendered visual observation."
                ),
            );
            self.record_gate(
                "browser-session-observation",
                false,
                format!(
                    "Successful `{tool_name}` invalidated the previous browser-session observation."
                ),
            );
        }
        let verified_browser_visual_observation =
            is_verified_browser_visual_observation(tool_name, artifacts)
                && (tool_name != "browser_session"
                    || normalized_tool_action(tool_arguments).as_deref() == Some("observe")
                    || verified_browser_opening_observation(tool_arguments, artifacts));
        if verified_browser_visual_observation && source_stable {
            if tool_name == "browser_session" {
                for target in self
                    .checkpoint
                    .browser_observation_targets
                    .iter()
                    .filter(|target| browser_observation_matches(target, tool_arguments, artifacts))
                {
                    let identity = format!("{}:{}", target.session_id, target.tab_id);
                    if !self
                        .checkpoint
                        .verified_browser_target_ids
                        .contains(&identity)
                    {
                        self.checkpoint.verified_browser_target_ids.push(identity);
                    }
                }
                self.checkpoint
                    .browser_observation_targets
                    .retain(|target| {
                        !browser_observation_matches(target, tool_arguments, artifacts)
                    });
            }
            self.record_gate(
                "browser-visual-observation",
                true,
                format!("Fresh rendered visual observation returned by `{tool_name}`."),
            );
            if tool_name == "browser_session" {
                self.record_gate(
                    "browser-session-observation",
                    self.checkpoint.browser_observation_targets.is_empty(),
                    "Fresh pixel-bearing browser observation must verify every pending session and tab.",
                );
            }
        }
        let terminal_closure_requirement =
            self.completion_contract.browser_terminal_closure_evidence;
        if terminal_closure_requirement.is_required() {
            if let Some(closure) = verified_browser_terminal_closure_receipt(
                terminal_closure_requirement,
                tool_name,
                tool_arguments,
                artifacts,
            ) {
                self.record_gate("browser-terminal-closure", true, closure.detail());
                if closure.removes_final_renderable_target() {
                    self.record_gate(
                        "browser-session-observation",
                        true,
                        closure.terminal_observation_detail(),
                    );
                }
            }
        }
        if tool_name == "computer_observe"
            && normalized_tool_action(tool_arguments).as_deref() == Some("capture_desktop")
            && artifacts.is_some_and(|receipt| {
                receipt
                    .pointer("/data/action")
                    .and_then(serde_json::Value::as_str)
                    == Some("capture_desktop")
                    && is_desktop_screenshot_receipt(receipt)
            })
        {
            self.record_gate(
                "desktop-overview",
                true,
                "The native host captured the requested desktop overview.",
            );
        }
        let desktop_capture = tool_name == "computer_observe"
            && is_verified_desktop_observation(tool_arguments, artifacts);
        let post_action_capture = tool_name == "computer_control"
            && verified_post_action_desktop_observation(tool_arguments, artifacts);
        if desktop_capture || post_action_capture {
            let evidence = artifacts.and_then(|value| value.get("data")).or(artifacts);
            let observation = if post_action_capture {
                evidence
                    .and_then(|value| value.get("observation"))
                    .or(evidence)
            } else {
                evidence
            };
            for target in self
                .checkpoint
                .desktop_observation_targets
                .iter()
                .filter(|target| {
                    observation
                        .is_some_and(|observation| desktop_observation_matches(target, observation))
                })
            {
                let identity = format!(
                    "{}:{}",
                    target.window_id,
                    target.target_identity.as_deref().unwrap_or_default()
                );
                if !self
                    .checkpoint
                    .verified_desktop_target_ids
                    .contains(&identity)
                {
                    self.checkpoint.verified_desktop_target_ids.push(identity);
                }
            }
            self.checkpoint
                .desktop_observation_targets
                .retain(|target| {
                    !observation
                        .is_some_and(|observation| desktop_observation_matches(target, observation))
                });
            let verified = self.checkpoint.desktop_observation_targets.is_empty();
            self.record_gate(
                "desktop-observation",
                verified,
                if verified { "Fresh target-bound desktop evidence verifies all outstanding native controls." }
                else { "Desktop evidence did not verify every outstanding control target; observe the pending target window." },
            );
        }
        if tool_name == "computer_control" {
            if let Some((source, destination, opened)) =
                verified_desktop_modal_handoff(tool_arguments, artifacts)
            {
                let intermediate_dialog = self
                    .checkpoint
                    .desktop_opened_dialogs
                    .iter()
                    .any(|dialog| dialog.matches(&source));
                if self.completion_contract.desktop_terminal_closure_evidence {
                    if opened {
                        if let Some(dialog) = DesktopWindowIdentity::from_observation(&destination)
                        {
                            if !self.checkpoint.desktop_opened_dialogs.contains(&dialog) {
                                self.checkpoint.desktop_opened_dialogs.push(dialog);
                            }
                        }
                    } else {
                        self.checkpoint
                            .desktop_opened_dialogs
                            .retain(|dialog| !dialog.matches(&source));
                    }
                }
                transfer_desktop_observation_target(
                    &mut self.checkpoint.desktop_observation_targets,
                    &source,
                    destination,
                );
                self.record_gate("desktop-observation", false,
                    if opened { "An owned modal dialog opened. Capture that exact dialog after the handoff to verify the resulting state." }
                    else { "The modal dialog closed and control returned to its verified owner. Capture that owner after the handoff before completion." });
                if !opened
                    && self.completion_contract.desktop_terminal_closure_evidence
                    && self
                        .checkpoint
                        .desktop_closure_target
                        .as_ref()
                        .map_or(!intermediate_dialog, |target| target.matches(&source))
                {
                    if self.checkpoint.desktop_closure_target.is_none() {
                        self.checkpoint.desktop_closure_target =
                            DesktopWindowIdentity::from_observation(&source);
                    }
                    self.record_gate("desktop-terminal-closure", true,
                        "The requested source dialog closed, but its verified owner still requires fresh visual evidence.");
                }
            } else if self.completion_contract.desktop_terminal_closure_evidence
                && artifacts
                    .and_then(|value| value.pointer("/data/modalChildTarget"))
                    .is_none_or(serde_json::Value::is_null)
                && artifacts
                    .and_then(|value| value.pointer("/data/modalOwnerHandoffReceipt"))
                    .is_none_or(serde_json::Value::is_null)
            {
                if let Some(closed) = verified_desktop_terminal_closure(tool_arguments, artifacts) {
                    // Confirming a dialog may destroy both HWNDs. The native
                    // worker reports the exact pre-observed owner separately.
                    let closed_owner = artifacts
                        .and_then(|artifact| {
                            artifact.pointer("/data/terminalWindowReceipt/closedModalOwner")
                        })
                        .filter(|owner| {
                            owner
                                .get("windowExists")
                                .and_then(serde_json::Value::as_bool)
                                == Some(false)
                                && owner
                                    .get("ownerObservedBeforeAction")
                                    .and_then(serde_json::Value::as_bool)
                                    == Some(true)
                        })
                        .and_then(|owner| {
                            Some(DesktopWindowIdentity {
                                window_id: owner.get("windowId")?.as_u64()?,
                                target_identity: owner.get("targetIdentity")?.as_str()?.to_owned(),
                            })
                        })
                        .filter(|owner| {
                            owner.window_id > 0
                                && owner.window_id != closed.window_id
                                && !owner.target_identity.trim().is_empty()
                                && closed.target_identity.as_deref() != Some(&owner.target_identity)
                        });
                    self.checkpoint
                        .desktop_observation_targets
                        .retain(|target| {
                            (target.window_id != closed.window_id
                                || target.target_identity != closed.target_identity)
                                && !closed_owner
                                    .as_ref()
                                    .is_some_and(|owner| owner.matches(target))
                        });
                    let verified = self.checkpoint.desktop_observation_targets.is_empty();
                    self.record_gate("desktop-observation", verified, if verified {
                    "The native host verified that the observed window closed after delivered input."
                } else {
                    "The requested window closed, but other desktop targets still require verification."
                });
                    let intermediate_dialog = self
                        .checkpoint
                        .desktop_opened_dialogs
                        .iter()
                        .any(|dialog| dialog.matches(&closed));
                    let verified_owner_closed = closed_owner.as_ref().is_some_and(|owner| {
                        !self.checkpoint.desktop_opened_dialogs.contains(owner)
                    });
                    self.checkpoint.desktop_opened_dialogs.retain(|dialog| {
                        !dialog.matches(&closed) && Some(dialog) != closed_owner.as_ref()
                    });
                    if self
                        .checkpoint
                        .desktop_closure_target
                        .as_ref()
                        .map_or(!intermediate_dialog || verified_owner_closed, |target| {
                            target.matches(&closed) || Some(target) == closed_owner.as_ref()
                        })
                    {
                        if self.checkpoint.desktop_closure_target.is_none() {
                            self.checkpoint.desktop_closure_target = if intermediate_dialog {
                                closed_owner
                            } else {
                                DesktopWindowIdentity::from_observation(&closed)
                            };
                        }
                        self.record_gate(
                            "desktop-terminal-closure",
                            true,
                            "Host-owned terminal receipt verifies the requested window closure.",
                        );
                    }
                }
            }
        }
        if matches!(
            tool_name,
            "search_knowledge_base"
                | "retrieve_evidence"
                | "web_search"
                | "fetch_url"
                | "browser_evidence_capture"
        ) {
            let claim = content
                .lines()
                .find(|line| !line.trim().is_empty())
                .unwrap_or("Evidence retrieval completed")
                .chars()
                .take(500)
                .collect::<String>();
            let mut source_ids = Vec::new();
            collect_source_ids(artifacts, &mut source_ids);
            for citation in crate::citations::extract_citations(content) {
                if !source_ids.contains(&citation) {
                    source_ids.push(citation);
                }
            }
            self.evidence_ledger.push(WorkflowEvidenceEntry {
                claim,
                status: "verified".to_string(),
                source_ids,
                node_id: self
                    .checkpoint
                    .active_node_ids
                    .first()
                    .cloned()
                    .unwrap_or_else(|| "runtime-evidence".to_string()),
            });
        }

        if tool_name == "judge_subagent_results"
            && source_stable
            && !self.completion_contract.controller_owned_review
        {
            let receipt = artifacts
                .filter(|value| {
                    value.get("kind").and_then(serde_json::Value::as_str)
                        == Some("subagent_judgement")
                        && value.get("verdict").and_then(serde_json::Value::as_str)
                            == Some("accepted")
                })
                .and_then(|value| value.get("reviewSource"))
                .and_then(|value| {
                    serde_json::from_value::<crate::workflow_verification::VerificationSourceState>(
                        value.clone(),
                    )
                    .ok()
                });
            if receipt.as_ref().is_some_and(|source| {
                !source.pending && self.verification_source.as_ref() == Some(source)
            }) {
                self.record_gate("independent-review", true, content);
            }
        }
        self.refresh_checkpoint();
    }

    pub fn observe_final_answer_audit(&mut self, audit: &serde_json::Value) {
        let status_for = |name: &str| {
            audit
                .get("checks")
                .and_then(serde_json::Value::as_array)
                .and_then(|checks| {
                    checks.iter().find(|check| {
                        check.get("name").and_then(serde_json::Value::as_str) == Some(name)
                    })
                })
                .and_then(|check| check.get("status"))
                .and_then(serde_json::Value::as_str)
        };
        if let Some(status) = status_for("Evidence requirement") {
            let citation_count = audit
                .get("citationCount")
                .and_then(serde_json::Value::as_u64)
                .unwrap_or_default();
            let explicit_insufficiency = audit
                .get("explicitInsufficiency")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false);
            self.record_gate(
                "evidence-sufficiency",
                status == "passed"
                    && (explicit_insufficiency
                        || citation_count >= u64::from(self.min_evidence_sources.max(1))),
                format!(
                    "Final answer evidence audit: {status}; citations={citation_count}; required={}",
                    self.min_evidence_sources
                ),
            );
        }
        if let Some(status) = status_for("Citation coverage") {
            self.record_gate(
                "citation-integrity",
                status == "passed",
                format!("Final answer citation audit: {status}"),
            );
        }
    }

    /// Stable runtime achievements for completion-repair liveness. Changing
    /// explanations, checkpoint revisions and pending states are not progress.
    pub(crate) fn completion_progress_milestones(&self) -> Vec<String> {
        let mut milestones = self
            .nodes
            .iter()
            .filter(|node| {
                self.completion_contract.require_all_nodes_succeeded
                    && node.status == WorkflowNodeStatus::Succeeded
            })
            .map(|node| format!("node:{}", node.id))
            .collect::<Vec<_>>();
        milestones.extend(
            self.verification_gates
                .iter()
                .filter(|gate| self.completion_gate_is_enforced(gate) && gate.passed == Some(true))
                .map(|gate| format!("gate:{}", gate.id)),
        );
        milestones.extend(
            self.checkpoint
                .verified_desktop_target_ids
                .iter()
                .map(|id| format!("desktop-target:{id}")),
        );
        milestones.extend(
            self.checkpoint
                .verified_browser_target_ids
                .iter()
                .map(|id| format!("browser-target:{id}")),
        );
        if self.completion_contract.require_evidence_ledger {
            milestones.extend(
                self.evidence_ledger
                    .iter()
                    .filter(|entry| entry.status == "verified")
                    .flat_map(|entry| entry.source_ids.iter())
                    .map(|source| format!("source:{source}")),
            );
        }
        milestones
    }

    pub fn completion_blockers(&self) -> Vec<String> {
        let mut blockers = if self.completion_contract.require_all_nodes_succeeded {
            self.nodes
                .iter()
                .filter(|node| !node.dependency_settled())
                .map(|node| format!("node:{}:{:?}", node.id, node.status))
                .collect::<Vec<_>>()
        } else {
            Vec::new()
        };
        blockers.extend(
            self.verification_gates
                .iter()
                .filter(|gate| self.completion_gate_is_enforced(gate) && gate.passed != Some(true))
                .map(|gate| format!("gate:{}:{:?}", gate.id, gate.passed)),
        );
        if self.completion_contract.require_evidence_ledger
            && self
                .evidence_ledger
                .iter()
                .filter(|entry| entry.status == "verified")
                .flat_map(|entry| entry.source_ids.iter())
                .collect::<HashSet<_>>()
                .len()
                < usize::from(self.min_evidence_sources.max(1))
        {
            blockers.push(format!(
                "evidenceLedger:requires{}Sources",
                self.min_evidence_sources.max(1)
            ));
        }
        blockers
    }

    fn record_executed_verification(
        &mut self,
        is_error: bool,
        artifacts: Option<&serde_json::Value>,
    ) {
        if let Some((gates, passed, detail)) =
            Self::command_verification_receipt(is_error, artifacts)
        {
            for gate in gates {
                self.record_gate(gate, passed, &detail);
            }
        }
    }

    /// Gate labels and exit state come from the shell's host-owned execution receipt.
    pub fn command_verification_receipt(
        is_error: bool,
        artifacts: Option<&serde_json::Value>,
    ) -> Option<(Vec<&'static str>, bool, String)> {
        let execution = artifacts?.get("execution")?;
        let program = execution.get("program")?.as_str()?;
        let args = execution
            .get("args")
            .and_then(serde_json::Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(serde_json::Value::as_str)
                    .map(str::to_ascii_lowercase)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let program_name = std::path::Path::new(program)
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or(program)
            .trim_end_matches(".exe")
            .trim_end_matches(".cmd")
            .to_ascii_lowercase();
        if program.contains('/') || program.contains('\\') {
            return None;
        }
        let informational_only = args.iter().any(|argument| {
            matches!(
                argument.as_str(),
                "-h" | "--help"
                    | "--version"
                    | "--no-run"
                    | "--list"
                    | "--listtests"
                    | "--collect-only"
            )
        });
        if informational_only {
            return None;
        }
        let first = args.first().map(String::as_str);
        let second = args.get(1).map(String::as_str);
        let third = args.get(2).map(String::as_str);
        let package_script = if matches!(program_name.as_str(), "npm" | "pnpm" | "yarn" | "bun") {
            if first == Some("run") {
                second
            } else {
                first
            }
        } else {
            None
        };
        let script_is = |name: &str| {
            package_script
                .is_some_and(|script| script == name || script.starts_with(&format!("{name}:")))
        };
        let npx_tool = (program_name == "npx").then_some(first).flatten();
        let python_module = matches!(program_name.as_str(), "python" | "python3" | "py")
            .then_some((first, second))
            .filter(|(flag, _)| *flag == Some("-m"))
            .and_then(|(_, module)| module);
        let mut gate_ids = Vec::new();
        if matches!(program_name.as_str(), "pytest" | "vitest" | "jest")
            || (program_name == "playwright" && first == Some("test"))
            || (program_name == "cargo" && first == Some("test"))
            || (matches!(program_name.as_str(), "go" | "dotnet") && first == Some("test"))
            || (program_name == "node" && first == Some("--test"))
            || matches!(python_module, Some("pytest" | "unittest"))
            || script_is("test")
            || matches!(npx_tool, Some("pytest" | "vitest" | "jest"))
            || (npx_tool == Some("playwright") && second == Some("test"))
        {
            gate_ids.push("tests");
        }
        if program_name == "eslint"
            || (program_name == "ruff" && first == Some("check"))
            || (program_name == "cargo" && first == Some("clippy"))
            || script_is("lint")
            || npx_tool == Some("eslint")
            || (npx_tool == Some("ruff") && second == Some("check"))
            || (python_module == Some("ruff") && third == Some("check"))
        {
            gate_ids.push("lint");
        }
        if matches!(program_name.as_str(), "tsc" | "mypy" | "pyright")
            || (program_name == "cargo" && first == Some("check"))
            || script_is("typecheck")
            || script_is("type-check")
            || matches!(npx_tool, Some("tsc" | "mypy" | "pyright"))
            || matches!(python_module, Some("mypy" | "pyright"))
        {
            gate_ids.push("typecheck");
        }
        if (program_name == "cargo" && first == Some("build"))
            || (matches!(program_name.as_str(), "go" | "dotnet") && first == Some("build"))
            || script_is("build")
            || script_is("compile")
            || script_is("package")
            || python_module == Some("build")
            || (program_name == "cmake" && first == Some("--build"))
            || (program_name == "make" && (first.is_none() || first == Some("all")))
        {
            gate_ids.push("build");
        }
        let exit_code = execution
            .get("exitCode")
            .and_then(serde_json::Value::as_i64);
        let timed_out = execution
            .get("timedOut")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false);
        let passed = !is_error && exit_code == Some(0) && !timed_out;
        let command = format!("{} {}", program_name, args.join(" "));
        (!gate_ids.is_empty()).then(|| {
            (
                gate_ids,
                passed,
                format!(
                    "Runtime command `{}` exited {:?}.",
                    command.trim(),
                    exit_code
                ),
            )
        })
    }

    pub fn start_node(&mut self, node_id: &str) -> Result<(), String> {
        if !self.ready_node_ids().iter().any(|id| id == node_id) {
            return Err(format!("Workflow node '{node_id}' is not ready."));
        }
        let node = self
            .nodes
            .iter_mut()
            .find(|node| node.id == node_id)
            .expect("ready workflow node exists");
        node.status = WorkflowNodeStatus::Running;
        node.attempts = node.attempts.saturating_add(1);
        self.refresh_checkpoint();
        Ok(())
    }

    pub fn complete_node(
        &mut self,
        node_id: &str,
        deliverable: WorkflowDeliverable,
    ) -> Result<(), String> {
        let node = self
            .nodes
            .iter_mut()
            .find(|node| node.id == node_id)
            .ok_or_else(|| format!("Unknown workflow node '{node_id}'."))?;
        if node.status != WorkflowNodeStatus::Running {
            return Err(format!("Workflow node '{node_id}' is not running."));
        }
        for claim in &deliverable.claims {
            self.evidence_ledger.push(WorkflowEvidenceEntry {
                claim: claim.clone(),
                status: if deliverable.evidence.is_empty() {
                    "unknown".to_string()
                } else {
                    "verified".to_string()
                },
                source_ids: deliverable.evidence.clone(),
                node_id: node_id.to_string(),
            });
        }
        node.deliverable = Some(deliverable);
        node.status = WorkflowNodeStatus::Succeeded;
        self.refresh_checkpoint();
        Ok(())
    }

    pub fn fail_node(&mut self, node_id: &str, detail: &str) -> Result<bool, String> {
        let node = self
            .nodes
            .iter_mut()
            .find(|node| node.id == node_id)
            .ok_or_else(|| format!("Unknown workflow node '{node_id}'."))?;
        if node.status != WorkflowNodeStatus::Running {
            return Err(format!("Workflow node '{node_id}' is not running."));
        }
        let retry = node.attempts < node.retry_policy.max_attempts;
        node.status = if retry {
            WorkflowNodeStatus::Pending
        } else {
            WorkflowNodeStatus::Failed
        };
        node.deliverable = Some(WorkflowDeliverable {
            claims: Vec::new(),
            evidence: Vec::new(),
            files_touched: Vec::new(),
            tests: Vec::new(),
            uncertainties: vec![detail.to_string()],
        });
        self.refresh_checkpoint();
        Ok(retry)
    }

    pub fn record_gate(&mut self, gate_id: &str, passed: bool, detail: impl Into<String>) {
        if let Some(gate) = self
            .verification_gates
            .iter_mut()
            .find(|gate| gate.id == gate_id)
        {
            gate.passed = Some(passed);
            gate.detail = Some(detail.into());
        }
        self.refresh_checkpoint();
    }

    pub fn completion_allowed(&self) -> bool {
        let nodes_pass = !self.completion_contract.require_all_nodes_succeeded
            || self.nodes.iter().all(WorkflowNode::dependency_settled);
        let gates_pass = self
            .verification_gates
            .iter()
            .filter(|gate| self.completion_gate_is_enforced(gate))
            .all(|gate| gate.passed == Some(true));
        let evidence_pass = !self.completion_contract.require_evidence_ledger
            || self
                .evidence_ledger
                .iter()
                .filter(|entry| entry.status == "verified")
                .flat_map(|entry| entry.source_ids.iter())
                .collect::<HashSet<_>>()
                .len()
                >= usize::from(self.min_evidence_sources.max(1));
        nodes_pass && gates_pass && evidence_pass
    }

    fn completion_gate_is_enforced(&self, gate: &VerificationGate) -> bool {
        gate.required
            && !(self.project_verification_pending_mutation
                && matches!(
                    gate.kind,
                    VerificationGateKind::Tests
                        | VerificationGateKind::Lint
                        | VerificationGateKind::Typecheck
                        | VerificationGateKind::Build
                ))
            && (self.completion_contract.require_verification_gates
                || (self.completion_contract.require_interaction_gates
                    && gate.kind.is_interaction_observation()))
    }

    pub fn requires_completion_audit(&self) -> bool {
        self.completion_contract.require_verification_gates
            || self.completion_contract.require_interaction_gates
            || self.completion_contract.require_evidence_ledger
    }

    pub fn completion_repair_guidance(&self) -> String {
        let mut actions = Vec::new();
        if self.verification_source.as_ref().is_some_and(|s| s.pending) {
            actions.push("workspace evidence is unsettled (a file can be locked or changing). Inspect existing activities and wait for their completion before checking the settled files. Do not restart commands or remove locks");
        }
        if !self.completion_contract.controller_owned_review
            && self.verification_gates.iter().any(|gate| {
                gate.id == "independent-review"
                    && self.completion_gate_is_enforced(gate)
                    && gate.passed != Some(true)
            })
        {
            actions.push("obtain an independent reviewer result for the final unchanged files and call judge_subagent_results on it. Only an accepted judgement with matching reviewSource satisfies the review. Resolve reported issues first");
        }
        if self.verification_gates.iter().any(|gate| {
            self.completion_gate_is_enforced(gate)
                && gate.kind == VerificationGateKind::BrowserVisualObservation
                && gate.passed != Some(true)
        }) {
            actions.push(
                "serve or render the artifact and call browser_evidence_capture after the last file or process mutation",
            );
        }
        if self.verification_gates.iter().any(|gate| {
            self.completion_gate_is_enforced(gate)
                && gate.kind == VerificationGateKind::BrowserSessionObservation
                && gate.passed != Some(true)
        }) {
            actions.push(if self
                .completion_contract
                .browser_terminal_closure_evidence
                .is_required()
            {
                "perform the explicitly requested browser closure and retain its target-bound terminal receipt; if a renderable tab remains, obtain a fresh screenshot with computer_use action=observe and target.kind=browser"
            } else {
                "use computer_use with target.kind=browser for the requested navigation or interaction and obtain its fresh screenshot-bearing observation"
            });
        }
        if self.verification_gates.iter().any(|gate| {
            self.completion_gate_is_enforced(gate)
                && gate.kind == VerificationGateKind::BrowserTerminalClosure
                && gate.passed != Some(true)
        }) {
            actions.push(match self
                .completion_contract
                .browser_terminal_closure_evidence
            {
                BrowserTerminalClosureRequirement::AllTabs => {
                    "continue closing explicitly targeted tabs until a typed close_tab receipt reports remainingTabCount 0"
                }
                _ => {
                    "perform the explicitly requested close_tab or close_session against its exact target and retain the typed successful closure receipt"
                }
            });
        }
        if self.verification_gates.iter().any(|gate| {
            self.completion_gate_is_enforced(gate)
                && gate.kind == VerificationGateKind::DesktopOverview
                && gate.passed != Some(true)
        }) {
            actions.push("capture the requested full desktop with computer_use action=observe and target.kind=desktop");
        }
        if self.verification_gates.iter().any(|gate| {
            self.completion_gate_is_enforced(gate)
                && gate.kind == VerificationGateKind::DesktopObservation
                && gate.passed != Some(true)
        }) {
            actions.push(
                "inspect the verified post-action observation, or call computer_use with action=observe and target.kind=window for each exact target.window_id; do not replay the action",
            );
        }
        if self.verification_gates.iter().any(|gate| {
            self.completion_gate_is_enforced(gate)
                && gate.kind == VerificationGateKind::DesktopTerminalClosure
                && gate.passed != Some(true)
        }) {
            actions.push("complete the explicitly requested window close and retain its exact-target host closure receipt; capture failure alone is not closure evidence");
        }
        if actions.is_empty() {
            actions.push(
                "run the required checks, record exact passed or failed outcomes, and use an independent reviewer when required",
            );
        }
        let pending_closure = self.checkpoint.desktop_closure_target.as_ref().filter(|_| {
            self.verification_gates.iter().any(|gate| {
                gate.kind == VerificationGateKind::DesktopTerminalClosure
                    && gate.required
                    && gate.passed != Some(true)
            })
        });
        let targets = self
            .checkpoint
            .desktop_observation_targets
            .iter()
            .map(|target| target.window_id.to_string())
            .collect::<Vec<_>>();
        let browser_targets = self
            .checkpoint
            .browser_observation_targets
            .iter()
            .map(|target| {
                format!(
                    "target.session_id={}, target.tab_id={}",
                    target.session_id, target.tab_id
                )
            })
            .collect::<Vec<_>>();
        format!(
            "Resolve the enforced completion contract with concrete tool results: {}. A pending, claimed, or skipped check is not success.",
            actions.join("; ")
        ) + &pending_closure.map(|target| format!(" The requested closure target remains window_id={}.", target.window_id)).unwrap_or_default()
          + &if targets.is_empty() { String::new() } else {
            format!(" Pending exact window_id values: {}.", targets.join(", "))
        } + &if browser_targets.is_empty() { String::new() } else {
            format!(" Observe existing browser targets with computer_use action=observe and target.kind=browser: {}. If missing after restart, use action=list_tabs with the same exact target.session_id and target.tab_id for host-confirmed presence. Never repeat create_session/open_tab to reconcile the old action.", browser_targets.join("; "))
        }
    }

    pub fn requires_runtime_write_isolation(&self) -> bool {
        self.verification_gates
            .iter()
            .any(|gate| gate.required && gate.kind == VerificationGateKind::WriteIsolation)
    }

    fn remove_reconnaissance_nodes(&mut self) {
        let mut removed = HashSet::new();
        self.nodes.retain(|node| {
            if node.phase == "reconnaissance" {
                removed.insert(node.id.clone());
                false
            } else {
                true
            }
        });
        for node in &mut self.nodes {
            node.dependencies.retain(|id| !removed.contains(id));
        }
    }

    /// For a fresh interactive turn, transfer only optional read jobs to
    /// the host's tracked worker queue. Parent verification gates stay in
    /// force. A resumed, required or already-started wave keeps its owner.
    pub(crate) fn detach_initial_reconnaissance(&mut self) -> bool {
        let mut count = 0;
        for node in self.nodes.iter().filter(|n| n.phase == "reconnaissance") {
            if node.origin != WorkflowNodeOrigin::RuntimeReconnaissance
                || node.requirement != WorkflowNodeRequirement::Advisory
                || node.status != WorkflowNodeStatus::Pending
                || node.attempts != 0
            {
                return false;
            }
            count += 1;
        }
        if count != 2 {
            return false;
        }
        self.remove_reconnaissance_nodes();
        self.refresh_checkpoint();
        true
    }

    /// Reconciles planner output with the stronger runtime contract of an
    /// unattended isolated patch. This removes delegation-only nodes that the
    /// sandboxed schedule cannot execute and makes worktree promotion plus a
    /// controller-owned independent patch review authoritative even when the
    /// planner underpredicts mutation.
    pub fn configure_for_scheduled_isolated_patch(&mut self) {
        self.project_verification_pending_mutation = false;
        self.completion_contract.controller_owned_review = true;
        self.remove_reconnaissance_nodes();
        for node in &mut self.nodes {
            node.allowed_tools.retain(|tool| {
                !matches!(
                    tool.as_str(),
                    "spawn_subagent" | "spawn_subagent_batch" | "judge_subagent_results"
                )
            });
        }
        ensure_required_gate(
            &mut self.verification_gates,
            "write-isolation",
            VerificationGateKind::WriteIsolation,
            "Scheduled isolated patches require controller-owned worktree promotion.",
        );
        ensure_required_gate(
            &mut self.verification_gates,
            "independent-review",
            VerificationGateKind::IndependentReview,
            "Scheduled isolated patches require the controller's non-delegating Git patch review.",
        );
        self.completion_contract.require_all_nodes_succeeded = true;
        self.completion_contract.require_verification_gates = true;
        self.refresh_checkpoint();
    }

    /// Returns true only when a controller review can be the final read of the
    /// patch before promotion. Excluding the review and promotion gates avoids
    /// circularity while preventing later repair mutations from invalidating a
    /// review that ran too early.
    pub fn ready_for_runtime_independent_review(&self) -> bool {
        let nodes_pass = !self.completion_contract.require_all_nodes_succeeded
            || self.nodes.iter().all(WorkflowNode::dependency_settled);
        let prerequisite_gates_pass = self
            .verification_gates
            .iter()
            .filter(|gate| {
                gate.required
                    && !matches!(
                        gate.kind,
                        VerificationGateKind::IndependentReview
                            | VerificationGateKind::WriteIsolation
                    )
            })
            .all(|gate| gate.passed == Some(true));
        let evidence_pass = !self.completion_contract.require_evidence_ledger
            || self
                .evidence_ledger
                .iter()
                .filter(|entry| entry.status == "verified")
                .flat_map(|entry| entry.source_ids.iter())
                .collect::<HashSet<_>>()
                .len()
                >= usize::from(self.min_evidence_sources.max(1));
        nodes_pass && prerequisite_gates_pass && evidence_pass
    }

    /// Plan Mode produces an approval handoff and never executes the compiled
    /// mutation workflow. Keep the IR as read-only planning context without
    /// requiring execution nodes, process isolation, or release gates.
    pub fn configure_for_plan_mode(&mut self) {
        for node in &mut self.nodes {
            node.phase = "planning".to_string();
            node.isolation = WorkflowIsolation::SharedReadOnly;
            node.write_scope.clear();
            node.allowed_tools.retain(|tool| {
                !tool_may_mutate_workspace(tool)
                    && !matches!(
                        tool.as_str(),
                        "spawn_subagent"
                            | "spawn_subagent_batch"
                            | "judge_subagent_results"
                            | "record_verification"
                    )
            });
        }
        self.verification_gates.clear();
        self.completion_contract = WorkflowCompletionContract {
            controller_owned_review: false,
            require_all_nodes_succeeded: false,
            require_verification_gates: false,
            require_evidence_ledger: false,
            require_interaction_gates: false,
            browser_terminal_closure_evidence: BrowserTerminalClosureRequirement::NotRequired,
            desktop_terminal_closure_evidence: false,
        };
        self.refresh_checkpoint();
    }

    /// Bind execution gates to tooling detected by the controller before the
    /// model can mutate the project. Unsupported categories remain visible as
    /// controller-validated not-applicable gates and cannot deadlock a run.
    pub fn configure_project_verification_support(&mut self, support: ProjectVerificationSupport) {
        for gate in &mut self.verification_gates {
            let supported = match gate.kind {
                VerificationGateKind::Tests => Some(support.tests),
                VerificationGateKind::Lint => Some(support.lint),
                VerificationGateKind::Typecheck => Some(support.typecheck),
                VerificationGateKind::Build => Some(support.build),
                _ => None,
            };
            let Some(supported) = supported else {
                continue;
            };
            if gate.required == supported && gate.passed == Some(true) {
                continue;
            }
            gate.required = supported;
            gate.passed = (!supported).then_some(true);
            gate.detail = Some(if supported {
                "Controller detected applicable project tooling; a successful runtime command is required."
                    .to_string()
            } else {
                "Controller marked this gate not applicable because no matching project tooling was detected before execution."
                    .to_string()
            });
        }
        self.refresh_checkpoint();
    }

    pub fn ready_to_promote_isolated_writes(&self) -> bool {
        let nodes_pass = !self.completion_contract.require_all_nodes_succeeded
            || self.nodes.iter().all(WorkflowNode::dependency_settled);
        let other_gates_pass = self
            .verification_gates
            .iter()
            .filter(|gate| gate.required && gate.kind != VerificationGateKind::WriteIsolation)
            .all(|gate| gate.passed == Some(true));
        let evidence_pass = !self.completion_contract.require_evidence_ledger
            || self
                .evidence_ledger
                .iter()
                .filter(|entry| entry.status == "verified")
                .flat_map(|entry| entry.source_ids.iter())
                .collect::<HashSet<_>>()
                .len()
                >= usize::from(self.min_evidence_sources.max(1));
        nodes_pass && other_gates_pass && evidence_pass
    }

    pub fn record_runtime_write_isolation(&mut self, passed: bool, detail: impl Into<String>) {
        self.record_gate("write-isolation", passed, detail);
    }

    pub fn record_runtime_independent_review(&mut self, passed: bool, detail: impl Into<String>) {
        self.record_gate("independent-review", passed, detail);
    }

    pub fn to_prompt_section(&self) -> String {
        let workflow = serde_json::to_string_pretty(self).unwrap_or_else(|_| "{}".to_string());
        format!(
            "## Runtime Workflow IR\n\n\
             The runtime compiled and validated this versioned DAG. Follow node dependencies, return structured deliverables, and do not bypass required verification gates. Runtime checkpoints and retry limits are authoritative.\n\n\
             ```json\n{workflow}\n```"
        )
    }

    pub(crate) fn refresh_checkpoint(&mut self) {
        self.checkpoint.revision = self.checkpoint.revision.saturating_add(1);
        self.checkpoint.completed_node_ids = self
            .nodes
            .iter()
            .filter(|node| node.status == WorkflowNodeStatus::Succeeded)
            .map(|node| node.id.clone())
            .collect();
        self.checkpoint.active_node_ids = self
            .nodes
            .iter()
            .filter(|node| node.status == WorkflowNodeStatus::Running)
            .map(|node| node.id.clone())
            .collect();
        self.checkpoint.failed_node_ids = self
            .nodes
            .iter()
            .filter(|node| node.status == WorkflowNodeStatus::Failed)
            .map(|node| node.id.clone())
            .collect();
    }
}

pub(crate) fn is_verified_browser_visual_observation(
    tool_name: &str,
    artifacts: Option<&serde_json::Value>,
) -> bool {
    let Some(artifacts) = artifacts else {
        return false;
    };
    let nested_kind = artifacts
        .pointer("/artifacts/kind")
        .or_else(|| artifacts.get("kind"))
        .and_then(serde_json::Value::as_str);
    match tool_name {
        "browser_evidence_capture" => {
            nested_kind == Some("browserEvidenceCapture")
                && (artifacts
                    .pointer("/artifacts/visual/screenshotAttached")
                    .or_else(|| artifacts.pointer("/visual/screenshotAttached"))
                    .and_then(serde_json::Value::as_bool)
                    == Some(true)
                    || has_nonempty_string_at(
                        artifacts,
                        &[
                            "/data/screenshotHash",
                            "/data/screenshot/hash",
                            "/artifacts/capture/screenshotHash",
                        ],
                    ))
        }
        "browser_session" => {
            nested_kind == Some("browserObservation")
                && has_nonempty_string_at(
                    artifacts,
                    &[
                        "/data/screenshotHash",
                        "/data/screenshot/contentHash",
                        "/artifacts/observation/screenshotHash",
                        "/artifacts/observation/screenshot/contentHash",
                    ],
                )
        }
        _ => false,
    }
}

pub(crate) fn browser_control_target(
    arguments: Option<&str>,
    artifacts: Option<&serde_json::Value>,
) -> Option<BrowserObservationTarget> {
    let args: serde_json::Value = serde_json::from_str(arguments?).ok()?;
    let receipt = artifacts?;
    let action = args.get("action")?.as_str()?;
    let opened = matches!(action, "create_session" | "open_tab")
        && receipt.get("kind").and_then(serde_json::Value::as_str) == Some("browserOpenReceipt")
        && receipt.get("action").and_then(serde_json::Value::as_str) == Some(action)
        && receipt.get("opened").and_then(serde_json::Value::as_bool) == Some(true)
        && receipt
            .get("observationPending")
            .and_then(serde_json::Value::as_bool)
            == Some(true);
    let get = |camel: &str, snake: &str| {
        if opened {
            receipt.get(camel)
        } else {
            args.get(snake).or_else(|| args.get(camel))
        }
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned)
    };
    let target = BrowserObservationTarget {
        session_id: get("sessionId", "session_id")?,
        tab_id: get("tabId", "tab_id")?,
        consumed_observation_id: args
            .get("observation_id")
            .or_else(|| args.get("observationId"))
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned),
        opened_without_observation: opened,
        observation_not_before_ms: Some(chrono::Utc::now().timestamp_millis()),
    };
    (target.is_bound() && (opened || tool_result_effect_may_have_occurred(artifacts)))
        .then_some(target)
}

pub(crate) fn browser_observation_matches(
    target: &BrowserObservationTarget,
    arguments: Option<&str>,
    artifacts: Option<&serde_json::Value>,
) -> bool {
    if normalized_tool_action(arguments).as_deref() != Some("observe")
        || !is_verified_browser_visual_observation("browser_session", artifacts)
    {
        return false;
    }
    let Some(data) = artifacts.and_then(|value| {
        value
            .get("data")
            .or_else(|| value.pointer("/artifacts/observation"))
    }) else {
        return false;
    };
    let Some(observation) = data
        .get("observationId")
        .and_then(serde_json::Value::as_str)
        .filter(|value| !value.is_empty())
    else {
        return false;
    };
    target.is_bound()
        && data.get("sessionId").and_then(serde_json::Value::as_str)
            == Some(target.session_id.as_str())
        && data.get("tabId").and_then(serde_json::Value::as_str) == Some(target.tab_id.as_str())
        && target.consumed_observation_id.as_deref() != Some(observation)
        && target.observation_not_before_ms.is_none_or(|minimum| {
            data.get("capturedAtMs")
                .and_then(serde_json::Value::as_i64)
                .is_some_and(|captured| captured >= minimum)
        })
        && serde_json::from_str::<serde_json::Value>(arguments.unwrap_or_default())
            .ok()
            .is_some_and(|args| {
                args.get("session_id")
                    .or_else(|| args.get("sessionId"))
                    .and_then(serde_json::Value::as_str)
                    == Some(target.session_id.as_str())
                    && args
                        .get("tab_id")
                        .or_else(|| args.get("tabId"))
                        .and_then(serde_json::Value::as_str)
                        == Some(target.tab_id.as_str())
            })
}

fn browser_absence_matches(
    target: &BrowserObservationTarget,
    arguments: Option<&str>,
    artifacts: Option<&serde_json::Value>,
) -> bool {
    if normalized_tool_action(arguments).as_deref() != Some("list_tabs") {
        return false;
    }
    let Some(data) = artifacts.and_then(|value| {
        value
            .get("data")
            .or_else(|| value.pointer("/artifacts"))
            .or(Some(value))
    }) else {
        return false;
    };
    let Some(args) =
        arguments.and_then(|args| serde_json::from_str::<serde_json::Value>(args).ok())
    else {
        return false;
    };
    data.get("kind").and_then(serde_json::Value::as_str) == Some("browserTargetPresence")
        && data.get("present").and_then(serde_json::Value::as_bool) == Some(false)
        && data
            .get("goalVerified")
            .and_then(serde_json::Value::as_bool)
            == Some(false)
        && data.get("sessionId").and_then(serde_json::Value::as_str)
            == Some(target.session_id.as_str())
        && data.get("tabId").and_then(serde_json::Value::as_str) == Some(target.tab_id.as_str())
        && args
            .get("sessionId")
            .or_else(|| args.get("session_id"))
            .and_then(serde_json::Value::as_str)
            == Some(target.session_id.as_str())
        && args
            .get("tabId")
            .or_else(|| args.get("tab_id"))
            .and_then(serde_json::Value::as_str)
            == Some(target.tab_id.as_str())
        && data
            .get("checkedAtMs")
            .and_then(serde_json::Value::as_i64)
            .is_some_and(|time| {
                time > 0
                    && target
                        .observation_not_before_ms
                        .is_none_or(|minimum| time >= minimum)
            })
}

pub(crate) fn desktop_control_target(
    arguments: Option<&str>,
    artifacts: Option<&serde_json::Value>,
) -> Option<DesktopObservationTarget> {
    let arguments =
        arguments.and_then(|value| serde_json::from_str::<serde_json::Value>(value).ok());
    let data = artifacts.and_then(|value| value.get("data")).or(artifacts);
    let window_id = arguments
        .as_ref()
        .and_then(|value| value.get("window_id").or_else(|| value.get("windowId")))
        .and_then(serde_json::Value::as_u64)
        .or_else(|| {
            data.and_then(|value| value.get("windowId"))
                .and_then(serde_json::Value::as_u64)
        })?;
    (window_id > 0).then(|| DesktopObservationTarget {
        window_id,
        target_identity: data
            .and_then(|value| value.get("targetIdentity"))
            .and_then(serde_json::Value::as_str)
            .filter(|value| !value.is_empty())
            .map(str::to_owned),
        consumed_observation_id: data
            .and_then(|value| value.get("consumedObservationId"))
            .and_then(serde_json::Value::as_str)
            .filter(|value| !value.is_empty() && *value != "<observation-token-redacted>")
            .or_else(|| {
                arguments
                    .as_ref()
                    .and_then(|value| {
                        value
                            .get("observation_id")
                            .or_else(|| value.get("observationId"))
                    })
                    .and_then(serde_json::Value::as_str)
                    .filter(|value| !value.is_empty() && *value != "<observation-token-redacted>")
            })
            .map(str::to_owned),
        observation_not_before_ms: None,
    })
}

pub(crate) fn transfer_desktop_observation_target(
    pending: &mut Vec<DesktopObservationTarget>,
    source: &DesktopObservationTarget,
    destination: DesktopObservationTarget,
) {
    pending.retain(|target| {
        target.window_id != source.window_id
            || target.target_identity != source.target_identity
            || target.consumed_observation_id != source.consumed_observation_id
    });
    if let Some(existing) = pending.iter_mut().find(|target| {
        target.window_id == destination.window_id
            && target.target_identity == destination.target_identity
    }) {
        existing.observation_not_before_ms = existing
            .observation_not_before_ms
            .max(destination.observation_not_before_ms);
    } else {
        pending.push(destination);
    }
}

pub(crate) fn verified_desktop_modal_handoff(
    arguments: Option<&str>,
    artifacts: Option<&serde_json::Value>,
) -> Option<(DesktopObservationTarget, DesktopObservationTarget, bool)> {
    use serde_json::Value;
    let artifacts = artifacts?;
    let data = artifacts.get("data")?;
    let kind = artifacts
        .pointer("/artifacts/kind")
        .or_else(|| artifacts.get("kind"))
        .and_then(Value::as_str);
    if kind != Some("computerControl")
        && data.get("kind").and_then(Value::as_str) != Some("computerControlReceipt")
    {
        return None;
    }
    let source = desktop_control_target(arguments, Some(artifacts))?;
    let identity = source.target_identity.as_deref()?;
    let consumed = source.consumed_observation_id.as_deref()?;
    let action = data
        .get("actionReceiptId")
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty())?;
    if data.get("inputDelivered").and_then(Value::as_bool) != Some(true)
        || data.get("targetVerified").and_then(Value::as_bool) != Some(true)
        || data.get("deliveryStatus").and_then(Value::as_str) != Some("delivered")
        || data.get("windowId").and_then(Value::as_u64) != Some(source.window_id)
        || data.get("consumedObservationId").and_then(Value::as_str) != Some(consumed)
    {
        return None;
    }
    let child = data
        .get("modalChildTarget")
        .filter(|value| !value.is_null());
    let closed = data
        .get("modalOwnerHandoffReceipt")
        .filter(|value| !value.is_null());
    let (destination, not_before, opened) = match (child, closed) {
        (Some(child), None) => {
            if data.get("effect").and_then(Value::as_str) != Some("modal_child_handoff")
                || child
                    .get("ownerRelationshipVerified")
                    .and_then(Value::as_bool)
                    != Some(true)
            {
                return None;
            }
            (child, child.get("observationNotBeforeMs")?.as_i64()?, true)
        }
        (None, Some(receipt)) => {
            if receipt.get("kind").and_then(Value::as_str) != Some("computerModalOwnerHandoff")
                || receipt.get("windowId").and_then(Value::as_u64) != Some(source.window_id)
                || receipt.get("targetIdentity").and_then(Value::as_str) != Some(identity)
                || receipt.get("consumedObservationId").and_then(Value::as_str) != Some(consumed)
                || receipt.get("actionReceiptId").and_then(Value::as_str) != Some(action)
                || receipt.get("windowExists").and_then(Value::as_bool) != Some(false)
                || receipt.get("inputDelivered").and_then(Value::as_bool) != Some(true)
                || receipt
                    .get("ownerRelationshipVerified")
                    .and_then(Value::as_bool)
                    != Some(true)
                || receipt
                    .get("ownerObservedBeforeAction")
                    .and_then(Value::as_bool)
                    != Some(true)
            {
                return None;
            }
            (
                receipt.get("owner")?,
                receipt.get("ownerObservationNotBeforeMs")?.as_i64()?,
                false,
            )
        }
        _ => return None,
    };
    let destination_id = destination.get("windowId")?.as_u64()?;
    let destination_identity = destination.get("targetIdentity")?.as_str()?.trim();
    if destination_id == 0
        || destination_id == source.window_id
        || destination_identity.is_empty()
        || destination_identity == identity
        || not_before <= 0
    {
        return None;
    }
    Some((
        source,
        DesktopObservationTarget {
            window_id: destination_id,
            target_identity: Some(destination_identity.to_owned()),
            consumed_observation_id: None,
            observation_not_before_ms: Some(not_before),
        },
        opened,
    ))
}

pub(crate) fn verified_desktop_terminal_closure(
    arguments: Option<&str>,
    artifacts: Option<&serde_json::Value>,
) -> Option<DesktopObservationTarget> {
    let artifacts = artifacts?;
    let data = artifacts.get("data")?;
    let kind = artifacts
        .pointer("/artifacts/kind")
        .or_else(|| artifacts.get("kind"))
        .and_then(serde_json::Value::as_str);
    if kind != Some("computerControl")
        && data.get("kind").and_then(serde_json::Value::as_str) != Some("computerControlReceipt")
    {
        return None;
    }
    let target = desktop_control_target(arguments, Some(artifacts))?;
    let identity = target.target_identity.as_deref()?;
    let receipt = data.get("terminalWindowReceipt")?;
    let receipt_id = data
        .get("actionReceiptId")
        .and_then(serde_json::Value::as_str)
        .filter(|value| !value.is_empty())?;
    (data
        .get("inputDelivered")
        .and_then(serde_json::Value::as_bool)
        == Some(true)
        && data
            .get("targetVerified")
            .and_then(serde_json::Value::as_bool)
            == Some(true)
        && receipt.get("kind").and_then(serde_json::Value::as_str) == Some("computerWindowClosure")
        && receipt
            .get("windowExists")
            .and_then(serde_json::Value::as_bool)
            == Some(false)
        && receipt
            .get("inputDelivered")
            .and_then(serde_json::Value::as_bool)
            == Some(true)
        && receipt.get("windowId").and_then(serde_json::Value::as_u64) == Some(target.window_id)
        && receipt
            .get("targetIdentity")
            .and_then(serde_json::Value::as_str)
            == Some(identity)
        && receipt
            .get("actionReceiptId")
            .and_then(serde_json::Value::as_str)
            == Some(receipt_id))
    .then_some(target)
}

fn desktop_terminal_closure_requested(plan: &AgentTaskPlan) -> bool {
    plan.interaction_requirements.desktop_interaction
        && crate::tool_visibility_policy::query_requests_desktop_terminal_closure(&plan.objective)
}
pub(crate) fn desktop_observation_matches(
    target: &DesktopObservationTarget,
    observation: &serde_json::Value,
) -> bool {
    let window_id = observation
        .get("windowId")
        .or_else(|| observation.pointer("/window/id"))
        .and_then(serde_json::Value::as_u64);
    let observation_id = observation
        .get("observationId")
        .and_then(serde_json::Value::as_str)
        .filter(|value| !value.is_empty());
    window_id == Some(target.window_id)
        && observation_id.is_some()
        && observation_id != target.consumed_observation_id.as_deref()
        && target.observation_not_before_ms.is_none_or(|not_before| {
            observation
                .get("observationCapturedAtMs")
                .and_then(serde_json::Value::as_i64)
                .is_some_and(|captured| captured > not_before)
        })
        && target.target_identity.as_deref().is_none_or(|identity| {
            observation
                .get("targetIdentity")
                .and_then(serde_json::Value::as_str)
                == Some(identity)
        })
}

/// Accept only the native host's delivered action plus its same-target fresh
/// capture. A claimed effect, screenshot hash alone, or failed capture is not
/// enough. The sanitized durable receipt keeps this decision, not screen text.
pub(crate) fn verified_post_action_desktop_observation(
    arguments: Option<&str>,
    artifacts: Option<&serde_json::Value>,
) -> bool {
    let Some(artifacts) = artifacts else {
        return false;
    };
    let Some(data) = artifacts.get("data") else {
        return false;
    };
    let kind = artifacts
        .pointer("/artifacts/kind")
        .or_else(|| artifacts.get("kind"))
        .and_then(serde_json::Value::as_str);
    let receipt =
        data.get("kind").and_then(serde_json::Value::as_str) == Some("computerControlReceipt");
    if (kind != Some("computerControl") && !receipt)
        || data
            .get("inputDelivered")
            .and_then(serde_json::Value::as_bool)
            != Some(true)
        || data
            .get("targetVerified")
            .and_then(serde_json::Value::as_bool)
            != Some(true)
        || data
            .get("deliveryStatus")
            .and_then(serde_json::Value::as_str)
            != Some("delivered")
        || !has_nonempty_string_at(data, &["/actionReceiptId"])
        || data
            .get("observationError")
            .is_some_and(|value| !value.is_null())
    {
        return false;
    }
    let Some(target) = desktop_control_target(arguments, Some(artifacts)) else {
        return false;
    };
    if target.target_identity.is_none() {
        return false;
    }
    let Some(observation_id) = data
        .get("observationId")
        .and_then(serde_json::Value::as_str)
        .filter(|value| !value.is_empty())
    else {
        return false;
    };
    if receipt {
        return data
            .get("postActionObservationVerified")
            .and_then(serde_json::Value::as_bool)
            == Some(true)
            && has_nonempty_string_at(data, &["/screenshotHash"])
            && desktop_observation_matches(&target, data);
    }
    let Some(observation) = data.get("observation") else {
        return false;
    };
    observation
        .get("observationId")
        .and_then(serde_json::Value::as_str)
        == Some(observation_id)
        && has_nonempty_string_at(observation, &["/screenshotHash"])
        && desktop_observation_matches(&target, observation)
}

pub(crate) fn is_verified_desktop_observation(
    tool_arguments: Option<&str>,
    artifacts: Option<&serde_json::Value>,
) -> bool {
    matches!(
        normalized_tool_action(tool_arguments).as_deref(),
        Some("capture_window" | "wait_for_change")
    ) && artifacts.is_some_and(is_desktop_screenshot_receipt)
}

fn is_desktop_screenshot_receipt(artifacts: &serde_json::Value) -> bool {
    let nested_kind = artifacts
        .pointer("/artifacts/kind")
        .or_else(|| artifacts.get("kind"))
        .and_then(serde_json::Value::as_str);
    let receipt_kind = artifacts
        .pointer("/data/kind")
        .and_then(serde_json::Value::as_str);
    (nested_kind == Some("computerObservation")
        || receipt_kind == Some("computerObservationReceipt"))
        && has_nonempty_string_at(
            artifacts,
            &[
                "/data/screenshotHash",
                "/data/observation/screenshotHash",
                "/screenshotHash",
                "/observation/screenshotHash",
            ],
        )
}

fn normalized_tool_action(tool_arguments: Option<&str>) -> Option<String> {
    tool_arguments
        .and_then(|arguments| serde_json::from_str::<serde_json::Value>(arguments).ok())
        .and_then(|arguments| {
            arguments
                .get("action")
                .and_then(serde_json::Value::as_str)
                .map(|action| action.trim().to_ascii_lowercase())
        })
}

fn presented_preview_target(artifacts: &serde_json::Value) -> Option<BrowserObservationTarget> {
    let receipt = artifacts.get("artifacts").unwrap_or(artifacts);
    if receipt.get("kind")?.as_str()? != "nexaPreview" {
        return None;
    }
    let browser = receipt.pointer("/receipt/browser")?;
    if browser.get("readiness")?.as_str()? != "presented" {
        return None;
    }
    let target = BrowserObservationTarget {
        session_id: browser.get("sessionId")?.as_str()?.to_owned(),
        tab_id: browser.get("tabId")?.as_str()?.to_owned(),
        consumed_observation_id: None,
        opened_without_observation: true,
        observation_not_before_ms: None,
    };
    target.is_bound().then_some(target)
}

fn browser_session_action_invalidates_observation(tool_arguments: Option<&str>) -> bool {
    match normalized_tool_action(tool_arguments).as_deref() {
        // Inventory calls do not change the shared page, and observe is the
        // usual read authorized to establish a fresh pixel completion gate.
        Some("list_sessions" | "list_tabs" | "observe") | None => false,
        // Every other successful browser_session action either changes the
        // session/tab/page or advances visible interaction state. Treat future
        // actions fail-closed so a newly added mutation cannot reuse old pixels.
        Some(_) => true,
    }
}

fn verified_browser_opening_observation(
    arguments: Option<&str>,
    artifacts: Option<&serde_json::Value>,
) -> bool {
    let Some(action) = normalized_tool_action(arguments) else {
        return false;
    };
    if !matches!(action.as_str(), "create_session" | "open_tab") {
        return false;
    }
    let Some(artifacts) = artifacts else {
        return false;
    };
    let Some(receipt) = artifacts.pointer("/artifacts/openingObservation") else {
        return false;
    };
    let Some(data) = artifacts.get("data") else {
        return false;
    };
    if receipt.get("action").and_then(serde_json::Value::as_str) != Some(action.as_str()) {
        return false;
    }
    ["sessionId", "tabId", "observationId"]
        .into_iter()
        .all(|key| {
            data.get(key)
                .and_then(serde_json::Value::as_str)
                .is_some_and(|value| {
                    !value.trim().is_empty()
                        && receipt.get(key).and_then(serde_json::Value::as_str) == Some(value)
                })
        })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VerifiedBrowserTerminalClosure {
    Session,
    Tab { remaining_tab_count: u64 },
}

impl VerifiedBrowserTerminalClosure {
    fn detail(self) -> &'static str {
        match self {
            Self::Session => {
                "Typed browser-session closure receipt proves the requested session close was performed."
            }
            Self::Tab { .. } => {
                "Typed browser-tab closure receipt proves the requested tab close was performed."
            }
        }
    }

    fn removes_final_renderable_target(self) -> bool {
        matches!(
            self,
            Self::Session
                | Self::Tab {
                    remaining_tab_count: 0
                }
        )
    }

    fn terminal_observation_detail(self) -> &'static str {
        match self {
            Self::Session => {
                "Typed browser-session closure receipt confirms no renderable session target remains."
            }
            Self::Tab {
                remaining_tab_count: 0,
            } => {
                "Typed final-tab closure receipt confirms no renderable tab remains in the session."
            }
            Self::Tab { .. } => {
                "A remaining browser tab still requires a fresh screenshot-bearing observation."
            }
        }
    }
}

fn verified_browser_terminal_closure_receipt(
    requirement: BrowserTerminalClosureRequirement,
    tool_name: &str,
    tool_arguments: Option<&str>,
    artifacts: Option<&serde_json::Value>,
) -> Option<VerifiedBrowserTerminalClosure> {
    if tool_name != "browser_session" {
        return None;
    }
    let arguments = tool_arguments
        .and_then(|arguments| serde_json::from_str::<serde_json::Value>(arguments).ok())?;
    let action = arguments
        .get("action")
        .and_then(serde_json::Value::as_str)?
        .trim()
        .to_ascii_lowercase();
    let artifacts = artifacts?;
    let receipt = [
        artifacts.get("artifacts"),
        artifacts.get("data"),
        Some(artifacts),
    ]
    .into_iter()
    .flatten()
    .find(|value| value.get("kind").is_some())?;

    let identity_matches = |field: &str| {
        let Some(expected) = arguments
            .get(field)
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
        else {
            return false;
        };
        let Some(actual) = receipt
            .get(field)
            .and_then(serde_json::Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
        else {
            return false;
        };
        expected == actual
    };

    match action.as_str() {
        "close_session"
            if requirement.allows_session()
                && receipt.get("kind").and_then(serde_json::Value::as_str)
                    == Some("browserSessionClosed")
                && receipt
                    .get("sessionClosed")
                    .and_then(serde_json::Value::as_bool)
                    == Some(true)
                && identity_matches("sessionId") =>
        {
            Some(VerifiedBrowserTerminalClosure::Session)
        }
        "close_tab"
            if receipt.get("kind").and_then(serde_json::Value::as_str)
                == Some("browserTabClosed")
                && receipt
                    .get("tabClosed")
                    .and_then(serde_json::Value::as_bool)
                    == Some(true)
                && identity_matches("sessionId")
                && identity_matches("tabId") =>
        {
            let remaining_tab_count = receipt
                .get("remainingTabCount")
                .and_then(serde_json::Value::as_u64)?;
            requirement
                .accepts_tab_receipt(remaining_tab_count)
                .then_some(VerifiedBrowserTerminalClosure::Tab {
                    remaining_tab_count,
                })
        }
        _ => None,
    }
}

pub(crate) fn tool_result_requires_desktop_observation(
    tool_name: &str,
    is_error: bool,
    artifacts: Option<&serde_json::Value>,
) -> bool {
    if tool_name != "computer_control" {
        return false;
    }
    if !is_error {
        // A guide or an already satisfied native condition consumes a token
        // but commits no input. Do not replace an older pending action with
        // this no-op, nor clear its gate based on a successful overlay.
        return !artifacts.is_some_and(verified_no_input_control);
    }
    if tool_result_effect_may_have_occurred(artifacts) {
        return true;
    }
    matches!(
        artifacts
            .and_then(|artifacts| artifacts.get("code"))
            .and_then(serde_json::Value::as_str),
        Some("computer_action_uncertain" | "computer_action_timeout_uncertain")
    )
}

fn verified_no_input_control(artifacts: &serde_json::Value) -> bool {
    let data = &artifacts["data"];
    let interaction = &data["interaction"];
    (artifacts["artifacts"]["kind"] == "computerControl"
        || data["kind"] == "computerControlReceipt")
        && matches!(
            (data["action"].as_str(), data["route"].as_str()),
            (Some("highlight"), Some("window_highlight"))
                | (Some("focus_window"), Some("window_focus"))
                | (Some("expand"), Some("expand_pattern"))
                | (Some("collapse"), Some("collapse_pattern"))
        )
        && data["targetVerified"] == true
        && data["inputDelivered"] == false
        && data["deliveryStatus"] == "not_committed"
        && data["effectMayHaveOccurred"] != true
        && !tool_result_effect_may_have_occurred(Some(artifacts))
        && has_nonempty_string_at(data, &["/actionReceiptId"])
        && has_nonempty_string_at(data, &["/targetIdentity"])
        && data["windowId"].as_u64().is_some_and(|id| id > 0)
        && interaction["delivery"] == "notCommitted"
        && interaction["observationConsumed"] == true
        && interaction["condition"] == "matched"
}

pub(crate) fn tool_result_effect_may_have_occurred(artifacts: Option<&serde_json::Value>) -> bool {
    artifacts.is_some_and(|artifacts| {
        match artifacts
            .get("sideEffect")
            .and_then(serde_json::Value::as_str)
        {
            Some("may_have_occurred") => true,
            Some("not_started") => false,
            _ => {
                // Compatibility only for persisted artifacts produced before
                // sideEffect became the authoritative typed field.
                artifacts
                    .get("effectMayHaveOccurred")
                    .and_then(serde_json::Value::as_bool)
                    == Some(true)
            }
        }
    })
}

fn has_nonempty_string_at(value: &serde_json::Value, pointers: &[&str]) -> bool {
    pointers.iter().any(|pointer| {
        value
            .pointer(pointer)
            .and_then(serde_json::Value::as_str)
            .is_some_and(|candidate| !candidate.trim().is_empty())
    })
}

fn ensure_required_gate(
    gates: &mut Vec<VerificationGate>,
    id: &str,
    kind: VerificationGateKind,
    detail: &str,
) {
    if let Some(gate) = gates.iter_mut().find(|gate| gate.kind == kind) {
        gate.id = id.to_string();
        gate.required = true;
        gate.passed = None;
        gate.detail = Some(detail.to_string());
        return;
    }
    gates.push(VerificationGate {
        id: id.to_string(),
        kind,
        required: true,
        passed: None,
        detail: Some(detail.to_string()),
    });
}

pub fn detect_project_verification_support(roots: &[PathBuf]) -> ProjectVerificationSupport {
    let mut support = ProjectVerificationSupport::default();
    for root in roots.iter().filter(|root| root.is_dir()) {
        if root.join("Cargo.toml").is_file() {
            support.tests = true;
            support.lint = true;
            support.typecheck = true;
            support.build = true;
        }

        if let Ok(raw) = std::fs::read_to_string(root.join("package.json")) {
            if let Ok(manifest) = serde_json::from_str::<serde_json::Value>(&raw) {
                let scripts = manifest
                    .get("scripts")
                    .and_then(serde_json::Value::as_object);
                let has_script = |name: &str| {
                    scripts.is_some_and(|scripts| {
                        scripts.iter().any(|(script_name, command)| {
                            (script_name == name || script_name.starts_with(&format!("{name}:")))
                                && command.as_str().is_some_and(|command| {
                                    !(command.trim().is_empty()
                                        || name == "test"
                                            && command
                                                .to_ascii_lowercase()
                                                .contains("no test specified"))
                                })
                        })
                    })
                };
                support.tests |= has_script("test");
                support.lint |= has_script("lint");
                support.typecheck |= has_script("typecheck") || has_script("type-check");
                support.build |=
                    has_script("build") || has_script("compile") || has_script("package");
            }
        }
        support.typecheck |= root.join("tsconfig.json").is_file();
        support.lint |= has_any(
            root,
            &[
                "eslint.config.js",
                "eslint.config.mjs",
                "eslint.config.cjs",
                ".eslintrc",
                ".eslintrc.json",
                ".eslintrc.js",
                ".eslintrc.cjs",
            ],
        );

        if root.join("go.mod").is_file() {
            support.tests = true;
            support.build = true;
        }
        support.build |= has_any(root, &["Makefile", "makefile", "CMakeLists.txt"]);

        let pyproject = std::fs::read_to_string(root.join("pyproject.toml"))
            .unwrap_or_default()
            .to_ascii_lowercase();
        support.tests |= root.join("tests").is_dir()
            || has_any(root, &["pytest.ini", "tox.ini"])
            || pyproject.contains("[tool.pytest");
        support.lint |=
            has_any(root, &["ruff.toml", ".ruff.toml"]) || pyproject.contains("[tool.ruff");
        support.typecheck |=
            has_any(root, &["mypy.ini", "pyrightconfig.json"]) || pyproject.contains("[tool.mypy");
    }
    support
}

fn has_any(root: &Path, candidates: &[&str]) -> bool {
    candidates
        .iter()
        .any(|candidate| root.join(candidate).is_file())
}

pub fn compile_workflow_ir(
    plan: &AgentTaskPlan,
    profile: &ResolvedOrchestrationProfile,
    nexus_enabled: bool,
) -> Result<WorkflowIr, String> {
    let parallel_recon = (nexus_enabled || profile.profile.is_ultra())
        && plan.steps.len() > 1
        && plan.delegation.max_workers >= 2
        && profile.max_calls_per_turn.is_none_or(|calls| calls >= 2)
        && plan_supports_parallel_reconnaissance(plan);
    let retry_policy = WorkflowRetryPolicy {
        max_attempts: profile.retry_limit.saturating_add(1),
        retry_affected_nodes_only: true,
    };
    let mut nodes = Vec::new();
    if parallel_recon {
        let (surface, risk, tools) = reconnaissance_scope(plan);
        for (id, title, model_policy) in [
            ("runtime-recon-surface", surface, ModelRoutingClass::Fast),
            (
                "runtime-recon-risk",
                risk,
                ModelRoutingClass::IndependentReviewer,
            ),
        ] {
            nodes.push(WorkflowNode {
                origin: WorkflowNodeOrigin::RuntimeReconnaissance,
                requirement: WorkflowNodeRequirement::Advisory,
                id: id.to_string(),
                phase: "reconnaissance".to_string(),
                title: title.to_string(),
                dependencies: Vec::new(),
                parallel_group: Some("reconnaissance".to_string()),
                model_policy,
                allowed_tools: tools.clone(),
                isolation: WorkflowIsolation::SharedReadOnly,
                write_scope: Vec::new(),
                retry_policy: retry_policy.clone(),
                artifact_contract: WorkflowArtifactContract {
                    required_sections: vec![
                        "claims".to_string(),
                        "evidence".to_string(),
                        "filesTouched".to_string(),
                        "tests".to_string(),
                        "uncertainties".to_string(),
                    ],
                    structured: true,
                },
                status: WorkflowNodeStatus::Pending,
                attempts: 0,
                deliverable: None,
            });
        }
    }
    let reconnaissance_dependencies = nodes
        .iter()
        .filter(|node| node.phase == "reconnaissance")
        .map(|node| node.id.clone())
        .collect::<Vec<_>>();
    let mut previous_plan_node_id: Option<String> = None;
    for (index, step) in plan.steps.iter().enumerate() {
        let dependency = if index == 0 {
            reconnaissance_dependencies.clone()
        } else {
            previous_plan_node_id
                .as_ref()
                .map(|id| vec![id.clone()])
                .unwrap_or_default()
        };
        let is_last = index + 1 == plan.steps.len();
        let mutation_capable = step
            .required_tools
            .iter()
            .any(|tool| tool_may_mutate_workspace(tool));
        nodes.push(WorkflowNode {
            origin: WorkflowNodeOrigin::TaskPlan,
            requirement: WorkflowNodeRequirement::Required,
            id: step.id.clone(),
            phase: if is_last {
                "synthesis".to_string()
            } else {
                "execution".to_string()
            },
            title: step.title.clone(),
            dependencies: dependency,
            parallel_group: None,
            model_policy: if is_last || mutation_capable {
                ModelRoutingClass::Strong
            } else {
                ModelRoutingClass::Fast
            },
            allowed_tools: step.required_tools.clone(),
            isolation: if profile.require_isolated_writes && mutation_capable {
                WorkflowIsolation::IsolatedPatchWorkspace
            } else if mutation_capable {
                WorkflowIsolation::ParentOwnedWrite
            } else {
                WorkflowIsolation::SharedReadOnly
            },
            write_scope: Vec::new(),
            retry_policy: retry_policy.clone(),
            artifact_contract: WorkflowArtifactContract {
                required_sections: vec![
                    "claims".to_string(),
                    "evidence".to_string(),
                    "filesTouched".to_string(),
                    "tests".to_string(),
                    "uncertainties".to_string(),
                ],
                structured: true,
            },
            status: WorkflowNodeStatus::Pending,
            attempts: 0,
            deliverable: None,
        });
        previous_plan_node_id = Some(step.id.clone());
    }

    let has_isolated_write_nodes = nodes
        .iter()
        .any(|node| node.isolation == WorkflowIsolation::IsolatedPatchWorkspace);

    let code_route = plan.route_kind.eq_ignore_ascii_case("CodebaseOperation");
    let mut verification_gates = vec![VerificationGate {
        id: "evidence-sufficiency".to_string(),
        kind: VerificationGateKind::EvidenceSufficiency,
        required: plan.evidence_policy.mode == EvidenceMode::Required
            || (profile.min_evidence_sources > 1 && plan.evidence_policy.allow_web),
        passed: None,
        detail: None,
    }];
    if plan.evidence_policy.require_citations {
        verification_gates.push(VerificationGate {
            id: "citation-integrity".to_string(),
            kind: VerificationGateKind::CitationIntegrity,
            required: true,
            passed: None,
            detail: None,
        });
    }
    if code_route || profile.require_isolated_writes {
        for (id, kind) in [
            ("tests", VerificationGateKind::Tests),
            ("lint", VerificationGateKind::Lint),
            ("typecheck", VerificationGateKind::Typecheck),
            ("build", VerificationGateKind::Build),
        ] {
            verification_gates.push(VerificationGate {
                id: id.to_string(),
                kind,
                required: true,
                passed: None,
                detail: None,
            });
        }
    }
    if has_isolated_write_nodes {
        verification_gates.push(VerificationGate {
            id: "write-isolation".to_string(),
            kind: VerificationGateKind::WriteIsolation,
            required: true,
            passed: None,
            detail: None,
        });
    }
    if profile.require_independent_verifier || nexus_enabled {
        verification_gates.push(VerificationGate {
            id: "independent-review".to_string(),
            kind: VerificationGateKind::IndependentReview,
            required: true,
            passed: None,
            detail: None,
        });
    }
    if plan
        .interaction_requirements
        .requires_visual_observation_after_mutation()
        && !plan.interaction_requirements.browser_observation
    {
        verification_gates.push(VerificationGate {
            id: "browser-visual-observation".to_string(),
            kind: VerificationGateKind::BrowserVisualObservation,
            required: true,
            passed: None,
            detail: Some(
                "A rendered visual observation is required after the last mutation.".to_string(),
            ),
        });
    }
    if plan.interaction_requirements.browser_observation {
        verification_gates.push(VerificationGate {
            id: "browser-session-observation".to_string(),
            kind: VerificationGateKind::BrowserSessionObservation,
            required: true,
            passed: None,
            detail: Some(if plan
                .interaction_requirements
                .browser_terminal_closure
                .is_required()
            {
                "A target-bound terminal closure receipt is required when the requested close removes the final renderable browser target; otherwise a real screenshot-bearing browser_session observation is required."
                    .to_string()
            } else {
                "A real screenshot-bearing browser_session observation is required for the requested browser operation."
                    .to_string()
            }),
        });
    }
    if plan
        .interaction_requirements
        .browser_terminal_closure
        .is_required()
    {
        let terminal_detail = if plan.interaction_requirements.browser_terminal_closure
            == BrowserTerminalClosureRequirement::AllTabs
        {
            "Closing all browser tabs requires target-bound successful close_tab receipts through the final receipt with remainingTabCount 0. Closing only one tab cannot satisfy this gate."
        } else {
            "The requested browser tab/session close requires a matching target-bound successful closure receipt. Pre-close pixels do not prove the close occurred."
        };
        verification_gates.push(VerificationGate {
            id: "browser-terminal-closure".to_string(),
            kind: VerificationGateKind::BrowserTerminalClosure,
            required: true,
            passed: None,
            detail: Some(terminal_detail.to_string()),
        });
    }
    if plan.interaction_requirements.desktop_observation
        == DesktopObservationRequirement::DesktopOverview
    {
        verification_gates.push(VerificationGate {
            id: "desktop-overview".into(),
            kind: VerificationGateKind::DesktopOverview,
            required: true,
            passed: None,
            detail: Some("The requested full desktop screenshot requires a host capture across the active displays.".into()),
        });
    } else if plan.interaction_requirements.requires_desktop_observation() {
        verification_gates.push(VerificationGate {
            id: "desktop-observation".to_string(),
            kind: VerificationGateKind::DesktopObservation,
            required: true,
            passed: None,
            detail: Some(
                "computer_observe is required before control and again after the last successful control."
                    .to_string(),
            ),
        });
    }
    if desktop_terminal_closure_requested(plan) {
        verification_gates.push(VerificationGate {
            id: "desktop-terminal-closure".into(), kind: VerificationGateKind::DesktopTerminalClosure,
            required: true, passed: None,
            detail: Some("The explicitly requested desktop window close requires a same-target native disappearance receipt after delivered input.".into()),
        });
    }

    let mut workflow = WorkflowIr {
        verification_source: None,
        project_verification_pending_mutation: code_route
            && !nexus_enabled
            && profile.profile == OrchestrationProfile::Balanced
            && !profile.require_independent_verifier
            && !profile.require_isolated_writes,
        version: WORKFLOW_IR_VERSION,
        id: uuid::Uuid::new_v4().to_string(),
        route_kind: plan.route_kind.clone(),
        orchestration_profile: profile.profile.as_str().to_string(),
        nexus_enabled,
        max_parallel: profile.max_parallel,
        min_evidence_sources: profile
            .min_evidence_sources
            .max(plan.evidence_policy.min_sources),
        nodes,
        verification_gates,
        evidence_ledger: Vec::new(),
        checkpoint: WorkflowCheckpoint {
            revision: 0,
            completed_node_ids: Vec::new(),
            active_node_ids: Vec::new(),
            failed_node_ids: Vec::new(),
            remaining_delegated_tokens: profile.delegated_token_budget.unwrap_or(u32::MAX),
            desktop_observation_targets: Vec::new(),
            desktop_closure_target: None,
            desktop_opened_dialogs: Vec::new(),
            browser_observation_targets: Vec::new(),
            browser_recovery_active: false,
            verified_desktop_target_ids: Vec::new(),
            verified_browser_target_ids: Vec::new(),
            imported_desktop_recovery_ids: Vec::new(),
        },
        completion_contract: WorkflowCompletionContract {
            controller_owned_review: false,
            // Balanced is the default interactive profile. Its task plan is
            // an observable controller projection, not a mandatory checklist
            // that can reject an otherwise valid answer or coerce update_plan
            // calls. Explicit deep/custom/ultra and Nexus runs retain strong
            // node completion gates; scheduled isolation strengthens them
            // again in configure_for_scheduled_isolated_patch().
            require_all_nodes_succeeded: nexus_enabled
                || profile.profile != OrchestrationProfile::Balanced,
            require_verification_gates: code_route
                || nexus_enabled
                || profile.require_independent_verifier,
            require_evidence_ledger: plan.evidence_policy.mode == EvidenceMode::Required,
            require_interaction_gates: plan.interaction_requirements.requires_completion_gate(),
            browser_terminal_closure_evidence: plan
                .interaction_requirements
                .browser_terminal_closure,
            desktop_terminal_closure_evidence: desktop_terminal_closure_requested(plan),
        },
    };
    workflow.refresh_checkpoint();
    workflow.validate()?;
    Ok(workflow)
}

/// Compile the heavyweight workflow only when a turn has an execution
/// contract that can enforce it. Balanced direct answers intentionally return
/// `None`; callers must not synthesize a placeholder workflow artifact or scan
/// project manifests for that lane.
pub fn compile_turn_workflow_ir(
    plan: &AgentTaskPlan,
    profile: &ResolvedOrchestrationProfile,
    nexus_enabled: bool,
    requires_workspace_isolation: bool,
) -> Result<Option<WorkflowIr>, String> {
    let requires_workflow = nexus_enabled
        || profile.profile != OrchestrationProfile::Balanced
        || requires_workspace_isolation
        || plan.route_kind.eq_ignore_ascii_case("CodebaseOperation")
        || plan.evidence_policy.mode == EvidenceMode::Required
        || plan.interaction_requirements.requires_completion_gate();
    if !requires_workflow {
        return Ok(None);
    }

    let mut workflow = compile_workflow_ir(plan, profile, nexus_enabled)?;
    if requires_workspace_isolation {
        workflow.configure_for_scheduled_isolated_patch();
    }
    Ok(Some(workflow))
}

pub(crate) fn ensure_runtime_desktop_observation_gate(
    workflow: &mut Option<WorkflowIr>,
    plan: &AgentTaskPlan,
    profile: &ResolvedOrchestrationProfile,
    nexus_enabled: bool,
) -> Result<(), String> {
    if workflow.is_none() {
        *workflow = Some(compile_workflow_ir(plan, profile, nexus_enabled)?);
    }
    workflow
        .as_mut()
        .expect("runtime desktop workflow was initialized")
        .require_fresh_desktop_observation(
            "Runtime computer_control requires a fresh computer_observe screenshot before completion.",
        );
    Ok(())
}

pub(crate) fn ensure_runtime_local_recovery_workflow(
    workflow: &mut Option<WorkflowIr>,
    plan: &AgentTaskPlan,
    profile: &ResolvedOrchestrationProfile,
    nexus_enabled: bool,
) -> Result<(), String> {
    if workflow.is_none() {
        *workflow = Some(compile_workflow_ir(plan, profile, nexus_enabled)?);
    }
    Ok(())
}

fn tool_may_mutate_workspace(tool: &str) -> bool {
    matches!(
        tool,
        "create_file" | "edit_file" | "project_tool" | "run_shell"
    )
}

// The host can queue work before the first model request. Use job titles
// instead of copying user text, file names or credentials into the board.
fn reconnaissance_name(route: &str, objective: &str, review: bool) -> &'static str {
    let (english, chinese) = match (route, review) {
        ("WebLookup" | "KnowledgeRetrieval" | "CollectionFocused", false) => {
            ("Source research", "资料检索")
        }
        ("WebLookup" | "KnowledgeRetrieval" | "CollectionFocused", true) => {
            ("Evidence review", "证据核查")
        }
        ("FileOperation", false) => ("File analysis", "文件分析"),
        ("FileOperation", true) => ("Format review", "格式复核"),
        (_, false) => ("Code exploration", "代码勘察"),
        (_, true) => ("Regression review", "回归排查"),
    };
    if objective
        .chars()
        .any(|c| matches!(c, '\u{4e00}'..='\u{9fff}'))
        && !objective
            .chars()
            .any(|c| matches!(c, '\u{3040}'..='\u{30ff}' | '\u{ac00}'..='\u{d7af}'))
    {
        chinese
    } else {
        english
    }
}

/// Prepare detached worker calls for the same dispatch and completion
/// pipeline used by model-initiated work. Never infer an account from text.
pub fn assigned_worker_calls(
    plan: &AgentTaskPlan,
    workers: crate::intelligence::AssignedWorkers,
    spawn: &crate::llm::ToolDefinition,
) -> Vec<crate::llm::ToolCallRequest> {
    let roles = crate::intelligence::assigned_worker_roles(plan, workers);
    if roles.is_empty() || spawn.name != "spawn_subagent" {
        return Vec::new();
    }
    let (research, review, mut tools) = reconnaissance_scope(plan);
    let properties = &spawn.parameters["properties"];
    let scope = &properties["allowed_tools"];
    let offered = scope["items"]["enum"].as_array();
    tools.retain(|name| {
        offered.is_some_and(|names| names.iter().any(|n| n.as_str() == Some(name.as_str())))
    });
    if let Some(max) = scope["maxItems"].as_u64() {
        tools.truncate(usize::try_from(max).unwrap_or(usize::MAX));
    }
    let offered_roles = properties["role_id"]["enum"].as_array();
    roles.into_iter()
        .filter(|role| offered_roles.is_none_or(|names| names.iter().any(|n| n.as_str() == Some(*role))))
        .map(|role| {
            let task = if role == "critic" { review } else { research };
            let mut args = serde_json::json!({
                "role_id": role,
                "task": format!("{task} Work independently. Do not edit files, send messages, delegate or operate the desktop."),
                "context": format!("Parent objective: {}", plan.objective),
                "expected_output": "Report concrete findings, sources, uncertainties and one check for the parent. State any access limitation.",
                "allowed_tools": tools,
            });
            if properties.get("name").is_some() {
                args["name"] = reconnaissance_name(&plan.route_kind, &plan.objective, role == "critic").into();
            }
            crate::llm::ToolCallRequest {
                id: format!("assigned-{}", uuid::Uuid::new_v4()),
                name: spawn.name.clone(),
                arguments: args.to_string(),
                thought_signature: None,
            }
        })
        .collect()
}

// Shape automatic tasks from their source policy. The parent registry
// narrows these recommendations again when the worker is admitted.
fn reconnaissance_scope(plan: &AgentTaskPlan) -> (&'static str, &'static str, Vec<String>) {
    let mut tools = Vec::new();
    let pair = match plan.route_kind.as_str() {
        "WebLookup" => (
            "Locate first-party sources that directly answer the question. Report URLs, dates and the supported claims.",
            "Look independently for contradicting evidence, scope differences and superseded information. Cite the sources that could change the answer.",
        ),
        "KnowledgeRetrieval" | "CollectionFocused" => (
            "Find the strongest passages in the selected sources. Return exact document and chunk references.",
            "Check the selected sources independently for conflicting versions, exceptions and missing evidence. Return the conflicting references.",
        ),
        "FileOperation" => {
            tools.extend(["list_dir", "read_file", "read_files", "get_document_info", "compare_documents", "glob_files", "search_files"]);
            (
                "Inspect the requested files and map the content and structure the parent must preserve.",
                "Independently check the requested deliverable against file formats and constraints. Identify likely losses and concrete acceptance checks.",
            )
        },
        _ => {
            tools.extend(["code_intelligence", "glob_files", "search_files", "read_file", "read_files", "list_dir"]);
            (
                "Trace the relevant entry points, symbols and dependencies. Cite the smallest set of files that explains current behavior.",
                "Trace a failure path independently. Identify conflicting assumptions, existing regression tests and a concrete test that could falsify the proposed change.",
            )
        },
    };
    if matches!(
        plan.route_kind.as_str(),
        "KnowledgeRetrieval" | "CollectionFocused"
    ) || plan.source_scope_count > 0
    {
        tools.extend(["search_knowledge_base", "retrieve_evidence"]);
    }
    if plan.evidence_policy.allow_web {
        tools.extend(["web_search", "fetch_url"]);
    }
    (
        pair.0,
        pair.1,
        tools.into_iter().map(String::from).collect(),
    )
}

fn plan_supports_parallel_reconnaissance(plan: &AgentTaskPlan) -> bool {
    match plan.delegation.mode {
        DelegationMode::Disabled => false,
        DelegationMode::Recommended => true,
        DelegationMode::Optional => {
            let objective = plan.objective.to_ascii_lowercase();
            let complexity_markers = [
                "complex",
                "cross-module",
                "cross module",
                "multiple",
                "compare",
                "research",
                "regression",
                "refactor",
                "audit",
                "investigate",
                "implement",
                "verify",
                "复杂",
                "多个",
                "跨模块",
                "对比",
                "研究",
                "回归",
                "重构",
                "审计",
                "调查",
                "实现",
                "验证",
            ];
            let marker_count = complexity_markers
                .iter()
                .filter(|marker| objective.contains(*marker))
                .count();
            marker_count >= 2 || plan.objective.chars().count() >= 120
        }
    }
}

fn collect_source_ids(value: Option<&serde_json::Value>, output: &mut Vec<String>) {
    let Some(value) = value else {
        return;
    };
    match value {
        serde_json::Value::Object(map) => {
            for (key, value) in map {
                if matches!(key.as_str(), "chunkId" | "sourceId" | "url" | "path") {
                    if let Some(value) = value.as_str() {
                        if !value.is_empty() && !output.iter().any(|existing| existing == value) {
                            output.push(value.to_string());
                        }
                    }
                }
                collect_source_ids(Some(value), output);
            }
        }
        serde_json::Value::Array(values) => {
            for value in values {
                collect_source_ids(Some(value), output);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::intelligence::{build_task_plan, TaskPlanningInput};
    use crate::quality_profile::{
        resolve_orchestration_profile, OrchestrationProfile, OrchestrationProfileInput,
    };
    use crate::tool_visibility_policy::{
        resolve_turn_capability_requirements, ToolVisibilityInput,
    };

    fn plan() -> AgentTaskPlan {
        build_task_plan(TaskPlanningInput::for_route(
            "Research and implement the change, then test it",
            "CodebaseOperation",
            false,
            0,
        ))
    }

    fn interaction_plan(query: &str) -> AgentTaskPlan {
        let requirements = resolve_turn_capability_requirements(ToolVisibilityInput {
            query,
            system_prompt: "",
            has_sources: false,
        });
        build_task_plan(TaskPlanningInput::for_requirements(
            query,
            &requirements,
            false,
            0,
        ))
    }

    fn profile() -> ResolvedOrchestrationProfile {
        resolve_orchestration_profile(OrchestrationProfileInput {
            profile: OrchestrationProfile::CodeUltra,
            custom: None,
            max_iterations: 20,
            max_parallel: None,
            max_calls_per_turn: None,
            delegated_token_budget: None,
            verification_reserve_percent: None,
        })
    }

    fn balanced_profile() -> ResolvedOrchestrationProfile {
        resolve_orchestration_profile(OrchestrationProfileInput {
            profile: OrchestrationProfile::Balanced,
            custom: None,
            max_iterations: 20,
            max_parallel: None,
            max_calls_per_turn: None,
            delegated_token_budget: None,
            verification_reserve_percent: None,
        })
    }

    #[test]
    fn explicit_parallel_requests_bypass_length_heuristics_but_respect_disabled_routes() {
        let wave = |prompt: &str, route: &str| {
            let plan = build_task_plan(TaskPlanningInput::for_route(prompt, route, false, 0));
            compile_workflow_ir(&plan, &profile(), true)
                .unwrap()
                .reconnaissance_batch_arguments(prompt)
        };
        assert!(wave("用子代理并行检查代码", "CodebaseOperation").is_some());
        assert!(wave("用子代理并行点击按钮", "InteractionOperation").is_none());
        assert!(wave(
            "Check multiple modules and investigate this regression. No subagents.",
            "CodebaseOperation"
        )
        .is_none());
        for request in [
            "Do not use a subagent to review this codebase",
            "Don't spawn a sub-agent to investigate multiple files",
            "不要用subagent排查此仓库",
            "请勿调用子智能体审计多个模块",
        ] {
            assert_eq!(
                crate::intelligence::worker_preference(request),
                Some(false),
                "{request}"
            );
            assert!(wave(request, "CodebaseOperation").is_none());
        }
        let long = format!("{}，不要使用子智能体", "比较所有模块，检查细节".repeat(30));
        assert!(wave(&long, "CodebaseOperation").is_none());
    }

    #[test]
    fn automatic_reconnaissance_intersects_the_host_allowlist_before_preflight() {
        let workflow = compile_workflow_ir(&plan(), &profile(), true).unwrap();
        for (allowed, expected) in [
            (
                serde_json::json!({"items":{"enum":["read_file","run_shell"]}}),
                serde_json::json!(["read_file"]),
            ),
            (serde_json::json!({"maxItems":0}), serde_json::json!([])),
            (
                serde_json::json!({"items":{"enum":["run_shell"]}}),
                serde_json::json!([]),
            ),
        ] {
            let schema = serde_json::json!({"properties":{"tasks":{"items":{"properties":{"allowed_tools":allowed}}}}});
            let wave = workflow
                .scoped_reconnaissance_batch("Investigate", &schema)
                .unwrap();
            for task in wave["tasks"].as_array().unwrap() {
                assert_eq!(task["allowed_tools"], expected);
            }
        }
    }

    #[test]
    fn automatic_workers_use_only_the_requested_sources_and_their_own_roles() {
        for (kind, included, forbidden) in [
            ("WebLookup", "web_search", "read_file"),
            ("KnowledgeRetrieval", "retrieve_evidence", "read_file"),
            ("CodebaseOperation", "code_intelligence", "web_search"),
            ("FileOperation", "get_document_info", "web_search"),
        ] {
            let mut plan = build_task_plan(TaskPlanningInput::for_route(
                "Investigate multiple sources and compare the evidence",
                kind,
                kind == "KnowledgeRetrieval",
                0,
            ));
            plan.delegation.mode = DelegationMode::Recommended;
            let workflow = compile_workflow_ir(&plan, &profile(), true).unwrap();
            let batch = workflow
                .reconnaissance_batch_arguments(&plan.objective)
                .unwrap();
            let tasks = batch["tasks"].as_array().unwrap();
            assert_eq!(tasks.len(), 2);
            assert_ne!(tasks[0]["role_id"], tasks[1]["role_id"]);
            for task in tasks {
                let tools = task["allowed_tools"].as_array().unwrap();
                assert!(tools.iter().any(|t| t == included), "{kind}: {tools:?}");
                assert!(!tools.iter().any(|t| t == forbidden), "{kind}: {tools:?}");
            }
            let mut limited = profile();
            limited.max_calls_per_turn = Some(1);
            let workflow = compile_workflow_ir(&plan, &limited, true).unwrap();
            assert!(workflow
                .reconnaissance_batch_arguments(&plan.objective)
                .is_none());
        }
    }

    #[test]
    fn compiler_builds_a_valid_parallel_dag_with_gates() {
        let workflow = compile_workflow_ir(&plan(), &profile(), true).unwrap();
        assert!(workflow.validate().is_ok());
        assert!(workflow.ready_node_ids().len() >= 2);
        assert!(workflow
            .verification_gates
            .iter()
            .any(|gate| gate.kind == VerificationGateKind::Tests));
        assert!(workflow
            .nodes
            .iter()
            .any(|node| node.artifact_contract.structured));
        let args = workflow
            .reconnaissance_batch_arguments("Investigate a regression")
            .expect("nexus should compile an automatic reconnaissance wave");
        assert_eq!(args["tasks"].as_array().unwrap().len(), 2);
        assert!(
            args["tasks"]
                .as_array()
                .unwrap()
                .iter()
                .all(|task| task.get("timeout_secs").is_none()),
            "controller reconnaissance must not invent a worker wall-clock deadline"
        );
        assert_eq!(args["tasks"][0]["role_id"], "researcher");
        assert_eq!(args["tasks"][0]["model_policy"], "fast");
        assert_eq!(args["tasks"][1]["role_id"], "critic");
        assert_eq!(args["tasks"][1]["model_policy"], "independentReviewer");
        assert!(args["tasks"].as_array().unwrap().iter().all(|task| {
            !task["allowed_tools"]
                .as_array()
                .unwrap()
                .iter()
                .any(|tool| tool == "run_shell" || tool == "edit_file")
        }));
    }

    #[test]
    fn scoped_worker_keeps_independent_browser_visual_verification() {
        let mut workflow = compile_workflow_ir(&plan(), &balanced_profile(), false).unwrap();
        for kind in [
            VerificationGateKind::BrowserVisualObservation,
            VerificationGateKind::BrowserSessionObservation,
        ] {
            workflow.verification_gates.push(VerificationGate {
                id: format!("{kind:?}"),
                kind,
                required: true,
                passed: None,
                detail: None,
            });
        }
        let mut tools = crate::tools::ToolRegistry::new();
        tools.register(Box::new(
            crate::tools::browser_evidence_tool::BrowserEvidenceCaptureTool,
        ));
        workflow.defer_unavailable_worker_interactions(&tools);
        let gate = |kind| {
            workflow
                .verification_gates
                .iter()
                .find(|gate| gate.kind == kind)
                .unwrap()
        };
        assert!(gate(VerificationGateKind::BrowserVisualObservation).required);
        assert_eq!(
            gate(VerificationGateKind::BrowserVisualObservation).passed,
            None
        );
        assert!(!gate(VerificationGateKind::BrowserSessionObservation).required);
        assert!(workflow.completion_contract.require_interaction_gates);
        assert!(workflow
            .completion_repair_guidance()
            .contains("browser_evidence_capture"));
        assert!(!workflow.completion_allowed());
    }

    #[test]
    fn legacy_completion_contract_defaults_terminal_closure_evidence_to_none() {
        let legacy = serde_json::json!({
            "requireAllNodesSucceeded": false,
            "requireVerificationGates": false,
            "requireEvidenceLedger": false,
            "requireInteractionGates": true
        });

        let contract: WorkflowCompletionContract = serde_json::from_value(legacy)
            .expect("legacy workflow completion contract must deserialize");

        assert_eq!(
            contract.browser_terminal_closure_evidence,
            BrowserTerminalClosureRequirement::NotRequired
        );
    }

    #[test]
    fn batch_results_checkpoint_siblings_independently() {
        let mut workflow = compile_workflow_ir(&plan(), &profile(), true).unwrap();
        workflow.reconcile_verification_source(
            crate::workflow_verification::VerificationSourceState {
                digest: "current".into(),
                pending: false,
            },
        );
        let ready = workflow.ready_node_ids();
        for id in &ready {
            workflow.start_node(id).unwrap();
        }
        let artifacts = serde_json::json!({
            "runs": [
                { "id": ready[0], "isError": false, "result": "Found the relevant module.", "evidenceHandoff": [{ "chunkId": "chunk-1" }], "verificationSource": workflow.verification_source },
                { "id": ready[1], "isError": true, "errorMessage": "diagnostic timed out" }
            ]
        });
        workflow.apply_reconnaissance_batch_result(&ready, Some(&artifacts), false, "batch");
        assert_eq!(workflow.nodes[0].status, WorkflowNodeStatus::Succeeded);
        assert_eq!(workflow.nodes[1].status, WorkflowNodeStatus::Pending);
        assert_eq!(workflow.evidence_ledger[0].source_ids, vec!["chunk-1"]);
        let retry = workflow
            .reconnaissance_batch_arguments("Retry only the failed worker")
            .expect("a single failed reconnaissance node remains schedulable");
        assert_eq!(retry["tasks"].as_array().unwrap().len(), 1);
        assert_eq!(retry["tasks"][0]["id"], ready[1]);
    }

    #[test]
    fn reconnaissance_adopts_only_current_stable_receipts_from_its_read_scope() {
        use crate::workflow_verification::VerificationSourceState;
        let source = VerificationSourceState {
            digest: "shared-current".into(),
            pending: false,
        };
        let old = VerificationSourceState {
            digest: "shared-old".into(),
            pending: false,
        };
        let pending = VerificationSourceState {
            pending: true,
            ..source.clone()
        };
        for receipt in [None, Some(old), Some(pending), Some(source.clone())] {
            let mut workflow = compile_workflow_ir(&plan(), &profile(), true).unwrap();
            // Write verification can cover an isolated checkout; reconnaissance
            // is attested independently against the original shared read scope.
            workflow.reconcile_verification_source(VerificationSourceState {
                digest: "isolated".into(),
                pending: false,
            });
            let ids = workflow.ready_node_ids();
            for id in &ids {
                workflow.start_node(id).unwrap();
            }
            let artifacts = serde_json::json!({"runs":[
                {"id":ids[0],"isError":false,"result":"Candidate advice","evidenceHandoff":[{"path":"candidate.rs"}],"verificationSource":receipt},
                {"id":ids[1],"isError":false,"result":"Current advice","evidenceHandoff":[{"path":"current.rs"}],"verificationSource":source}
            ]});
            workflow.apply_reconnaissance_batch_result_at_source(
                &ids,
                Some(&artifacts),
                false,
                "batch",
                Some(&source),
            );
            let first = workflow
                .nodes
                .iter()
                .find(|node| node.id == ids[0])
                .unwrap();
            let accepted = receipt.as_ref() == Some(&source);
            assert_eq!(
                first.status,
                if accepted {
                    WorkflowNodeStatus::Succeeded
                } else {
                    WorkflowNodeStatus::Failed
                }
            );
            assert_eq!(first.attempts, 1);
            assert!(
                workflow
                    .nodes
                    .iter()
                    .find(|node| node.id == ids[1])
                    .unwrap()
                    .status
                    == WorkflowNodeStatus::Succeeded
            );
            if !accepted {
                assert!(first.deliverable.as_ref().unwrap().claims.is_empty());
                assert!(!workflow
                    .evidence_ledger
                    .iter()
                    .any(|entry| entry.node_id == ids[0]));
                assert!(workflow
                    .reconnaissance_batch_arguments("parent takeover")
                    .is_none());
            }
        }
        let mut workflow = compile_workflow_ir(&plan(), &profile(), true).unwrap();
        let ids = workflow.ready_node_ids();
        for id in &ids {
            workflow.start_node(id).unwrap();
        }
        let artifacts = serde_json::json!({"runs":ids.iter().map(|id|serde_json::json!({"id":id,"isError":false,"result":"advice","verificationSource":source})).collect::<Vec<_>>()});
        workflow.apply_reconnaissance_batch_result_at_source(
            &ids,
            Some(&artifacts),
            false,
            "batch",
            Some(&VerificationSourceState {
                pending: true,
                ..source
            }),
        );
        assert!(workflow.evidence_ledger.is_empty());
        assert!(workflow
            .nodes
            .iter()
            .filter(|node| ids.contains(&node.id))
            .all(|node| node.status == WorkflowNodeStatus::Failed));
    }

    #[test]
    fn verification_artifacts_drive_named_release_gates() {
        let mut workflow = compile_workflow_ir(&plan(), &profile(), true).unwrap();
        let artifact = serde_json::json!({
            "checks": [
                { "name": "unit tests", "status": "passed" },
                { "name": "cargo clippy", "status": "passed" },
                { "name": "Typecheck", "status": "passed" },
                { "name": "production build", "status": "passed" },
                { "name": "worktree isolation", "status": "passed" },
                { "name": "independent code review", "status": "passed" }
            ]
        });
        workflow.observe_tool_result(
            "verify-1",
            "record_verification",
            false,
            Some(&artifact),
            "passed",
        );
        for kind in [
            VerificationGateKind::Tests,
            VerificationGateKind::Lint,
            VerificationGateKind::Typecheck,
            VerificationGateKind::Build,
        ] {
            assert_eq!(
                workflow
                    .verification_gates
                    .iter()
                    .find(|gate| gate.kind == kind)
                    .and_then(|gate| gate.passed),
                None,
                "model-authored verification must not pass an execution gate"
            );
        }
        assert_eq!(
            workflow
                .verification_gates
                .iter()
                .find(|gate| gate.kind == VerificationGateKind::WriteIsolation)
                .and_then(|gate| gate.passed),
            None,
            "model-authored verification must not pass a controller-owned isolation gate"
        );
        assert_eq!(
            workflow
                .verification_gates
                .iter()
                .find(|gate| gate.kind == VerificationGateKind::IndependentReview)
                .and_then(|gate| gate.passed),
            None,
            "model-authored verification must not pass a runtime reviewer gate"
        );
        workflow.observe_tool_result(
            "judge-1",
            "judge_subagent_results",
            false,
            Some(&serde_json::json!({ "kind": "subagent_judgement" })),
            "independent judge completed",
        );
        let failed_test = serde_json::json!({
            "kind": "commandExecution",
            "execution": {
                "program": "cargo",
                "args": ["test"],
                "exitCode": 1,
                "timedOut": false
            }
        });
        workflow.observe_tool_result(
            "test-failed",
            "run_shell",
            true,
            Some(&failed_test),
            "command failed",
        );
        assert_eq!(
            workflow
                .verification_gates
                .iter()
                .find(|gate| gate.kind == VerificationGateKind::Tests)
                .and_then(|gate| gate.passed),
            Some(false)
        );
        for (call_id, program, args) in [
            ("spoof-echo", "echo", vec!["test"]),
            ("spoof-path", "/tmp/workspace/cargo", vec!["test"]),
            ("spoof-help", "cargo", vec!["test", "--no-run"]),
        ] {
            let artifact = serde_json::json!({
                "kind": "commandExecution",
                "execution": {
                    "program": program,
                    "args": args,
                    "exitCode": 0,
                    "timedOut": false
                }
            });
            workflow.observe_tool_result(
                call_id,
                "run_shell",
                false,
                Some(&artifact),
                "command passed",
            );
        }
        assert_eq!(
            workflow
                .verification_gates
                .iter()
                .find(|gate| gate.kind == VerificationGateKind::Tests)
                .and_then(|gate| gate.passed),
            Some(false),
            "untrusted or non-executing lookalike commands must not pass tests"
        );
        let python_test = serde_json::json!({
            "kind": "commandExecution",
            "execution": {
                "program": "python",
                "args": ["-m", "pytest", "-v"],
                "exitCode": 0,
                "timedOut": false
            }
        });
        workflow.observe_tool_result(
            "test-python",
            "run_shell",
            false,
            Some(&python_test),
            "command passed",
        );
        assert_eq!(
            workflow
                .verification_gates
                .iter()
                .find(|gate| gate.kind == VerificationGateKind::Tests)
                .and_then(|gate| gate.passed),
            Some(true),
            "python -m pytest -v must satisfy the executed tests gate"
        );
        for (call_id, program, args) in [
            ("test-1", "cargo", vec!["test"]),
            ("lint-1", "cargo", vec!["clippy"]),
            ("typecheck-1", "cargo", vec!["check"]),
            ("build-1", "cargo", vec!["build"]),
        ] {
            let artifact = serde_json::json!({
                "kind": "commandExecution",
                "execution": {
                    "program": program,
                    "args": args,
                    "exitCode": 0,
                    "timedOut": false
                }
            });
            workflow.observe_tool_result(
                call_id,
                "run_shell",
                false,
                Some(&artifact),
                "command passed",
            );
        }
        workflow.record_runtime_write_isolation(true, "controller promoted isolated patch");
        workflow
            .record_runtime_independent_review(true, "controller reviewed the same source state");
        assert!(workflow
            .verification_gates
            .iter()
            .filter(|gate| gate.required)
            .all(|gate| gate.id == "evidence-sufficiency" || gate.passed == Some(true)));
        assert!(workflow
            .verification_gates
            .iter()
            .any(|gate| gate.kind == VerificationGateKind::WriteIsolation));
    }

    #[test]
    fn scheduler_retries_only_the_failed_node_and_checkpoints_progress() {
        let mut workflow = compile_workflow_ir(&plan(), &profile(), true).unwrap();
        let node_id = workflow.ready_node_ids()[0].clone();
        workflow.start_node(&node_id).unwrap();
        let revision = workflow.checkpoint.revision;
        assert!(workflow.fail_node(&node_id, "test failure").unwrap());
        assert!(workflow.checkpoint.revision > revision);
        assert!(workflow.ready_node_ids().contains(&node_id));
    }

    #[test]
    fn validation_rejects_cycles() {
        let mut workflow = compile_workflow_ir(&plan(), &profile(), true).unwrap();
        let first = workflow.nodes[0].id.clone();
        let last = workflow.nodes.last().unwrap().id.clone();
        workflow.nodes[0].dependencies = vec![last];
        assert!(workflow.validate().unwrap_err().contains("cycle"));
        assert!(!first.is_empty());
    }

    #[test]
    fn simple_optional_tasks_do_not_fan_out() {
        let simple = build_task_plan(TaskPlanningInput::for_route(
            "Rename one file",
            "FileOperation",
            false,
            0,
        ));
        let workflow = compile_workflow_ir(&simple, &profile(), true).unwrap();
        assert_eq!(workflow.ready_node_ids().len(), 1);
        assert!(workflow
            .reconnaissance_batch_arguments(&simple.objective)
            .is_none());
    }

    #[test]
    fn balanced_task_plan_is_advisory_unless_an_evidence_gate_applies() {
        let file_plan = build_task_plan(TaskPlanningInput::for_route(
            "Create the requested file",
            "FileOperation",
            false,
            0,
        ));
        let workflow = compile_workflow_ir(&file_plan, &balanced_profile(), false).unwrap();

        assert!(!workflow.completion_contract.require_all_nodes_succeeded);
        assert!(!workflow.completion_contract.require_verification_gates);
        assert!(workflow.completion_allowed());
        assert!(workflow
            .nodes
            .iter()
            .any(|node| { node.status != WorkflowNodeStatus::Succeeded }));
    }

    #[test]
    fn balanced_direct_turn_skips_workflow_while_interaction_contracts_compile_one() {
        let direct = build_task_plan(TaskPlanningInput::for_route(
            "What is the capital of France?",
            "DirectResponse",
            false,
            0,
        ));
        assert!(
            compile_turn_workflow_ir(&direct, &balanced_profile(), false, false)
                .expect("workflow policy")
                .is_none(),
            "ordinary Balanced answers must not carry an unused workflow artifact"
        );

        for query in [
            "帮我用html写一个黑洞演示图",
            "打开浏览器访问 example.com 并点击 More information",
            "Capture this app window, click Save, then verify it",
        ] {
            let plan = interaction_plan(query);
            let workflow = compile_turn_workflow_ir(&plan, &balanced_profile(), false, false)
                .expect("workflow policy")
                .expect("interaction completion contract must compile a workflow gate");
            assert!(workflow.completion_contract.require_interaction_gates);
        }
    }

    #[test]
    fn balanced_codebase_turn_enforces_only_detected_project_checks() {
        let plan = build_task_plan(TaskPlanningInput::for_route(
            "Fix the parser",
            "CodebaseOperation",
            false,
            0,
        ));
        let mut workflow = compile_turn_workflow_ir(&plan, &balanced_profile(), false, false)
            .unwrap()
            .expect("code changes require a workflow even in Balanced mode");
        workflow.configure_project_verification_support(ProjectVerificationSupport {
            tests: true,
            ..Default::default()
        });
        assert!(!workflow.completion_contract.require_all_nodes_succeeded);
        assert!(workflow.completion_contract.require_verification_gates);
        assert!(
            workflow.completion_allowed(),
            "read-only code inspection needs no build"
        );
        workflow.reconcile_verification_source(
            crate::workflow_verification::VerificationSourceState {
                digest: "before".into(),
                pending: false,
            },
        );
        assert!(
            workflow.completion_allowed(),
            "the initial source inventory is not a mutation"
        );
        workflow.reconcile_verification_source(
            crate::workflow_verification::VerificationSourceState {
                digest: "after".into(),
                pending: false,
            },
        );
        assert!(!workflow.completion_allowed());
        workflow.record_gate(
            "tests",
            true,
            "Controller recorded a successful project test command",
        );
        assert!(workflow.completion_allowed());
        workflow.record_gate("tests", false, "Regression failed");
        assert!(!workflow.completion_allowed());
        workflow.record_gate("tests", true, "Repaired");
        let mut restored: WorkflowIr =
            serde_json::from_value(serde_json::to_value(workflow).unwrap()).unwrap();
        restored.reconcile_verification_source(
            crate::workflow_verification::VerificationSourceState {
                digest: "changed-again".into(),
                pending: false,
            },
        );
        assert!(
            !restored.completion_allowed(),
            "resumed checks cannot attest later changes"
        );
    }

    #[test]
    fn balanced_single_source_answer_requires_one_real_receipt_not_an_extra_source() {
        let plan = build_task_plan(TaskPlanningInput::for_route(
            "What does this note say?",
            "KnowledgeRetrieval",
            true,
            1,
        ));
        let mut workflow = compile_turn_workflow_ir(&plan, &balanced_profile(), false, false)
            .unwrap()
            .expect("evidence-required turns retain an evidence ledger");
        assert!(!workflow.completion_allowed());
        workflow.observe_tool_result(
            "read-evidence",
            "retrieve_evidence",
            false,
            Some(&serde_json::json!({"sourceId":"only-source"})),
            "Verified note",
        );
        assert!(workflow.completion_allowed());
        let wider = build_task_plan(TaskPlanningInput::for_route(
            "Compare these sources",
            "KnowledgeRetrieval",
            true,
            2,
        ));
        let mut workflow = compile_turn_workflow_ir(&wider, &balanced_profile(), false, false)
            .unwrap()
            .unwrap();
        workflow.observe_tool_result(
            "read-evidence",
            "retrieve_evidence",
            false,
            Some(&serde_json::json!({"sourceId":"only-source"})),
            "One side only",
        );
        assert!(!workflow.completion_allowed());
    }

    #[test]
    fn late_computer_control_dynamically_establishes_a_desktop_completion_gate() {
        let direct = build_task_plan(TaskPlanningInput::for_route(
            "在微信里点击发送按钮",
            "DirectResponse",
            false,
            0,
        ));
        let profile = balanced_profile();
        let mut workflow =
            compile_turn_workflow_ir(&direct, &profile, false, false).expect("workflow policy");
        assert!(workflow.is_none());

        ensure_runtime_desktop_observation_gate(&mut workflow, &direct, &profile, false)
            .expect("late desktop gate");
        let workflow = workflow.as_mut().expect("runtime workflow");
        workflow.observe_tool_result(
            "control",
            "computer_control",
            false,
            Some(&serde_json::json!({
                "data": {
                    "kind": "computerControlReceipt",
                    "effect": "unverifiable"
                }
            })),
            "Input was delivered but no screenshot was available.",
        );
        assert!(workflow.completion_contract.require_interaction_gates);
        assert!(!workflow.completion_allowed());

        workflow.observe_tool_result_with_arguments(
            "observe",
            "computer_observe",
            Some(r#"{"action":"capture_window"}"#),
            false,
            Some(&serde_json::json!({
                "data": {
                    "kind": "computerObservationReceipt",
                    "screenshotHash": "fresh-desktop-shot"
                }
            })),
            "Fresh window capture.",
        );
        assert!(workflow.completion_allowed());
    }

    #[test]
    fn desktop_overview_receipts_complete_only_the_requested_read_only_overview() {
        let compile = |query| {
            compile_workflow_ir(&interaction_plan(query), &balanced_profile(), false).unwrap()
        };
        let live = serde_json::json!({
            "artifacts":{"kind":"computerObservation"},
            "data":{"action":"capture_desktop","target":{"kind":"desktop"},"observationOnly":true,"screenshotHash":"pixels"}
        });
        let archived = serde_json::json!({
            "data":{"kind":"computerObservationReceipt","action":"capture_desktop","screenshotHash":"pixels"}
        });
        let capture = |workflow: &mut WorkflowIr, result: &serde_json::Value| {
            workflow.observe_tool_result_with_arguments(
                "overview",
                "computer_use",
                Some(r#"{"action":"observe","target":{"kind":"desktop"}}"#),
                false,
                Some(result),
                "Captured the desktop.",
            );
        };
        for query in ["Take a screenshot of the desktop", "截取整个桌面"] {
            let pending = compile(query);
            assert!(!pending.completion_allowed());
            let mut unavailable = pending.clone();
            unavailable.configure_desktop_overview_availability(&crate::tools::ToolRegistry::new());
            assert!(unavailable.completion_allowed());
            let optional = unavailable
                .verification_gates
                .iter()
                .find(|gate| gate.kind == VerificationGateKind::DesktopOverview)
                .unwrap();
            assert!(!optional.required && optional.passed.is_none());
            let mut native = crate::tools::ToolRegistry::new();
            native.register(Box::new(
                crate::tools::computer_use_tool::ComputerObserveTool,
            ));
            unavailable.completion_contract.require_interaction_gates = false;
            unavailable.configure_desktop_overview_availability(&native);
            assert_eq!(
                unavailable.desktop_evidence_pending(),
                cfg!(all(windows, feature = "desktop-control"))
            );
            assert_eq!(
                unavailable.completion_allowed(),
                !cfg!(all(windows, feature = "desktop-control"))
            );
            for receipt in [&live, &archived] {
                let mut workflow = compile(query);
                workflow.restore_desktop_checkpoint(&pending);
                capture(
                    &mut workflow,
                    &serde_json::json!({"data":{"kind":"computerObservationReceipt","action":"capture_desktop"}}),
                );
                assert!(!workflow.completion_allowed());
                capture(&mut workflow, receipt);
                assert!(workflow.completion_allowed());
                assert!(workflow.checkpoint.verified_desktop_target_ids.is_empty());
                let mut resumed = compile(query);
                resumed.restore_desktop_checkpoint(&workflow);
                assert!(resumed.completion_allowed());
            }
        }
        let mut window = compile("Capture this app window");
        capture(&mut window, &archived);
        assert!(!window.completion_allowed());

        let mut after_input = compile("Take a screenshot of my desktop");
        after_input.observe_tool_result_with_arguments(
            "edit", "computer_control", Some(r#"{"action":"click","window_id":42,"observation_id":"before"}"#), false,
            Some(&serde_json::json!({"data":{"kind":"computerControlReceipt","windowId":42,"targetIdentity":"window-42","effect":"unverifiable"}})), "Input delivered.",
        );
        capture(&mut after_input, &archived);
        after_input.configure_desktop_overview_availability(&crate::tools::ToolRegistry::new());
        assert!(!after_input.completion_allowed());
        assert_eq!(
            after_input.checkpoint.desktop_observation_targets[0].window_id,
            42
        );
    }

    #[test]
    fn verified_guidance_and_idempotent_window_actions_do_not_require_another_capture() {
        for (action, route) in [
            ("highlight", "window_highlight"),
            ("expand", "expand_pattern"),
            ("collapse", "collapse_pattern"),
            ("focus_window", "window_focus"),
        ] {
            let mut receipt = serde_json::json!({"data":{
                "action": action, "route":route, "kind":"computerControlReceipt",
                "actionReceiptId":"receipt", "windowId":7, "targetIdentity":"target",
                "inputDelivered":false, "targetVerified":true, "deliveryStatus":"not_committed",
                "interaction":{"delivery":"notCommitted","condition":"matched","observationConsumed":true}
            }});
            let needs = |value: &serde_json::Value| {
                tool_result_requires_desktop_observation("computer_control", false, Some(value))
            };
            assert!(!needs(&receipt));
            assert!(!verified_post_action_desktop_observation(
                None,
                Some(&receipt)
            ));
            receipt["data"]["interaction"]["condition"] = serde_json::json!("pending");
            assert!(needs(&receipt));
            receipt["data"]["interaction"]["condition"] = serde_json::json!("matched");
            receipt["data"]["interaction"]["delivery"] = serde_json::json!("mayHaveOccurred");
            assert!(needs(&receipt));
        }
    }

    #[test]
    fn only_uncertain_computer_control_errors_require_a_fresh_observation() {
        for code in [
            "computer_action_uncertain",
            "computer_action_timeout_uncertain",
        ] {
            let artifacts = serde_json::json!({
                "kind": "toolContractError",
                "code": code
            });
            assert!(tool_result_requires_desktop_observation(
                "computer_control",
                true,
                Some(&artifacts),
            ));
        }

        for artifacts in [
            serde_json::json!({
                "kind": "toolContractError",
                "code": "invalid_computer_action",
                "effectMayHaveOccurred": true,
            }),
            serde_json::json!({
                "kind": "toolContractError",
                "code": "invalid_computer_action",
                "sideEffect": "may_have_occurred",
            }),
        ] {
            assert!(tool_result_requires_desktop_observation(
                "computer_control",
                true,
                Some(&artifacts),
            ));
        }

        assert!(
            !tool_result_effect_may_have_occurred(Some(&serde_json::json!({
                "sideEffect": "not_started",
                "effectMayHaveOccurred": true,
            }))),
            "the typed sideEffect field must override a conflicting legacy boolean"
        );

        for code in [
            "computer_observation_stale",
            "computer_action_refused",
            "computer_user_takeover",
            "invalid_computer_action",
        ] {
            let artifacts = serde_json::json!({
                "kind": "toolContractError",
                "code": code
            });
            assert!(
                !tool_result_requires_desktop_observation(
                    "computer_control",
                    true,
                    Some(&artifacts),
                ),
                "{code} did not cross an uncertain commit boundary"
            );
        }
    }

    #[test]
    fn skipped_visual_check_cannot_complete_html_artifact_after_mutation() {
        let plan = interaction_plan("帮我用html写一个黑洞演示图");
        let mut workflow =
            compile_workflow_ir(&plan, &balanced_profile(), false).expect("visual workflow");
        // A standalone HTML artifact has no project test/build commands.
        workflow.configure_project_verification_support(ProjectVerificationSupport::default());

        workflow.observe_tool_result("write", "create_file", false, None, "created index.html");
        workflow.observe_tool_result(
            "claimed",
            "record_verification",
            false,
            Some(&serde_json::json!({
                "kind": "verification",
                "overallStatus": "passed",
                "checks": [{ "name": "Rendered visual check", "status": "skipped" }]
            })),
            "Verification recorded: passed. 0 passed, 0 failed, 0 pending, 1 skipped.",
        );
        assert!(!workflow.completion_allowed());

        workflow.observe_tool_result(
            "list",
            "browser_session",
            false,
            Some(&serde_json::json!({
                "artifacts": { "kind": "browserSessionList" },
                "data": { "sessions": [] }
            })),
            "Listed browser sessions.",
        );
        assert!(!workflow.completion_allowed());
        workflow.observe_tool_result(
            "capture",
            "browser_evidence_capture",
            false,
            Some(&serde_json::json!({
                "artifacts": {
                    "kind": "browserEvidenceCapture",
                    "visual": { "screenshotAttached": true }
                }
            })),
            "Rendered screenshot captured.",
        );
        assert!(workflow.completion_allowed());

        workflow.observe_tool_result("edit", "edit_file", false, None, "updated canvas.js");
        assert!(
            !workflow.completion_allowed(),
            "a later mutation must invalidate the older visual observation"
        );
    }

    #[test]
    fn opening_html_preview_rebinds_a_visual_only_workflow_to_the_presented_tab() {
        let plan = interaction_plan("创建一个可用的 Web 页面并实际检查界面");
        let mut workflow = compile_workflow_ir(&plan, &balanced_profile(), false).unwrap();
        workflow
            .verification_gates
            .retain(|g| g.kind != VerificationGateKind::BrowserSessionObservation);
        ensure_required_gate(
            &mut workflow.verification_gates,
            "browser-visual-observation",
            VerificationGateKind::BrowserVisualObservation,
            "Check the rendered page.",
        );
        workflow.record_gate(
            "browser-visual-observation",
            true,
            "Observed the former page.",
        );
        workflow.observe_tool_result("open", "open_in_nexa", false, Some(&serde_json::json!({
            "kind":"nexaPreview","receipt":{"browser":{"readiness":"presented","sessionId":"desktop","tabId":"new-document"}}
        })), "Opened the new HTML preview.");
        assert!(!workflow.completion_allowed());
        let target = workflow
            .checkpoint
            .browser_observation_targets
            .last()
            .unwrap();
        assert_eq!(
            (&*target.session_id, &*target.tab_id),
            ("desktop", "new-document")
        );
        assert!(workflow.browser_evidence_pending());
    }

    #[test]
    fn explicit_browser_operation_requires_screenshot_bearing_session_observation() {
        let plan = interaction_plan("打开浏览器访问 example.com 并点击 More information");
        let mut workflow =
            compile_workflow_ir(&plan, &balanced_profile(), false).expect("browser workflow");

        workflow.observe_tool_result(
            "list",
            "browser_session",
            false,
            Some(&serde_json::json!({
                "artifacts": { "kind": "browserSessionList" },
                "data": { "sessions": [] }
            })),
            "Listed browser sessions.",
        );
        assert!(!workflow.completion_allowed());
        workflow.observe_tool_result(
            "other-capture",
            "browser_evidence_capture",
            false,
            Some(&serde_json::json!({
                "artifacts": {
                    "kind": "browserEvidenceCapture",
                    "visual": { "screenshotAttached": true }
                }
            })),
            "Captured a separate browser surface.",
        );
        assert!(!workflow.completion_allowed());
        let session_observation = serde_json::json!({
            "artifacts": {
                "kind": "browserObservation",
                "observation": { "screenshotHash": "session-shot" }
            },
            "data": { "screenshotHash": "session-shot" }
        });
        workflow.observe_tool_result_with_arguments(
            "session-click",
            "browser_session",
            Some(r#"{"action":"click"}"#),
            false,
            Some(&session_observation),
            "Clicked in the browser session.",
        );
        assert!(
            !workflow.completion_allowed(),
            "only an explicit browser observe may satisfy the session gate"
        );
        workflow.observe_tool_result_with_arguments(
            "session-observe",
            "browser_session",
            Some(r#"{"action":"observe"}"#),
            false,
            Some(&session_observation),
            "Observed the interacted browser tab.",
        );
        assert!(workflow.completion_allowed());
        workflow.observe_tool_result("preview", "open_in_nexa", false, Some(&serde_json::json!({
            "kind":"nexaPreview","receipt":{"browser":{"readiness":"presented","sessionId":"s","tabId":"new"}}
        })), "Opened HTML.");
        assert!(!workflow.completion_allowed());
        for tab in ["old", "new"] {
            let args = serde_json::json!({"action":"observe","sessionId":"s","tabId":tab});
            let mut pixels = session_observation.clone();
            pixels["data"] = serde_json::json!({"screenshotHash":"shot","observationId":"obs","sessionId":"s","tabId":tab});
            workflow.observe_tool_result_with_arguments(
                "inspect",
                "browser_session",
                Some(&args.to_string()),
                false,
                Some(&pixels),
                "Observed tab.",
            );
            assert_eq!(workflow.completion_allowed(), tab == "new");
        }
    }

    #[test]
    fn successful_browser_state_changes_invalidate_the_previous_session_observation() {
        let session_observation = serde_json::json!({
            "artifacts": {
                "kind": "browserObservation",
                "observation": { "screenshotHash": "fresh-session-shot" }
            },
            "data": { "screenshotHash": "fresh-session-shot" }
        });

        for action in [
            "create_session",
            "open_tab",
            "activate_tab",
            "close_tab",
            "close_session",
            "navigate",
            "go_back",
            "go_forward",
            "reload",
            "click",
            "double_click",
            "drag",
            "type",
            "select",
            "press",
            "scroll",
            "move",
            "hover",
            "wait_for",
        ] {
            let plan =
                interaction_plan("Open the browser, visit https://example.com, and click More");
            let mut workflow =
                compile_workflow_ir(&plan, &balanced_profile(), false).expect("browser workflow");

            workflow.observe_tool_result_with_arguments(
                "observe-before",
                "browser_session",
                Some(r#"{"action":"observe"}"#),
                false,
                Some(&session_observation),
                "Observed the browser tab.",
            );
            assert!(workflow.completion_allowed(), "setup failed for {action}");

            workflow.observe_tool_result_with_arguments(
                "browser-action",
                "browser_session",
                Some(&format!(r#"{{"action":"{action}"}}"#)),
                false,
                Some(&session_observation),
                "Browser action completed.",
            );
            assert!(
                !workflow.completion_allowed(),
                "successful browser action `{action}` must invalidate the previous observation even when its result embeds a screenshot"
            );

            workflow.observe_tool_result_with_arguments(
                "observe-without-pixels",
                "browser_session",
                Some(r#"{"action":"observe"}"#),
                false,
                Some(&serde_json::json!({
                    "artifacts": { "kind": "browserObservation" },
                    "data": {}
                })),
                "Observed without a screenshot.",
            );
            assert!(
                !workflow.completion_allowed(),
                "a screenshot-free observe must not repair `{action}`"
            );

            workflow.observe_tool_result_with_arguments(
                "observe-after",
                "browser_session",
                Some(r#"{"action":"observe"}"#),
                false,
                Some(&session_observation),
                "Observed the changed browser tab.",
            );
            assert!(
                workflow.completion_allowed(),
                "a fresh screenshot-bearing observe must repair `{action}`"
            );
        }
    }

    #[test]
    fn browser_opening_pixels_complete_the_gate_only_with_a_bound_capture_receipt() {
        use crate::tools::browser_session_tool::{
            browser_open_observation_failure, mark_browser_open_observation,
        };
        use crate::tools::{ToolOutput, ToolResult};
        for action in ["create_session", "open_tab"] {
            let plan = interaction_plan("Open the browser and visit https://example.com");
            let mut workflow = compile_workflow_ir(&plan, &balanced_profile(), false).unwrap();
            let args = serde_json::json!({"action":action,"url":"https://example.com"}).to_string();
            let result = mark_browser_open_observation(
                ToolResult::from_output(
                    "opening",
                    false,
                    ToolOutput {
                        llm_content: "Fresh page state".into(),
                        display_content: "Fresh page state".into(),
                        data: Some(
                            serde_json::json!({"sessionId":"session","tabId":"tab","observationId":"capture","screenshotHash":"pixels"}),
                        ),
                        artifacts: Some(serde_json::json!({"kind":"browserObservation"})),
                        attachments: vec![],
                    },
                ),
                action,
            );
            for invalid in [
                "sessionId",
                "tabId",
                "observationId",
                "action",
                "pixels",
                "receipt",
            ] {
                let mut artifacts = result.artifacts.clone().unwrap();
                match invalid {
                    "pixels" => artifacts["data"]["screenshotHash"] = serde_json::Value::Null,
                    "receipt" => {
                        artifacts["artifacts"]["openingObservation"] = serde_json::Value::Null
                    }
                    key => {
                        artifacts["artifacts"]["openingObservation"][key] =
                            serde_json::json!("different")
                    }
                }
                workflow.observe_tool_result_with_arguments(
                    "bad-opening",
                    "browser_session",
                    Some(&args),
                    false,
                    Some(&artifacts),
                    "Opened a page",
                );
                assert!(
                    !workflow.completion_allowed(),
                    "{action}: {invalid} must not count as fresh capture"
                );
            }
            workflow.observe_tool_result_with_arguments(
                "opening",
                "browser_session",
                Some(&args),
                false,
                result.artifacts.as_ref(),
                "Opened and observed the exact page",
            );
            assert!(
                workflow.completion_allowed(),
                "{action} includes an actual bound capture"
            );
            let failed = browser_open_observation_failure(
                "later-opening",
                action,
                "session",
                "new-tab",
                "capture unavailable",
            );
            workflow.observe_tool_result_with_arguments(
                "later-opening",
                "browser_session",
                Some(&args),
                true,
                failed.artifacts.as_ref(),
                &failed.content,
            );
            assert!(
                !workflow.completion_allowed(),
                "failed new opening invalidates previous page evidence"
            );
        }
    }

    #[test]
    fn typed_terminal_browser_closure_receipts_complete_without_an_impossible_observe() {
        let session_observation = serde_json::json!({
            "artifacts": {
                "kind": "browserObservation",
                "observation": { "screenshotHash": "fresh-session-shot" }
            },
            "data": { "screenshotHash": "fresh-session-shot" }
        });
        let terminal_closures = [
            (
                "Close the browser session",
                r#"{"action":"close_session","sessionId":"browser-1"}"#,
                serde_json::json!({
                    "kind": "browserSessionClosed",
                    "sessionId": "browser-1",
                    "sessionClosed": true
                }),
            ),
            (
                "Close the current browser tab",
                r#"{"action":"close_tab","sessionId":"browser-1","tabId":"tab-1"}"#,
                serde_json::json!({
                    "kind": "browserTabClosed",
                    "sessionId": "browser-1",
                    "tabId": "tab-1",
                    "tabClosed": true,
                    "remainingTabCount": 0
                }),
            ),
        ];

        for (query, arguments, closure_receipt) in terminal_closures {
            let plan = interaction_plan(query);
            assert!(
                plan.interaction_requirements.browser_observation,
                "an explicit browser-close request must compile an interaction completion gate: {query}"
            );
            let mut workflow =
                compile_workflow_ir(&plan, &balanced_profile(), false).expect("browser workflow");
            workflow.observe_tool_result_with_arguments(
                "observe-before",
                "browser_session",
                Some(r#"{"action":"observe"}"#),
                false,
                Some(&session_observation),
                "Observed the browser tab before closing it.",
            );
            assert!(
                !workflow.completion_allowed(),
                "pre-close observation cannot prove the requested close was performed"
            );

            for source_stable in [false, true] {
                let mut closed = workflow.clone();
                closed.observe_tool_result_at_source(
                    "close",
                    "browser_session",
                    Some(arguments),
                    false,
                    Some(&closure_receipt),
                    "Closed the requested browser target.",
                    source_stable,
                );
                assert!(
                    closed.completion_allowed(),
                    "a typed terminal closure receipt remains valid after the renderable target is gone: {arguments}"
                );
            }
        }
    }

    #[test]
    fn cleanup_pending_invalidates_pre_close_pixels_until_terminal_retry_succeeds() {
        let plan = interaction_plan("Close the browser session");
        let mut workflow =
            compile_workflow_ir(&plan, &balanced_profile(), false).expect("browser close workflow");
        let session_observation = serde_json::json!({
            "artifacts": {
                "kind": "browserObservation",
                "observation": { "screenshotHash": "pre-close-shot" }
            },
            "data": { "screenshotHash": "pre-close-shot" }
        });
        let close_arguments = r#"{"action":"close_session","sessionId":"browser-1"}"#;
        workflow.observe_tool_result_with_arguments(
            "observe-before",
            "browser_session",
            Some(r#"{"action":"observe"}"#),
            false,
            Some(&session_observation),
            "Observed before closing.",
        );
        assert!(!workflow.completion_allowed());
        assert_eq!(
            workflow
                .verification_gates
                .iter()
                .find(|gate| gate.kind == VerificationGateKind::BrowserSessionObservation)
                .and_then(|gate| gate.passed),
            Some(true),
            "pre-close pixels satisfy only the observation gate, not closure-performed"
        );

        workflow.observe_tool_result_with_arguments(
            "cleanup-pending",
            "browser_session",
            Some(close_arguments),
            true,
            Some(&serde_json::json!({
                "kind": "toolContractError",
                "code": "browser_cleanup_pending",
                "sideEffect": "may_have_occurred",
                "retryable": true
            })),
            "Temporary profile cleanup is pending.",
        );
        assert!(
            !workflow.completion_allowed(),
            "pre-close pixels cannot prove a cleanup-pending terminal state"
        );
        assert_eq!(
            workflow
                .verification_gates
                .iter()
                .find(|gate| gate.kind == VerificationGateKind::BrowserSessionObservation)
                .and_then(|gate| gate.passed),
            Some(false),
            "cleanup-pending must invalidate the pre-close screenshot"
        );

        workflow.observe_tool_result_with_arguments(
            "cleanup-retry",
            "browser_session",
            Some(close_arguments),
            false,
            Some(&serde_json::json!({
                "kind": "browserSessionClosed",
                "sessionId": "browser-1",
                "sessionClosed": true
            })),
            "Closed the retained empty session after cleanup succeeded.",
        );
        assert!(workflow.completion_allowed());
    }

    #[test]
    fn nonfinal_tab_close_requires_post_close_pixels_after_the_closure_receipt() {
        let plan = interaction_plan("Close the current browser tab");
        let mut workflow =
            compile_workflow_ir(&plan, &balanced_profile(), false).expect("browser close workflow");
        let observation = serde_json::json!({
            "artifacts": {
                "kind": "browserObservation",
                "observation": { "screenshotHash": "session-shot" }
            },
            "data": { "screenshotHash": "session-shot" }
        });
        workflow.observe_tool_result_with_arguments(
            "observe-before",
            "browser_session",
            Some(r#"{"action":"observe"}"#),
            false,
            Some(&observation),
            "Observed before closing one tab.",
        );
        assert!(!workflow.completion_allowed());

        workflow.observe_tool_result_with_arguments(
            "close-tab",
            "browser_session",
            Some(r#"{"action":"close_tab","sessionId":"browser-1","tabId":"tab-1"}"#),
            false,
            Some(&serde_json::json!({
                "kind": "browserTabClosed",
                "sessionId": "browser-1",
                "tabId": "tab-1",
                "tabClosed": true,
                "remainingTabCount": 1
            })),
            "Closed one tab; another tab remains.",
        );
        assert_eq!(
            workflow
                .verification_gates
                .iter()
                .find(|gate| gate.kind == VerificationGateKind::BrowserTerminalClosure)
                .and_then(|gate| gate.passed),
            Some(true)
        );
        assert!(
            !workflow.completion_allowed(),
            "a remaining tab must be observed after the close"
        );

        workflow.observe_tool_result_with_arguments(
            "open-follow-up-tab",
            "browser_session",
            Some(r#"{"action":"open_tab","sessionId":"browser-1","url":"https://example.com"}"#),
            false,
            None,
            "Opened a follow-up tab requested after the target close.",
        );
        assert_eq!(
            workflow
                .verification_gates
                .iter()
                .find(|gate| gate.kind == VerificationGateKind::BrowserTerminalClosure)
                .and_then(|gate| gate.passed),
            Some(true),
            "a target-bound close receipt is a monotonic action fact"
        );
        assert!(!workflow.completion_allowed());

        workflow.observe_tool_result_with_arguments(
            "observe-after",
            "browser_session",
            Some(r#"{"action":"observe"}"#),
            false,
            Some(&observation),
            "Observed the remaining tab after closing the target.",
        );
        assert!(workflow.completion_allowed());
    }

    #[test]
    fn all_tabs_requirement_completes_only_after_the_final_tab_receipt() {
        let plan = interaction_plan("Close all browser tabs");
        assert_eq!(
            plan.interaction_requirements.browser_terminal_closure,
            BrowserTerminalClosureRequirement::AllTabs
        );
        let mut workflow =
            compile_workflow_ir(&plan, &balanced_profile(), false).expect("all-tabs workflow");
        let observation = serde_json::json!({
            "artifacts": {
                "kind": "browserObservation",
                "observation": { "screenshotHash": "remaining-tab-shot" }
            },
            "data": { "screenshotHash": "remaining-tab-shot" }
        });

        workflow.observe_tool_result_with_arguments(
            "close-first",
            "browser_session",
            Some(r#"{"action":"close_tab","sessionId":"browser-1","tabId":"tab-1"}"#),
            false,
            Some(&serde_json::json!({
                "kind": "browserTabClosed",
                "sessionId": "browser-1",
                "tabId": "tab-1",
                "tabClosed": true,
                "remainingTabCount": 1
            })),
            "Closed only one of two tabs.",
        );
        workflow.observe_tool_result_with_arguments(
            "observe-remaining",
            "browser_session",
            Some(r#"{"action":"observe"}"#),
            false,
            Some(&observation),
            "Observed the remaining tab.",
        );
        assert!(
            !workflow.completion_allowed(),
            "a non-final tab receipt plus fresh pixels must not satisfy close-all"
        );
        assert_eq!(
            workflow
                .verification_gates
                .iter()
                .find(|gate| gate.kind == VerificationGateKind::BrowserTerminalClosure)
                .and_then(|gate| gate.passed),
            None
        );

        workflow.observe_tool_result_with_arguments(
            "close-final",
            "browser_session",
            Some(r#"{"action":"close_tab","sessionId":"browser-1","tabId":"tab-2"}"#),
            false,
            Some(&serde_json::json!({
                "kind": "browserTabClosed",
                "sessionId": "browser-1",
                "tabId": "tab-2",
                "tabClosed": true,
                "remainingTabCount": 0
            })),
            "Closed the final tab.",
        );
        assert!(workflow.completion_allowed());
    }

    #[test]
    fn terminal_closure_evidence_is_intent_bound_and_final_tab_only() {
        let close_tab_arguments =
            r#"{"action":"close_tab","sessionId":"browser-1","tabId":"tab-1"}"#;
        let final_tab_receipt = serde_json::json!({
            "kind": "browserTabClosed",
            "sessionId": "browser-1",
            "tabId": "tab-1",
            "tabClosed": true,
            "remainingTabCount": 0
        });

        let mut ordinary_workflow = compile_workflow_ir(
            &interaction_plan("Open the browser and click More information"),
            &balanced_profile(),
            false,
        )
        .expect("ordinary browser workflow");
        ordinary_workflow.observe_tool_result_with_arguments(
            "close",
            "browser_session",
            Some(close_tab_arguments),
            false,
            Some(&final_tab_receipt),
            "Closed a tab instead of performing the requested interaction.",
        );
        assert!(
            !ordinary_workflow.completion_allowed(),
            "terminal closure evidence must not satisfy a non-closure browser objective"
        );

        for (query, arguments, mismatched_receipt) in [
            (
                "Close the current browser tab",
                r#"{"action":"close_session","sessionId":"browser-1"}"#,
                serde_json::json!({
                    "kind": "browserSessionClosed",
                    "sessionId": "browser-1",
                    "sessionClosed": true
                }),
            ),
            (
                "Close the browser session",
                close_tab_arguments,
                final_tab_receipt.clone(),
            ),
        ] {
            let mut scoped_workflow =
                compile_workflow_ir(&interaction_plan(query), &balanced_profile(), false)
                    .expect("scoped browser close workflow");
            scoped_workflow.observe_tool_result_with_arguments(
                "wrong-close-kind",
                "browser_session",
                Some(arguments),
                false,
                Some(&mismatched_receipt),
                "Closed the wrong kind of browser target.",
            );
            assert!(
                !scoped_workflow.completion_allowed(),
                "terminal evidence must match the requested tab/session closure scope: {query}"
            );
        }

        for invalid_receipt in [
            serde_json::json!({
                "kind": "browserTabClosed",
                "sessionId": "browser-1",
                "tabId": "tab-1",
                "tabClosed": true,
                "remainingTabCount": 1
            }),
            serde_json::json!({
                "kind": "browserTabClosed",
                "sessionId": "browser-1",
                "tabId": "different-tab",
                "tabClosed": true,
                "remainingTabCount": 0
            }),
            serde_json::json!({
                "kind": "browserTabClosed",
                "sessionId": "browser-1",
                "tabId": "tab-1",
                "remainingTabCount": 0
            }),
        ] {
            let mut close_workflow = compile_workflow_ir(
                &interaction_plan("Close the current browser tab"),
                &balanced_profile(),
                false,
            )
            .expect("browser close workflow");
            close_workflow.observe_tool_result_with_arguments(
                "close",
                "browser_session",
                Some(close_tab_arguments),
                false,
                Some(&invalid_receipt),
                "Browser close returned incomplete terminal evidence.",
            );
            assert!(
                !close_workflow.completion_allowed(),
                "non-final, mismatched, or incomplete closure receipts must not bypass fresh observation: {invalid_receipt}"
            );
        }

        for arguments_without_target in [
            r#"{"action":"close_tab","sessionId":"browser-1"}"#,
            r#"{"action":"close_tab","tabId":"tab-1"}"#,
        ] {
            let mut close_workflow = compile_workflow_ir(
                &interaction_plan("Close the current browser tab"),
                &balanced_profile(),
                false,
            )
            .expect("browser close workflow");
            close_workflow.observe_tool_result_with_arguments(
                "close",
                "browser_session",
                Some(arguments_without_target),
                false,
                Some(&final_tab_receipt),
                "Browser close omitted its canonical target.",
            );
            assert!(
                !close_workflow.completion_allowed(),
                "terminal evidence must bind both sessionId and tabId: {arguments_without_target}"
            );
        }

        let compound_plan =
            interaction_plan("Open example.com, close the tab, then close the browser session");
        assert_eq!(
            compound_plan
                .interaction_requirements
                .browser_terminal_closure,
            BrowserTerminalClosureRequirement::Session,
            "the last terminal clause owns the requested end state"
        );
        let mut compound_workflow = compile_workflow_ir(&compound_plan, &balanced_profile(), false)
            .expect("compound browser close workflow");
        compound_workflow.observe_tool_result_with_arguments(
            "close-only-tab",
            "browser_session",
            Some(close_tab_arguments),
            false,
            Some(&final_tab_receipt),
            "Closed only the earlier tab clause.",
        );
        assert!(
            !compound_workflow.completion_allowed(),
            "an earlier tab closure cannot satisfy a later session-close end state"
        );
    }

    #[test]
    fn browser_inventory_reads_preserve_a_fresh_session_observation() {
        let plan = interaction_plan("Open the browser, visit https://example.com, and click More");
        let mut workflow =
            compile_workflow_ir(&plan, &balanced_profile(), false).expect("browser workflow");
        let session_observation = serde_json::json!({
            "artifacts": { "kind": "browserObservation" },
            "data": { "screenshotHash": "fresh-session-shot" }
        });
        workflow.observe_tool_result_with_arguments(
            "observe",
            "browser_session",
            Some(r#"{"action":"observe"}"#),
            false,
            Some(&session_observation),
            "Observed the browser tab.",
        );
        assert!(workflow.completion_allowed());

        for action in ["list_sessions", "list_tabs"] {
            workflow.observe_tool_result_with_arguments(
                "inventory",
                "browser_session",
                Some(&format!(r#"{{"action":"{action}"}}"#)),
                false,
                None,
                "Listed browser state.",
            );
            assert!(
                workflow.completion_allowed(),
                "read-only browser action `{action}` must not invalidate a fresh observation"
            );
        }
    }

    #[test]
    fn page_search_intermediate_baseline_requires_verified_submission_and_fresh_receiver() {
        use serde_json::json;
        let plan = interaction_plan("Capture this app window, click Search, then verify it");
        let mut receipt = json!({"data":{"frame":24,"sourceFrame":20,"baselineFrame":23,
            "captureMs":8,"sameReceiver":true,"inputEpochMatched":true,"status":"submitted",
            "browserSearchVerified":true,"evidence":{"delivery":"delivered","effectObserved":true,"uncertain":false}}});
        let accepted = |args: &serde_json::Value, receipt: &serde_json::Value| {
            let mut ir = compile_workflow_ir(&plan, &balanced_profile(), false).unwrap();
            ir.observe_fast_desktop(&args.to_string(), false, Some(receipt));
            ir.completion_allowed()
        };
        let args =
            json!({"action":"click","frame":20,"x":300,"y":150,"text":"query","submit":true});
        assert!(accepted(&args, &receipt));
        assert!(accepted(
            &json!({"action":"type","frame":20,"text":"query","submit":true}),
            &receipt
        ));
        for key in [
            "sourceFrame",
            "baselineFrame",
            "sameReceiver",
            "inputEpochMatched",
            "status",
            "browserSearchVerified",
            "captureMs",
        ] {
            let mut missing = receipt.clone();
            missing["data"][key] = serde_json::Value::Null;
            assert!(!accepted(&args, &missing), "{key}");
        }
        for baseline in [19, 24, 25] {
            let mut stale = receipt.clone();
            stale["data"]["baselineFrame"] = json!(baseline);
            assert!(!accepted(&args, &stale));
        }
        assert!(!accepted(
            &json!({"action":"press","frame":20,"key_sequence":"enter"}),
            &receipt
        ));
        assert!(!accepted(
            &json!({"action":"click","frame":20,"x":300,"y":150}),
            &receipt
        ));
        receipt["data"]["evidence"]["uncertain"] = json!(true);
        assert!(!accepted(&args, &receipt));
    }

    #[test]
    fn fast_desktop_workflow_binds_native_activation_to_a_verified_foreground_transition() {
        use crate::live_analysis::control_session::{readback_evidence, View, REUSED};
        use serde_json::{json, Value};

        let plan = interaction_plan("Capture this app window, click Save, then verify it");
        let make = || compile_workflow_ir(&plan, &balanced_profile(), false).unwrap();
        let accepts = |args: &Value, receipt: &Value, error: bool| {
            let mut state = make();
            state.observe_fast_desktop(&args.to_string(), error, Some(receipt));
            state.completion_allowed()
        };
        for (action, path) in [
            ("switch_app", "existing_window"),
            ("activate_installed", "installed_application"),
        ] {
            let args = json!({"action":action,"frame":7});
            let mut data = json!({
                "frame":8,"sourceFrame":7,"baselineFrame":7,"captureMs":8,
                "status":REUSED,"activationPath":path,"appForegroundVerified":true,
                "foregroundVerified":true,"foregroundChanged":true,"inputEpochMatched":true,
                "sameReceiver":false,"sameView":true,"fullDesktop":true,"cropped":false
            });
            // Use the adapter's actual proof generator. Identical pixels
            // across different native windows are not identity evidence.
            let view = View {
                number: 8,
                jpeg: String::new(),
                changed: false,
            };
            let proof = readback_evidence(REUSED, Some(7), &view, &data, false);
            data["evidence"] = proof;
            let receipt = json!({"data":data});
            assert!(accepts(&args, &receipt, false), "{action}");
            let mut from_panel = receipt.clone();
            from_panel["data"]["sameReceiver"] = Value::Null;
            assert!(accepts(&args, &from_panel, false));
            assert!(!accepts(&args, &receipt, true));
            assert!(!accepts(
                &json!({"action":action,"frame":6}),
                &receipt,
                false
            ));
            assert!(!accepts(
                &json!({"action":action,"frame":7,"app":"other"}),
                &receipt,
                false
            ));

            for (key, bad) in [
                (
                    "/data/activationPath",
                    json!(if action == "switch_app" {
                        "installed_application"
                    } else {
                        "existing_window"
                    }),
                ),
                ("/data/activationPath", json!("visible_icon")),
                ("/data/appForegroundVerified", json!(false)),
                ("/data/foregroundVerified", json!(false)),
                ("/data/foregroundChanged", json!(false)),
                ("/data/foregroundChanged", Value::Null),
                ("/data/sameReceiver", json!(true)),
                ("/data/sameView", json!(false)),
                ("/data/fullDesktop", json!(false)),
                ("/data/cropped", json!(true)),
                ("/data/frame", json!(7)),
                ("/data/sourceFrame", json!(6)),
                ("/data/baselineFrame", json!(6)),
                ("/data/captureMs", Value::Null),
                ("/data/inputEpochMatched", json!(false)),
                ("/data/evidence/uncertain", json!(true)),
                ("/data/evidence/effectObserved", json!(false)),
                ("/data/evidence/effectVerified", json!(false)),
                ("/data/evidence/verifiedEffect", Value::Null),
                ("/data/evidence/viewCheck", json!("inspect_view")),
            ] {
                let mut broken = receipt.clone();
                *broken.pointer_mut(key).unwrap() = bad;
                assert!(!accepts(&args, &broken, false), "{action} {key}");
            }
            let mut uncertain = receipt.clone();
            uncertain["sideEffect"] = json!("may_have_occurred");
            assert!(!accepts(&args, &uncertain, false));
            let mut same = receipt.clone();
            same["data"]["sameReceiver"] = json!(true);
            same["data"]["foregroundChanged"] = json!(false);
            same["data"]["status"] = json!("input_delivered");
            // An ordinary same-window readback cannot substitute for an
            // activation, even after a second successful inspection.
            let mut state = make();
            state.observe_fast_desktop(&args.to_string(), false, Some(&same));
            state.observe_fast_desktop(
                r#"{"action":"observe"}"#,
                false,
                Some(
                    &json!({"data":{"frame":9,"captureMs":3,"status":"inspection",
                    "evidence":{"delivery":"not_sent"}}}),
                ),
            );
            assert!(!state.completion_allowed());

            let mut pending = make();
            pending.observe_tool_result_with_arguments(
                "original",
                "computer_control",
                Some(r#"{"action":"invoke","window_id":42,"observation_id":"before"}"#),
                false,
                Some(&json!({"artifacts":{"kind":"computerControl"},
                    "data":{"windowId":42,"inputDelivered":true,"targetVerified":true}})),
                "Sent to the original window.",
            );
            pending.observe_fast_desktop(&args.to_string(), false, Some(&receipt));
            assert!(!pending.completion_allowed());
        }
    }

    #[test]
    fn fast_desktop_workflow_requires_correlated_evidence_and_keeps_ordinary_targets() {
        use serde_json::json;
        let plan = interaction_plan("Capture this app window, click Save, then verify it");
        let make = || compile_workflow_ir(&plan, &balanced_profile(), false).unwrap();
        let args = r#"{"action":"click","frame":20,"x":40,"y":64}"#;
        let receipt = json!({"data":{"frame":21,"sourceFrame":20,"baselineFrame":20,
            "captureMs":16,"sameReceiver":true,"inputEpochMatched":true,"status":"input_delivered",
            "evidence":{"delivery":"delivered","effectObserved":true,"uncertain":false}}});
        let mut state = make();
        assert!(!state.completion_allowed());
        state.observe_fast_desktop(args, false, Some(&receipt));
        assert!(state.completion_allowed());
        for field in [
            "frame",
            "baselineFrame",
            "inputEpochMatched",
            "sourceFrame",
            "sameReceiver",
            "captureMs",
        ] {
            let mut invalid = receipt.clone();
            invalid["data"][field] = serde_json::Value::Null;
            let mut state = make();
            state.observe_fast_desktop(args, false, Some(&invalid));
            state.observe_fast_desktop(r#"{"action":"observe"}"#,false,Some(&json!({"data":{
                "frame":22,"captureMs":16,"status":"inspection","evidence":{"delivery":"not_sent"}
            }})));
            assert!(!state.completion_allowed(), "{field}");
        }
        let mut switched = json!({"data":{"frame":8,"captureMs":22,"status":"window_activated",
            "inputEpochMatched":true,"foregroundVerified":true,
            "evidence":{"delivery":"delivered","effectObserved":true,"effectVerified":true,"uncertain":false}}});
        let open = r#"{"action":"open_app","app":"Calculator"}"#;
        let mut state = make();
        state.observe_fast_desktop(open, false, Some(&switched));
        assert!(state.completion_allowed());
        switched["data"]["foregroundVerified"] = json!(false);
        state.observe_fast_desktop(open, false, Some(&switched));
        assert!(!state.completion_allowed());
        let mut state = make();
        state.observe_tool_result_with_arguments(
            "control-a",
            "computer_control",
            Some(r#"{"action":"invoke","window_id":42,"observation_id":"before-a"}"#),
            false,
            Some(&json!({"artifacts":{"kind":"computerControl"},
                "data":{"windowId":42,"inputDelivered":true,"targetVerified":true}})),
            "Sent in A.",
        );
        state.observe_fast_desktop(args, false, Some(&receipt));
        assert!(!state.completion_allowed());
    }

    #[test]
    fn desktop_completion_does_not_accept_a_different_window() {
        let plan = interaction_plan("Capture this app window, click Save, then verify it");
        let mut workflow = compile_workflow_ir(&plan, &balanced_profile(), false).unwrap();
        workflow.observe_tool_result_with_arguments(
            "control-a",
            "computer_control",
            Some(r#"{"action":"invoke","window_id":42,"observation_id":"before-a"}"#),
            false,
            Some(&serde_json::json!({
                "artifacts": {"kind":"computerControl"},
                "data": {"windowId":42,"inputDelivered":true,"targetVerified":true}
            })),
            "Save clicked in window A.",
        );
        workflow.observe_tool_result_with_arguments(
            "capture-b",
            "computer_observe",
            Some(r#"{"action":"capture_window","window_id":43}"#),
            false,
            Some(&serde_json::json!({
                "artifacts": {"kind":"computerObservation"},
                "data": {"observationId":"after-b","window":{"id":43},"screenshotHash":"b-pixels"}
            })),
            "Captured unrelated window B.",
        );
        assert!(
            !workflow.completion_allowed(),
            "pixels from B cannot verify input delivered to A"
        );
    }

    fn desktop_closure_fixture() -> serde_json::Value {
        serde_json::json!({"artifacts":{"kind":"computerControl"},"data":{
            "windowId":42,"targetIdentity":"target-a","targetVerified":true,"inputDelivered":true,
            "deliveryStatus":"delivered","effect":"window_closed","actionReceiptId":"close-a",
            "terminalWindowReceipt":{"kind":"computerWindowClosure","windowId":42,"targetIdentity":"target-a",
                "actionReceiptId":"close-a","windowExists":false,"inputDelivered":true}
        }})
    }

    fn desktop_modal_handoff_fixture() -> serde_json::Value {
        let mut receipt = desktop_closure_fixture();
        receipt["data"]["consumedObservationId"] = serde_json::json!("before");
        receipt["data"]["modalOwnerHandoffReceipt"] = serde_json::json!({
            "kind":"computerModalOwnerHandoff","windowId":42,"targetIdentity":"target-a",
            "consumedObservationId":"before","actionReceiptId":"close-a","windowExists":false,
            "inputDelivered":true,"ownerRelationshipVerified":true,"ownerObservedBeforeAction":true,
            "ownerObservationNotBeforeMs":1000,"owner":{"windowId":77,"targetIdentity":"exact-owner"}
        });
        receipt
    }

    fn observe_modal_owner(
        workflow: &mut WorkflowIr,
        window: u64,
        identity: &str,
        captured: Option<i64>,
    ) {
        workflow.observe_tool_result_with_arguments(
            "owner-capture",
            "computer_observe",
            Some(&serde_json::json!({"action":"capture_window","window_id":window}).to_string()),
            false,
            Some(
                &serde_json::json!({"data":{"kind":"computerObservationReceipt","windowId":window,
                "targetIdentity":identity,"observationId":format!("owner-{captured:?}"),
                "observationCapturedAtMs":captured,"screenshotHash":"owner-pixels"}}),
            ),
            "owner screenshot",
        );
    }

    #[test]
    fn modal_handoff_transfers_editing_obligation_to_fresh_exact_owner_evidence() {
        for objective in [
            "Capture this app window and click Save",
            "Capture this app window, close the window, then verify it",
        ] {
            let plan = interaction_plan(objective);
            let mut workflow = compile_workflow_ir(&plan, &balanced_profile(), false).unwrap();
            let close_contract = workflow
                .completion_contract
                .desktop_terminal_closure_evidence;
            workflow.observe_tool_result_with_arguments(
                "dialog-ok",
                "computer_control",
                Some(r#"{"action":"invoke","window_id":42,"observation_id":"before"}"#),
                false,
                Some(&desktop_modal_handoff_fixture()),
                "dialog closed, owner available",
            );
            assert_eq!(workflow.checkpoint.desktop_observation_targets.len(), 1);
            assert_eq!(
                workflow.checkpoint.desktop_observation_targets[0].window_id,
                77
            );
            assert_eq!(
                workflow.checkpoint.desktop_observation_targets[0].observation_not_before_ms,
                Some(1000)
            );
            assert!(workflow.checkpoint.desktop_observation_targets[0]
                .consumed_observation_id
                .is_none());
            assert_eq!(
                workflow
                    .completion_contract
                    .desktop_terminal_closure_evidence,
                close_contract
            );
            assert!(
                !workflow.completion_allowed(),
                "handoff cannot directly complete even an explicit close task"
            );
            for (window, identity, time) in [
                (78, "exact-owner", Some(1001)),
                (77, "same-pid-other-window", Some(1001)),
                (77, "exact-owner", None),
                (77, "exact-owner", Some(999)),
                (77, "exact-owner", Some(1000)),
            ] {
                observe_modal_owner(&mut workflow, window, identity, time);
                assert!(
                    !workflow.completion_allowed(),
                    "accepted wrong or stale owner: {window}/{identity}/{time:?}"
                );
            }
            observe_modal_owner(&mut workflow, 77, "exact-owner", Some(1001));
            assert!(workflow.completion_allowed());
        }
    }

    #[test]
    fn closure_targets_the_closing_window_after_unrelated_edits_and_dialogs() {
        let plan = interaction_plan("Capture this app window, close the window, then verify it");
        let mut workflow = compile_workflow_ir(&plan, &balanced_profile(), false).unwrap();
        workflow.observe_tool_result_with_arguments("edit", "computer_control",
            Some(r#"{"action":"type_text","window_id":77,"observation_id":"edited","text":"draft"}"#), false,
            Some(&serde_json::json!({"data":{"windowId":77,"targetIdentity":"exact-owner","consumedObservationId":"edited"}})), "Edited the other app");
        observe_modal_owner(&mut workflow, 77, "exact-owner", Some(100));
        let opening = serde_json::json!({"artifacts":{"kind":"computerControl"},"data":{
            "windowId":77,"targetIdentity":"exact-owner","consumedObservationId":"before-opening",
            "targetVerified":true,"inputDelivered":true,"deliveryStatus":"delivered",
            "effect":"modal_child_handoff","actionReceiptId":"open-picker",
            "modalChildTarget":{"windowId":42,"targetIdentity":"target-a","ownerRelationshipVerified":true,"observationNotBeforeMs":101}
        }});
        workflow.observe_tool_result_with_arguments(
            "picker",
            "computer_control",
            None,
            false,
            Some(&opening),
            "Opened a picker",
        );
        workflow.observe_tool_result_with_arguments(
            "dismiss",
            "computer_control",
            None,
            false,
            Some(&desktop_modal_handoff_fixture()),
            "Dismissed picker",
        );
        observe_modal_owner(&mut workflow, 77, "exact-owner", Some(1001));
        assert!(workflow.checkpoint.desktop_closure_target.is_none());
        assert!(!workflow.completion_allowed());
        let mut closed = desktop_closure_fixture();
        for path in ["/data", "/data/terminalWindowReceipt"] {
            let value = closed.pointer_mut(path).unwrap();
            value["windowId"] = serde_json::json!(88);
            value["targetIdentity"] = serde_json::json!("requested-window");
        }
        workflow.observe_tool_result_with_arguments("close", "computer_use",
            Some(r#"{"action":"invoke","target":{"kind":"window","window_id":88},"observation_id":"latest","element_id":"e3"}"#),
            false, Some(&closed), "Closed the requested window");
        assert!(workflow.completion_allowed());
    }

    #[test]
    fn modal_handoff_cancel_preserves_original_terminal_target_until_its_own_closure() {
        let plan = interaction_plan("Capture this app window, close the window, then verify it");
        let opening = serde_json::json!({"artifacts":{"kind":"computerControl"},"data":{
            "windowId":77,"targetIdentity":"exact-owner","consumedObservationId":"owner-before",
            "targetVerified":true,"inputDelivered":true,"deliveryStatus":"delivered",
            "effect":"modal_child_handoff","actionReceiptId":"open",
            "modalChildTarget":{"windowId":42,"targetIdentity":"target-a","ownerRelationshipVerified":true,
                "observationNotBeforeMs":990}
        }});
        let mut original = compile_workflow_ir(&plan, &balanced_profile(), false).unwrap();
        original.observe_tool_result_with_arguments(
            "open",
            "computer_use",
            Some(&crate::tool_argument_projection::audit_safe_arguments_string(
                "computer_use", r#"{"action":"press","target":{"kind":"window","window_id":77},"observation_id":"owner-before","key_sequence":"Alt + F4"}"#,
            )),
            false,
            Some(&opening),
            "opened confirmation",
        );
        let saved: WorkflowIr =
            serde_json::from_value(serde_json::to_value(&original).unwrap()).unwrap();
        for confirm_exit in [false, true] {
            let mut resumed = compile_workflow_ir(&plan, &balanced_profile(), false).unwrap();
            resumed.restore_desktop_checkpoint(&saved);
            assert_eq!(
                resumed
                    .checkpoint
                    .desktop_closure_target
                    .as_ref()
                    .unwrap()
                    .window_id,
                77
            );
            observe_modal_owner(&mut resumed, 42, "target-a", Some(999));
            assert!(!resumed.completion_allowed());
            let mut close = desktop_modal_handoff_fixture();
            if confirm_exit {
                close["data"]["modalOwnerHandoffReceipt"] = serde_json::Value::Null;
                close["data"]["terminalWindowReceipt"]["closedModalOwner"] = serde_json::json!({
                    "windowId":77,"targetIdentity":"exact-owner","windowExists":false,"ownerObservedBeforeAction":true
                });
            }
            resumed.observe_tool_result_with_arguments(
                "answer",
                "computer_control",
                None,
                false,
                Some(&close),
                "dialog closed",
            );
            if !confirm_exit {
                observe_modal_owner(&mut resumed, 77, "exact-owner", Some(1001));
                assert!(
                    !resumed.completion_allowed(),
                    "cancel closed only the dialog"
                );
                let mut close_owner = desktop_closure_fixture();
                for path in ["/data", "/data/terminalWindowReceipt"] {
                    let fields = close_owner.pointer_mut(path).unwrap();
                    fields["windowId"] = serde_json::json!(77);
                    fields["targetIdentity"] = serde_json::json!("exact-owner");
                }
                resumed.observe_tool_result_with_arguments(
                    "quit",
                    "computer_control",
                    None,
                    false,
                    Some(&close_owner),
                    "owner closed",
                );
            }
            assert!(resumed.completion_allowed());
        }
    }

    #[test]
    fn modal_handoff_rejects_forged_or_missing_owner_relation_receipts() {
        let plan = interaction_plan("Capture this app window and click Save");
        for (path, invalid) in [
            ("/data/modalOwnerHandoffReceipt", serde_json::Value::Null),
            (
                "/data/modalOwnerHandoffReceipt/ownerRelationshipVerified",
                serde_json::json!(false),
            ),
            (
                "/data/modalOwnerHandoffReceipt/ownerObservedBeforeAction",
                serde_json::Value::Null,
            ),
            (
                "/data/modalOwnerHandoffReceipt/windowExists",
                serde_json::json!(true),
            ),
            (
                "/data/modalOwnerHandoffReceipt/consumedObservationId",
                serde_json::json!("other-token"),
            ),
            (
                "/data/modalOwnerHandoffReceipt/actionReceiptId",
                serde_json::json!("other-action"),
            ),
            (
                "/data/modalOwnerHandoffReceipt/targetIdentity",
                serde_json::json!("recycled-dialog"),
            ),
            (
                "/data/modalOwnerHandoffReceipt/owner/windowId",
                serde_json::json!(42),
            ),
            (
                "/data/modalOwnerHandoffReceipt/owner/targetIdentity",
                serde_json::json!(""),
            ),
            (
                "/data/modalOwnerHandoffReceipt/ownerObservationNotBeforeMs",
                serde_json::json!(0),
            ),
            ("/data/targetVerified", serde_json::json!(false)),
            ("/data/inputDelivered", serde_json::json!(false)),
            ("/data/windowId", serde_json::json!(99)),
            ("/data/consumedObservationId", serde_json::Value::Null),
        ] {
            let mut workflow = compile_workflow_ir(&plan, &balanced_profile(), false).unwrap();
            let mut receipt = desktop_modal_handoff_fixture();
            *receipt.pointer_mut(path).unwrap() = invalid;
            workflow.observe_tool_result_with_arguments(
                "dialog-ok",
                "computer_control",
                Some(r#"{"action":"invoke","window_id":42,"observation_id":"before"}"#),
                false,
                Some(&receipt),
                "unverified handoff",
            );
            observe_modal_owner(&mut workflow, 77, "exact-owner", Some(1001));
            assert!(
                !workflow.completion_allowed(),
                "invalid handoff accepted at {path}"
            );
            assert_eq!(
                workflow.checkpoint.desktop_observation_targets[0].window_id, 42,
                "{path}"
            );
        }
    }

    #[test]
    fn explicit_desktop_close_requires_and_accepts_bound_host_terminal_evidence() {
        let plan = interaction_plan("Capture this app window, close the window, then verify it");
        let mut workflow = compile_workflow_ir(&plan, &balanced_profile(), false).unwrap();
        assert!(
            workflow
                .completion_contract
                .desktop_terminal_closure_evidence
        );
        workflow.observe_tool_result_with_arguments("capture", "computer_observe", Some(r#"{"action":"capture_window","window_id":42}"#), false,
            Some(&serde_json::json!({"artifacts":{"kind":"computerObservation"},"data":{"windowId":42,"observationId":"before","targetIdentity":"target-a","screenshotHash":"pixels"}})), "pre-close capture");
        assert!(
            !workflow.completion_allowed(),
            "pre-close pixels do not prove closure"
        );
        workflow.observe_tool_result_with_arguments("close", "computer_control", Some(r#"{"action":"key","window_id":42,"observation_id":"before","key_sequence":"alt+f4"}"#), false, Some(&desktop_closure_fixture()), "closed exact window");
        assert!(workflow.completion_allowed());
    }

    #[test]
    fn explicit_known_app_close_tasks_accept_bound_terminal_evidence() {
        for objective in [
            "关闭 Excel",
            "退出计算器",
            "Close Microsoft Word",
            "Quit Outlook",
            "Exit Discord",
            "关掉飞书",
        ] {
            let plan = interaction_plan(objective);
            let mut workflow = compile_workflow_ir(&plan, &balanced_profile(), false).unwrap();
            assert!(
                workflow
                    .completion_contract
                    .desktop_terminal_closure_evidence,
                "{objective}"
            );
            assert!(!workflow.completion_allowed());
            workflow.observe_tool_result_with_arguments("close", "computer_control",
                Some(r#"{"action":"key","window_id":42,"observation_id":"before","key_sequence":"alt+f4"}"#),
                false, Some(&desktop_closure_fixture()), "closed exact window");
            assert!(workflow.completion_allowed(), "{objective}");
        }
    }

    #[test]
    fn ordinary_edit_or_negated_close_cannot_accept_a_disappeared_window_as_success() {
        for objective in [
            "Capture this app window and click Save",
            "Capture this app window, but do not close the window",
            "Capture this app window and change the close the window setting",
            "观察这个窗口，不要关闭窗口",
            "在记事本输入 Alt+F4 的使用方法并保存",
            "In Notepad, type close the window",
            "观察这个窗口，但无需关闭窗口",
            "输入‘关闭Excel’的操作说明",
            "在记事本输入‘退出计算器’并保存",
            "Type Close Microsoft Word",
            "不要关闭 Excel",
            "不退出计算器",
        ] {
            let plan = interaction_plan(objective);
            let mut workflow = compile_workflow_ir(&plan, &balanced_profile(), false).unwrap();
            assert!(
                !workflow
                    .completion_contract
                    .desktop_terminal_closure_evidence,
                "{objective}"
            );
            workflow.observe_tool_result_with_arguments(
                "control",
                "computer_control",
                Some(r#"{"action":"invoke","window_id":42,"observation_id":"before"}"#),
                false,
                Some(&desktop_closure_fixture()),
                "window disappeared",
            );
            assert!(
                !workflow.completion_allowed(),
                "ordinary editing cannot be verified by a crash: {objective}"
            );
        }
    }

    #[test]
    fn desktop_close_rejects_wrong_target_and_unverified_capture_failures() {
        let plan = interaction_plan("Capture this app window, close the window, then verify it");
        let base = desktop_closure_fixture();
        for (path, invalid) in [
            (
                "/data/terminalWindowReceipt/windowId",
                serde_json::json!(43),
            ),
            (
                "/data/terminalWindowReceipt/targetIdentity",
                serde_json::json!("other-process"),
            ),
            (
                "/data/terminalWindowReceipt/actionReceiptId",
                serde_json::json!("other-action"),
            ),
            (
                "/data/terminalWindowReceipt/windowExists",
                serde_json::json!(true),
            ),
            (
                "/data/terminalWindowReceipt/inputDelivered",
                serde_json::json!(false),
            ),
            ("/data/terminalWindowReceipt", serde_json::Value::Null),
        ] {
            let mut workflow = compile_workflow_ir(&plan, &balanced_profile(), false).unwrap();
            let mut data = base.clone();
            *data.pointer_mut(path).unwrap() = invalid;
            workflow.observe_tool_result_with_arguments("close", "computer_control", Some(r#"{"action":"key","window_id":42,"observation_id":"before","key_sequence":"alt+f4"}"#), false, Some(&data), "capture unavailable");
            assert!(
                !workflow.completion_allowed(),
                "invalid closure accepted at {path}"
            );
        }
    }

    #[test]
    fn desktop_control_target_uses_normalized_aliases_and_host_consumed_token() {
        let data = serde_json::json!({"data":{"windowId":42,"targetIdentity":"target-a","consumedObservationId":"before-host"}});
        let target = desktop_control_target(
            Some(r#"{"windowId":42,"observationId":"before-alias"}"#),
            Some(&data),
        )
        .unwrap();
        assert_eq!(
            target.consumed_observation_id.as_deref(),
            Some("before-host")
        );
        let fallback = desktop_control_target(None, Some(&data)).unwrap();
        assert_eq!(
            fallback.consumed_observation_id.as_deref(),
            Some("before-host")
        );
        let alias_only = desktop_control_target(
            Some(r#"{"windowId":42,"observationId":"before-alias"}"#),
            None,
        )
        .unwrap();
        assert_eq!(
            alias_only.consumed_observation_id.as_deref(),
            Some("before-alias")
        );
        let redacted = desktop_control_target(
            Some(r#"{"window_id":42,"observation_id":"<observation-token-redacted>"}"#),
            None,
        )
        .unwrap();
        assert!(redacted.consumed_observation_id.is_none());
    }

    #[test]
    fn redacted_stop_replay_uses_host_token_and_rejects_pre_action_capture() {
        for (tool, arguments, observe_tool, observe_arguments) in [
            (
                "computer_control",
                r#"{"action":"invoke","window_id":42,"observation_id":"before-host"}"#,
                "computer_observe",
                r#"{"action":"capture_window","window_id":42}"#,
            ),
            (
                "computer_use",
                r#"{"action":"invoke","target":{"kind":"window","window_id":42},"observation_id":"before-host"}"#,
                "computer_use",
                r#"{"action":"observe","target":{"kind":"window","window_id":42}}"#,
            ),
        ] {
            let plan = interaction_plan("Capture this app window, click Save, then verify it");
            let mut workflow = compile_workflow_ir(&plan, &balanced_profile(), false).unwrap();
            let audit =
                crate::tool_argument_projection::audit_safe_arguments_string(tool, arguments);
            workflow.observe_tool_result_with_arguments("replayed-control", tool, Some(&audit), false,
            Some(&serde_json::json!({"data":{"windowId":42,"targetIdentity":"target-a","consumedObservationId":"before-host"}})), "committed host receipt");
            assert_eq!(workflow.checkpoint.desktop_observation_targets.len(), 1);
            assert_eq!(
                workflow.checkpoint.desktop_observation_targets[0]
                    .consumed_observation_id
                    .as_deref(),
                Some("before-host")
            );
            for (token, expected) in [("before-host", false), ("after-host", true)] {
                workflow.observe_tool_result_with_arguments("capture", observe_tool, Some(observe_arguments), false,
                Some(&serde_json::json!({"data":{"kind":"computerObservationReceipt","windowId":42,"targetIdentity":"target-a","observationId":token,"screenshotHash":"pixels"}})), "host capture");
                assert_eq!(workflow.completion_allowed(), expected);
            }
        }
    }

    #[test]
    fn desktop_completion_accepts_verified_post_action_observation() {
        let plan = interaction_plan("Capture this app window, click Save, then verify it");
        let mut workflow = compile_workflow_ir(&plan, &balanced_profile(), false).unwrap();
        workflow.observe_tool_result_with_arguments(
            "control-a", "computer_control",
            Some(r#"{"action":"invoke","window_id":42,"observation_id":"before-a"}"#),
            false,
            Some(&serde_json::json!({
                "artifacts": {"kind":"computerControl"},
                "data": {
                    "windowId":42,"targetIdentity":"target-a","targetVerified":true,
                    "inputDelivered":true,"deliveryStatus":"delivered", "actionReceiptId":"action-a",
                    "observationId":"after-a",
                    "observation":{"observationId":"after-a","targetIdentity":"target-a",
                        "window":{"id":42},"screenshotHash":"a-after-pixels"}
                }
            })), "Input delivered, followed by a fresh verified capture of A.",
        );
        assert!(
            workflow.completion_allowed(),
            "the native action already returned fresh same-target evidence"
        );
    }

    #[test]
    fn desktop_completion_retains_every_pending_target_through_checkpoint_replay() {
        let plan = interaction_plan("Capture this app window, click Save, then verify it");
        let mut workflow = compile_workflow_ir(&plan, &balanced_profile(), false).unwrap();
        for window in [42, 43] {
            workflow.observe_tool_result_with_arguments(
                "control", "computer_control",
                Some(&serde_json::json!({"action":"invoke","window_id":window,"observation_id":format!("before-{window}")}).to_string()),
                false,
                Some(&serde_json::json!({"data":{"windowId":window,"targetIdentity":format!("target-{window}")}})),
                "Input delivered without a post-action capture.",
            );
        }
        let saved = serde_json::to_string(&workflow).unwrap();
        let mut workflow: WorkflowIr = serde_json::from_str(&saved).unwrap();
        for (window, identity, token, expected) in [
            (42, "recycled-window", "new", false),
            (42, "target-42", "before-42", false),
            (43, "target-43", "after-43", false),
            (42, "target-42", "after-42", true),
        ] {
            workflow.observe_tool_result_with_arguments(
                "capture", "computer_observe",
                Some(&serde_json::json!({"action":"capture_window","window_id":window}).to_string()),
                false,
                Some(&serde_json::json!({"artifacts":{"kind":"computerObservation"},"data":{
                    "window":{"id":window},"targetIdentity":identity,"observationId":token,"screenshotHash":"pixels"
                }})), "Captured a window.",
            );
            assert_eq!(
                workflow.completion_allowed(),
                expected,
                "window={window}, identity={identity}, token={token}"
            );
            if token == "after-43" {
                assert!(workflow
                    .completion_progress_milestones()
                    .iter()
                    .any(|item| item == "desktop-target:43:target-43"));
                assert!(workflow
                    .completion_repair_guidance()
                    .contains("window_id values: 42"));
            }
        }
    }

    #[test]
    fn desktop_post_action_evidence_requires_actual_fresh_same_target_capture() {
        let base = serde_json::json!({
            "artifacts":{"kind":"computerControl"},"data":{
                "windowId":42,"targetIdentity":"target-a","targetVerified":true,
                "inputDelivered":true,"deliveryStatus":"delivered","actionReceiptId":"a",
                "observationId":"after-a","observation":{
                    "observationId":"after-a","window":{"id":42},"targetIdentity":"target-a","screenshotHash":"pixels"
                }
            }
        });
        let args = Some(r#"{"action":"invoke","window_id":42,"observation_id":"before-a"}"#);
        assert!(verified_post_action_desktop_observation(args, Some(&base)));
        for (path, invalid) in [
            ("/data/targetVerified", serde_json::json!(false)),
            ("/data/inputDelivered", serde_json::json!(false)),
            ("/data/deliveryStatus", serde_json::json!("not_started")),
            ("/data/actionReceiptId", serde_json::json!("")),
            ("/data/observationId", serde_json::json!("before-a")),
            (
                "/data/observation/observationId",
                serde_json::json!("before-a"),
            ),
            ("/data/observation/window/id", serde_json::json!(43)),
            (
                "/data/observation/targetIdentity",
                serde_json::json!("other-target"),
            ),
            ("/data/observation/screenshotHash", serde_json::json!("")),
        ] {
            let mut value = base.clone();
            *value.pointer_mut(path).unwrap() = invalid;
            assert!(
                !verified_post_action_desktop_observation(args, Some(&value)),
                "accepted invalid receipt at {path}"
            );
        }
    }

    #[test]
    fn desktop_control_requires_fresh_computer_observation_before_completion() {
        let plan = interaction_plan(
            "Capture this app window, click the Save button with the mouse, then verify it",
        );
        let mut workflow =
            compile_workflow_ir(&plan, &balanced_profile(), false).expect("desktop workflow");

        assert!(!workflow.completion_allowed());
        workflow.observe_tool_result_with_arguments(
            "list-before",
            "computer_observe",
            Some(r#"{"action":"list_windows"}"#),
            false,
            Some(&serde_json::json!({
                "artifacts": { "kind": "computerObservation" },
                "data": {
                    "windows": [],
                    "screenshotHash": "forged-or-stale-list-thumbnail"
                }
            })),
            "Listed windows.",
        );
        assert!(!workflow.completion_allowed());
        let captured_window = serde_json::json!({
            "artifacts": { "kind": "computerObservation" },
            "data": { "screenshotHash": "capture-hash" }
        });
        workflow.observe_tool_result_with_arguments(
            "observe-before",
            "computer_observe",
            Some(r#"{"action":"capture_window"}"#),
            false,
            Some(&captured_window),
            "Window captured.",
        );
        assert!(workflow.completion_allowed());
        workflow.observe_tool_result("control", "computer_control", false, None, "Save clicked.");
        assert!(!workflow.completion_allowed());
        workflow.observe_tool_result_with_arguments(
            "observe-after",
            "computer_observe",
            Some(r#"{"action":"capture_window"}"#),
            false,
            Some(&captured_window),
            "Fresh window capture shows the saved state.",
        );
        assert!(workflow.completion_allowed());
    }

    #[test]
    fn explicit_nexus_keeps_strong_task_completion_gates() {
        let workflow = compile_workflow_ir(&plan(), &balanced_profile(), true).unwrap();

        assert!(workflow.completion_contract.require_all_nodes_succeeded);
        assert!(!workflow.completion_allowed());
    }

    #[test]
    fn plan_mode_removes_execution_isolation_and_release_gates() {
        let mut workflow = compile_workflow_ir(&plan(), &profile(), true).unwrap();
        assert!(workflow.requires_runtime_write_isolation());

        workflow.configure_for_plan_mode();

        assert!(!workflow.requires_runtime_write_isolation());
        assert!(workflow.verification_gates.is_empty());
        assert!(!workflow.completion_contract.require_all_nodes_succeeded);
        assert!(!workflow.completion_contract.require_verification_gates);
        assert!(!workflow.completion_contract.require_evidence_ledger);
        assert!(workflow.nodes.iter().all(|node| {
            node.phase == "planning"
                && node.isolation == WorkflowIsolation::SharedReadOnly
                && node
                    .allowed_tools
                    .iter()
                    .all(|tool| !tool_may_mutate_workspace(tool))
        }));
    }

    #[test]
    fn scheduled_isolated_patch_overrides_underpredicted_write_and_delegation_plan() {
        let mut underpredicted = plan();
        for step in &mut underpredicted.steps {
            step.required_tools = vec!["read_file".to_string()];
        }
        let mut workflow = compile_workflow_ir(&underpredicted, &profile(), true).unwrap();
        assert!(!workflow.requires_runtime_write_isolation());
        assert!(workflow
            .nodes
            .iter()
            .any(|node| node.phase == "reconnaissance"));

        workflow.configure_for_scheduled_isolated_patch();

        assert!(workflow.requires_runtime_write_isolation());
        assert!(workflow
            .nodes
            .iter()
            .all(|node| node.phase != "reconnaissance"));
        assert!(workflow
            .nodes
            .iter()
            .all(|node| node.allowed_tools.iter().all(|tool| !matches!(
                tool.as_str(),
                "spawn_subagent" | "spawn_subagent_batch" | "judge_subagent_results"
            ))));
        let independent = workflow
            .verification_gates
            .iter()
            .find(|gate| gate.kind == VerificationGateKind::IndependentReview)
            .unwrap();
        assert!(independent.required);
        assert_eq!(independent.passed, None);

        workflow.record_runtime_independent_review(
            true,
            "Controller independently checked the isolated Git patch.",
        );
        assert_eq!(
            workflow
                .verification_gates
                .iter()
                .find(|gate| gate.kind == VerificationGateKind::IndependentReview)
                .and_then(|gate| gate.passed),
            Some(true)
        );
    }

    #[test]
    fn controller_requires_only_project_supported_verification_gates() {
        let python = tempfile::tempdir().unwrap();
        std::fs::create_dir(python.path().join("tests")).unwrap();
        std::fs::write(
            python.path().join("pyproject.toml"),
            "[project]\nname = \"small-python-package\"\n",
        )
        .unwrap();
        let support = detect_project_verification_support(&[python.path().to_path_buf()]);
        assert_eq!(
            support,
            ProjectVerificationSupport {
                tests: true,
                lint: false,
                typecheck: false,
                build: false,
            }
        );

        let mut workflow = compile_workflow_ir(&plan(), &profile(), true).unwrap();
        workflow.configure_project_verification_support(support);
        workflow.record_gate("tests", true, "worker verification before promotion");
        let accepted =
            serde_json::json!({"codeReview":{"status":"accepted","integrationChecks":["tests"]}});
        let mut mixed_workflow = workflow.clone();
        mixed_workflow
            .verification_gates
            .retain(|g| g.kind != VerificationGateKind::Tests);
        mixed_workflow.observe_tool_result(
            "promote",
            "code_review",
            false,
            Some(&accepted),
            "accepted",
        );
        assert!(mixed_workflow
            .verification_gates
            .iter()
            .any(|g| g.kind == VerificationGateKind::Tests && g.required && g.passed.is_none()));
        workflow.observe_tool_result("promote", "code_review", false, Some(&accepted), "accepted");
        for gate in workflow.verification_gates.iter().filter(|gate| {
            matches!(
                gate.kind,
                VerificationGateKind::Tests
                    | VerificationGateKind::Lint
                    | VerificationGateKind::Typecheck
                    | VerificationGateKind::Build
            )
        }) {
            if gate.kind == VerificationGateKind::Tests {
                assert!(gate.required);
                assert_eq!(gate.passed, None);
            } else {
                assert!(!gate.required);
                assert_eq!(gate.passed, Some(true));
                assert!(gate
                    .detail
                    .as_deref()
                    .is_some_and(|detail| detail.contains("not applicable")));
            }
        }

        let rust = tempfile::tempdir().unwrap();
        std::fs::write(
            rust.path().join("Cargo.toml"),
            "[package]\nname = \"demo\"\n",
        )
        .unwrap();
        assert_eq!(
            detect_project_verification_support(&[rust.path().to_path_buf()]),
            ProjectVerificationSupport {
                tests: true,
                lint: true,
                typecheck: true,
                build: true,
            }
        );
    }

    #[test]
    fn evidence_ledger_never_treats_a_tool_call_id_as_a_source() {
        let mut workflow = compile_workflow_ir(&plan(), &profile(), true).unwrap();
        workflow.observe_tool_result(
            "call-123",
            "web_search",
            false,
            None,
            "Verified result without a source identifier",
        );
        assert!(workflow.evidence_ledger[0].source_ids.is_empty());

        workflow.observe_tool_result(
            "call-456",
            "retrieve_evidence",
            false,
            None,
            "Supported claim [cite:chunk-real]",
        );
        assert_eq!(
            workflow.evidence_ledger[1].source_ids,
            vec!["chunk-real".to_string()]
        );
    }

    #[test]
    fn reconnaissance_nodes_never_replace_file_mutation_steps() {
        let file_plan = build_task_plan(TaskPlanningInput::for_route(
            "Investigate multiple file constraints, implement the requested edits, and verify every output across the project",
            "FileOperation",
            true,
            1,
        ));
        let mut workflow = compile_workflow_ir(&file_plan, &profile(), true).unwrap();
        workflow.reconcile_verification_source(
            crate::workflow_verification::VerificationSourceState {
                digest: "current".into(),
                pending: false,
            },
        );
        let ready = workflow.ready_node_ids();
        assert_eq!(ready.len(), 2);
        assert!(ready.iter().all(|id| id.starts_with("runtime-recon-")));
        assert!(workflow
            .nodes
            .iter()
            .find(|node| node.id == "act")
            .is_some_and(|node| {
                node.phase == "execution"
                    && node.isolation == WorkflowIsolation::IsolatedPatchWorkspace
            }));

        for id in &ready {
            workflow.start_node(id).unwrap();
        }
        let artifacts = serde_json::json!({
            "runs": ready.iter().map(|id| serde_json::json!({
                "id": id,
                "isError": false,
                "result": "read-only findings",
                "verificationSource": workflow.verification_source
            })).collect::<Vec<_>>()
        });
        workflow.apply_reconnaissance_batch_result(&ready, Some(&artifacts), false, "batch");
        let mut checkpointed_plan = file_plan.clone();
        workflow.apply_checkpoint_to_task_plan(&mut checkpointed_plan);
        assert_ne!(
            checkpointed_plan
                .steps
                .iter()
                .find(|step| step.id == "act")
                .unwrap()
                .status,
            PlanStepStatus::Completed
        );
    }

    #[test]
    fn exhausted_advisory_reconnaissance_releases_parent_but_not_required_review() {
        let mut workflow = compile_workflow_ir(&plan(), &profile(), true).unwrap();
        let ids = workflow.ready_node_ids();
        for id in &ids {
            loop {
                workflow.start_node(id).unwrap();
                if !workflow.fail_node(id, "Provider unavailable").unwrap() {
                    break;
                }
            }
        }
        assert!(!workflow.ready_node_ids().is_empty());
        assert!(workflow
            .nodes
            .iter()
            .filter(|node| ids.contains(&node.id))
            .all(|node| node.status == WorkflowNodeStatus::Failed
                && node
                    .deliverable
                    .as_ref()
                    .is_some_and(|value| !value.uncertainties.is_empty())));
        for node in workflow
            .nodes
            .iter_mut()
            .filter(|node| !ids.contains(&node.id))
        {
            node.status = WorkflowNodeStatus::Succeeded;
        }
        for gate in &mut workflow.verification_gates {
            gate.passed = Some(true);
        }
        workflow.completion_contract.require_evidence_ledger = false;
        assert!(workflow.completion_allowed());
        workflow.record_runtime_independent_review(false, "Review is still required");
        assert!(!workflow.completion_allowed());
    }

    #[test]
    fn legacy_checkpoint_cannot_adopt_current_source_with_stale_green_checks() {
        let mut workflow = compile_workflow_ir(&plan(), &profile(), true).unwrap();
        for gate in &mut workflow.verification_gates {
            gate.passed = Some(true);
        }
        let mut old = serde_json::to_value(workflow).unwrap();
        old.as_object_mut().unwrap().remove("verificationSource");
        let mut restored: WorkflowIr = serde_json::from_value(old).unwrap();
        assert!(!restored.reconcile_verification_source(
            crate::workflow_verification::VerificationSourceState {
                digest: "source-after-pause".into(),
                pending: false,
            }
        ));
        assert!(restored
            .verification_gates
            .iter()
            .filter(|gate| gate.required
                && matches!(
                    gate.kind,
                    VerificationGateKind::Tests | VerificationGateKind::IndependentReview
                ))
            .all(|gate| gate.passed.is_none()));
        assert!(!restored.completion_allowed());
    }

    #[tokio::test]
    async fn mixed_edit_and_browser_observation_cannot_attest_the_new_source() {
        use crate::{db::Database, workflow_verification, workspace::Workspace};
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("index.html");
        std::fs::write(&file, "state A").unwrap();
        let db = Database::open_memory().unwrap();
        let workspace = Workspace {
            roots: vec![root.path().to_string_lossy().into()],
        };
        let plan = interaction_plan("帮我用html写一个黑洞演示图");
        let mut workflow = compile_workflow_ir(&plan, &balanced_profile(), false).unwrap();
        workflow.reconcile_verification_source(
            workflow_verification::capture(&db, None, None, &[], Some(&workspace))
                .await
                .unwrap(),
        );
        // The screenshot settles first, then a parallel edit changes its source.
        let pixels = serde_json::json!({"artifacts":{"kind":"browserEvidenceCapture","visual":{"screenshotAttached":true}}});
        std::fs::write(&file, "state B").unwrap();
        let after = workflow_verification::capture(&db, None, None, &[], Some(&workspace))
            .await
            .unwrap();
        let stable = workflow.reconcile_verification_source(after.clone());
        assert!(!stable);
        workflow.observe_tool_result_at_source(
            "edit",
            "edit_file",
            None,
            false,
            None,
            "Changed the page",
            stable,
        );
        workflow.observe_tool_result_at_source(
            "old-pixels",
            "browser_evidence_capture",
            None,
            false,
            Some(&pixels),
            "Captured A",
            stable,
        );
        assert!(workflow.reconcile_verification_source(after));
        assert_ne!(
            workflow
                .verification_gates
                .iter()
                .find(|gate| gate.kind == VerificationGateKind::BrowserVisualObservation)
                .unwrap()
                .passed,
            Some(true)
        );
        workflow.observe_tool_result_at_source(
            "fresh-pixels",
            "browser_evidence_capture",
            None,
            false,
            Some(&pixels),
            "Captured B",
            true,
        );
        assert_eq!(
            workflow
                .verification_gates
                .iter()
                .find(|gate| gate.kind == VerificationGateKind::BrowserVisualObservation)
                .unwrap()
                .passed,
            Some(true)
        );
    }

    #[test]
    fn source_changes_invalidate_checks_and_generic_rankings_never_pass_review() {
        let mut workflow = compile_workflow_ir(&plan(), &profile(), true).unwrap();
        let source = crate::workflow_verification::VerificationSourceState {
            digest: "source-a".into(),
            pending: false,
        };
        assert!(!workflow.reconcile_verification_source(source.clone()));
        for gate in &mut workflow.verification_gates {
            gate.passed = Some(true);
        }
        assert!(workflow.reconcile_verification_source(source.clone()));
        assert!(workflow
            .verification_gates
            .iter()
            .all(|gate| gate.passed == Some(true)));
        assert!(!workflow.reconcile_verification_source(
            crate::workflow_verification::VerificationSourceState {
                digest: "source-b".into(),
                pending: false
            }
        ));
        assert!(workflow
            .verification_gates
            .iter()
            .filter(|gate| matches!(
                gate.kind,
                VerificationGateKind::Tests | VerificationGateKind::IndependentReview
            ))
            .all(|gate| gate.passed.is_none()));
        workflow.observe_tool_result("judge", "judge_subagent_results", false, Some(&serde_json::json!({"kind":"subagent_judgement", "verdict":"accepted", "reviewSource":source})), "Stale review");
        assert!(workflow
            .verification_gates
            .iter()
            .find(|gate| gate.kind == VerificationGateKind::IndependentReview)
            .unwrap()
            .passed
            .is_none());
        let receipt = serde_json::json!({"kind":"subagent_judgement", "verdict":"accepted", "reviewSource":workflow.verification_source});
        workflow.observe_tool_result(
            "judge",
            "judge_subagent_results",
            false,
            Some(&receipt),
            "Owned review",
        );
        assert_eq!(
            workflow
                .verification_gates
                .iter()
                .find(|gate| gate.kind == VerificationGateKind::IndependentReview)
                .unwrap()
                .passed,
            Some(true)
        );
        workflow.configure_for_scheduled_isolated_patch();
        workflow.record_runtime_independent_review(false, "Controller review pending");
        workflow.observe_tool_result(
            "judge",
            "judge_subagent_results",
            false,
            Some(&receipt),
            "Generic ranking",
        );
        assert_eq!(
            workflow
                .verification_gates
                .iter()
                .find(|gate| gate.kind == VerificationGateKind::IndependentReview)
                .unwrap()
                .passed,
            Some(false)
        );
    }
}
