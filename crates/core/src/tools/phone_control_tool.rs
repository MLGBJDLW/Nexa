//! One phone-control contract for local Android and paired desktop hosts.
use super::{Tool, ToolExecutionContext, ToolResult};
use crate::activity::{
    ActivityEventKind, ActivityRuntime, ActivitySpec, ActivityState, ActivitySurface,
};
use crate::error::CoreError;
use async_trait::async_trait;
use serde_json::{json, Value};
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

mod launcher;
mod sequence;
pub(crate) mod steps;
pub use launcher::{launcher_key, requested_app};
pub use sequence::FormIntent;

#[async_trait]
pub trait PhoneControlHost: Send + Sync {
    fn sensitive_target(&self, _args: &Value) -> bool {
        false
    }
    /// Explicit local-only authority for initial accessibility reads.
    fn local_only(&self) -> bool {
        false
    }
    /// Only the local bar can supply the original typed field assignments.
    fn allows_form(&self, _steps: &[Value]) -> bool {
        false
    }
    /// Only a local, explicitly requested guide can draw on the phone.
    /// Paired hosts and ordinary phone tasks retain their current schemas.
    fn guidance_only(&self) -> bool {
        false
    }
    /// A request to describe visible content can require pixels even
    /// when the user has ruled out all device input and annotations.
    fn inspect_without_input(&self) -> bool {
        false
    }
    async fn control(
        &self,
        call_id: &str,
        arguments: Value,
        cancel: CancellationToken,
    ) -> Result<Value, CoreError>;
}
/// One guard per Fast turn. The observation key and sensitive node IDs
/// never leave the phone, and a dropped call retains its reservation.
#[derive(Default, Clone)]
pub struct ControlFence {
    observation: Option<String>,
    submissions: Vec<u64>,
    submission_bounds: Vec<[i32; 4]>,
    editor_targets: Vec<(u64, Option<[u64; 2]>)>,
    tap_grid: Option<[f64; 4]>,
    navigation_pending: bool,
    committed: bool,
    edited: bool,
    sensitive: bool,
    draft_only: bool,
    guide_only: bool,
    inspect_only: bool,
    steps: u8,
}

impl ControlFence {
    pub fn new(request: &str) -> Self {
        let lower = request.to_lowercase();
        let sensitive = [
            "send", "pay", "submit", "purchase", "发送", "转账", "支付", "付款", "下单", "提交",
            "发布",
        ]
        .iter()
        .any(|s| lower.contains(s));
        Self {
            sensitive,
            draft_only: crate::live_analysis::control_session::draft_only(request),
            guide_only: crate::nexa_mode::guidance_only(request),
            inspect_only: inspection_requested(request),
            ..Default::default()
        }
    }
    pub fn reserve(&mut self, args: &Value) -> Result<bool, CoreError> {
        if self.steps >= crate::live_analysis::control_session::LIMIT {
            return Err(CoreError::InvalidInput(
                "Nexa Mode step budget reached.".into(),
            ));
        }
        self.steps += 1;
        if self.inspect_only && !inspection_action(args) {
            return Err(CoreError::InvalidInput(
                "This request only permits inspecting the current screen.".into(),
            ));
        }
        if self.guide_only
            && !matches!(
                args["action"].as_str(),
                Some("observe" | "status" | "list_devices" | "highlight")
            )
        {
            return Err(CoreError::InvalidInput(
                "Guidance only. No phone input is permitted.".into(),
            ));
        }
        if args["action"] == "highlight"
            && (!self.guide_only
                || !valid_phone_guide(args)
                || self
                    .observation
                    .as_deref()
                    .is_none_or(|key| args["observationId"] != key))
        {
            return Err(CoreError::InvalidInput(
                "Point only to a node in the current phone observation.".into(),
            ));
        }
        let input = is_phone_mutation(args);
        if self.committed && input {
            return Err(CoreError::InvalidInput("An earlier submission may have been delivered. Check the current state before a new request.".into()));
        }
        let current = self
            .observation
            .as_deref()
            .is_some_and(|key| args["observationId"] == key);
        if input
            && (self.navigation_pending
                || (!current
                    && !matches!(
                        args["action"].as_str(),
                        Some("home" | "recents" | "open_app")
                    )))
        {
            return Err(CoreError::InvalidInput(
                "Observe the active phone screen in this turn before acting.".into(),
            ));
        }
        let submission_point = match (args["x"].as_f64(), args["y"].as_f64()) {
            (Some(x), Some(y)) => {
                // Match PhoneScreenEvidence.tapPoint in physical display
                // pixels. An inward-rounded screenshot rectangle can omit
                // a display pixel that still receives the tap.
                let [dw, dh, width, height] = self.tap_grid.unwrap_or([1.; 4]);
                let x = (x * dw / width) as f32;
                let y = (y * dh / height) as f32;
                let hits = |p: f32, start: i32, end: i32| {
                    let range = start as f32..end as f32;
                    range.contains(&p) || range.contains(&(p + 0.5).floor())
                };
                self.submission_bounds
                    .iter()
                    .any(|&[l, t, r, b]| hits(x, l, r) && hits(y, t, b))
            }
            _ => false,
        };
        // Tapping a native editor to focus it is common in a "draft, don't
        // send" request. Match only this observation's editor or its exact
        // projected center. Never exempt a send icon or an ambiguous tap.
        let editor_focus = current
            && self.editor_targets.iter().any(|(node, point)| {
                (args["action"] == "click" && args["nodeId"] == *node)
                    || (args["action"] == "tap"
                        && args["tapCount"] != 2
                        && point.is_some_and(|[x, y]| {
                            args["x"].as_f64() == Some(x as f64)
                                && args["y"].as_f64() == Some(y as f64)
                        }))
            });
        let commit = matches!(args["action"].as_str(), Some("click" | "tap"))
            && ((current
                && (submission_point
                    || args["nodeId"]
                        .as_u64()
                        .is_some_and(|id| self.submissions.contains(&id))))
                || (self.sensitive && !editor_focus && (self.edited || args["action"] == "tap")));
        if commit && (self.draft_only || args["tapCount"] == 2) {
            return Err(CoreError::InvalidInput(
                "This action could submit a draft or send twice. No phone input sent.".into(),
            ));
        }
        self.committed |= commit;
        Ok(commit)
    }

    pub fn finish(&mut self, op: &str, commit: bool, receipt: &Value) {
        if receipt["actionPerformed"] == false && receipt["actionOutcomeUnknown"] != true {
            if commit {
                self.committed = false;
            }
        } else {
            if op == "set_text" {
                self.edited = true;
            }
            if receipt["actionOutcomeUnknown"] == true {
                if matches!(op, "open_app" | "home" | "recents") {
                    self.navigation_pending = true;
                } else {
                    self.committed = true;
                }
            }
        }
        if let Some(key) = receipt["observationId"].as_str() {
            if matches!(op, "observe" | "screenshot") && receipt["code"].is_null() {
                self.navigation_pending = false;
            }
            self.observation = Some(key.to_owned());
            let nodes = receipt["nodes"].as_array().map_or(&[][..], Vec::as_slice);
            // A button, a label inside its row, and a tap on the same
            // screenshot control must share one submission reservation.
            let owner = |node: &Value| {
                node["clickNodeId"].as_u64().or_else(|| {
                    node["nodeId"]
                        .as_u64()
                        .filter(|_| node["clickable"] == true)
                })
            };
            let buttons = nodes
                .iter()
                .filter(|node| {
                    ["text", "description"].iter().any(|k| {
                        node[*k]
                            .as_str()
                            .is_some_and(crate::live_analysis::control_session::submission_label)
                    })
                })
                .filter_map(owner)
                .collect::<std::collections::HashSet<_>>();
            self.submissions.clear();
            self.submission_bounds.clear();
            self.editor_targets.clear();
            self.tap_grid = receipt
                .get("image")
                .or_else(|| receipt.get("tapGrid"))
                .and_then(|image| {
                    let grid = [
                        image["displayWidth"].as_f64()?,
                        image["displayHeight"].as_f64()?,
                        image["width"].as_f64()?,
                        image["height"].as_f64()?,
                    ];
                    grid.iter()
                        .all(|n| n.is_finite() && *n > 0.)
                        .then_some(grid)
                });
            if receipt["truncated"] == false && receipt["containsSensitiveFields"] == false {
                for node in nodes {
                    if let Some(id) = node["nodeId"].as_u64().filter(|id| *id < 512) {
                        if node["class"] == "android.widget.EditText"
                            && node["editable"] == true
                            && node["enabled"] == true
                            && node["clickNodeId"] == id
                            && !buttons.contains(&id)
                        {
                            let center = self.tap_grid.and_then(|_| {
                                serde_json::from_value(node["tapPoint"].clone()).ok()
                            });
                            self.editor_targets.push((id, center));
                        }
                    }
                }
            }
            for node in nodes
                .iter()
                .filter(|node| owner(node).is_some_and(|id| buttons.contains(&id)))
            {
                if let Some(id) = node["nodeId"].as_u64() {
                    self.submissions.push(id);
                }
                let field = if self.tap_grid.is_some() {
                    "bounds"
                } else {
                    "screenshotBounds"
                };
                if let Some(bounds) = node
                    .get(field)
                    .and_then(|b| serde_json::from_value::<[i32; 4]>(b.clone()).ok())
                {
                    self.submission_bounds.push(bounds);
                }
            }
        }
    }
}

#[test]
fn phone_draft_can_focus_the_observed_editor_without_consuming_submission() {
    let mut fence = ControlFence::new("起草消息，不要发送");
    let mut frame = json!({"observationId":"one", "truncated":false,"containsSensitiveFields":false,
        "image":{"width":320,"height":640,"displayWidth":640,"displayHeight":1280},
        "nodes":[{"nodeId":3,"clickNodeId":3,"class":"android.widget.EditText",
            "editable":true,"enabled":true,"tapPoint":[100,150],"bounds":[20,220,380,380]},
            {"nodeId":4,"clickNodeId":4,"text":"发送","bounds":[320,240,380,360]}]});
    fence.finish("screenshot", false, &frame);
    let tap = |x| json!({"action":"tap","observationId":"one","x":x,"y":150});
    assert!(!fence.reserve(&tap(100)).unwrap());
    assert!(fence.reserve(&tap(170)).is_err());
    fence.finish("set_text", false, &frame);
    assert!(!fence
        .reserve(&json!({"action":"click","observationId":"one","nodeId":3}))
        .unwrap());
    assert!(fence
        .reserve(&json!({"action":"click","observationId":"one","nodeId":4}))
        .is_err());
    frame["nodes"][1]["bounds"] = json!([180, 250, 220, 350]);
    fence.finish("screenshot", false, &frame);
    assert!(fence.reserve(&tap(100)).is_err());
    frame["nodes"][1]["bounds"] = json!([320, 240, 380, 360]);
    frame["truncated"] = json!(true);
    fence.finish("screenshot", false, &frame);
    assert!(fence.reserve(&tap(100)).is_err());
}

#[test]
fn fast_phone_rejects_a_second_submit_even_when_the_node_changes() {
    let mut fence = ControlFence::default();
    fence.finish(
        "observe",
        false,
        &json!({"observationId":"a","nodes":[{"nodeId":9,"clickable":true,"text":"Send"}]}),
    );
    let a = json!({"action":"click","observationId":"a","nodeId":9});
    assert!(fence.reserve(&a).unwrap());
    fence.finish(
        "click",
        true,
        &json!({"actionPerformed":false,"code":"stale_observation"}),
    );
    assert!(fence.reserve(&a).unwrap());
    fence.finish(
        "click",
        true,
        &json!({"actionAccepted":true,"observationId":"b"}),
    );
    assert!(fence
        .reserve(&json!({"action":"tap","observationId":"b","x":0.3,"y":0.2}))
        .is_err());
    assert!(!fence.reserve(&json!({"action":"observe"})).unwrap());
}

#[test]
fn fast_phone_navigation_recovers_without_authorizing_old_or_nested_submission_targets() {
    let mut fence = ControlFence::new("only draft, don't send");
    fence.finish("home", false, &json!({"actionOutcomeUnknown":true}));
    assert!(fence.reserve(&json!({"action":"recents"})).is_err());
    fence.finish(
        "observe",
        false,
        &json!({"observationId":"fresh","nodes":[
            {"nodeId":1,"clickNodeId":1,"clickable":true,"screenshotBounds":[10,30,60,70]},
            {"nodeId":2,"clickNodeId":1,"text":"Send"},
            {"nodeId":3,"clickNodeId":3,"text":"Cancel"}
        ]}),
    );
    for id in [1, 2] {
        assert!(fence
            .reserve(&json!({"action":"click","nodeId":id,"observationId":"fresh"}))
            .is_err());
    }
    assert!(fence
        .reserve(&json!({"action":"click","nodeId":3,"observationId":"old"}))
        .is_err());
    assert!(!fence
        .reserve(&json!({"action":"click","nodeId":3,"observationId":"fresh"}))
        .unwrap());
    let mut tap = ControlFence::default();
    for grid_key in ["image", "tapGrid"] {
        let mut screen = json!({"observationId":"edges","nodes":[
            {"nodeId":1,"clickNodeId":1,"text":"Send","bounds":[20,60,103,141],"screenshotBounds":[10,30,51,70]}
        ]});
        screen[grid_key] =
            json!({"displayWidth":1080,"displayHeight":2400,"width":540,"height":1200});
        tap.finish("screenshot", false, &screen);
        for x in [9.8, 51., 51.4] {
            assert!(tap
                .reserve(&json!({"action":"tap","tapCount":2,"x":x,"y":70,"observationId":"edges"}))
                .is_err());
        }
        assert!(!tap
            .reserve(&json!({"action":"tap","tapCount":2,"x":52,"y":70,"observationId":"edges"}))
            .unwrap());
    }
    tap.finish(
        "screenshot",
        false,
        &json!({"observationId":"fresh","nodes":[
            {"nodeId":1,"clickNodeId":1,"text":"Send","screenshotBounds":[10,30,60,70]}
        ]}),
    );
    assert!(tap
        .reserve(&json!({"action":"tap","tapCount":2,"x":25,"y":43,"observationId":"fresh"}))
        .is_err());
}

pub struct PhoneControlTool(pub Arc<dyn PhoneControlHost>);

pub(crate) const PHONE_ACTIONS: &[&str] = &[
    "list_devices",
    "status",
    "list_apps",
    "observe",
    "screenshot",
    "tap",
    "click",
    "set_text",
    "scroll_forward",
    "scroll_backward",
    "back",
    "home",
    "recents",
    "open_app",
];

fn valid_phone_guide(args: &Value) -> bool {
    args["action"] == "highlight"
        && args["deviceId"] == "local"
        && args["nodeId"].as_u64().is_some_and(|id| id < 512)
        && ["observationId", "packageName"]
            .iter()
            .all(|key| args[key].as_str().is_some_and(|s| !s.trim().is_empty()))
        && args
            .get("highlightStyle")
            .is_none_or(|s| matches!(s.as_str(), Some("arrow" | "ring" | "box")))
        && args.as_object().is_some_and(|fields| {
            fields.keys().all(|k| {
                matches!(
                    k.as_str(),
                    "action"
                        | "observationId"
                        | "packageName"
                        | "deviceId"
                        | "nodeId"
                        | "highlightStyle"
                )
            })
        })
}

#[test]
fn fast_phone_guide_requires_fresh_local_node_and_forbids_mutations() {
    let mut guard = ControlFence::new("请用箭头指向这个按钮");
    let action = json!({"action":"highlight","deviceId":"local","nodeId":4,"packageName":"demo","observationId":"seen"});
    assert!(guard.reserve(&action).is_err());
    guard.finish("observe", false, &json!({"observationId":"seen"}));
    assert!(!guard.reserve(&action).unwrap());
    assert!(!is_phone_mutation(&action));
    for (key, value) in [
        ("nodeId", json!(512)),
        ("text", json!("no")),
        ("deviceId", json!("paired")),
        ("highlightStyle", json!("other")),
        ("action", json!("click")),
        ("observationId", json!("stale")),
    ] {
        let mut bad = action.clone();
        bad[key] = value;
        assert!(guard.reserve(&bad).is_err());
    }
    let mut ordinary = ControlFence::new("打开时钟");
    ordinary.finish("observe", false, &json!({"observationId":"seen"}));
    assert!(ordinary.reserve(&action).is_err());
}

pub(crate) fn is_phone_mutation(args: &Value) -> bool {
    matches!(
        args["action"].as_str(),
        Some(
            super::verified_sequence::ACTION
                | "tap"
                | "click"
                | "set_text"
                | "scroll_forward"
                | "scroll_backward"
                | "back"
                | "home"
                | "recents"
                | "open_app"
        )
    )
}

pub fn validate_phone_gesture(args: &Value) -> Result<(), CoreError> {
    if args["action"] == super::verified_sequence::ACTION {
        return super::verified_sequence::phone(args)
            .map(|_| ())
            .ok_or_else(sequence::invalid);
    }
    if args.get("commands").is_some() {
        return Err(sequence::invalid());
    }
    let action = args["action"].as_str().unwrap_or_default();
    let tap = action == "tap";
    let scroll = matches!(action, "scroll_forward" | "scroll_backward");
    let point = args.get("x").is_some() || args.get("y").is_some();
    let node = args.get("nodeId").is_some();
    let count = args.get("tapCount");
    if args.get("query").is_some_and(|value| {
        action != "list_apps"
            || value.as_str().is_none_or(|query| {
                query.chars().count() > 160 || query.chars().any(char::is_control)
            })
    }) {
        return Err(CoreError::InvalidInput(
            "Use a single app name or package fragment of up to 160 characters with list_apps."
                .into(),
        ));
    }
    if args.get("offset").is_some_and(|offset| {
        action != "list_apps" || offset.as_u64().is_none_or(|n| n > i32::MAX as u64)
    }) {
        return Err(CoreError::InvalidInput(
            "Only list_apps accepts a non-negative page offset.".into(),
        ));
    }
    if count.is_some_and(|v| !tap || !matches!(v.as_u64(), Some(1 | 2)))
        || (point && (!tap && !scroll || node))
        || (tap && (!point || node))
        || (scroll && !point && !node)
        || (point
            && ["x", "y"]
                .iter()
                .any(|k| !args[*k].as_f64().is_some_and(|v| v.is_finite() && v >= 0.)))
    {
        return Err(CoreError::InvalidInput("Use one node or one screenshot pixel pair for a scroll. Tap requires x and y from a fresh screenshot, tapCount 1 or 2, no node.".into()));
    }
    if matches!(action, "home" | "recents")
        && [
            "nodeId",
            "observationId",
            "packageName",
            "text",
            "x",
            "y",
            "tapCount",
        ]
        .iter()
        .any(|k| args.get(*k).is_some())
    {
        return Err(CoreError::InvalidInput(
            "Use only a device target for Home or Recents.".into(),
        ));
    }
    Ok(())
}

#[test]
fn fast_phone_coordinate_units_and_gestures_are_unambiguous() {
    for a in [
        json!({"action":"tap","x":150,"y":200,"tapCount":2}),
        json!({"action":"recents"}),
        json!({"action":"scroll_forward","nodeId":15}),
        json!({"action":"scroll_backward","x":110,"y":850}),
    ] {
        assert!(validate_phone_gesture(&a).is_ok());
        assert!(is_phone_mutation(&a));
    }
    for a in [
        json!({"action":"tap","x":1,"y":2,"tapCount":3}),
        json!({"action":"click","nodeId":2,"tapCount":2}),
        json!({"action":"tap","x":2,"nodeId":2,"y":3}),
        json!({"action":"scroll_forward","x":33}),
        json!({"action":"recents","packageName":"other"}),
        json!({"action":"tap","x":-1,"y":5}),
    ] {
        assert!(validate_phone_gesture(&a).is_err(), "{a}");
    }
}

fn receipt_error(call_id: &str, code: &str, message: &str, uncertain: bool) -> ToolResult {
    super::structured_tool_error_result_with_side_effect(
        call_id,
        code,
        message.to_string(),
        json!({"tool":"phone_control","recovery":"Inspect a fresh phone observation before continuing. Never repeat an uncertain send; saved receipts do not restore screen access or authorize input."}),
        false,
        if uncertain {
            super::ToolSideEffect::MayHaveOccurred
        } else {
            super::ToolSideEffect::NotStarted
        },
        None,
    )
}

/// Use the existing durable activity journal for phone input, just as desktop
/// input does. A dropped caller cannot erase the possibility of native input.
/// Receipts contain identities/outcomes, never screen pixels or typed text.
struct PhoneActionReceipt {
    runtime: ActivityRuntime,
    id: String,
    settled: bool,
}

impl PhoneActionReceipt {
    fn start(context: &ToolExecutionContext<'_>, args: &Value) -> Result<Self, ToolResult> {
        let Some(runtime) = context
            .activity_runtime
            .filter(|runtime| runtime.is_persistent())
        else {
            return Err(receipt_error(
                context.call_id,
                "phone_receipt_unavailable",
                "Phone input requires a persistent action-receipt runtime. No input was sent.",
                false,
            ));
        };
        // Provider call IDs can repeat in another turn. The host execution ID
        // is authoritative when available, with the full turn scope otherwise.
        let identity = json!([
            context.conversation_id,
            context.turn_id,
            context.execution_id,
            context.call_id
        ]);
        let id = format!(
            "phone_control:{}",
            blake3::hash(identity.to_string().as_bytes()).to_hex()
        );
        let mut spec = ActivitySpec::new(ActivitySurface::Phone, "phone_control")
            .with_activity_id(&id)
            .with_session_id(context.call_id);
        if let Some(conversation) = context.conversation_id {
            spec = spec.with_conversation_id(conversation);
        }
        if let Some(turn) = context.turn_id {
            spec = spec.with_turn_id(turn);
        }
        if runtime.get(&id).is_some() {
            return Err(receipt_error(context.call_id, "phone_action_already_recorded",
                "This execution already has a durable phone action receipt and was not replayed. Observe the phone before deciding what remains necessary.", true));
        }
        runtime.start(spec).map_err(|_| {
            receipt_error(
                context.call_id,
                "phone_receipt_unavailable",
                "The phone action receipt could not be started. No input was sent.",
                false,
            )
        })?;
        if runtime.append(&id, ActivityEventKind::Progress, json!({
            "stage":"dispatching", "effectMayHaveOccurred":true,
            "action":args["action"], "tapCount":args.get("tapCount").and_then(Value::as_u64), "deviceId":args["deviceId"].as_str().unwrap_or("local"),
            "packageName":args["packageName"], "consumedObservationId":args["observationId"],
            "screenContentPersistence":"removed",
        })).is_err() {
            let _ = runtime.transition(&id, ActivityState::Failed, json!({"stage":"precommit_rejected","effectMayHaveOccurred":false}));
            return Err(receipt_error(context.call_id, "phone_receipt_unavailable",
                "The phone dispatch receipt could not be persisted. No input was sent.", false));
        }
        Ok(Self {
            runtime: runtime.clone(),
            id,
            settled: false,
        })
    }

    fn finish(&mut self, result: &Value) -> Result<(), CoreError> {
        self.runtime.transition(&self.id,
            if result["code"].is_string() { ActivityState::Failed } else { ActivityState::Completed },
            json!({
                "stage":"returned", "code":result["code"],
                "actionAccepted":result["actionAccepted"], "actionPerformed":result["actionPerformed"],
                "effectMayHaveOccurred":result["effectMayHaveOccurred"],
                "observationId":result["observationId"], "observationPending":result["observationPending"],
                "screenContentPersistence":"removed",
            }))?;
        self.settled = true;
        Ok(())
    }
}

impl Drop for PhoneActionReceipt {
    fn drop(&mut self) {
        if !self.settled {
            let _ = self.runtime.transition(&self.id, ActivityState::Failed,
                json!({"stage":"interrupted","effectMayHaveOccurred":true,"recovery":"Observe the phone; never replay uncertain input."}));
        }
    }
}

const INSPECTION_ACTIONS: &[&str] = &["list_devices", "status", "observe", "screenshot"];

pub fn inspection_requested(words: &str) -> bool {
    crate::nexa_mode::observation_only(words)
        && !crate::nexa_mode::guidance_only(words)
        && !crate::nexa_mode::answer_only(words)
}

fn inspection_action(args: &Value) -> bool {
    args["action"]
        .as_str()
        .is_some_and(|op| INSPECTION_ACTIONS.contains(&op))
        && args.get("deviceId").is_none_or(|id| id == "local")
        && args.as_object().is_some_and(|fields| {
            fields.keys().all(|k| {
                matches!(
                    k.as_str(),
                    "action" | "deviceId" | "packageName" | "observationId"
                )
            })
        })
}

#[async_trait]
impl Tool for PhoneControlTool {
    fn sensitive_control_target(&self, args: &Value) -> bool {
        self.0.sensitive_target(args)
    }
    fn name(&self) -> &str {
        "phone_control"
    }
    fn description(&self) -> &str {
        "Control the chosen local or paired Android device. Inspect visible nodes or a current screenshot. Use clickNodeId for a clickable ancestor and scrollNodeId for the scroll container. With a screenshot use its tapPoint or screenshotBounds, never display pixels or the desktop 0–1000 grid. TapCount 2 is one requested double tap. For scroll_forward or scroll_backward supply one node or one screenshot point. After each action check the new package, observation ID, content and focus. Never repeat an uncertain input. For navigation use recents to switch or home to find a visible launcher icon. Sensitive screens remain unavailable."
    }
    fn parameters_schema(&self) -> Value {
        if self.0.local_only() && self.0.inspect_without_input() {
            return json!({"type":"object","additionalProperties":false,"properties":{
                "action":{"type":"string","enum":INSPECTION_ACTIONS},
                "deviceId":{"type":"string","enum":["local"]},
                "observationId":{"type":"string"},"packageName":{"type":"string"}
            },"required":["action"]});
        }
        if self.0.guidance_only() {
            return json!({"type":"object","additionalProperties":false,"properties":{
                "action":{"type":"string","enum":["list_devices","status","observe","highlight"]},
                "deviceId":{"type":"string","enum":["local"]},
                "observationId":{"type":"string"},"packageName":{"type":"string"},
                "nodeId":{"type":"integer","minimum":0,"maximum":511},
                "highlightStyle":{"type":"string","enum":["arrow","ring","box"]}
            },"required":["action"]});
        }
        let mut schema = json!({"type":"object","properties":{
            "action":{"type":"string","enum":PHONE_ACTIONS},
            "deviceId":{"type":"string","description":"Exact ID from list_devices, including local for this phone."},
            "observationId":{"type":"string"},"nodeId":{"type":"integer"},"packageName":{"type":"string"},"text":{"type":"string"},
            "query":{"type":"string","maxLength":160,"description":"For list_apps only. Use the app name or package fragment, without any follow-up instructions."},
            "offset":{"type":"integer","minimum":0,"maximum":i32::MAX,"description":"Only for list_apps. Copy nextOffset with the same query, when the host returns it."},
            "tapCount":{"type":"integer","enum":[1,2],"description":"For a screenshot tap only. Use 2 for one deliberate double tap, never for send."},
            "x":{"type":"number","minimum":0,"description":"X in screenshot pixels."},
            "y":{"type":"number","minimum":0,"description":"Y in screenshot pixels."}
        },"required":["action"]});
        if self.0.local_only() {
            sequence::extend_schema(&mut schema["properties"]);
            schema["properties"]["deviceId"]["enum"] = json!(["local"]);
        }
        schema
    }
    fn requires_confirmation(&self, args: &Value) -> bool {
        if self.0.guidance_only() && valid_phone_guide(args) {
            return false;
        }
        !matches!(
            args["action"].as_str(),
            Some("observe" | "status" | "list_apps" | "list_devices")
        )
    }
    fn is_read_only(&self, args: &Value) -> bool {
        if self.0.guidance_only() && valid_phone_guide(args) {
            return true;
        }
        matches!(
            args["action"].as_str(),
            Some("observe" | "status" | "list_apps" | "list_devices" | "screenshot")
        )
    }
    fn is_concurrency_safe(&self, _: &Value) -> bool {
        false
    }
    fn confirmation_message(&self, args: &Value) -> Option<String> {
        if let Some(steps) = super::verified_sequence::phone(args) {
            return Some(format!("Allow {} verified steps in {}? No submit or keyboard input. Check the foreground after each step.",
                steps.len(), args["packageName"].as_str()?));
        }
        Some(format!(
            "Phone action: {} on {} in {}",
            args["action"].as_str().unwrap_or("unknown"),
            args["deviceId"].as_str().unwrap_or("this phone"),
            args["packageName"].as_str().unwrap_or("the observed app")
        ))
    }
    async fn execute(&self, context: ToolExecutionContext<'_>) -> Result<ToolResult, CoreError> {
        let arguments: Value = serde_json::from_str(context.arguments)?;
        validate_phone_gesture(&arguments)?;
        if arguments["action"] == super::verified_sequence::ACTION {
            return self.run_sequence(context, &arguments).await;
        }
        self.run_one(context, arguments, None).await
    }
}

impl PhoneControlTool {
    async fn run_one(
        &self,
        context: ToolExecutionContext<'_>,
        mut arguments: Value,
        witness: Option<Value>,
    ) -> Result<ToolResult, CoreError> {
        validate_phone_gesture(&arguments)?;
        if context.computer_use_mode().is_fast()
            && arguments["action"] == "open_app"
            && (!self.0.local_only() || arguments["deviceId"] != "local")
        {
            return Err(CoreError::InvalidInput("Use recents for an existing app or home to find the visible launcher icon. Observe before tapping. No app was launched.".into()));
        }
        let allowed = if self.0.inspect_without_input() {
            self.0.local_only() && inspection_action(&arguments)
        } else if self.0.guidance_only() {
            matches!(
                arguments["action"].as_str(),
                Some("list_devices" | "status" | "observe")
            ) || valid_phone_guide(&arguments)
        } else {
            arguments["action"]
                .as_str()
                .is_some_and(|action| PHONE_ACTIONS.contains(&action))
        };
        if !allowed {
            return Err(CoreError::InvalidInput(
                "Provide an object with a supported phone action.".into(),
            ));
        }
        let mutation = is_phone_mutation(&arguments);
        // This is a host-to-adapter scheduling hint, never an input grant or
        // model parameter. Older Android hosts safely ignore the extra key.
        if let Some(fields) = arguments.as_object_mut() {
            fields.remove("nexaFastFeedback");
            fields.remove("nexaSequence");
            if let Some(marker) = witness {
                fields.insert("nexaSequence".into(), marker);
            }
            if mutation && context.computer_use_mode().is_fast() {
                fields.insert("nexaFastFeedback".into(), Value::Bool(true));
            }
        }
        let device_id = arguments["deviceId"].as_str().map(str::to_owned);
        let capture = matches!(
            arguments["action"].as_str(),
            Some("observe" | "screenshot" | "highlight")
        );
        let expected_package = arguments["packageName"].as_str().map(str::to_owned);
        let cancel = context.cancel_token.cloned().unwrap_or_default();
        if cancel.is_cancelled() {
            return Ok(receipt_error(
                context.call_id,
                "phone_control_cancelled",
                "Phone control was cancelled before dispatch. No input was sent.",
                false,
            ));
        }
        let mut receipt = if mutation {
            match PhoneActionReceipt::start(&context, &arguments) {
                Ok(receipt) => Some(receipt),
                Err(result) => return Ok(result),
            }
        } else {
            None
        };
        let result = if cancel.is_cancelled() {
            Ok(
                json!({"code":"phone_control_cancelled","retryable":false,"actionPerformed":false,"message":"Phone control was cancelled before dispatch. No input was sent."}),
            )
        } else {
            self.0.control(context.call_id, arguments, cancel).await
        };
        let mut value = match result {
            Ok(value) => value,
            Err(_) if mutation => {
                json!({"code":"phone_action_uncertain","retryable":false,"message":"The phone host did not return a verified action outcome. Observe before continuing; never repeat an uncertain send."})
            }
            Err(error) => return Err(error),
        };
        if !value.is_object() {
            value = json!({"code":"phone_response_invalid","retryable":false,"message":"The phone host returned an invalid response. Observe before continuing."});
        }
        if let Some(device) = &device_id {
            if value["deviceId"]
                .as_str()
                .is_some_and(|returned| returned != device)
            {
                value = json!({"code":"phone_target_mismatch","retryable":false,"message":"The phone host returned another device. Discover the device again before continuing."});
            }
            value["deviceId"] = json!(device);
        }
        // A paired or local observer reads the currently visible app. Discard
        // its entire frame/tree if a read or a rejected input crossed an app
        // switch. A successful navigation may intentionally return a new app.
        if let Some(expected) = expected_package {
            let rejected_before_input = mutation
                && value["actionPerformed"] == false
                && value["actionOutcomeUnknown"] != true;
            let has_observation = (capture && value["code"].is_null())
                || value.get("observationId").is_some()
                || value.get("nodes").is_some()
                || value.get("image").is_some();
            if (capture || rejected_before_input)
                && has_observation
                && value["packageName"] != expected
            {
                value = json!({"code":"phone_package_changed","deviceId":device_id,"retryable":false,
                    "actionPerformed":false,"message":"The requested package is no longer the observed app. Select the intended app before observing it again."});
            }
        }
        if let Some(receipt) = receipt.as_mut() {
            if value["actionPerformed"] == true {
                value["nextStep"] = json!(if value["actionOutcomeUnknown"] == true {
                    "Outcome unknown. Inspect a fresh observation. Never repeat this action."
                } else if value["screenChanged"] == false {
                    "No visible change confirmed. Check focus and the target. Do not tap twice to retry."
                } else {
                    "Check the new visible result, app and focus. Only the new observation can target another input."
                });
            }
            // Only an explicit native no-input receipt proves safe failure.
            // Transport errors/cancellation may arrive after input was sent.
            let uncertain =
                value["actionPerformed"] != false || value["actionOutcomeUnknown"] == true;
            value["effectMayHaveOccurred"] = json!(uncertain);
            if value["code"].is_string() && uncertain {
                value["retryable"] = json!(false);
                value["recovery"] =
                    json!("Observe the phone before continuing; never repeat an uncertain send.");
            }
            value["actionReceiptId"] = json!(receipt.id);
            if receipt.finish(&value).is_err() {
                return Ok(receipt_error(context.call_id, "phone_receipt_unavailable",
                    "The phone outcome could not be persisted after dispatch. Observe before continuing; do not repeat the action.", true));
            }
        }
        let pixels = value
            .get_mut("image")
            .and_then(Value::as_object_mut)
            .and_then(|image| image.remove("base64"));
        if self.0.local_only() {
            steps::record(context.call_id, &value);
        }
        let mut artifacts = json!({"kind":"phoneObservation","result":value,
            "code":value["code"],"sideEffect":if mutation && value["effectMayHaveOccurred"] == true {"may_have_occurred"} else {"not_started"}});
        if let Some(pixels) = pixels.and_then(|value| value.as_str().map(str::to_owned)) {
            if pixels.len() > 6 * 1024 * 1024 {
                return Ok(receipt_error(context.call_id, "phone_screenshot_too_large",
                    "Phone screenshot exceeds the transport envelope. Observe accessible nodes instead; do not repeat an input action to obtain pixels.", mutation));
            }
            artifacts["toolOutput"] = json!({"attachments":[{"name":"Android screen","mimeType":"image/jpeg","data":{"base64":pixels}}]});
        }
        Ok(ToolResult {
            call_id: context.call_id.into(),
            content: value.to_string(),
            is_error: value["code"].is_string(),
            artifacts: Some(artifacts),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Database;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    struct Host {
        calls: AtomicUsize,
        fast: std::sync::atomic::AtomicBool,
        response: Value,
        fail: bool,
        pending: bool,
        db: Database,
    }

    #[async_trait]
    impl PhoneControlHost for Host {
        async fn control(
            &self,
            _: &str,
            arguments: Value,
            _: CancellationToken,
        ) -> Result<Value, CoreError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            self.fast
                .store(arguments["nexaFastFeedback"] == true, Ordering::SeqCst);
            if is_phone_mutation(&arguments) {
                let started: u32 = self.db.conn().query_row(
                    "SELECT COUNT(*) FROM activity_events WHERE event_json LIKE '%dispatching%'", [], |row| row.get(0),
                ).unwrap();
                assert!(
                    started > 0,
                    "input cannot precede its durable dispatch receipt"
                );
            }
            if self.pending {
                std::future::pending::<()>().await;
            }
            if self.fail {
                return Err(CoreError::Internal("private-native-error".into()));
            }
            Ok(self.response.clone())
        }
    }

    fn host(db: &Database, response: Value, fail: bool, pending: bool) -> Arc<Host> {
        Arc::new(Host {
            calls: AtomicUsize::new(0),
            fast: std::sync::atomic::AtomicBool::new(false),
            response,
            fail,
            pending,
            db: db.clone(),
        })
    }

    #[tokio::test]
    async fn phone_inspection_can_read_pixels_without_mutation_or_highlight() {
        struct Inspect;
        #[async_trait]
        impl PhoneControlHost for Inspect {
            fn local_only(&self) -> bool {
                true
            }
            fn inspect_without_input(&self) -> bool {
                true
            }
            async fn control(
                &self,
                _: &str,
                args: Value,
                _: CancellationToken,
            ) -> Result<Value, CoreError> {
                assert_eq!(args["action"], "screenshot");
                Ok(
                    json!({"image":{"base64":"eA=="},"packageName":"example.chart","observationId":"one"}),
                )
            }
        }
        let db = Database::open_memory().unwrap();
        let tool = PhoneControlTool(Arc::new(Inspect));
        assert_eq!(
            tool.parameters_schema()["properties"]["action"]["enum"],
            json!(INSPECTION_ACTIONS)
        );
        for words in [
            "Only look at the screen and describe the chart",
            "只看一下图表，不要操作",
        ] {
            assert!(inspection_requested(words), "{words}");
            let mut fence = ControlFence::new(words);
            let shot =
                json!({"action":"screenshot","deviceId":"local","packageName":"example.chart"});
            assert!(!fence.reserve(&shot).unwrap());
            assert!(tool.is_read_only(&shot));
            let raw = shot.to_string();
            let result = tool
                .execute(ToolExecutionContext::new("shot", &raw, &db, &[]))
                .await
                .unwrap();
            assert!(!result.is_error);
            // Dispatch extracts this ephemeral list independently before
            // serializing the phone receipt. It is not a full ToolOutput.
            let mut artifacts = result.artifacts.unwrap();
            let images: Vec<crate::tools::ToolOutputAttachment> =
                serde_json::from_value(artifacts["toolOutput"]["attachments"].take()).unwrap();
            assert_eq!(images.len(), 1);
            assert_eq!(images[0].mime_type, "image/jpeg");
            assert_eq!(images[0].data["base64"], "eA==");
            assert!(!artifacts.to_string().contains("eA=="));
            assert!(!result.content.contains("eA=="));
            for action in [
                "click",
                "tap",
                "set_text",
                "scroll_forward",
                "back",
                "highlight",
            ] {
                let input = json!({"action":action,"deviceId":"local"});
                assert!(fence.reserve(&input).is_err());
                let raw = input.to_string();
                assert!(tool
                    .execute(ToolExecutionContext::new("blocked", &raw, &db, &[]))
                    .await
                    .is_err());
            }
        }
        assert!(!inspection_requested("打开浏览器"));
        assert!(!inspection_action(
            &json!({"action":"screenshot","deviceId":"other"})
        ));
    }

    #[tokio::test]
    async fn phone_input_requires_durability_but_observation_does_not() {
        let db = Database::open_memory().unwrap();
        let host = host(&db, json!({"observationId":"fresh"}), false, false);
        let tool = PhoneControlTool(host.clone());
        let denied = tool
            .execute(ToolExecutionContext::new(
                "action",
                r#"{"action":"home"}"#,
                &db,
                &[],
            ))
            .await
            .unwrap();
        assert_eq!(denied.artifacts.unwrap()["sideEffect"], "not_started");
        assert_eq!(host.calls.load(Ordering::SeqCst), 0);
        let observed = tool
            .execute(ToolExecutionContext::new(
                "observe",
                r#"{"action":"observe","nexaFastFeedback":true}"#,
                &db,
                &[],
            ))
            .await
            .unwrap();
        assert!(!observed.is_error);
        assert_eq!(host.calls.load(Ordering::SeqCst), 1);
        assert!(!host.fast.load(Ordering::SeqCst));
    }

    #[tokio::test]
    async fn phone_receipts_survive_restart_without_replaying_input_or_saving_screen_content() {
        let db = Database::open_memory().unwrap();
        let host = host(
            &db,
            json!({"actionAccepted":true,"observationId":"after","nodes":[{"text":"private-screen"}],"image":{"base64":"private-pixels"}}),
            false,
            false,
        );
        let tool = PhoneControlTool(host.clone());
        let args = r#"{"action":"set_text","text":"private-input","observationId":"before","packageName":"test.app"}"#;
        let runtime = ActivityRuntime::with_database(db.clone()).unwrap();
        let registry = crate::tools::ToolRegistry::new()
            .with_computer_use_mode(crate::app_settings::ComputerUseMode::Fast);
        let mut action = ToolExecutionContext::new("call", args, &db, &[])
            .with_conversation_id(Some("chat"))
            .with_turn_id(Some("turn"))
            .with_execution_id("execution")
            .with_activity_runtime(&runtime);
        action.tool_registry = Some(&registry);
        let result = tool.execute(action).await.unwrap();
        assert!(host.fast.load(Ordering::SeqCst));
        assert!(!result.is_error);
        let id = result.artifacts.unwrap()["result"]["actionReceiptId"]
            .as_str()
            .unwrap()
            .to_string();
        drop(runtime);
        let recovered = ActivityRuntime::with_database(db.clone()).unwrap();
        let receipt = recovered.observe(&id, 0, Duration::ZERO).await.unwrap();
        assert_eq!(receipt.record.state, ActivityState::Completed);
        let serialized = serde_json::to_string(&receipt).unwrap();
        for secret in ["private-input", "private-screen", "private-pixels"] {
            assert!(!serialized.contains(secret));
        }
        let replay = tool
            .execute(
                ToolExecutionContext::new("call", args, &db, &[])
                    .with_conversation_id(Some("chat"))
                    .with_turn_id(Some("turn"))
                    .with_execution_id("execution")
                    .with_activity_runtime(&recovered),
            )
            .await
            .unwrap();
        assert_eq!(
            replay.artifacts.unwrap()["code"],
            "phone_action_already_recorded"
        );
        assert_eq!(host.calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn phone_transport_failure_and_dropped_call_leave_uncertain_receipts() {
        for pending in [false, true] {
            let db = Database::open_memory().unwrap();
            let runtime = ActivityRuntime::with_database(db.clone()).unwrap();
            let host = host(&db, json!({}), true, pending);
            let tool = PhoneControlTool(host.clone());
            let context = ToolExecutionContext::new("call", r#"{"action":"home"}"#, &db, &[])
                .with_activity_runtime(&runtime);
            if pending {
                assert!(
                    tokio::time::timeout(Duration::from_millis(20), tool.execute(context))
                        .await
                        .is_err()
                );
            } else {
                let result = tool.execute(context).await.unwrap();
                assert!(result.is_error);
                assert!(!result.content.contains("private-native-error"));
                assert_eq!(result.artifacts.unwrap()["sideEffect"], "may_have_occurred");
            }
            let id = runtime.list()[0].activity_id.clone();
            drop(runtime);
            let recovered = ActivityRuntime::with_database(db.clone()).unwrap();
            let receipt = recovered.observe(&id, 0, Duration::ZERO).await.unwrap();
            assert_eq!(receipt.record.state, ActivityState::Failed);
            assert_eq!(
                receipt.events.last().unwrap().payload["detail"]["effectMayHaveOccurred"],
                true
            );
            assert_eq!(host.calls.load(Ordering::SeqCst), 1);
        }
    }

    #[tokio::test]
    async fn native_no_input_errors_remain_safe_and_explicit() {
        let db = Database::open_memory().unwrap();
        let runtime = ActivityRuntime::with_database(db.clone()).unwrap();
        let tool = PhoneControlTool(host(
            &db,
            json!({"code":"stale_observation","retryable":true,"actionPerformed":false}),
            false,
            false,
        ));
        let result = tool
            .execute(
                ToolExecutionContext::new("call", r#"{"action":"click"}"#, &db, &[])
                    .with_activity_runtime(&runtime),
            )
            .await
            .unwrap();
        let artifacts = result.artifacts.unwrap();
        assert_eq!(artifacts["sideEffect"], "not_started");
        assert_eq!(artifacts["result"]["retryable"], true);
    }
}
