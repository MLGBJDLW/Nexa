//! One independent observation after a single successful, observation-bound
//! browser click. No model-supplied URL, text or point is carried to the read.
use super::tool_dispatch::ToolDispatchSummary;
use crate::llm::{Message, Role, ToolCallRequest, ToolDefinition};
use crate::tools::{unified_control::TOOL_NAME, ToolRegistry};
use serde_json::{json, Value};

mod button;

pub(super) type Tab = (String, String, u64);

/// Match only a complete, literal one-button request that ends with a
/// verification. This narrows the next model choice, never dispatches a click.
pub(super) fn single_button(words: &str) -> Option<&str> {
    if !requests_current_tab(words) {
        return None;
    }
    let (_, task) = words.trim().split_once(['，', ',', '。', '.', '；', ';'])?;
    static END: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(concat!(
        r#"(?ix)\A(?:"#,
        r#"(?:请)?(?:单击|点击)(?:一次)?\s*[“「"]([^”」"\r\n]{1,64})[”」"]\s*(?:按钮|选项)(?:一次)?[。；，,]\s*"#,
        r#"(?:不要(?:点|点击)其他控件[，,]\s*)?(?:核实|确认|验证)(?:结果)?后(?:停止|结束)"#,
        r#"|(?:please\s+)?(?:single[- ]?)?click\s+(?:the\s+)?([\p{L}\p{N}\x20_-]{1,64})\s+button\s+once[,.;]\s*"#,
        r#"(?:then\s+)?(?:verify|confirm|check)(?:\s+the\s+result)?\s+and\s+(?:stop|finish)"#,
        r#")[。.！!]?\z"#
    )).expect("browser one-button grammar")
    });
    let caps = END.captures(task.trim())?;
    let name = caps.get(1).or_else(|| caps.get(2))?.as_str().trim();
    (!name.is_empty()).then_some(name)
}

/// A direct imperative must be the first complete clause. Quotes, examples,
/// conditions, deferred requests and other browsers stay on the model path.
pub(super) fn requests_current_tab(words: &str) -> bool {
    let lower = words.trim().to_lowercase();
    if lower.len() > 1024
        || lower.contains(['?', '？', '\n', '\r', '`'])
        || [
            "if ",
            "unless ",
            "except ",
            "but first",
            "wait ",
            "only after",
            "do not observe",
            "don't observe",
            "no screenshot",
            "don't use",
            "do not use",
            "如果",
            "假如",
            "前提",
            "等我",
            "暂时",
            "不要观察",
            "别观察",
            "不要查看",
            "禁止",
            "不要用",
            "别用",
            "不要截图",
        ]
        .iter()
        .any(|s| lower.contains(s))
    {
        return false;
    }
    let first = lower
        .split(['，', ',', '。', '.', '；', ';'])
        .next()
        .unwrap_or_default();
    let normalized = first.split_whitespace().collect::<Vec<_>>().join(" ");
    let english = normalized.strip_prefix("please ").unwrap_or(&normalized);
    if matches!(
        english,
        "use computer_use to observe the current browser tab"
            | "use computer_use to inspect the current browser tab"
            | "use computer_use to observe the active browser tab"
            | "observe the current nexa browser tab"
            | "inspect the current nexa browser tab"
            | "look at the active nexa browser tab"
    ) {
        return true;
    }
    let chinese = normalized
        .strip_prefix('请')
        .unwrap_or(&normalized)
        .replace(' ', "");
    if matches!(
        chinese.as_str(),
        "查看当前nexa浏览器标签页" | "观察当前nexa浏览器标签页" | "看一下当前nexa浏览器页签"
    ) {
        return true;
    }
    let Some(rest) = chinese
        .strip_prefix("使用computer_use")
        .or_else(|| chinese.strip_prefix("用computer_use"))
    else {
        return false;
    };
    matches!(
        rest,
        "观察当前浏览器标签页"
            | "查看当前浏览器标签页"
            | "观察当前浏览器页签"
            | "查看当前浏览器页签"
    )
}

pub(super) fn active(
    tools: &ToolRegistry,
    conversation: Option<&str>,
    control: Option<&ToolDefinition>,
) -> Option<Tab> {
    let tool = tools.get("browser_session")?;
    let offered = control?.parameters["oneOf"].as_array()?.iter().any(|v| {
        let p = &v["properties"];
        p["target"]["properties"]["kind"]["const"] == "browser"
            && p["action"]["enum"]
                .as_array()
                .is_some_and(|ops| ops.iter().any(|op| op == "observe"))
    });
    if !offered {
        return None;
    }
    let tab = tool.active_browser_tab(conversation.filter(|id| !id.trim().is_empty())?)?;
    (!tab.0.trim().is_empty()
        && !tab.1.trim().is_empty()
        && tool.is_read_only(&json!({"action":"observe","sessionId":tab.0,"tabId":tab.1})))
    .then_some(tab)
}

pub(super) fn read(tab: &Tab) -> crate::nexa_mode::hybrid::Read {
    crate::nexa_mode::hybrid::Read {
        name: TOOL_NAME,
        args: json!({"action":"observe","target":{"kind":"browser",
            "session_id":tab.0,"tab_id":tab.1}}),
    }
}

#[derive(Debug)]
pub(super) struct View {
    session: String,
    tab: String,
    observation: String,
    url: String,
    captured: i64,
    pixels: String,
    revision: u64,
    epoch: u64,
    call: String,
    buttons: Vec<button::Button>,
    transition: Option<button::Transition>,
}

fn id(value: &Value) -> Option<&str> {
    value.as_str().filter(|s| !s.trim().is_empty())
}

impl View {
    fn from_receipt(
        summary: &ToolDispatchSummary,
        messages: &[Message],
        tab: &Tab,
    ) -> Option<Self> {
        let receipt = summary.artifacts.as_ref()?;
        if summary.is_error
            || !crate::workflow_ir::is_verified_browser_visual_observation(
                "browser_session",
                Some(receipt),
            )
            || crate::workflow_ir::tool_result_effect_may_have_occurred(Some(receipt))
        {
            return None;
        }
        let data = &receipt["data"];
        let mirror = &receipt["artifacts"]["observation"];
        if [
            "sessionId",
            "tabId",
            "observationId",
            "url",
            "capturedAtMs",
            "screenshot",
        ]
        .iter()
        .any(|&key| data[key] != mirror[key])
            || data["observationPending"] == true
            || data["actionOutcomeUnknown"] == true
            || data["deliveryStatus"] == "uncertain"
        {
            return None;
        }
        let message = messages.iter().rev().find(|m| m.role == Role::Tool)?;
        if message.name.as_deref()? != summary.call_id {
            return None;
        }
        if data["sessionId"] != tab.0 || data["tabId"] != tab.1 {
            return None;
        }
        Some(Self {
            session: id(&data["sessionId"])?.into(),
            tab: id(&data["tabId"])?.into(),
            observation: id(&data["observationId"])?.into(),
            url: id(&data["url"])?.into(),
            captured: data["capturedAtMs"].as_i64()?,
            pixels: id(&data["screenshot"]["contentHash"])?.into(),
            revision: message.revision(),
            epoch: tab.2,
            call: summary.call_id.clone(),
            buttons: button::read(data, mirror, message).unwrap_or_default(),
            transition: None,
        })
    }

    fn follows(&self, prior: &Self) -> bool {
        self.epoch == prior.epoch
            && self.session == prior.session
            && self.tab == prior.tab
            && self.url == prior.url
            && self.observation != prior.observation
            && self.captured >= prior.captured
    }

    pub(super) fn confirmed(
        &self,
        results: &[ToolDispatchSummary],
        messages: &[Message],
        tab: &Tab,
    ) -> bool {
        matches!(results, [result] if Self::from_receipt(result,messages,tab).is_some_and(|view|view.follows(self)))
    }

    pub(super) fn ready(&self, messages: &[Message], tab: &Tab) -> bool {
        tab.0 == self.session
            && tab.1 == self.tab
            && tab.2 == self.epoch
            && messages
                .iter()
                .rev()
                .find(|m| m.role == Role::Tool)
                .is_some_and(|m| m.revision() == self.revision)
    }
}

#[derive(Default)]
pub(super) struct Review {
    observed: Option<Box<View>>,
    pub(super) pending: Option<Box<View>>,
    used: bool,
}

impl Review {
    pub(super) fn fresh_button(&self, label: &str, messages: &[Message]) -> Option<String> {
        let view = self.observed.as_ref()?;
        let m = messages.iter().rev().find(|m| m.role == Role::Tool)?;
        if m.revision() != view.revision {
            return None;
        }
        let text = m.text_content();
        let pos = text.find('{')?;
        let page = serde_json::Deserializer::from_str(&text[pos..])
            .into_iter::<Value>()
            .next()?
            .ok()?;
        if page["sessionId"] != view.session
            || page["tabId"] != view.tab
            || page["observationId"] != view.observation
        {
            return None;
        }
        let mut matches = page["elements"].as_array()?.iter().filter(|item| {
            item["name"]
                .as_str()
                .is_some_and(|name| name.trim().eq_ignore_ascii_case(label))
        });
        let row = matches.next()?;
        if matches.next().is_some()
            || row["role"] != "button"
            || row["disabled"] == true
            || row["visible"] == false
            || row["enabled"] == false
            || row["sensitive"] == true
        {
            return None;
        }
        // This is only a lookup key. An exact live host binding is also
        // required before it can appear in a tool declaration.
        Some(row["ref"].as_str()?.to_owned())
    }
    /// Only adjacent single-call rounds in this turn can form a pair. Missing
    /// or conflicting identities always leave the normal model path intact.
    pub(super) fn record(
        &mut self,
        calls: &[ToolCallRequest],
        results: &[ToolDispatchSummary],
        messages: &[Message],
        gate_passed: Option<bool>,
        tab: &Tab,
    ) -> bool {
        let prior = self.observed.take();
        let ([call], [result]) = (calls, results) else {
            return false;
        };
        if self.used || call.name != TOOL_NAME || call.id != result.call_id || gate_passed.is_none()
        {
            return false;
        }
        let Ok(args) = serde_json::from_str::<Value>(&call.arguments) else {
            return false;
        };
        if args["target"]["kind"] != "browser" {
            return false;
        }
        let Some(mut view) = View::from_receipt(result, messages, tab) else {
            return false;
        };
        let target = &args["target"];
        if target.get("session_id").is_some_and(|s| s != &view.session)
            || target.get("tab_id").is_some_and(|t| t != &view.tab)
        {
            return false;
        }
        if args["action"] == "observe" && gate_passed == Some(true) {
            // Never broaden a filtered or special-purpose read.
            if args
                .as_object()
                .is_some_and(|o| o.keys().all(|k| matches!(k.as_str(), "action" | "target")))
            {
                self.observed = Some(Box::new(view));
            }
            return false;
        }
        let Some(prior) = prior else { return false };
        if gate_passed != Some(false)
            || args["action"] != "click"
            || !args.as_object().is_some_and(|o| {
                o.keys().all(|k| {
                    matches!(
                        k.as_str(),
                        "action" | "target" | "observation_id" | "target_ref" | "button"
                    )
                })
            })
            || args.get("button").is_some_and(|b| b != "left")
            || id(&args["target_ref"]).is_none()
            || args["observation_id"] != prior.observation
            || !view.follows(&prior)
        {
            return false;
        }
        let data = &result.artifacts.as_ref().unwrap()["data"];
        // Native and headless hosts have different delivery receipts. Older
        // adapters must at least show new pixels. Neither proves task success.
        let committed = if let Some(i) = data.get("interaction") {
            i["observationConsumed"] == true
                && i["delivery"] == "inputSent"
                && matches!(i["evidence"].as_str(), Some("changed" | "unchanged"))
        } else if let Some(r) = data.get("actionReceipt") {
            r["callId"] == call.id
                && r["action"] == "click"
                && r["status"] == "observed_after_action"
                && r["observationConsumed"] == true
        } else {
            view.pixels != prior.pixels
        };
        if committed {
            view.transition = button::transition(&prior, &view, &args, data);
            self.used = true;
            self.pending = Some(Box::new(view));
        }
        committed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browser_readback_only_limits_an_explicit_button_and_terminal_check() {
        assert_eq!(single_button("Inspect the current Nexa Browser tab. Click the More Options button once, then check and finish."),Some("More Options"));
        assert_eq!(
            single_button("请查看当前 Nexa 浏览器标签页，点击“主题设置”按钮，确认后停止。"),
            Some("主题设置")
        );
        assert_eq!(single_button("Use computer_use to observe the current browser tab. Click the Notes button once, verify the result and stop."),Some("Notes"));
        assert_eq!(single_button("用 computer_use 观察当前浏览器标签页，点击一次“日历”按钮。不要点其他控件，核实后结束。"),Some("日历"));
        for task in ["Use computer_use to observe the current browser tab. Click an option and enter text.",
            "Use computer_use to observe the current browser tab. Click the Notes button once, verify the result and stop. Then close it.",
            "请解释怎么点击“设置”按钮。","用computer_use观察当前浏览器标签页，点击“登录”按钮，输入账号。"] {
            assert!(single_button(task).is_none());
        }
    }

    fn call(args: Value) -> ToolCallRequest {
        ToolCallRequest {
            id: "call".into(),
            name: TOOL_NAME.into(),
            arguments: args.to_string(),
            thought_signature: None,
        }
    }
    fn receipt(n: usize) -> ToolDispatchSummary {
        let data = json!({"sessionId":"s","tabId":"t","url":"https://fixture.invalid/",
            "capturedAtMs":n,"observationId":format!("obs_{n}"),"screenshot":{"contentHash":format!("hash_{n}")}});
        ToolDispatchSummary {
            call_id: "call".into(),
            content: String::new(),
            is_error: false,
            artifacts: Some(json!({
            "data":data, "artifacts":{"kind":"browserObservation","observation":data}})),
        }
    }

    #[test]
    fn browser_readback_first_observation_requires_an_explicit_current_tab_instruction() {
        for words in [
            "用 computer_use 观察当前浏览器标签页，点击一次日历。不要点其他控件，核实后结束。",
            "Use computer_use to observe the current browser tab. Click Notes once, verify and stop.",
            "请使用 computer_use 查看当前浏览器标签页。"
        ] { assert!(requests_current_tab(words), "{words}"); }
        for words in [
            "观察当前浏览器标签页",
            "用 computer_use 观察当前浏览器标签页吗？",
            "用 computer_use 观察当前浏览器标签页，但不要截图",
            "不要用 computer_use 观察当前浏览器标签页",
            "Please explain how to use computer_use to observe the current browser tab.",
            "Use computer_use to observe the current browser tab, only after I agree.",
            "Use computer_use to observe the current browser tab in a different session.",
            "Use computer_use to open a new browser tab.",
        ] {
            assert!(!requests_current_tab(words), "{words}");
        }
    }

    #[test]
    fn browser_readback_requires_adjacent_fresh_receipts_without_replaying_input() {
        let tab = ("s".into(), "t".into(), 3);
        let messages = [Message::text_with_name(Role::Tool, "observation", "call")];
        let observe = call(json!({"action":"observe","target":{"kind":"browser"}}));
        let click = json!({"action":"click","target":{"kind":"browser","session_id":"s","tab_id":"t"},
            "observation_id":"obs_1","target_ref":"e_2"});
        let start = || {
            let mut review = Review::default();
            assert!(!review.record(
                std::slice::from_ref(&observe),
                &[receipt(1)],
                &messages,
                Some(true),
                &tab
            ));
            review
        };
        for (path, value) in [
            ("/tabId", json!("other")),
            ("/sessionId", json!("other")),
            ("/url", json!("https://other.invalid/")),
            ("/observationId", json!("obs_1")),
            ("/capturedAtMs", json!(0)),
            ("/screenshot/contentHash", json!("")),
        ] {
            let mut response = receipt(2);
            let meta = response.artifacts.as_mut().unwrap();
            for root in ["/data", "/artifacts/observation"] {
                *meta.pointer_mut(&format!("{root}{path}")).unwrap() = value.clone();
            }
            assert!(!start().record(
                &[call(click.clone())],
                &[response],
                &messages,
                Some(false),
                &tab
            ));
        }
        let mut uncertain = receipt(2);
        uncertain.artifacts.as_mut().unwrap()["data"]["interaction"] =
            json!({"delivery":"mayHaveOccurred"});
        assert!(!start().record(
            &[call(click.clone())],
            &[uncertain],
            &messages,
            Some(false),
            &tab
        ));
        assert!(!start().record(
            &[call(click.clone())],
            &[receipt(2)],
            &messages,
            Some(true),
            &tab
        ));
        assert!(!start().record(&[call(click.clone())], &[receipt(2)], &messages, None, &tab));
        let replacement = ("s".into(), "t".into(), 4);
        assert!(!start().record(
            &[call(click.clone())],
            &[receipt(2)],
            &messages,
            Some(false),
            &replacement
        ));
        assert!(!start().record(
            &[call(click.clone()), observe.clone()],
            &[receipt(2)],
            &messages,
            Some(false),
            &tab
        ));
        let mut review = start();
        assert!(review.record(
            &[call(click.clone())],
            &[receipt(2)],
            &messages,
            Some(false),
            &tab
        ));
        let pending = review.pending.take().unwrap();
        assert_eq!(
            read(&tab).args,
            json!({"action":"observe","target":{"kind":"browser","session_id":"s","tab_id":"t"}})
        );
        assert!(pending.ready(&messages, &tab));
        assert!(!pending.ready(&messages, &replacement));
        assert!(!pending.ready(&[], &tab));
        assert!(!pending.confirmed(&[receipt(2)], &messages, &tab));
        assert!(pending.confirmed(&[receipt(3)], &messages, &tab));
        assert!(!review.record(&[call(click)], &[receipt(3)], &messages, Some(false), &tab));
        assert!(review.pending.is_none());
    }
}
