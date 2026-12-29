//! A verified sequence is one model proposal and several independently
//! journaled host actions. Only the last verified observation can leave this
//! module. Intermediate screen images, identifiers and field values stay local.
use super::{ToolExecutionContext, ToolResult, ToolSideEffect};
use serde_json::{json, Value};
use std::time::Instant;

pub(crate) const ACTION: &str = "verified_sequence";
/// Longer batches require exact caller names and a host witness for each
/// target. Unbound move/scroll proposals keep their original limit.
pub(crate) const MAX_NAMED_STEPS: usize = 6;
const MAX_NAVIGATION_STEPS: usize = 3;
#[cfg(all(windows, feature = "desktop-control"))]
pub(crate) const INVALID: &str = "Use 2 or 3 moves and scrolls in one foreground window. Up to 6 clicks and typing actions require caller-named controls bound by the host. No key, submit, app switch or nested sequence. No input was sent.";

fn only(value: &Value, allowed: &[&str]) -> bool {
    value
        .as_object()
        .is_some_and(|o| o.keys().all(|k| allowed.contains(&k.as_str())))
}

fn commands(args: &Value) -> Option<&[Value]> {
    let items = args["commands"].as_array()?;
    let limit = match items.first()?["action"].as_str()? {
        "click" | "set_text" => MAX_NAMED_STEPS,
        _ => MAX_NAVIGATION_STEPS,
    };
    (args["action"] == ACTION && (2..=limit).contains(&items.len())).then_some(items.as_slice())
}

pub(crate) fn desktop(args: &Value) -> Option<Vec<Value>> {
    if !only(args, &["action", "frame", "commands"]) {
        return None;
    }
    let frame = args["frame"].as_u64().filter(|n| *n > 0)?;
    let steps = commands(args)?;
    let form = steps[0]["action"] == "set_text";
    let chain = steps[0]["action"] == "click";
    let mut actions = Vec::new();
    let mut scrolled = false;
    for (i, item) in steps.iter().enumerate() {
        let mut step = item.clone();
        match item["action"].as_str()? {
            "move" if !form && !chain && only(item, &["action", "x", "y"]) => (),
            "scroll"
                if !form && !chain && only(item, &["action", "x", "y", "scroll_x", "scroll_y"]) =>
            {
                scrolled = true
            }
            "click" if chain && only(item, &["action", "x", "y", "label"]) => {
                if !valid_label(item["label"].as_str()?)
                    || steps[..i].iter().any(|old| {
                        old["label"] == item["label"]
                            || (old["x"] == item["x"] && old["y"] == item["y"])
                    })
                {
                    return None;
                }
                step.as_object_mut()?.remove("label");
            }
            "type"
                if chain
                    && i > 0
                    && steps[i - 1]["action"] == "click"
                    && only(item, &["action", "text"])
                    && valid_field(steps[i - 1]["label"].as_str()?, item["text"].as_str()?) => {}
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
    (scrolled || form || chain).then_some(actions)
}

pub(crate) fn desktop_form(args: &Value) -> bool {
    args["action"] == ACTION && args["commands"][0]["action"] == "set_text"
}

pub(crate) fn desktop_chain(args: &Value) -> bool {
    args["action"] == ACTION && args["commands"][0]["action"] == "click"
}

pub(crate) fn desktop_bound(args: &Value) -> bool {
    desktop_form(args) || desktop_chain(args)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ChainAction<'a> {
    Click(&'a str),
    Type(&'a str),
}

/// Delimit each argument, never treat a word inside a label or a value as
/// a second operation. A bare click is restricted to single-select controls.
pub(crate) fn explicit_chain(words: &str) -> Option<Vec<ChainAction<'_>>> {
    use crate::live_analysis::control_session::{sensitive_action, sensitive_words};
    use ChainAction::{Click, Type};
    let words = words.trim();
    if words.len() > 620
        || words.contains(['\n', '\r', '`'])
        || words.contains("://")
        || sensitive_words(words)
        || words.contains(['?', '？'])
    {
        return None;
    }
    let body = ["请帮我", "帮我", "请", "Please ", "please "]
        .into_iter()
        .find_map(|p| words.strip_prefix(p))
        .unwrap_or(words)
        .trim();
    let mut actions = Vec::new();
    for part in body.split([';', '；', ',', '，']) {
        let part = part.trim();
        let part = if actions.is_empty() {
            part
        } else {
            part.strip_prefix("然后")
                .or_else(|| part.strip_prefix("then "))
                .unwrap_or(part)
                .trim()
        };
        let (click, arg) = if let Some(arg) = part
            .strip_prefix("点击")
            .or_else(|| part.strip_prefix("单击"))
            .or_else(|| part.strip_prefix("Click "))
            .or_else(|| part.strip_prefix("click "))
        {
            (true, arg.trim())
        } else {
            (
                false,
                part.strip_prefix("输入")
                    .or_else(|| part.strip_prefix("Type "))
                    .or_else(|| part.strip_prefix("type "))?
                    .trim(),
            )
        };
        let arg = [('「', '」'), ('“', '”'), ('"', '"')]
            .into_iter()
            .find_map(|(a, b)| arg.strip_prefix(a)?.strip_suffix(b))?;
        if arg.contains(['「', '」', '“', '”', '"']) || actions.len() == MAX_NAMED_STEPS {
            return None;
        }
        if click {
            if !valid_label(arg) || actions.contains(&Click(arg)) {
                return None;
            }
            actions.push(Click(arg));
        } else {
            let Some(Click(label)) = actions.last() else {
                return None;
            };
            if !valid_field(label, arg)
                || sensitive_action(words, &json!({"action":"type","text":arg}))
            {
                return None;
            }
            actions.push(Type(arg));
        }
    }
    (2..=MAX_NAMED_STEPS)
        .contains(&actions.len())
        .then_some(actions)
}

pub(crate) fn matches_named_steps(words: &str, steps: &[Value]) -> bool {
    if steps.first().is_some_and(|v| v["action"] == "click") {
        return !crate::nexa_mode::restrict_gestures(words)
            && explicit_chain(words).is_some_and(|actions| {
                actions.len() == steps.len()
                    && actions
                        .iter()
                        .zip(steps)
                        .all(|(action, step)| match action {
                            ChainAction::Click(label) => {
                                step["action"] == "click" && step["label"] == *label
                            }
                            ChainAction::Type(text) => {
                                step["action"] == "type" && step["text"] == *text
                            }
                        })
            });
    }
    FormIntent::parse(words).is_some_and(|intent| intent.matches(steps))
}

fn literal(s: &str, limit: usize) -> bool {
    !s.is_empty() && s.trim() == s && s.chars().count() <= limit && !s.chars().any(char::is_control)
}

fn valid_label(label: &str) -> bool {
    use crate::live_analysis::control_session::{close_label, sensitive_words, submission_label};
    literal(label, 80) && !submission_label(label) && !close_label(label) && !sensitive_words(label)
}

pub(super) fn valid_field(label: &str, text: &str) -> bool {
    literal(label, 80) && literal(text, 256)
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
        if !(2..=MAX_NAMED_STEPS).contains(&parts.len()) {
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
                if only(item, &["action", "nodeId"]) && item["nodeId"] == steps[0]["nodeId"] => {}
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
        let kind = match self.rows.first().and_then(|s| s["action"].as_str()) {
            Some("click") => "control_chain",
            Some("set_text") => "form",
            _ => "navigation",
        };
        json!({"kind":kind,"steps":self.rows,"completed":self.completed,"total":self.rows.len(),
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
    fn verified_sequence_long_batches_require_named_bindings_and_redact_values() {
        let mut chain = json!({"action":ACTION, "frame":12, "commands":[
            {"action":"click","label":"Notes","x":100,"y":100},
            {"action":"click","label":"Title","x":100,"y":200},
            {"action":"type","text":"April"},
            {"action":"click","label":"City","x":100,"y":300},
            {"action":"type","text":"Venice"},
            {"action":"click","label":"Details","x":100,"y":400}
        ]});
        let words = r#"click "Notes"; click "Title"; type "April"; click "City"; type "Venice"; click "Details""#;
        let steps = chain["commands"].as_array().unwrap();
        assert!(matches_named_steps(words, steps));
        assert!(!matches_named_steps(
            &words.replace("Venice", "Rome"),
            steps
        ));
        assert_eq!(desktop(&chain).unwrap().len(), 6);
        let audit = crate::tool_argument_projection::audit_safe_arguments("computer_use", &chain);
        assert_eq!(audit["stepCount"], 6);
        assert!(!audit.to_string().contains("Venice"));
        chain["commands"]
            .as_array_mut()
            .unwrap()
            .push(json!({"action":"click","label":"Other","x":10,"y":500}));
        assert!(desktop(&chain).is_none());
        let commands = (0..6)
            .map(|i| json!({"action":"set_text","field":format!("A{i}"),"text":"abc","nodeId":i}))
            .collect::<Vec<_>>();
        let mut args = json!({"action":ACTION,"deviceId":"local","packageName":"demo","observationId":"frame","commands":commands});
        let fields = "Fill: A0=abc; A1=abc; A2=abc; A3=abc; A4=abc; A5=abc";
        assert!(matches_named_steps(fields, phone(&args).unwrap()));
        assert!(explicit_assignments(&format!("{fields}; A6=abc")).is_none());
        args["commands"][5]["nodeId"] = json!(0);
        assert!(phone(&args).is_none());
        args["commands"] = json!(vec![json!({"action":"scroll_forward","nodeId":1}); 4]);
        assert!(phone(&args).is_none());
        chain["commands"] = json!(vec![
            json!({"action":"scroll","x":100,"y":500,"scroll_y":3});
            4
        ]);
        assert!(desktop(&chain).is_none());
    }

    #[test]
    fn verified_sequence_chain_requires_literal_order_and_exact_named_controls() {
        use ChainAction::{Click, Type};
        let words = "点击「草稿」；点击「搜索」；输入「杭州」";
        let requested = vec![Click("草稿"), Click("搜索"), Type("杭州")];
        assert_eq!(explicit_chain(words), Some(requested));
        let args = json!({"action":ACTION,"frame":4,"commands":[
            {"action":"click","label":"草稿","x":100,"y":200},
            {"action":"click","label":"搜索","x":100,"y":300},
            {"action":"type","text":"杭州"}
        ]});
        let steps = args["commands"].as_array().unwrap();
        assert!(matches_named_steps(words, steps));
        let adapted = desktop(&args).unwrap();
        assert_eq!(
            adapted[0],
            json!({"action":"click","frame":4,"x":100,"y":200})
        );
        assert_eq!(adapted[2], json!({"action":"type","frame":4,"text":"杭州"}));
        assert!(!matches_named_steps(
            "点击「搜索」；点击「草稿」；输入「杭州」",
            steps
        ));
        assert!(!matches_named_steps(
            "点击「草稿」；点击「搜索」；输入「武汉」",
            steps
        ));
        let english = r#"Please click "Search", then type "June""#;
        assert_eq!(
            explicit_chain(english),
            Some(vec![Click("Search"), Type("June")])
        );
        for bad in [
            "输入「A」；点击「选择」",
            "点击「发送」；点击「搜索」",
            "点击「关闭」；点击「搜索」",
            "点击「搜索」；输入「甲」；输入「乙」",
            "如果可以，点击「搜索」；输入「示例」",
            "点击「搜索」；输入「示例」；提交",
            "点击「搜索」；输入「示例」并发送",
            "点击「搜索」；点击「搜索」",
            "点击「搜索」；输入「示例」；点击「列表」；点击「单选」；点击「档案」；点击「文档」；点击「音频」",
            "点击「搜索」；输入「https://example.org」",
            "点击「搜索」；输入「杭州\n」",
            "Click \"search\"; type \"x\"; press Enter",
        ] {
            assert!(explicit_chain(bad).is_none(), "{bad}");
        }
        for (step, key, value) in [
            (0, "click_count", json!(2)),
            (1, "x", json!(1001)),
            (1, "label", json!("草稿")),
            (1, "label", json!("Submit")),
            (1, "y", json!(200)),
            (1, "text", json!("x")),
            (2, "action", json!("press")),
            (2, "x", json!(25)),
            (2, "submit", json!(true)),
            (2, "text", json!("x\ny")),
        ] {
            let mut bad = args.clone();
            bad["commands"][step][key] = value;
            assert!(desktop(&bad).is_none(), "{key}");
        }
        let mut ledger = Ledger::new(steps);
        ledger.verified(Instant::now(), "selection_matched");
        let result = ledger.interrupted("test", Instant::now(), "Focus changed.", true);
        let receipt = result.artifacts.unwrap();
        assert_eq!(receipt["sequence"]["kind"], "control_chain");
        assert_eq!(receipt["sequence"]["steps"][2]["status"], "not_started");
        assert!(!receipt.to_string().contains("杭州"));
        assert!(!receipt.to_string().contains("草稿"));
    }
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
