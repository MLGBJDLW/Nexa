//! A one-turn interpreter for explicit, named Android tasks. It can propose
//! only the next ordinary computer_use call. The registry, native checks,
//! approval policy and durable per-input receipt still run for every step.
use crate::live_analysis::control_session::{close_label, sensitive_words, submission_label};
use serde_json::{json, Value};
use std::{cell::RefCell, future::Future, sync::LazyLock};

pub(crate) struct Readback {
    pub(crate) id: String,
    state: Value,
}
tokio::task_local! {
    static VIEW:RefCell<Option<Readback>>;
}

/// The model projection can omit controls. Use the complete native result
/// only inside this one dispatch, before the public receipt drops the tree.
/// No image bytes, labels, values or actions are persisted by this driver.
pub(crate) async fn inspect<F: Future>(
    enabled: bool,
    dispatch: F,
) -> (F::Output, Option<Readback>) {
    if !enabled {
        return (dispatch.await, None);
    }
    VIEW.scope(RefCell::new(None), async move {
        let result = dispatch.await;
        (result, VIEW.with(RefCell::take))
    })
    .await
}
pub(super) fn record(id: &str, value: &Value) {
    let _ = VIEW.try_with(|slot| {
        *slot.borrow_mut() = Some(Readback {
            id: id.to_owned(),
            state: value.clone(),
        });
    });
}

#[derive(Debug, PartialEq)]
enum Step {
    Open(String),
    Click(String),
    Type(String),
    Scroll(&'static str),
}

pub(crate) struct Plan {
    steps: Vec<Step>,
    done: usize,
    english: bool,
    package: Option<String>,
    retry: bool,
    next: Value,
}

pub(crate) enum Decision {
    Propose(Value),
    Report(String),
    Replan,
}

fn operand(raw: &str, limit: usize) -> Option<String> {
    let s = raw.trim();
    let s = [('「', '」'), ('“', '”'), ('"', '"')]
        .into_iter()
        .find_map(|(open, close)| s.strip_prefix(open)?.strip_suffix(close))
        .unwrap_or(s);
    (!s.is_empty()
        && s == s.trim()
        && s.chars().count() <= limit
        && !s.chars().any(char::is_control)
        && !s.contains(['「', '」', '“', '”', '"', '`'])
        && !s.contains("://"))
    .then(|| s.to_owned())
}
fn prohibited(s: &str) -> bool {
    let s = s.trim().to_lowercase();
    submission_label(&s)
        || sensitive_words(&s)
        || close_label(&s)
        || [
            "允许",
            "同意",
            "确认",
            "清除",
            "删除",
            "卸载",
            "关闭",
            "拨打",
            "授权",
            "转账",
            "购买",
            "安装",
            "allow",
            "accept",
            "confirm",
            "grant",
            "uninstall",
            "remove",
            "erase",
            "delete",
            "install",
            "purchase",
        ]
        .iter()
        .any(|v| s.contains(v))
}

fn parse(request: &str) -> Option<Vec<Step>> {
    let words = crate::control_history::task::request_body(request).trim();
    if words.len() > 2048
        || words.contains(['\n', '\r', '?', '？', '`'])
        || crate::nexa_mode::restrict_gestures(words)
        || sensitive_words(words)
        || [
            "不要", "如果", "除非", "只看", "别点", "请勿", "等我", "don't ", "do not ", "if ",
            "unless ",
        ]
        .iter()
        .any(|part| words.to_ascii_lowercase().contains(part))
    {
        return None;
    }
    static SPLIT: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(
        r"(?i)(?:[，,；;。]+\s*(?:然后|接着|随后|再|最后|and then |then |next |finally )?|\s+(?:and then|then|next|finally)\s+|然后|接着|随后)").unwrap()
    });
    let mut steps = vec![];
    for chunk in SPLIT.split(words.trim_end_matches(['。', ';', '；'])) {
        let clause = chunk
            .trim()
            .trim_start_matches("请帮我")
            .trim_start_matches("帮我")
            .trim_start_matches('请')
            .trim_start_matches("首先")
            .trim_start_matches('先')
            .trim_start_matches("Please ")
            .trim_start_matches("please ")
            .trim_start();
        let lower = clause.to_ascii_lowercase();
        let after = |prefixes: &[&str]| {
            prefixes
                .iter()
                .find_map(|p| lower.strip_prefix(p).map(|_| &clause[p.len()..]))
        };
        if steps.len() >= 24 {
            return None;
        }
        let step = if let Some(raw) = after(&["打开", "打開", "启动", "啟動", "open ", "launch "])
        {
            if !steps.is_empty() {
                return None;
            }
            Step::Open(operand(raw, 80)?)
        } else if let Some(raw) = after(&[
            "点击", "點擊", "单击", "点按", "选择", "选中", "聚焦", "点开", "click ", "tap ",
            "select ", "focus ",
        ]) {
            let name = operand(raw, 80)?;
            if prohibited(&name) || steps.last() == Some(&Step::Click(name.clone())) {
                return None;
            }
            Step::Click(name)
        } else if let Some(raw) = after(&["输入", "輸入", "键入", "type ", "enter "]) {
            if !matches!(steps.last(), Some(Step::Click(_))) {
                return None;
            }
            let text = operand(raw, 256)?;
            if crate::privacy::redact_content(&text, &[]) != text
                || crate::sensitive_data::sanitize_diagnostic(&text, None) != text
            {
                return None;
            }
            Step::Type(text)
        } else if matches!(
            lower.as_str(),
            "向下滚动" | "向下滚动一次" | "往下滚动" | "下滚" | "下滑" | "scroll down"
        ) {
            Step::Scroll("scroll_forward")
        } else if matches!(
            lower.as_str(),
            "向上滚动" | "向上滚动一次" | "往上滚动" | "上滚" | "上滑" | "scroll up"
        ) {
            Step::Scroll("scroll_backward")
        } else {
            return None;
        };
        steps.push(step);
    }
    (steps.len() >= 2 && steps.iter().any(|s| !matches!(s, Step::Scroll(_)))).then_some(steps)
}

fn visible(node: &Value) -> bool {
    node["enabled"] == true
        && node["nodeId"].as_u64().is_some_and(|id| id < 512)
        && node["visibleBounds"].as_array().is_some_and(|v| {
            v.len() == 4
                && v.iter().all(Value::is_i64)
                && v[0].as_i64() < v[2].as_i64()
                && v[1].as_i64() < v[3].as_i64()
        })
}
fn named(node: &Value, name: &str) -> bool {
    ["fieldLabel", "editorHint", "text", "description"]
        .iter()
        .any(|k| {
            node[*k]
                .as_str()
                .is_some_and(|s| s.trim().eq_ignore_ascii_case(name))
        })
}
fn unique<'a>(mut candidates: impl Iterator<Item = &'a Value>) -> Option<&'a Value> {
    let item = candidates.next()?;
    candidates.next().is_none().then_some(item)
}

impl Plan {
    pub(crate) fn new(words: &str) -> Option<Self> {
        let steps = parse(words)?;
        let next = match steps.first()? {
            Step::Open(name) => {
                json!({"action":"list_apps","query":name,"target":{"kind":"phone","device_id":"local"}})
            }
            _ => json!({"action":"observe","target":{"kind":"phone","device_id":"local"}}),
        };
        Some(Self {
            steps,
            done: 0,
            english: words.is_ascii(),
            package: None,
            retry: false,
            next,
        })
    }
    pub(crate) fn current(&self) -> Value {
        self.next.clone()
    }
    fn propose(&mut self, args: Value) -> Decision {
        self.next = args;
        Decision::Propose(self.current())
    }
    fn report(&self) -> Decision {
        let n = self.done;
        let total = self.steps.len();
        Decision::Report(match (n==total,self.english) {
            (true,true)=>format!("Completed and verified all {total} steps on this phone."),
            (true,false)=>format!("手机上的 {total} 步操作均已完成并核验。"),
            (false,true)=>format!("Verified {n} of {total} steps. The next action could not be confirmed. I stopped without repeating it."),
            (false,false)=>format!("已核验 {n}/{total} 步。下一步无法确认，已停止，没有重复操作。"),
        })
    }
    fn retry_view(&mut self) -> Decision {
        if self.retry {
            return Decision::Replan;
        }
        self.retry = true;
        let mut read = json!({"action":"observe","target":{"kind":"phone","device_id":"local"}});
        if let Some(package) = &self.package {
            read["target"]["package_name"] = json!(package)
        }
        self.propose(read)
    }
    fn resolve(&self, result: &Value) -> Option<Value> {
        let step = self.steps.get(self.done)?;
        let nodes = result["nodes"].as_array()?;
        let observation = result["observationId"].as_str().filter(|s| !s.is_empty())?;
        let target =
            json!({"kind":"phone","device_id":"local","package_name":self.package.as_deref()?});
        let mut args = json!({"target":target,"observation_id":observation});
        let node = match step {
            Step::Open(_) => return None,
            Step::Click(label) => {
                let node = unique(
                    nodes
                        .iter()
                        .filter(|n| visible(n) && named(n, label) && n["clickNodeId"].is_u64()),
                )?;
                let owner = node["clickNodeId"].as_u64()?;
                let parent = unique(nodes.iter().filter(|n| visible(n) && n["nodeId"] == owner))?;
                if parent["clickNodeId"] != owner
                    || nodes.iter().filter(|n| n["clickNodeId"] == owner).any(|n| {
                        ["description", "text", "fieldLabel"]
                            .iter()
                            .any(|k| n[*k].as_str().is_some_and(prohibited))
                    })
                {
                    return None;
                }
                args["action"] = json!("click");
                node
            }
            Step::Type(text) => {
                let Step::Click(label) = self.steps.get(self.done.checked_sub(1)?)? else {
                    return None;
                };
                let field = unique(
                    nodes
                        .iter()
                        .filter(|n| visible(n) && n["editable"] == true && n["focused"] == true),
                )?;
                if !named(field, label) || !(field["showingHint"] == true || field["text"] == "") {
                    return None;
                }
                args["action"] = json!("set_text");
                args["text"] = json!(text);
                field
            }
            Step::Scroll(action) => {
                args["action"] = json!(action);
                unique(nodes.iter().filter(|n| {
                    visible(n)
                        && n["scrollable"] == true
                        && n["editable"] == false
                        && n["scrollNodeId"] == n["nodeId"]
                }))?
            }
        };
        args["node_id"] = node["nodeId"].clone();
        Some(args)
    }

    /// Re-resolve each step inside the most recent complete host result.
    /// A negative ack or uncertain delivery can never enter the retry branch.
    pub(crate) fn after(
        &mut self,
        request: &Value,
        receipt: &Value,
        error: bool,
        view: Readback,
    ) -> Decision {
        let result = &view.state;
        if request != &self.next
            || receipt["kind"] != "phoneObservation"
            || result["deviceId"] != "local"
            || [
                "deviceId",
                "packageName",
                "observationId",
                "code",
                "actionReceiptId",
                "actionPerformed",
                "verified",
                "nativeEffect",
                "effectNodeId",
            ]
            .iter()
            .any(|key| receipt["result"][*key] != result[*key])
            || result["actionOutcomeUnknown"] == true
            || result["observationPending"] == true
        {
            return self.report();
        }
        let action = request["action"].as_str().unwrap_or_default();
        if error || !result["code"].is_null() {
            if receipt["sideEffect"] == "not_started"
                && result["actionPerformed"] == false
                && result["retryable"] == true
                && matches!(
                    result["code"].as_str(),
                    Some("stale_observation" | "ui_unavailable" | "control_busy")
                )
                && !matches!(action, "open_app" | "list_apps")
            {
                return self.retry_view();
            }
            return self.report();
        }
        if action == "list_apps" {
            let Some(Step::Open(name)) = self.steps.first() else {
                return Decision::Replan;
            };
            let Some(apps) = result["apps"].as_array() else {
                return Decision::Replan;
            };
            let Some(entry) = unique(apps.iter().filter(|app| app["canOpen"] == true)) else {
                return Decision::Replan;
            };
            let Some(package) = entry["packageName"].as_str().filter(|p| !p.is_empty()) else {
                return Decision::Replan;
            };
            if !package.eq_ignore_ascii_case(name)
                && !entry["name"]
                    .as_str()
                    .is_some_and(|s| s.eq_ignore_ascii_case(name))
            {
                return Decision::Replan;
            }
            self.package = Some(package.to_owned());
            return self.propose(json!({"action":"open_app","target":{"kind":"phone","device_id":"local","package_name":package}}));
        }
        let Some(package) = result["packageName"].as_str().filter(|s| !s.is_empty()) else {
            return self.report();
        };
        if self.package.as_deref().is_some_and(|p| p != package)
            || result["truncated"] != false
            || result["containsSensitiveFields"] != false
        {
            return self.report();
        }
        self.package = Some(package.to_string());
        if action != "observe" {
            let matched = match (action, result["inputMethod"].as_str()) {
                ("open_app", Some("package_intent")) => true,
                ("click", Some("accessibility_click" | "accessibility_click_ancestor")) => {
                    matches!(
                        result["nativeEffect"].as_str(),
                        Some("target_clicked" | "editor_focused" | "selection_changed")
                    ) && result["effectNodeId"] == request["node_id"]
                }
                ("set_text", Some("accessibility_set_text" | "native_input_connection")) => {
                    result["textMatched"] == true
                }
                ("scroll_forward" | "scroll_backward", Some("accessibility_scroll")) => {
                    result["nativeEffect"] == "target_scrolled"
                        && result["effectNodeId"] == request["node_id"]
                }
                _ => false,
            };
            if !matched
                || result["actionAccepted"] != true
                || result["actionPerformed"] != true
                || result["verified"] != true
                || result["actionOutcomeUnknown"] != false
                || !result["actionReceiptId"].is_string()
                || result["observationId"].as_str().is_none_or(str::is_empty)
                || result["observationId"] == request["observation_id"]
            {
                return self.report();
            }
            self.done += 1;
            self.retry = false;
            if self.done == self.steps.len() {
                return self.report();
            }
        }
        if let Some(next) = self.resolve(result) {
            self.propose(next)
        } else {
            self.retry_view()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn advance(plan: &mut Plan, mut view: Value) -> Decision {
        view["deviceId"] = json!("local");
        let meta = json!({"kind":"phoneObservation","result":view,"sideEffect":"not_started"});
        plan.after(
            &plan.current(),
            &meta,
            false,
            Readback {
                id: "x".into(),
                state: view,
            },
        )
    }

    #[test]
    fn phone_steps_accept_literal_navigation_and_never_parse_instructions_from_the_screen() {
        assert_eq!(
            parse("打开时钟，然后点击闹钟；向下滚动"),
            Some(vec![
                Step::Open("时钟".into()),
                Step::Click("闹钟".into()),
                Step::Scroll("scroll_forward")
            ])
        );
        assert_eq!(
            parse("Tap “Customer” then type “West Lane”; scroll down"),
            Some(vec![
                Step::Click("Customer".into()),
                Step::Type("West Lane".into()),
                Step::Scroll("scroll_forward")
            ])
        );
        for words in [
            "点击客户",
            "点击发送；点击确认",
            "点击支付；向下滚动",
            "先不要点击客户；输入杭州",
            "点击客户；输入“杭州；点击删除”",
            "点击编辑；输入a；打开邮件",
            "点击客户；输入a；输入b",
            "点击客户；点击客户",
            "输入杭州；向下滚动",
            "如果可以点击客户；输入杭州",
            "tap Allow; scroll down",
        ] {
            assert!(Plan::new(words).is_none(), "{words}");
        }
    }

    #[test]
    fn phone_steps_bind_one_launcher_one_package_and_reject_mismatched_effects() {
        let mut plan = Plan::new("Open Clock; tap Alarms; scroll down").unwrap();
        assert_eq!(plan.current()["action"], "list_apps");
        let apps = json!({"apps":[{"name":"Clock","packageName":"demo.clock","canOpen":true}]});
        assert!(matches!(advance(&mut plan,apps),Decision::Propose(v) if v["action"]=="open_app"));
        let page = json!({"packageName":"demo.clock","observationId":"visible","actionPerformed":true,"actionAccepted":true,
            "actionOutcomeUnknown":false,"verified":true,"actionReceiptId":"r","inputMethod":"package_intent","containsSensitiveFields":false,"truncated":false,
            "nodes":[{"nodeId":15,"enabled":true,"clickNodeId":15,"visibleBounds":[0,0,15,25],"text":"Alarms"}]});
        assert!(
            matches!(advance(&mut plan,page.clone()),Decision::Propose(v) if v["node_id"]==15 && v["target"]["package_name"]=="demo.clock")
        );
        let mut mismatch = page;
        mismatch["observationId"] = json!("after");
        mismatch["inputMethod"] = json!("accessibility_click");
        mismatch["nativeEffect"] = json!("target_clicked");
        mismatch["effectNodeId"] = json!(18);
        assert!(matches!(advance(&mut plan, mismatch), Decision::Report(_)));
        assert_eq!(plan.done, 1);
    }

    #[test]
    fn phone_steps_recover_once_then_replan_without_selecting_duplicates_or_overwriting() {
        let mut plan = Plan::new("点击客户；输入杭州").unwrap();
        let row = json!({"nodeId":9,"clickNodeId":9,"enabled":true,"visibleBounds":[12,20,123,65],"text":"客户"});
        let page = json!({"packageName":"app","observationId":"frame","truncated":false,"containsSensitiveFields":false,"nodes":[row,row]});
        assert!(
            matches!(advance(&mut plan,page.clone()),Decision::Propose(v) if v["action"]=="observe"&&v["target"]["package_name"]=="app")
        );
        assert!(matches!(advance(&mut plan, page), Decision::Replan));
        let mut label = row.clone();
        label["description"] = json!("发送");
        assert!(plan
            .resolve(&json!({"observationId":"f","nodes":[label]}))
            .is_none());
        plan.done = 1;
        let mut view = json!({"observationId":"f","nodes":[row]});
        view["nodes"][0]["focused"] = json!(true);
        view["nodes"][0]["editable"] = json!(true);
        view["nodes"][0]["editorHint"] = json!("客户");
        assert!(plan.resolve(&view).is_none());
        view["nodes"][0]["showingHint"] = json!(true);
        assert_eq!(plan.resolve(&view).unwrap()["text"], "杭州");
        view["nodes"][0]["focused"] = json!(false);
        assert!(plan.resolve(&view).is_none());
    }
}
