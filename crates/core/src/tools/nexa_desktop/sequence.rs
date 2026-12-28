//! One typed proposal. Hold the same camera lease through all
//! child calls; never synthesize extra input from a changed region.
use super::*;
use crate::tools::{
    computer_input::physical_epoch,
    computer_use_tool::FormField,
    verified_sequence::{self as plan, Ledger},
};

pub(super) struct Child<'a> {
    pub owner: &'a Arc<Desktop>,
    pub field: Option<FormField>,
}

/// No model request can construct this binding. It belongs to one camera,
/// the exact numbered proposal and its next host-controlled dispatch.
pub(crate) struct BoundForm {
    session: uuid::Uuid,
    proposal: blake3::Hash,
    fields: Vec<FormField>,
}

tokio::task_local! {
    pub(crate) static FORM: Option<BoundForm>;
}

pub(crate) async fn propose_form(
    camera: &Desktop,
    frame: u64,
    words: &str,
) -> Option<(Value, BoundForm)> {
    let pairs = plan::explicit_assignments(words)?;
    if control_session::sensitive_words(words)
        || pairs.iter().any(|(_, value)| {
            control_session::sensitive_action(words, &json!({"action":"click","text":value}))
        })
        || !camera.non_shell_foreground(frame)
    {
        return None;
    }
    let labels = pairs.iter().map(|(name, _)| name.to_string()).collect();
    let found = camera.form_positions(frame, labels).await?;
    if found.len() != pairs.len() {
        return None;
    }
    let mut fields = Vec::new();
    let mut commands = Vec::new();
    for ((field, text), (target, (x, y))) in pairs.into_iter().zip(found) {
        fields.push(target);
        commands.push(json!({"action":"set_text","x":x,"y":y,"field":field,"text":text}));
    }
    let args = json!({"action":plan::ACTION,"frame":frame,"commands":commands});
    plan::desktop(&args)?;
    let binding = BoundForm {
        session: camera.session_id,
        proposal: blake3::hash(args.to_string().as_bytes()),
        fields,
    };
    Some((args, binding))
}

pub(super) fn bound_fields(camera: &Desktop, args: &Value) -> Option<Vec<FormField>> {
    FORM.try_with(|bound| {
        let bound = bound.as_ref()?;
        (bound.session == camera.session_id
            && bound.proposal == blake3::hash(args.to_string().as_bytes())
            && bound.fields.len() == args["commands"].as_array()?.len())
        .then(|| bound.fields.clone())
    })
    .ok()?
}

pub(super) fn extend_schema(fields: &mut Value) {
    fields["action"]["enum"]
        .as_array_mut()
        .unwrap()
        .push(json!(plan::ACTION));
    let commands = &mut fields["commands"];
    commands["description"] = json!("Prefer verified_sequence for 2–3 known moves and scrolls in one foreground window, including at least one scroll. Provide x,y on each. Use one outer frame. Stop and inspect if a later target depends on new content. For sequence use click+type, move+click or hold+drag+release only.");
    let item = &mut commands["items"]["properties"];
    item["action"]["enum"]
        .as_array_mut()
        .unwrap()
        .push(json!("scroll"));
    if FORM.try_with(Option::is_some).unwrap_or(false) {
        item["action"]["enum"]
            .as_array_mut()
            .unwrap()
            .push(json!("set_text"));
        item["field"] = json!({"type":"string","minLength":1,"maxLength":80});
    }
    for key in ["scroll_x", "scroll_y"] {
        item[key] = json!({"type":"integer","minimum":-20,"maximum":20});
    }
}

pub(super) fn preview(camera: &Desktop, args: &Value) -> Result<String, CoreError> {
    let steps = plan::desktop(args).ok_or_else(|| invalid(plan::INVALID))?;
    let label = camera
        .receiver_label(&steps[0])
        .ok_or_else(|| invalid(control_session::STALE_VIEW))?;
    if plan::desktop_form(args) {
        bound_fields(camera, args).ok_or_else(|| invalid(plan::INVALID))?;
        return Ok(format!(
            "Allow clicks and text in {} named blank fields in {label}? Each value is checked. No submit.",
            steps.len()
        ));
    }
    let operations = steps
        .iter()
        .map(|s| s["action"].as_str().unwrap_or_default())
        .collect::<Vec<_>>()
        .join(" → ");
    Ok(format!(
        "Allow {operations} in {label}? Each step reads back the same window. No typing or clicks."
    ))
}

fn verified_readback(source: u64, action: &str, data: &Value) -> Option<u64> {
    let next = data["frame"].as_u64()?;
    let evidence = &data["evidence"];
    let dispatch = &data["pointerDispatch"];
    let baseline = data["baselineFrame"].as_u64()?;
    let form = action == "click";
    if next <= source
        || data["sourceFrame"] != source
        || if form {
            // The standard combined click + type path publishes a fresh
            // keyboard observation after the click and before typing.
            baseline <= source
                || baseline >= next
                || data["status"] != "field_filled"
                || dispatch["buttonDown"] != 1
                || dispatch["buttonUp"] != 1
        } else {
            baseline != source
        }
        || data["fullDesktop"] != true
        || data["sameView"] != true
        || data["sameReceiver"] != true
        || data["inputEpochMatched"] != true
        || data["foregroundChanged"] != false
        || data["focusChanged"] != false
        || data["menuVisible"] != false
        || data["menuChanged"] != false
        || evidence["delivery"] != "delivered"
        || evidence["uncertain"] != false
        || dispatch["action"] != action
        || dispatch["requestedDelivered"] != true
        || dispatch["incompleteBatch"] != false
    {
        return None;
    }
    if action == "scroll"
        && (data["targetRegionChanged"] != true
            || !matches!(
                data["settling"]["state"].as_str(),
                Some("settled" | "quiet")
            ))
    {
        return None;
    }
    Some(next)
}

impl SessionTool {
    pub(super) async fn run_verified_sequence(
        &self,
        ctx: ToolExecutionContext<'_>,
        args: &Value,
    ) -> Result<ToolResult, CoreError> {
        if self.streaming
            || self.guide_only
            || !self.inner.contains("computer_control")
            || !ctx.computer_use_mode().is_fast()
        {
            return Err(invalid(
                "Verified navigation requires an interactive text session.",
            ));
        }
        let steps = plan::desktop(args).ok_or_else(|| invalid(plan::INVALID))?;
        let camera = self.camera_for(
            ctx.conversation_id
                .ok_or_else(|| invalid("A desktop conversation is required."))?,
        );
        let _serial = camera.gate.lock().await;
        let fields = if plan::desktop_form(args) {
            if self.visual_only {
                return Err(invalid(plan::INVALID));
            }
            Some(bound_fields(&camera, args).ok_or_else(|| invalid(plan::INVALID))?)
        } else {
            None
        };
        let mut ledger = Ledger::new(args["commands"].as_array().unwrap());
        let mut frame = args["frame"].as_u64().unwrap();
        let epoch = physical_epoch();
        let receiver = camera.inventory_foreground(frame);
        let deadline = camera.published_deadline(frame);
        let points = steps
            .iter()
            .map(|step| camera.desktop_point(step))
            .collect::<Option<Vec<_>>>();
        let ready = |n: u64| {
            epoch.is_monitored()
                && !stopped(&ctx)
                && physical_epoch() == epoch
                && deadline.is_some_and(|until| Instant::now() < until)
                && camera.non_shell_foreground(n)
                && camera.inventory_foreground(n) == receiver
                && camera.frame_metadata(n).is_some_and(|meta| {
                    meta["view"] == meta["desktop"]
                        && meta["cropped"] == false
                        && meta["menuVisible"] == false
                })
        };
        if receiver.is_none()
            || points.is_none()
            || !ready(frame)
            || steps.iter().any(|step| camera.receiver(step) != receiver)
        {
            return Ok(ledger.interrupted(
                ctx.call_id,
                Instant::now(),
                "The original view cannot bind every step to one foreground window.",
                false,
            ));
        }
        let points = points.unwrap();
        for (index, mut step) in steps.iter().cloned().enumerate() {
            if index > 0 {
                plan::yield_for_steering().await;
            }
            let started = Instant::now();
            step["frame"] = json!(frame);
            if !ready(frame)
                || camera.receiver(&step) != receiver
                || camera.desktop_point(&step) != Some(points[index])
            {
                return Ok(ledger.interrupted(
                    ctx.call_id,
                    started,
                    "The window, image mapping or input owner changed.",
                    false,
                ));
            }
            let key = format!("{}-seq-{index}", ctx.call_id);
            let execution = ctx.execution_id.map(|id| format!("{id}:seq:{index}"));
            let raw = step.to_string();
            let child = plan::step_context(&ctx, &key, execution.as_deref(), &raw);
            let binding = Child {
                owner: &camera,
                field: fields.as_ref().map(|f| f[index]),
            };
            let result = match self.run_single(child, &step, Some(binding)).await {
                Ok(result) if !result.is_error => result,
                Ok(result) => {
                    let uncertain = result
                        .artifacts
                        .as_ref()
                        .is_none_or(|a| a["sideEffect"] != "not_started");
                    return Ok(ledger.interrupted(
                        ctx.call_id,
                        started,
                        "Desktop input stopped.",
                        uncertain,
                    ));
                }
                Err(_) => {
                    return Ok(ledger.interrupted(
                        ctx.call_id,
                        started,
                        "Desktop preflight failed.",
                        false,
                    ))
                }
            };
            let action = step["action"].as_str().unwrap();
            let next = result
                .artifacts
                .as_ref()
                .and_then(|a| verified_readback(frame, action, &a["data"]));
            let Some(n) = next.filter(|n| ready(*n) && camera.pointer_drifted(points[index]))
            else {
                return Ok(ledger.interrupted(
                    ctx.call_id,
                    started,
                    "Fresh same-window readback could not verify the input.",
                    true,
                ));
            };
            if let Some(fields) = &fields {
                // Check the whole completed prefix. Autofill or a validation
                // callback may have changed an earlier field after focus left.
                let prefix = fields[..=index]
                    .iter()
                    .copied()
                    .zip(&steps)
                    .map(|(field, s)| (field, s["text"].as_str().unwrap().to_owned()))
                    .collect::<Vec<_>>();
                let matched = tokio::task::spawn_blocking(move || {
                    prefix.iter().enumerate().all(|(i, (field, expected))| {
                        field.matches(field.center(), i == index, expected)
                    })
                })
                .await
                .unwrap_or(false);
                if !matched || !ready(n) {
                    return Ok(ledger.interrupted(
                        ctx.call_id,
                        started,
                        "The named fields or their values could not be confirmed.",
                        true,
                    ));
                }
            }
            ledger.verified(
                started,
                match action {
                    "move" => "cursor_at_target",
                    "click" => "field_value_matched",
                    _ => "scroll_region_changed",
                },
            );
            frame = n;
            if index + 1 == points.len() {
                return Ok(ledger.finish(ctx.call_id, result, false));
            }
        }
        unreachable!("validated nonempty sequence")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn verified_sequence_form_requires_a_click_and_a_new_keyboard_frame() {
        let good = json!({"frame":6,"sourceFrame":2,"baselineFrame":4,"sameReceiver":true,"inputEpochMatched":true,
            "fullDesktop":true,"sameView":true,"foregroundChanged":false,"focusChanged":false,
            "menuVisible":false,"menuChanged":false,"status":"field_filled",
            "evidence":{"delivery":"delivered","uncertain":false},
            "pointerDispatch":{"action":"click","requestedDelivered":true,"incompleteBatch":false,
                "buttonDown":1,"buttonUp":1}});
        assert_eq!(verified_readback(2, "click", &good), Some(6));
        for (path, value) in [
            ("/baselineFrame", json!(2)),
            ("/baselineFrame", json!(6)),
            ("/pointerDispatch/buttonDown", json!(2)),
            ("/pointerDispatch/buttonUp", json!(0)),
            ("/focusChanged", json!(true)),
            ("/menuVisible", json!(true)),
            ("/status", json!("submitted")),
            ("/pointerDispatch/action", json!("move")),
        ] {
            let mut bad = good.clone();
            *bad.pointer_mut(path).unwrap() = value;
            assert!(verified_readback(2, "click", &bad).is_none(), "{path}");
        }
    }

    #[tokio::test]
    async fn verified_sequence_form_is_private_to_the_bound_dispatch() {
        let tools = crate::tools::default_tool_registry().with_text_desktop();
        let args = json!({"action":plan::ACTION,"frame":7,"commands":[
            {"action":"set_text","x":400,"y":200,"field":"Title","text":"test"},
            {"action":"set_text","x":400,"y":300,"field":"City","text":"Tokyo"}
        ]});
        let camera = Desktop::default();
        let offers_form = || {
            tools.definition("computer_use").unwrap().parameters["properties"]["commands"]["items"]
                ["properties"]["action"]["enum"]
                .as_array()
                .unwrap()
                .iter()
                .any(|action| action == "set_text")
        };
        assert!(bound_fields(&camera, &args).is_none());
        assert!(!offers_form());
        assert!(draft::prepare(
            &tools,
            BACKEND,
            Some("test-form"),
            Some("turn"),
            "Fill: Title=test; City=Tokyo",
            &args
        )
        .is_err());
        let wrong = BoundForm {
            session: camera.session_id,
            proposal: blake3::hash(args.to_string().as_bytes()),
            fields: Vec::new(),
        };
        FORM.scope(Some(wrong), async {
            assert!(offers_form());
            assert!(tools
                .argument_error_for_scheduling("computer_use", "host", &args.to_string())
                .is_none());
            assert!(bound_fields(&camera, &args).is_none());
        })
        .await;
        assert!(!offers_form());
    }

    #[test]
    fn verified_sequence_requires_stable_fresh_desktop_evidence() {
        let good = json!({"frame":4,"sourceFrame":2,"baselineFrame":2,"sameReceiver":true,"inputEpochMatched":true,
            "fullDesktop":true,"sameView":true,"foregroundChanged":false,"focusChanged":false,
            "menuVisible":false,"menuChanged":false,"targetRegionChanged":true,"settling":{"state":"quiet"},
            "evidence":{"delivery":"delivered","uncertain":false},
            "pointerDispatch":{"action":"scroll","requestedDelivered":true,"incompleteBatch":false}});
        assert_eq!(verified_readback(2, "scroll", &good), Some(4));
        for path in [
            "/frame",
            "/sourceFrame",
            "/baselineFrame",
            "/sameReceiver",
            "/focusChanged",
            "/menuVisible",
            "/inputEpochMatched",
            "/pointerDispatch/requestedDelivered",
            "/evidence/uncertain",
            "/targetRegionChanged",
            "/settling/state",
        ] {
            let mut bad = good.clone();
            *bad.pointer_mut(path).unwrap() = Value::Null;
            assert!(
                verified_readback(2, "scroll", &bad).is_none(),
                "missing {path}"
            );
        }
        let mut stale = good;
        stale["frame"] = json!(2);
        assert!(verified_readback(2, "scroll", &stale).is_none());
    }
}
