//! Local batches deliberately reuse each normal phone call's native
//! freshness, cancellation, action ledger and submission fence.
use super::*;
use crate::tools::verified_sequence::{self as plan, Ledger};
use std::time::{Duration, Instant};

pub(super) fn invalid() -> CoreError {
    CoreError::InvalidInput("Use 2–3 navigation steps for one local app. Scroll the same native node in one direction, optionally ending with screenshot. Or fill 2–6 distinct blank fields using the exact user-supplied Field=Value assignments. No tap, keyboard or submit.".into())
}

pub(super) fn extend_schema(fields: &mut Value) {
    fields["action"]["enum"]
        .as_array_mut()
        .unwrap()
        .push(json!(plan::ACTION));
    fields["commands"] = json!({"type":"array","minItems":2,"maxItems":plan::MAX_NAMED_STEPS,
    "description":"Prefer verified_sequence for 2–3 navigation steps in one package and observation. Scroll the same node in one direction, optionally ending with screenshot. For 2–6 explicit Field=Value assignments, group set_text on distinct blank native fields in user order. Match field to fieldLabel. No submit. Stop on uncertainty and inspect the receipt before continuing.",
    "items":{"type":"object","additionalProperties":false,"required":["action"],"properties":{
        "action":{"type":"string","enum":["scroll_forward","scroll_backward","screenshot","set_text"]},
        "nodeId":{"type":"integer","minimum":0,"maximum":511},
        "field":{"type":"string","minLength":1,"maxLength":80},
        "text":{"type":"string","minLength":1,"maxLength":256}
    }}});
}

pub use plan::FormIntent;
impl FormIntent {
    /// Compile exactly the user's own assignments after a local read.
    /// Labels from the app can only locate a named field, never supply text.
    pub(crate) fn proposal(words: &str, view: &Value) -> Option<Value> {
        if view["deviceId"] != "local"
            || view["containsSensitiveFields"] != false
            || view["truncated"] != false
            || view["code"].is_string()
            || view["actionOutcomeUnknown"] == true
        {
            return None;
        }
        let nodes = view["nodes"].as_array()?;
        let mut commands = Vec::new();
        for (field, text) in plan::explicit_assignments(words)? {
            let mut same = nodes.iter().filter(|n| n["fieldLabel"] == field);
            let node = same.next()?;
            if same.next().is_some()
                || node["editable"] != true
                || node["enabled"] != true
                || !matches!(node["text"].as_str(),Some(v) if v.is_empty() || v==field)
                || !node["visibleBounds"]
                    .as_array()
                    .is_some_and(|r| r.len() == 4)
            {
                return None;
            }
            let id = node["nodeId"].as_u64().filter(|n| *n < 512)?;
            if commands.iter().any(|c: &Value| c["node_id"] == id) {
                return None;
            }
            commands.push(json!({"action":"set_text","node_id":id,"field":field,"text":text}));
        }
        Some(
            json!({"action":plan::ACTION,"commands":commands,"observation_id":view["observationId"].as_str()?,
            "target":{"kind":"phone","device_id":"local","package_name":view["packageName"].as_str()?}}),
        )
    }
}

impl PhoneControlTool {
    pub(super) async fn run_sequence(
        &self,
        ctx: ToolExecutionContext<'_>,
        args: &Value,
    ) -> Result<ToolResult, CoreError> {
        let steps = plan::phone(args).ok_or_else(invalid)?;
        let form = steps[0]["action"] == "set_text";
        if !self.0.local_only()
            || self.0.guidance_only()
            || self.0.inspect_without_input()
            || !ctx.computer_use_mode().is_fast()
            || (form && !self.0.allows_form(steps))
        {
            return Err(invalid());
        }
        let mut ledger = Ledger::new(steps);
        let mut observation = args["observationId"].clone();
        let mut mapped = if form {
            steps
                .iter()
                .map(|s| s["nodeId"].clone())
                .collect::<Vec<_>>()
        } else {
            vec![steps[0]["nodeId"].clone()]
        };
        let labels: Vec<_> = steps.iter().filter_map(|s| s["field"].as_str()).collect();
        let start = Instant::now();
        for (i, step) in steps.iter().enumerate() {
            if i != 0 {
                plan::yield_for_steering().await;
            }
            let began = Instant::now();
            if start.elapsed() > Duration::from_secs(12)
                || ctx.cancel_token.is_some_and(|t| t.is_cancelled())
            {
                return Ok(ledger.interrupted(ctx.call_id, began, "Phone control stopped.", false));
            }
            let screenshot = step["action"] == "screenshot";
            let mut input = json!({"action":step["action"],"deviceId":"local",
                "packageName":args["packageName"],"observationId":observation});
            if !screenshot {
                input["nodeId"] = mapped[if form { i } else { 0 }].clone();
            }
            if form {
                input["text"] = step["text"].clone();
            }
            let marker = json!({"index":i,"nodeIds":mapped,"labels":labels});
            let call = format!("{}-seq-{i}", ctx.call_id);
            let execution = ctx.execution_id.map(|id| format!("{id}:seq:{i}"));
            let raw = input.to_string();
            let child = plan::step_context(&ctx, &call, execution.as_deref(), &raw);
            let result = self.run_one(child, input, Some(marker)).await;
            let Ok(mut result) = result else {
                return Ok(ledger.interrupted(
                    ctx.call_id,
                    began,
                    "The phone did not return a receipt.",
                    !screenshot,
                ));
            };
            let Some(meta) = result.artifacts.as_mut() else {
                return Ok(ledger.interrupted(
                    ctx.call_id,
                    began,
                    "Missing phone receipt.",
                    !screenshot,
                ));
            };
            let has_pixels = meta
                .pointer("/toolOutput/attachments/0/data/base64")
                .and_then(Value::as_str)
                .is_some_and(|s| !s.is_empty());
            let uncertain_receipt = meta["sideEffect"] == "may_have_occurred";
            let data = &mut meta["result"];
            let proof = data
                .as_object_mut()
                .and_then(|row| row.remove("nativeSequence"));
            let ids = proof.as_ref().and_then(|p| p["nodeIds"].as_array());
            let changed = data["observationId"].as_str().is_some_and(|id| {
                !id.is_empty() && (screenshot || observation.as_str() != Some(id))
            });
            let current_frame = proof.as_ref().is_some_and(|p| p["index"] == i)
                && data["frameId"].as_str().is_some_and(|s| !s.is_empty())
                && data["image"]["width"].as_u64().is_some_and(|n| n > 0)
                && data["image"]["height"].as_u64().is_some_and(|n| n > 0)
                && has_pixels;
            let confirmed = if screenshot {
                data["frameId"].is_string() && data["image"]["width"].is_number()
            } else {
                data["actionAccepted"] == true
                    && data["actionPerformed"] == true
                    && data["actionOutcomeUnknown"] == false
                    && if form {
                        data["textMatched"] == true
                            && data["inputMethod"] == "accessibility_set_text"
                    } else {
                        data["screenChanged"] == true
                            && data["inputMethod"] == "accessibility_scroll"
                    }
            };
            if result.is_error
                || !current_frame
                || !changed
                || !confirmed
                || data["deviceId"] != "local"
                || data["packageName"] != args["packageName"]
                || data["containsSensitiveFields"] != false
                || data["truncated"] != false
                || !ids.is_some_and(|ids| {
                    ids.len() == mapped.len()
                        && ids.iter().enumerate().all(|(n, id)| {
                            id.as_u64().is_some_and(|i| i < 512) && !ids[..n].contains(id)
                        })
                })
            {
                let uncertain = !screenshot
                    && (uncertain_receipt
                        || data["actionOutcomeUnknown"] == true
                        || data["actionPerformed"] != false);
                return Ok(ledger.interrupted(
                    ctx.call_id,
                    began,
                    "The original native target or its effect could not be verified.",
                    uncertain,
                ));
            }
            mapped = ids.unwrap().clone();
            observation = data["observationId"].clone();
            ledger.verified(
                began,
                if screenshot {
                    "fresh_screenshot"
                } else if form {
                    "field_value_matched"
                } else {
                    "same_pane_scrolled"
                },
            );
            if i + 1 == steps.len() {
                return Ok(ledger.finish(ctx.call_id, result, true));
            }
        }
        unreachable!("validated phone sequence")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{app_settings::ComputerUseMode, db::Database, tools::ToolRegistry};
    use std::sync::Mutex;
    #[derive(Clone, Copy, PartialEq)]
    enum Fault {
        None,
        Changed,
        Cancel,
        NoWitness,
        Moved,
        NoPixels,
    }
    struct Fixture {
        calls: Mutex<Vec<Value>>,
        fault: Fault,
    }

    #[async_trait]
    impl PhoneControlHost for Fixture {
        fn local_only(&self) -> bool {
            true
        }
        fn allows_form(&self, steps: &[Value]) -> bool {
            FormIntent::parse("填写：标题=春天；城市=杭州")
                .unwrap()
                .matches(steps)
        }
        async fn control(
            &self,
            _id: &str,
            args: Value,
            cancel: CancellationToken,
        ) -> Result<Value, CoreError> {
            let mut calls = self.calls.lock().unwrap();
            let i = calls.len();
            let form = args["action"] == "set_text";
            let mut value = json!({
                "actionAccepted":true,"actionPerformed":true,"actionOutcomeUnknown":false,
                "packageName":"demo.editor","observationId":format!("observation-{}",i+1),
                "screenChanged":true,"truncated":false,"containsSensitiveFields":false,
                "inputMethod":if form {"accessibility_set_text"} else {"accessibility_scroll"},
                "textMatched":form,"frameId":format!("frame-{}",i+1),
                "image":{"width":640,"height":480,"base64":"ZXhhbXBsZQ=="},
                "nativeSequence":{"index":i,"nodeIds":if form {json!([14,18])} else {json!([14])}}
            });
            if i == 0 {
                match self.fault {
                    Fault::Changed => value["packageName"] = json!("foreign.package"),
                    Fault::Cancel => cancel.cancel(),
                    Fault::NoWitness => value["nativeSequence"] = Value::Null,
                    Fault::Moved => value["observationId"] = json!("observation-0"),
                    Fault::NoPixels => value["image"] = Value::Null,
                    Fault::None => (),
                }
            }
            calls.push(args);
            Ok(value)
        }
    }
    fn setup(fault: Fault) -> (Database, ActivityRuntime, ToolRegistry, Arc<Fixture>) {
        let db = Database::open_memory().unwrap();
        let activities = ActivityRuntime::with_database(db.clone()).unwrap();
        let host = Arc::new(Fixture {
            calls: Mutex::new(Vec::new()),
            fault,
        });
        let mut tools = ToolRegistry::new().with_computer_use_mode(ComputerUseMode::Fast);
        tools.register(Box::new(PhoneControlTool(host.clone())));
        (db, activities, tools, host)
    }
    fn form() -> Value {
        json!({"action":plan::ACTION, "target":{"kind":"phone","device_id":"local","package_name":"demo.editor"},
            "observation_id":"observation-0","commands":[
                {"action":"set_text","node_id":2,"field":"标题","text":"春天"},
                {"action":"set_text","node_id":4,"field":"城市","text":"杭州"}]})
    }

    #[test]
    fn verified_sequence_host_compiler_requires_unique_visible_empty_inputs() {
        let words = "填写：标题=春天；城市=杭州";
        let mut view = json!({"deviceId":"local","observationId":"observation-0","packageName":"demo.editor",
            "containsSensitiveFields":false,"truncated":false,"nodes":[
            {"nodeId":2,"fieldLabel":"标题","text":"标题","editable":true,"enabled":true,"visibleBounds":[0,0,100,20]},
            {"nodeId":4,"fieldLabel":"城市","text":"","editable":true,"enabled":true,"visibleBounds":[0,21,100,50]}]});
        assert_eq!(FormIntent::proposal(words, &view), Some(form()));
        view["nodes"][1]["text"] = json!("existing");
        assert!(FormIntent::proposal(words, &view).is_none());
        view["nodes"][1]["text"] = json!("");
        view["nodes"][1]["fieldLabel"] = json!("标题");
        assert!(FormIntent::proposal(words, &view).is_none());
        assert!(FormIntent::proposal("按屏幕要求填写", &view).is_none());
        assert!(
            FormIntent::parse(&format!("填写：标题={}；城市=杭州", "长".repeat(257))).is_none()
        );
        assert!(
            FormIntent::parse(&format!("填写：标题={}；城市=杭州", "长".repeat(256))).is_some()
        );
        assert!(FormIntent::parse(&format!("填写：{}=春天；城市=杭州", "名".repeat(81))).is_none());
    }
    async fn dispatch(
        db: &Database,
        activities: &ActivityRuntime,
        registry: &ToolRegistry,
        id: &str,
        args: &Value,
    ) -> ToolResult {
        let raw = args.to_string();
        let cancel = CancellationToken::new();
        let mut context = ToolExecutionContext::new(id, &raw, db, &[])
            .with_conversation_id(Some("test"))
            .with_turn_id(Some("turn"))
            .with_execution_id(id)
            .with_activity_runtime(activities);
        context.cancel_token = Some(&cancel);
        registry.execute("computer_use", context).await.unwrap()
    }

    #[tokio::test]
    async fn verified_sequence_dispatch_comparison_and_receipt_replay_fence() {
        // Exercise the actual public registry, nested normalization, native
        // bridge boundary and persistent receipt journal. Only IPC is a fixture.
        let (db, activities, registry, host) = setup(Fault::None);
        let args = form();
        let start = Instant::now();
        for (i, node) in [2, 18].into_iter().enumerate() {
            let cmd = json!({"action":"set_text","target":args["target"],"observation_id":format!("observation-{i}"),
                "node_id":node,"text":args["commands"][i]["text"]});
            assert!(
                !dispatch(&db, &activities, &registry, &format!("single-{i}"), &cmd)
                    .await
                    .is_error
            );
        }
        let separate = start.elapsed();
        assert_eq!(host.calls.lock().unwrap().len(), 2);
        host.calls.lock().unwrap().clear();
        let start = Instant::now();
        let batch = dispatch(&db, &activities, &registry, "batch", &args).await;
        let elapsed = start.elapsed();
        assert!(!batch.is_error, "{}", batch.content);
        let info = &batch.artifacts.as_ref().unwrap()["sequence"];
        assert_eq!(info["completed"], 2);
        let audit = crate::tool_argument_projection::audit_safe_arguments("computer_use", &args);
        assert_eq!(audit["action"], "verified_sequence");
        assert_eq!(audit["stepCount"], 2);
        assert!(audit.get("commands").is_none());
        assert!(!info.to_string().contains("春天"));
        assert!(
            !crate::tool_argument_projection::audit_safe_arguments("computer_use", &args)
                .to_string()
                .contains("杭州")
        );
        {
            let calls = host.calls.lock().unwrap();
            assert_eq!(calls.len(), 2);
            assert_eq!(calls[1]["nodeId"], 18);
            assert_eq!(calls[1]["observationId"], "observation-1");
        }
        println!("verified_sequence fixture: separate model calls=2, host calls=2, elapsed={separate:?}; grouped model calls=1, host calls=2, elapsed={elapsed:?}, receipt={info}");
        let replay = dispatch(&db, &activities, &registry, "batch", &args).await;
        assert!(replay.is_error);
        assert_eq!(host.calls.lock().unwrap().len(), 2);
    }

    #[tokio::test]
    async fn verified_sequence_stops_on_new_owner_cancel_or_invalid_readback() {
        for fault in [
            Fault::Changed,
            Fault::Cancel,
            Fault::NoWitness,
            Fault::Moved,
            Fault::NoPixels,
        ] {
            let (db, activities, registry, host) = setup(fault);
            let result = dispatch(&db, &activities, &registry, "stopped", &form()).await;
            assert!(result.is_error);
            assert_eq!(host.calls.lock().unwrap().len(), 1);
            let meta = result.artifacts.unwrap();
            assert_eq!(meta["retryable"], false);
            assert_eq!(meta["sideEffect"], "may_have_occurred");
            assert_ne!(meta["sequence"]["steps"][1]["status"], "verified");
        }
    }

    #[tokio::test]
    async fn verified_sequence_rejects_invented_field_data_and_uses_fresh_scroll_owner() {
        let (db, activities, registry, host) = setup(Fault::None);
        let mut args = form();
        args["commands"][1]["text"] = json!("invented");
        assert!(
            dispatch(&db, &activities, &registry, "bad", &args)
                .await
                .is_error
        );
        assert!(host.calls.lock().unwrap().is_empty());
        args["commands"] = json!([{"action":"scroll_forward","node_id":4},
            {"action":"scroll_forward","node_id":4},{"action":"screenshot"}]);
        let result = dispatch(&db, &activities, &registry, "scroll", &args).await;
        assert!(!result.is_error, "{}", result.content);
        assert_eq!(result.artifacts.unwrap()["sequence"]["completed"], 3);
        let calls = host.calls.lock().unwrap();
        assert_eq!(calls[1]["nodeId"], 14);
        assert_eq!(calls[2]["action"], "screenshot");
        assert!(calls[2].get("nodeId").is_none());
    }
}
