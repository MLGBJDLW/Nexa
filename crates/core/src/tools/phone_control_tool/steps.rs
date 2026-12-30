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
    Find(String),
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
    handoff: bool,
    search_scrolls: u8,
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
        // The existing chain parser covers literal taps/edits. Other
        // requests can still start from a verified launcher result, then
        // leave all remaining work to the model with the current view.
        let launch = super::launcher::request(words);
        let (steps, handoff) = if let Some(mut steps) = parse(words) {
            if let Some(Step::Open(name)) = steps.first_mut() {
                let app = launch.filter(|app| app.open)?;
                if !app.has_tail {
                    return None;
                }
                *name = app.name;
            }
            (steps, false)
        } else {
            let app = launch?;
            // A launcher label can itself contain a word such as "Pay".
            // Never use the shortcut to act on a compound payment request.
            if app.has_tail && sensitive_words(words) {
                return None;
            }
            let step = if app.open {
                Step::Open(app.name)
            } else {
                Step::Find(app.name)
            };
            (vec![step], app.has_tail)
        };
        let next = match steps.first()? {
            Step::Open(name) | Step::Find(name) => {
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
            handoff,
            search_scrolls: 0,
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

    // A named click can be below the fold on a phone. Move only within a
    // single native list whose visible rows agree on their scroll owner.
    // Nested Android containers often describe the same viewport twice.
    fn seek_label(&self, result: &Value) -> Option<Value> {
        let Step::Click(label) = self.steps.get(self.done)? else {
            return None;
        };
        if self.search_scrolls >= 2
            || self.done != 1
            || !matches!(self.steps.first(), Some(Step::Open(_)))
            || result["containsSensitiveFields"] != false
            || result["truncated"] != false
            || result["nativeTextInput"] == true
            || result["packageName"].as_str()? != self.package.as_deref()?
        {
            return None;
        }
        let nodes = result["nodes"].as_array()?;
        if nodes
            .iter()
            .any(|n| named(n, label) || (n["editable"] == true && n["focused"] == true))
        {
            return None;
        }
        let mut owners = nodes
            .iter()
            .filter(|n| {
                visible(n)
                    && n["clickNodeId"].is_u64()
                    && ["text", "description"]
                        .iter()
                        .any(|k| n[*k].as_str().is_some_and(|s| !s.is_empty()))
            })
            .filter_map(|n| {
                n["scrollForwardNodeId"]
                    .as_u64()
                    .or_else(|| n["scrollNodeId"].as_u64())
            });
        let owner = owners.next()?;
        if owners.any(|id| id != owner) {
            return None;
        }
        let pane = unique(nodes.iter().filter(|n| n["nodeId"] == owner && visible(n)))?;
        if pane["canScrollForward"] != true
            || pane["scrollNodeId"] != owner
            || pane["scrollable"] != true
            || !matches!(
                pane["class"].as_str(),
                Some(
                    "android.widget.ListView"
                        | "android.widget.ScrollView"
                        | "androidx.recyclerview.widget.RecyclerView"
                )
            )
            || nodes.iter().any(|n| {
                visible(n) && n["scrollable"] == true && n["visibleBounds"] != pane["visibleBounds"]
            })
        {
            return None;
        }
        let observation = result["observationId"]
            .as_str()
            .filter(|id| !id.is_empty())?;
        Some(
            json!({"action":"scroll_forward","node_id":owner,"observation_id":observation,
            "target":{"kind":"phone","device_id":"local","package_name":self.package.as_deref()?}}),
        )
    }
    fn resolve(&self, result: &Value) -> Option<Value> {
        let step = self.steps.get(self.done)?;
        let nodes = result["nodes"].as_array()?;
        let observation = result["observationId"].as_str().filter(|s| !s.is_empty())?;
        let target =
            json!({"kind":"phone","device_id":"local","package_name":self.package.as_deref()?});
        let mut args = json!({"target":target,"observation_id":observation});
        let node = match step {
            Step::Open(_) | Step::Find(_) => return None,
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
                "scrollForwardMoved",
            ]
            .iter()
            .any(|key| receipt["result"][*key] != result[*key])
        {
            return self.report();
        }
        if result["code"] == "control_disconnected" {
            return Decision::Report(if self.english {
                "Phone control disconnected. Re-enable Nexa in Accessibility, then inspect the current app before continuing. Do not repeat an unconfirmed action."
            } else {
                "手机控制已断开。请在无障碍设置中重新开启 Nexa，先核对当前应用再继续，不要重发未确认的操作。"
            }.into());
        }
        if result["actionOutcomeUnknown"] == true || result["observationPending"] == true {
            return self.report();
        }
        let action = request["action"].as_str().unwrap_or_default();
        if error || !result["code"].is_null() {
            if result["actionPerformed"] == false {
                let reason = match result["code"].as_str() {
                    Some("accessibility_disabled") => Some(("Enable Phone control access in Phone settings and try again.", "请在手机设置中开启「手机控制权限」，再试一次。")),
                    Some("accessibility_disconnected") => Some(("Phone control is enabled but disconnected. Turn Nexa off and on in Accessibility, then try again.", "手机控制已启用但连接已断开。请在无障碍设置中重新开启 Nexa，再试一次。")),
                    Some("task_notifications_disabled") => Some(("Enable Task notifications in Phone settings to keep Stop available.", "请在手机设置中开启「任务通知」，以便随时停止操作。")),
                    Some("screen_locked_or_asleep") => Some(("Wake and unlock this phone, then try again.", "请唤醒并解锁手机后再试。")),
                    _ => None,
                };
                if let Some((en, zh)) = reason {
                    return Decision::Report(if self.english { en.into() } else { zh.into() });
                }
            }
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
            if let [Step::Find(_)] = self.steps.as_slice() {
                if self.handoff {
                    return Decision::Replan;
                }
                let Some(total) = result["totalMatches"].as_u64() else {
                    return Decision::Replan;
                };
                return Decision::Report(if self.english {
                    format!(
                        "Found {total} matching launcher entries on this phone. No app was opened."
                    )
                } else {
                    format!("在本机找到 {total} 个匹配的应用入口，未打开应用。")
                });
            }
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
            let requested = super::launcher_key(name);
            if !["packageName", "name", "matchedName"].iter().any(|key| {
                entry[*key]
                    .as_str()
                    .is_some_and(|s| super::launcher_key(s) == requested)
            }) {
                return Decision::Replan;
            }
            self.package = Some(package.to_owned());
            return self.propose(json!({"action":"open_app","target":{"kind":"phone","device_id":"local","package_name":package}}));
        }
        let Some(package) = result["packageName"].as_str().filter(|s| !s.is_empty()) else {
            return self.report();
        };
        if self.package.as_deref().is_some_and(|p| p != package) {
            return self.report();
        }
        let incomplete = result["truncated"] != false || result["containsSensitiveFields"] != false;
        if incomplete && action != "open_app" {
            // Keep recovery available without using a partial tree to
            // select a supposedly unique target.
            return if action == "observe" {
                Decision::Replan
            } else {
                self.report()
            };
        }
        self.package = Some(package.to_string());
        if action != "observe" {
            let matched = match (action, result["inputMethod"].as_str()) {
                ("open_app", Some("package_intent")) => true,
                ("open_app", Some("already_foreground")) => true,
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
            let dispatched = result["inputMethod"] != "already_foreground";
            if !matched
                || result["actionAccepted"] != dispatched
                || result["actionPerformed"] != dispatched
                || result["verified"] != true
                || result["actionOutcomeUnknown"] != false
                || !result["actionReceiptId"].is_string()
                || result["observationId"].as_str().is_none_or(str::is_empty)
                || result["observationId"] == request["observation_id"]
            {
                return self.report();
            }
            let seeking = action == "scroll_forward"
                && matches!(self.steps.get(self.done), Some(Step::Click(_)));
            if seeking {
                // A scroll notification can be sent at the end of a list.
                // Require motion from the exact pane, independent of the
                // notification itself, before searching another viewport.
                if result["screenChanged"] != true || result["scrollForwardMoved"] != true {
                    return self.report();
                }
            } else {
                self.done += 1;
                self.retry = false;
            }
            if self.handoff || (incomplete && self.done < self.steps.len()) {
                return Decision::Replan;
            }
            if self.done == self.steps.len() {
                if action == "open_app" && self.steps.len() == 1 {
                    return Decision::Report(
                        match (self.english, dispatched) {
                            (true, true) => "The requested app is open.",
                            (true, false) => {
                                "The app is already in front. I kept the current page."
                            }
                            (false, true) => "已打开指定应用。",
                            (false, false) => "应用已在前台，保留了当前页面。",
                        }
                        .into(),
                    );
                }
                return self.report();
            }
        }
        if let Some(next) = self.resolve(result) {
            self.propose(next)
        } else if self.retry {
            if let Some(next) = self.seek_label(result) {
                self.search_scrolls += 1;
                self.propose(next)
            } else {
                Decision::Replan
            }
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
    fn phone_steps_seek_missing_named_row_in_one_verified_native_list() {
        let mut plan = Plan::new("Open Settings, then tap Battery").unwrap();
        assert!(matches!(
            advance(
                &mut plan,
                json!({"apps":[{"name":"Settings","packageName":"demo.settings","canOpen":true}]})
            ),
            Decision::Propose(_)
        ));
        let base = json!({"enabled":true,"visibleBounds":[0,10,400,800],"scrollable":true,
            "canScrollForward":true,"class":"androidx.recyclerview.widget.RecyclerView","nodeId":3,"scrollNodeId":3});
        let row = json!({"enabled":true,"visibleBounds":[20,70,200,120],"text":"Network",
            "clickNodeId":4,"nodeId":4,"scrollNodeId":6,"scrollForwardNodeId":3});
        let mut view = json!({"packageName":"demo.settings","observationId":"a","truncated":false,
            "containsSensitiveFields":false,"nodes":[base,row],"inputMethod":"already_foreground",
            "verified":true,"actionReceiptId":"open","actionOutcomeUnknown":false,
            "actionAccepted":false,"actionPerformed":false});
        assert!(
            matches!(advance(&mut plan, view.clone()), Decision::Propose(a) if a["action"]=="observe")
        );
        let mut unsafe_view = view.clone();
        unsafe_view["nodes"][0]["canScrollForward"] = json!(false);
        assert!(plan.seek_label(&unsafe_view).is_none());
        for (key, value) in [
            ("nativeTextInput", json!(true)),
            ("truncated", json!(true)),
            ("containsSensitiveFields", json!(true)),
            ("packageName", json!("other")),
        ] {
            let mut blocked = view.clone();
            blocked[key] = value;
            assert!(plan.seek_label(&blocked).is_none());
        }
        view["observationId"] = json!("b");
        assert!(
            matches!(advance(&mut plan, view.clone()), Decision::Propose(args)
            if args["action"] == "scroll_forward" && args["node_id"]==3 && args["observation_id"]=="b")
        );
        view["observationId"] = json!("c");
        view["inputMethod"] = json!("accessibility_scroll");
        view["nativeEffect"] = json!("target_scrolled");
        view["screenChanged"] = json!(true);
        view["scrollForwardMoved"] = json!(true);
        view["effectNodeId"] = json!(3);
        view["actionPerformed"] = json!(true);
        view["actionAccepted"] = json!(true);
        let mut stationary = Plan {
            steps: vec![Step::Open("Settings".into()), Step::Click("Battery".into())],
            done: plan.done,
            package: plan.package.clone(),
            english: true,
            retry: true,
            handoff: false,
            search_scrolls: 1,
            next: plan.current(),
        };
        let mut no_motion = view.clone();
        no_motion["scrollForwardMoved"] = json!(false);
        assert!(matches!(
            advance(&mut stationary, no_motion),
            Decision::Report(_)
        ));
        assert_eq!(stationary.search_scrolls, 1);
        view["nodes"][1]["text"] = json!("Battery");
        assert!(matches!(advance(&mut plan, view), Decision::Propose(args)
            if args["action"]=="click" && args["observation_id"]=="c" && args["node_id"]==4));
        assert_eq!(plan.done, 1);
        assert_eq!(plan.search_scrolls, 1);
    }

    #[test]
    fn phone_steps_keep_full_names_in_the_initial_launcher_query() {
        for name in [
            "微信输入法",
            "百度搜索",
            "下厨房",
            "百度输入法",
            "图片查看器",
            "时钟点击助手",
        ] {
            let mut plan = Plan::new(&format!("打开{name}")).unwrap();
            assert_eq!(plan.current()["query"], name);
            let apps = json!({"apps":[{"name":"微信","packageName":"short","canOpen":true}]});
            assert!(matches!(advance(&mut plan, apps), Decision::Replan));
        }
    }

    #[test]
    fn phone_steps_disconnect_never_replays_a_search_or_launch() {
        for launched in [false, true] {
            let mut plan = Plan::new("打开时钟").unwrap();
            if launched {
                assert!(matches!(
                    advance(
                        &mut plan,
                        json!({"apps":[{"name":"时钟","packageName":"demo.clock","canOpen":true}]})
                    ),
                    Decision::Propose(_)
                ));
            }
            let receipt = json!({"code":"control_disconnected","actionOutcomeUnknown":launched});
            assert!(
                matches!(advance(&mut plan,receipt),Decision::Report(text) if text.contains("已断开") && text.contains("不要重发"))
            );
        }
    }

    #[test]
    fn phone_steps_report_missing_permissions_instead_of_a_generic_zero_step_result() {
        for (code, text) in [
            ("accessibility_disabled", "手机控制权限"),
            ("accessibility_disconnected", "断开"),
            ("task_notifications_disabled", "任务通知"),
            ("screen_locked_or_asleep", "解锁"),
        ] {
            let mut plan = Plan::new("打开时钟").unwrap();
            let receipt = json!({"code":code,"actionPerformed":false});
            assert!(
                matches!(advance(&mut plan, receipt), Decision::Report(message) if message.contains(text))
            );
        }
    }

    #[test]
    fn phone_steps_single_app_reuses_the_current_page_and_hands_off_unparsed_work() {
        for (words, handoff) in [
            ("请你打开一下时钟", false),
            ("帮我打开时钟，然后看看下次闹钟是几点", true),
        ] {
            let mut plan = Plan::new(words).unwrap();
            assert_eq!(plan.current()["query"], "时钟");
            let apps = json!({"apps":[{"name":"Clock","matchedName":"时钟","packageName":"demo.clock","canOpen":true}]});
            assert!(matches!(advance(&mut plan, apps), Decision::Propose(v)
                if v["action"]=="open_app" && v["target"]["package_name"]=="demo.clock"));
            let page = json!({"packageName":"demo.clock","observationId":"visible",
                "actionPerformed":false,"actionAccepted":false,"actionOutcomeUnknown":false,
                "verified":true,"actionReceiptId":"r","inputMethod":"already_foreground",
                "containsSensitiveFields":false,"truncated":false,"nodes":[]});
            let next = advance(&mut plan, page);
            assert!(match next {
                Decision::Report(text) => !handoff && text.contains("当前页面"),
                Decision::Replan => handoff,
                _ => false,
            });
        }
        let mut find = Plan::new("查找应用 微信").unwrap();
        assert_eq!(find.current()["query"], "微信");
        assert!(matches!(
            advance(
                &mut find,
                json!({"apps":[{"name":"微信","packageName":"app","canOpen":true}]})
            ),
            Decision::Replan
        ));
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
