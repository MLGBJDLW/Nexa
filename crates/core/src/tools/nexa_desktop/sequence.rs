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
    use plan::ChainAction::{Click, Type};
    if control_session::sensitive_words(words)
        || !camera.non_shell_foreground(frame)
        || crate::nexa_mode::restrict_gestures(words)
    {
        return None;
    }
    let mut labels = Vec::new();
    let mut fields = Vec::new();
    let mut commands = Vec::new();
    if let Some(actions) = plan::explicit_chain(words) {
        for (i, action) in actions.iter().enumerate() {
            match action {
                Click(label) => {
                    labels.push((
                        label.to_string(),
                        matches!(actions.get(i + 1), Some(Type(_))),
                    ));
                    commands.push(json!({"action":"click","label":label}));
                }
                Type(text) => commands.push(json!({"action":"type","text":text})),
            }
        }
    } else {
        for (field, text) in plan::explicit_assignments(words)? {
            if control_session::sensitive_action(words, &json!({"action":"click","text":text})) {
                return None;
            }
            labels.push((field.to_owned(), true));
            commands.push(json!({"action":"set_text","field":field,"text":text}));
        }
    }
    let mut found = camera.form_positions(frame, labels).await?.into_iter();
    for command in &mut commands {
        if command["action"] == "type" {
            // Typing is bound to exactly the editor hit by the previous
            // click. Never choose a control merely because it has focus.
            fields.push(*fields.last()?);
        } else {
            let (target, (x, y)) = found.next()?;
            command["x"] = json!(x);
            command["y"] = json!(y);
            fields.push(target);
        }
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
    commands["maxItems"] = json!(plan::MAX_NAMED_STEPS);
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
        item["label"] = json!({"type":"string","minLength":1,"maxLength":80});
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
    if plan::desktop_bound(args) {
        bound_fields(camera, args).ok_or_else(|| invalid(plan::INVALID))?;
        if plan::desktop_chain(args) {
            let summary = steps
                .iter()
                .map(|s| s["action"].as_str().unwrap_or_default())
                .collect::<Vec<_>>()
                .join(" → ");
            return Ok(format!("Allow {summary} on the named controls in {label}? Each action is checked. No submit."));
        }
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

pub(super) fn verified_readback(source: u64, action: &str, data: &Value) -> Option<u64> {
    let next = data["frame"].as_u64()?;
    let evidence = &data["evidence"];
    let dispatch = &data["pointerDispatch"];
    let baseline = data["baselineFrame"].as_u64()?;
    let combined = action == "click";
    let named_click = matches!(action, "focus" | "select");
    let typing = action == "type";
    if next <= source
        || data["sourceFrame"] != source
        || if combined {
            // The standard combined click + type path publishes a fresh
            // keyboard observation after the click and before typing.
            baseline <= source
                || baseline >= next
                || data["status"] != "field_filled"
        } else {
            baseline != source
        }
        || data["fullDesktop"] != true
        || data["sameView"] != true
        || data["sameReceiver"] != true
        || data["inputEpochMatched"] != true
        || data["foregroundChanged"] != false
        // A click may move focus to its named editor. Actual UIA ownership
        // must be checked before and after the next keyboard dispatch.
        || (!named_click && data["focusChanged"] != false)
        || (named_click && (!data["focusChanged"].is_boolean() || data["status"] != "input_delivered"))
        || (typing && (data["status"] != "field_filled" || !dispatch.is_null()))
        || data["menuVisible"] != false
        || data["menuChanged"] != false
        || evidence["delivery"] != "delivered"
        || evidence["uncertain"] != false
        || ((combined || named_click) && (dispatch["buttonDown"] != 1 || dispatch["buttonUp"] != 1))
        || (!typing && (dispatch["action"] != (if named_click {"click"} else {action})
            || dispatch["requestedDelivered"] != true || dispatch["incompleteBatch"] != false))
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
        let fields = if plan::desktop_bound(args) {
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
        let point_at = |index: usize, number: u64| {
            let mut point = if steps[index]["action"] == "type" {
                steps[index.checked_sub(1)?].clone()
            } else {
                steps[index].clone()
            };
            point["frame"] = json!(number);
            camera.desktop_point(&point)
        };
        let points = steps
            .iter()
            .enumerate()
            .map(|(i, _)| point_at(i, frame))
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
                || point_at(index, frame) != Some(points[index])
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
            let action = match step["action"].as_str().unwrap() {
                "click" if step["text"].is_null() => {
                    if steps.get(index + 1).is_some_and(|s| s["action"] == "type") {
                        "focus"
                    } else {
                        "select"
                    }
                }
                other => other,
            };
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
                    .enumerate()
                    // After typing, the keyboard result supersedes the prior
                    // click's empty-value check for this exact same editor.
                    .filter(|(i, _)| *i == index || steps[*i + 1]["action"] != "type")
                    .map(|(i, (field, s))| {
                        (
                            field,
                            i == index && action != "select",
                            s["text"].as_str().unwrap_or_default().to_owned(),
                        )
                    })
                    .collect::<Vec<_>>();
                let matched = tokio::task::spawn_blocking(move || {
                    prefix
                        .iter()
                        .all(|(field, focused, expected)| field.verified(*focused, expected))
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
                    "click" | "type" => "field_value_matched",
                    "focus" => "editor_focus_matched",
                    "select" => "selection_matched",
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
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "requires the foreground disposable WPF window from scripts/test-verified-chain.ps1"]
    async fn verified_sequence_natives_in_disposable_window() {
        use crate::{
            activity::ActivityRuntime, app_settings::ComputerUseMode, db::Database,
            tools::default_tool_registry,
        };
        use windows::Win32::UI::WindowsAndMessaging::{
            GetForegroundWindow, GetWindowTextW, GetWindowThreadProcessId,
        };
        let env = |name| std::env::var(name).expect("Run scripts/test-verified-chain.ps1");
        let name = env("NEXA_CHAIN_FIXTURE");
        assert!(name
            .strip_prefix("NexaTest")
            .is_some_and(|s| s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit())));
        let pid = env("NEXA_CHAIN_PID").parse::<u32>().unwrap();
        let handle = env("NEXA_CHAIN_WINDOW").parse::<u64>().unwrap();
        let active = || {
            let mut actual = 0;
            let mut title = [0u16; 128];
            let n = unsafe {
                let hwnd = GetForegroundWindow();
                assert!(
                    !hwnd.is_invalid() && hwnd.0 as usize as u64 == handle,
                    "Fixture lost the foreground"
                );
                GetWindowThreadProcessId(hwnd, Some(&mut actual));
                GetWindowTextW(hwnd, &mut title)
            };
            assert!(
                pid != 0
                    && actual == pid
                    && n > 0
                    && String::from_utf16_lossy(&title[..n as usize]) == name,
                "Fixture identity changed"
            );
        };
        let (words, kind, count) = match env("NEXA_CHAIN_CASE").as_str() {
            "Form" => ("Fill: Title=Spring; City=Kyoto", "form", 2),
            "ControlChain" => (
                r#"Click "Drafts"; click "Search"; type "Orchard""#,
                "control_chain",
                3,
            ),
            "ExtendedChain" => (
                r#"Click "Title"; type "Spring"; click "City"; type "Kyoto"; click "Search"; type "Orchard""#,
                "control_chain",
                6,
            ),
            _ => panic!("Unknown fixture case"),
        };
        let db = Database::open_memory().unwrap();
        let activities = ActivityRuntime::with_database(db.clone()).unwrap();
        let registry = default_tool_registry()
            .with_computer_use_mode(ComputerUseMode::Fast)
            .with_text_desktop();
        let scope = format!("fast-control-{name}");
        let camera = registry
            .get(BACKEND)
            .unwrap()
            .desktop_camera(&scope)
            .unwrap();
        let started = Instant::now();
        active();
        let view = registry
            .execute(
                "computer_use",
                ToolExecutionContext::new("view", r#"{"action":"observe"}"#, &db, &[])
                    .with_conversation_id(Some(&scope))
                    .with_turn_id(Some("fixture"))
                    .with_activity_runtime(&activities),
            )
            .await
            .unwrap();
        assert!(!view.is_error, "Observation failed");
        let n = view.artifacts.as_ref().unwrap()["data"]["frame"]
            .as_u64()
            .unwrap();
        active();
        let receiver = camera.inventory_foreground(n).unwrap();
        assert_eq!((receiver.0, receiver.1), (handle, pid));
        let (args, binding) = propose_form(&camera, n, words)
            .await
            .expect("Named controls unavailable on fixture");
        let raw = args.to_string();
        assert!(draft::prepare(
            &registry,
            BACKEND,
            Some(&scope),
            Some("fixture"),
            words,
            &args
        )
        .is_err());
        let result = FORM
            .scope(Some(binding), async {
                let mut draft = draft::prepare(
                    &registry,
                    BACKEND,
                    Some(&scope),
                    Some("fixture"),
                    words,
                    &args,
                )
                .unwrap()
                .unwrap();
                assert!(!draft.requires_review());
                active();
                draft.begin_input();
                let result = registry
                    .execute(
                        "computer_use",
                        ToolExecutionContext::new("batch", &raw, &db, &[])
                            .with_conversation_id(Some(&scope))
                            .with_turn_id(Some("fixture"))
                            .with_activity_runtime(&activities),
                    )
                    .await
                    .unwrap();
                active();
                if !result.is_error {
                    draft.delivered();
                }
                result
            })
            .await;
        let meta = result.artifacts.as_ref().unwrap();
        let sequence = &meta["sequence"];
        println!(
            "case={kind} elapsed_ms={} code={} receipt={sequence}",
            started.elapsed().as_millis(),
            meta["code"]
        );
        assert!(!result.is_error && sequence["kind"] == kind && sequence["completed"] == count);
        assert_eq!(sequence["replay"], false);
    }

    #[test]
    fn verified_sequence_named_chain_requires_distinct_keyboard_and_pointer_receipts() {
        let click = json!({"sourceFrame":7,"baselineFrame":7,"frame":8,"fullDesktop":true,"sameView":true,
            "sameReceiver":true,"inputEpochMatched":true,"foregroundChanged":false,"focusChanged":true,
            "menuVisible":false,"menuChanged":false,"status":"input_delivered",
            "evidence":{"delivery":"delivered","uncertain":false},
            "pointerDispatch":{"action":"click","buttonDown":1,"buttonUp":1,"incompleteBatch":false,"requestedDelivered":true}});
        assert_eq!(verified_readback(7, "focus", &click), Some(8));
        assert_eq!(verified_readback(7, "select", &click), Some(8));
        assert_eq!(verified_readback(7, "type", &click), None);
        let mut keyboard = click.clone();
        keyboard["pointerDispatch"] = Value::Null;
        keyboard["status"] = json!("field_filled");
        keyboard["focusChanged"] = json!(false);
        assert_eq!(verified_readback(7, "type", &keyboard), Some(8));
        assert_eq!(verified_readback(7, "focus", &keyboard), None);
        for key in [
            "sameReceiver",
            "inputEpochMatched",
            "sameView",
            "fullDesktop",
            "focusChanged",
            "menuVisible",
            "menuChanged",
        ] {
            let mut bad = keyboard.clone();
            bad[key] = Value::Null;
            assert_eq!(verified_readback(7, "type", &bad), None, "{key}");
        }
    }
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
