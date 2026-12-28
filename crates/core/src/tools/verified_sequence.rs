//! A verified sequence is one model proposal and several independently
//! journaled host actions. Only the last verified observation can leave this
//! module. Intermediate screen images, identifiers and field values stay local.
use super::{ToolExecutionContext, ToolResult, ToolSideEffect};
use serde_json::{json, Value};
use std::time::Instant;

pub(crate) const ACTION: &str = "verified_sequence";
#[cfg(all(windows, feature = "desktop-control"))]
pub(crate) const INVALID: &str = "Use 2 or 3 moves and scrolls in one foreground window. Only a host-bound form can enter text. No key, submit, app switch or nested sequence. No input was sent.";

fn only(value: &Value, allowed: &[&str]) -> bool {
    value
        .as_object()
        .is_some_and(|o| o.keys().all(|k| allowed.contains(&k.as_str())))
}

fn commands(args: &Value) -> Option<&[Value]> {
    let items = args["commands"].as_array()?;
    (args["action"] == ACTION && (2..=3).contains(&items.len())).then_some(items.as_slice())
}

pub(crate) fn desktop(args: &Value) -> Option<Vec<Value>> {
    if !only(args, &["action", "frame", "commands"]) {
        return None;
    }
    let frame = args["frame"].as_u64().filter(|n| *n > 0)?;
    let steps = commands(args)?;
    let form = steps[0]["action"] == "set_text";
    let mut actions = Vec::new();
    let mut scrolled = false;
    for (i, item) in steps.iter().enumerate() {
        let mut step = item.clone();
        match item["action"].as_str()? {
            "move" if !form && only(item, &["action", "x", "y"]) => (),
            "scroll" if !form && only(item, &["action", "x", "y", "scroll_x", "scroll_y"]) => {
                scrolled = true
            }
            "set_text" if form && only(item, &["action", "x", "y", "field", "text"]) => {
                if !valid_field(item["field"].as_str()?, item["text"].as_str()?)
                    || steps[..i].iter().any(|old| {
                        old["field"] == item["field"]
                            || (old["x"] == item["x"] && old["y"] == item["y"])
                    })
                {
                    return None;
                }
                // The normal compound gesture still owns both native inputs.
                // A declaration alone never grants access to a form.
                step.as_object_mut()?.remove("field");
                step["action"] = json!("click");
            }
            _ => return None,
        }
        step["frame"] = json!(frame);
        if !crate::live_analysis::fast_control::valid_proposal(&step) {
            return None;
        }
        actions.push(step);
    }
    (scrolled || form).then_some(actions)
}

pub(crate) fn desktop_form(args: &Value) -> bool {
    args["action"] == ACTION && args["commands"][0]["action"] == "set_text"
}

pub(super) fn valid_field(label: &str, text: &str) -> bool {
    [(label, 80), (text, 256)].into_iter().all(|(s, limit)| {
        !s.is_empty()
            && s.trim() == s
            && s.chars().count() <= limit
            && !s.chars().any(char::is_control)
    })
}

/// Only the exact caller-supplied pairs authorize a batch. Do not retain a
/// second copy of either the request text or the field contents.
pub struct FormIntent(Vec<blake3::Hash>);
impl FormIntent {
    fn pair(field: &str, value: &str) -> blake3::Hash {
        blake3::hash(json!([field, value]).to_string().as_bytes())
    }
    pub fn parse(words: &str) -> Option<Self> {
        Some(Self(
            explicit_assignments(words)?
                .into_iter()
                .map(|(k, v)| Self::pair(k, v))
                .collect(),
        ))
    }
    fn pairs(words: &str) -> Option<Vec<(&str, &str)>> {
        let words = words.trim();
        let body = [
            "填写：",
            "填写:",
            "请填写：",
            "请填写:",
            "帮我填写：",
            "帮我填写:",
            "请帮我填写：",
            "请帮我填写:",
            "Fill:",
            "fill:",
            "Please fill:",
            "please fill:",
        ]
        .iter()
        .find_map(|prefix| words.strip_prefix(prefix))?
        .trim();
        let parts = body.split([';', '；', '\n']).collect::<Vec<_>>();
        if !(2..=3).contains(&parts.len()) {
            return None;
        }
        let pairs = parts
            .into_iter()
            .map(|part| {
                let (label, value) = part.split_once(['=', ':', '：'])?;
                let (label, value) = (label.trim(), value.trim());
                if !valid_field(label, value)
                    || crate::live_analysis::control_session::sensitive_words(label)
                {
                    return None;
                }
                Some((label, value))
            })
            .collect::<Option<Vec<_>>>()?;
        Some(pairs)
    }

    pub fn matches(&self, steps: &[Value]) -> bool {
        self.0.len() == steps.len()
            && self.0.iter().zip(steps).all(|(hash, step)| {
                step["action"] == "set_text"
                    && step["field"]
                        .as_str()
                        .zip(step["text"].as_str())
                        .is_some_and(|(label, value)| Self::pair(label, value) == *hash)
            })
    }
}

pub(crate) fn explicit_assignments(words: &str) -> Option<Vec<(&str, &str)>> {
    let pairs = unambiguous_assignments(words)?;
    (!crate::nexa_mode::restrict_gestures(words)).then_some(pairs)
}

pub(crate) fn unambiguous_assignments(words: &str) -> Option<Vec<(&str, &str)>> {
    let pairs = FormIntent::pairs(words)?;
    if pairs
        .iter()
        .enumerate()
        .any(|(i, (name, _))| pairs[..i].iter().any(|(prior, _)| prior == name))
    {
        return None;
    }
    // Compound requests and qualifications need interpretation. Do not infer
    // whether they belong to a field or restrict the user's request.
    let lower = words.to_lowercase();
    if lower.contains(['，', ',', '。', '?', '？', '!', '！'])
        || [
            "不要",
            "先别",
            "如果",
            "除非",
            "禁止",
            "请勿",
            "别再",
            "不要操作",
            "但是",
            "然后",
            "don't",
            "do not",
            "unless ",
            "if ",
            "then ",
            "without ",
        ]
        .iter()
        .any(|p| lower.contains(p))
    {
        return None;
    }
    Some(pairs)
}

pub(crate) fn phone(args: &Value) -> Option<&[Value]> {
    if !only(
        args,
        &[
            "action",
            "deviceId",
            "packageName",
            "observationId",
            "commands",
        ],
    ) || args["deviceId"] != "local"
        || ["packageName", "observationId"]
            .iter()
            .any(|k| args[*k].as_str().is_none_or(|s| s.trim().is_empty()))
    {
        return None;
    }
    let steps = commands(args)?;
    let first = steps[0]["action"].as_str()?;
    for (i, item) in steps.iter().enumerate() {
        if first != "set_text" && i + 1 == steps.len() && *item == json!({"action":"screenshot"}) {
            continue;
        }
        if item["action"] != first || !item["nodeId"].as_u64().is_some_and(|id| id < 512) {
            return None;
        }
        match first {
            "scroll_forward" | "scroll_backward"
                if only(item, &["action", "nodeId"]) && item["nodeId"] == steps[0]["nodeId"] =>
            {
                ()
            }
            "set_text" if only(item, &["action", "nodeId", "field", "text"]) => {
                if !valid_field(item["field"].as_str()?, item["text"].as_str()?) {
                    return None;
                }
                if steps[..i]
                    .iter()
                    .any(|old| old["field"] == item["field"] || old["nodeId"] == item["nodeId"])
                {
                    return None;
                }
            }
            _ => return None,
        }
    }
    Some(steps)
}

/// Give the dispatcher's 20 ms correction watcher a poll between inputs,
/// even if a native adapter returns a cached receipt immediately.
pub(super) async fn yield_for_steering() {
    tokio::time::sleep(std::time::Duration::from_millis(24)).await;
}

pub(super) fn step_context<'a>(
    parent: &'a ToolExecutionContext<'_>,
    key: &'a str,
    execution: Option<&'a str>,
    raw: &'a str,
) -> ToolExecutionContext<'a> {
    ToolExecutionContext {
        call_id: key,
        arguments: raw,
        execution_id: execution,
        file_change_owner: parent.file_change_owner.clone(),
        ..*parent
    }
}

/// Compact, typed facts only. Mark the whole suffix unstarted up front so a
/// failure cannot accidentally report skipped commands as delivered.
pub(super) struct Ledger {
    rows: Vec<Value>,
    began: Instant,
    completed: usize,
}
impl Ledger {
    pub(super) fn new(steps: &[Value]) -> Self {
        Self {
            rows: steps
                .iter()
                .map(|s| json!({"action":s["action"],"status":"not_started"}))
                .collect(),
            began: Instant::now(),
            completed: 0,
        }
    }
    pub(super) fn verified(&mut self, started: Instant, proof: &'static str) {
        let row = &mut self.rows[self.completed];
        row["status"] = json!("verified");
        row["check"] = json!(proof);
        row["elapsedMs"] = json!(started.elapsed().as_millis() as u64);
        self.completed += 1;
    }
    fn info(&self) -> Value {
        json!({"steps":self.rows,"completed":self.completed,"total":self.rows.len(),
            "elapsedMs":self.began.elapsed().as_millis() as u64,"replay":false})
    }
    pub(super) fn interrupted(
        mut self,
        id: &str,
        started: Instant,
        reason: &'static str,
        uncertain: bool,
    ) -> ToolResult {
        let row = &mut self.rows[self.completed];
        row["status"] = json!(if uncertain { "unverified" } else { "withheld" });
        row["elapsedMs"] = json!(started.elapsed().as_millis() as u64);
        let effect = if uncertain || self.completed > 0 {
            ToolSideEffect::MayHaveOccurred
        } else {
            ToolSideEffect::NotStarted
        };
        let info = self.info();
        let mut result=super::structured_tool_error_result_with_side_effect(id,"verified_sequence_stopped",
            format!("Stopped at step {}. {reason} Observe before continuing. Do not replay this sequence. {info}",self.completed+1),
            json!({"tool":"computer_use","recovery":"Reconcile completed and unverified effects. Only unstarted work may be replanned."}),
            false,effect,None);
        if let Some(meta) = &mut result.artifacts {
            meta["data"]["sequence"] = info.clone();
            meta["sequence"] = info;
        }
        result
    }
    pub(super) fn finish(self, id: &str, mut last: ToolResult, phone: bool) -> ToolResult {
        let info = self.info();
        last.call_id = id.into();
        if let Some(meta) = &mut last.artifacts {
            meta["sequence"] = info.clone();
            if phone {
                meta["result"]["sequence"] = info;
                last.content = meta["result"].to_string();
            } else {
                for path in ["/data", "/toolOutput/data"] {
                    if let Some(data) = meta.pointer_mut(path) {
                        data["sequence"] = info.clone();
                        data["elapsedMs"] = info["elapsedMs"].clone();
                    }
                }
                let note = format!("Verified sequence {info}. Inspect the final view.");
                last.content = note.clone();
                if let Some(output) = meta.get_mut("toolOutput") {
                    output["displayContent"] = json!(note);
                    if let Some(text) = output["llmContent"].as_str() {
                        output["llmContent"] = json!(format!("{note}\n{text}"));
                    }
                }
            }
        }
        last
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn verified_sequence_form_accepts_only_exact_distinct_assignments() {
        let words = "填写：标题=春天；城市=杭州";
        let args = json!({"action":ACTION, "frame":8,"commands":[
            {"action":"set_text","x":410,"y":321,"field":"标题","text":"春天"},
            {"action":"set_text","x":410,"y":476,"field":"城市","text":"杭州"}
        ]});
        let intent = FormIntent::parse(words).unwrap();
        assert!(intent.matches(args["commands"].as_array().unwrap()));
        assert_eq!(
            desktop(&args).unwrap(),
            vec![
                json!({"action":"click","frame":8,"x":410,"y":321,"text":"春天"}),
                json!({"action":"click","frame":8,"x":410,"y":476,"text":"杭州"}),
            ]
        );
        assert_eq!(explicit_assignments(words).unwrap().len(), 2);
        assert_eq!(
            explicit_assignments("请帮我填写：标题=春天；城市=杭州"),
            explicit_assignments(words)
        );
        let audit = crate::tool_argument_projection::audit_safe_arguments("computer_use", &args);
        assert_eq!(audit["stepCount"], 2);
        assert!(!audit.to_string().contains("杭州"));
        for request in [
            "填写：标题=春天；标题=杭州",
            "Fill: Title=May; City=Tokyo, then submit",
            "填写：标题=春天；城市=杭州；不要点击",
            "照着网页填写",
            "填写：标题=春天",
        ] {
            assert!(explicit_assignments(request).is_none(), "{request}");
            assert!(FormIntent::parse(request).is_none(), "{request}");
        }
        let mut altered = args.clone();
        altered["commands"][1]["text"] = json!("replaced");
        assert!(!intent.matches(altered["commands"].as_array().unwrap()));
        for (key, value) in [
            ("field", json!("标题")),
            ("text", json!("unwanted\nline")),
            ("y", json!(321)),
            ("x", json!(1001)),
            ("frame", json!(9)),
            ("intent", json!("submit")),
            ("submit", json!(true)),
            ("action", json!("press")),
        ] {
            let mut bad = args.clone();
            bad["commands"][1][key] = value;
            assert!(desktop(&bad).is_none(), "{key}");
        }
        let mut mixed = args;
        mixed["commands"][1] = json!({"action":"scroll","x":105,"y":500,"scroll_y":2});
        assert!(desktop(&mixed).is_none());
    }

    #[test]
    fn verified_sequence_validates_every_step_before_effects() {
        let mut input = json!({"action":ACTION,"frame":1,"commands":[{"action":"move","x":100,"y":500},{"action":"scroll","x":100,"y":500,"scroll_y":3}]});
        assert!(desktop(&input).is_some());
        for bad in [
            json!({"action":"click","x":1,"y":2}),
            json!({"action":"press","key_sequence":"enter"}),
            json!({"action":"scroll","x":3,"y":4,"frame":8,"scroll_y":2}),
            json!({"action":"scroll","x":3,"y":4,"scroll_y":999}),
            json!({"action":ACTION,"commands":[]}),
        ] {
            input["commands"][1] = bad;
            assert!(desktop(&input).is_none());
        }
        let mut phone_args = json!({"action":ACTION,"deviceId":"local","packageName":"demo","observationId":"initial",
            "commands":[{"action":"set_text","nodeId":1,"field":"Title","text":"private-a"},
                {"action":"set_text","nodeId":2,"field":"City","text":"private-b"}]});
        let steps = phone(&phone_args).unwrap();
        let mut ledger = Ledger::new(steps);
        ledger.verified(Instant::now(), "verified_text");
        let failure = ledger.interrupted("id", Instant::now(), "Target changed.", true);
        assert!(!failure.content.contains("private"));
        let receipt = failure.artifacts.unwrap();
        assert_eq!(receipt["sideEffect"], "may_have_occurred");
        assert_eq!(receipt["sequence"]["completed"], 1);
        phone_args["commands"][1]["nodeId"] = json!(1);
        assert!(phone(&phone_args).is_none());
        phone_args["commands"][1] =
            json!({"action":"set_text","nodeId":2,"field":"City","text":"new\nline"});
        assert!(phone(&phone_args).is_none());
    }
}
