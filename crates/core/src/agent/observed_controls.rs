//! Short references for the next model step after a single, successful
//! computer_use observation. No lookups by label, coordinates or active app.
//! Only the verified dispatch batch can expand a reference for execution.

use crate::llm::{CompletionRequest, Message, ToolCallRequest, ToolDefinition};
use crate::tools::unified_control::TOOL_NAME;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub(super) struct ObservedControls {
    pub(super) revision: u64,
    pub(super) named: bool,
    target: Value,
    page_url: Option<String>,
    observation: String,
    field: &'static str,
    pub(super) units: super::fast_window_action::PointUnits,
    image_control: Option<String>,
    references: BTreeMap<String, Value>,
    phone_points: BTreeMap<String, [u64; 2]>,
}

/// A temporary provider declaration belongs to the exact message revision
/// that supplied its references. Context recovery may discard that message.
pub(super) struct ControlOffer {
    bindings: ObservedControls,
    original: ToolDefinition,
}

impl ControlOffer {
    pub(super) fn restore(self, tools: &mut [ToolDefinition]) -> ObservedControls {
        if let Some(tool) = tools.iter_mut().find(|tool| tool.name == TOOL_NAME) {
            *tool = self.original;
        }
        self.bindings
    }

    pub(super) fn reconcile(
        active: &mut Option<Self>,
        request: &mut CompletionRequest,
        definitions: &mut [ToolDefinition],
    ) {
        let Some(offer) = active.as_ref() else { return };
        let offered = request.tools.as_mut().and_then(|tools| {
            tools.iter_mut().find(|tool| {
                tool.name == TOOL_NAME && tool.parameters["properties"].get("control").is_some()
            })
        });
        if offered.is_some() && offer.bindings.present_in(&request.messages) {
            return;
        }
        if let Some(tool) = offered {
            tool.clone_from(&offer.original);
        }
        if let Some(offer) = active.take() {
            offer.restore(definitions);
        }
    }
}

/// Parse the original response before protocol normalization so duplicate
/// fields, mixed targets and incomplete arguments cannot be repaired into input.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Choice {
    action: String,
    control: String,
    target: Option<RepeatedTarget>,
    observation_id: Option<String>,
    url: Option<String>,
    text: Option<String>,
    highlight_style: Option<String>,
    guide_label: Option<String>,
    tap_count: Option<u8>,
}

// Some local chat templates repeat the tab or full surface even with a short
// control. Check every identifier, including duplicate or unknown fields.
#[derive(Deserialize, serde::Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum RepeatedTarget {
    Browser {
        #[serde(skip_serializing_if = "Option::is_none")]
        session_id: Option<String>,
        tab_id: String,
    },
    Window {
        window_id: u64,
    },
    Phone {
        device_id: String,
        package_name: String,
    },
}

pub(super) struct BoundChoice {
    id: String,
    args: String,
}

impl BoundChoice {
    pub(super) fn apply(self, calls: &mut [ToolCallRequest]) {
        if let [call] = calls {
            if call.name == TOOL_NAME && call.id == self.id {
                call.arguments = self.args;
            }
        }
    }
}

fn identity(value: &Value) -> Option<&str> {
    value.as_str().filter(|v| !v.trim().is_empty())
}

/// For a text-only step, put the name next to its short reference. Preserve
/// the real DOM ref, link destination, form values, state and every inactive
/// item. Native vision and explicit image requests keep full geometry.
fn text_browser_view(mut root: Value) -> Option<String> {
    #[derive(serde::Serialize)]
    struct Element {
        #[serde(skip_serializing_if = "Option::is_none")]
        name: Option<Value>,
        #[serde(skip_serializing_if = "Option::is_none")]
        control: Option<Value>,
        #[serde(flatten)]
        other: serde_json::Map<String, Value>,
    }
    #[derive(serde::Serialize)]
    struct Page {
        elements: Vec<Element>,
        #[serde(flatten)]
        other: Value,
    }
    let Value::Array(nodes) = root.as_object_mut()?.remove("elements")? else {
        return None;
    };
    let mut elements = Vec::with_capacity(nodes.len());
    for node in nodes {
        let Value::Object(mut item) = node else {
            return None;
        };
        let name = item.remove("name");
        let control = item.remove("control");
        if control.is_some() && name.as_ref().and_then(identity).is_some() {
            item.remove("bounds");
            for key in ["inputType", "tag", "href"] {
                if item
                    .get(key)
                    .is_some_and(|v| v.is_null() || (key != "href" && item.get("role") == Some(v)))
                {
                    item.remove(key);
                }
            }
            for key in ["enabled", "visible"] {
                if item.get(key) == Some(&Value::Bool(true)) {
                    item.remove(key);
                }
            }
        }
        elements.push(Element {
            name,
            control,
            other: item,
        });
    }
    serde_json::to_string(&Page {
        elements,
        other: root,
    })
    .ok()
}

impl ObservedControls {
    pub(super) fn available(backend: &str, tools: &[ToolDefinition]) -> bool {
        let (kind, field) = match backend {
            "browser_session" => ("browser", "target_ref"),
            "computer_observe" | "computer_control" => ("window", "element_id"),
            "phone_control" => ("phone", "node_id"),
            _ => return false,
        };
        let Some(tool) = tools.iter().find(|tool| tool.name == TOOL_NAME) else {
            return false;
        };
        let fields = &tool.parameters["properties"];
        fields.get(field).is_some()
            && fields.get("observation_id").is_some()
            && tool.parameters["oneOf"].as_array().is_some_and(|variants| {
                variants.iter().any(|variant| {
                    let properties = &variant["properties"];
                    properties["target"]["properties"]["kind"]["const"] == kind
                        && properties["action"]["enum"]
                            .as_array()
                            .is_some_and(|actions| {
                                actions.iter().any(|v| {
                                    matches!(
                                        v.as_str(),
                                        Some(
                                            "click"
                                                | "highlight"
                                                | "type"
                                                | "set_value"
                                                | "set_text"
                                        )
                                    )
                                })
                            })
                })
            })
    }

    /// Auto can rely on control names for ordinary interactions. A request for
    /// pixels, a raw capture, or a deliberate visual inspection keeps the
    /// configured route. Never decide this from arbitrary text on a page.
    pub(super) fn permits_text(call: &ToolCallRequest) -> bool {
        let Ok(args) = serde_json::from_str::<Value>(&call.arguments) else {
            return false;
        };
        let action = args["action"].as_str().unwrap_or_default().trim();
        !action.eq_ignore_ascii_case("screenshot")
            && !action.eq_ignore_ascii_case("capture_desktop")
            && [
                "capture_mode",
                "captureMode",
                "detail_region",
                "detailRegion",
                "menu_image",
                "menuImage",
            ]
            .iter()
            .all(|key| args[*key].is_null())
            && ["include_visual_analysis", "includeVisualAnalysis"]
                .iter()
                .all(|key| {
                    let value = &args[*key];
                    value.is_null()
                        || value == false
                        || value
                            .as_str()
                            .is_some_and(|s| s.trim().eq_ignore_ascii_case("false"))
                })
    }

    /// The model channel can have a smaller, re-ordered list of visible items.
    /// Accept IDs only when the host receipt independently agrees on the entire
    /// surface. The prefix, page text, labels and values stay untrusted data.
    pub(super) fn inspect(
        backend: &str,
        content: &mut String,
        receipt: &Value,
        offer_short_ids: bool,
        text_only: bool,
    ) -> Option<Self> {
        let (source, list, key, field, prefix) = match backend {
            "browser_session" if receipt["artifacts"]["kind"] == "browserObservation" => {
                (&receipt["data"], "elements", "ref", "target_ref", "B")
            }
            "computer_observe" | "computer_control"
                if receipt["data"]["screenContentPersistence"] == "removed" =>
            {
                (&receipt["data"], "elements", "id", "element_id", "W")
            }
            "phone_control" if receipt["kind"] == "phoneObservation" => {
                (&receipt["result"], "nodes", "nodeId", "node_id", "P")
            }
            _ => return None,
        };
        let observation = identity(&source["observationId"])?;
        let start = if content.trim_start().starts_with('{') {
            content.len() - content.trim_start().len()
        } else {
            content.find("\n{")? + 1
        };
        let mut json = serde_json::Deserializer::from_str(&content[start..]).into_iter::<Value>();
        let mut view = json.next()?.ok()?;
        // The phone always records effectMayHaveOccurred for dispatched
        // input, including verified launches and text readbacks. Rebind only
        // a corroborated fresh result, never an uncertain acknowledgement.
        let verified_phone_result = field == "node_id"
            && [source, &view].into_iter().all(|result| {
                result["verified"] == true
                    && result["actionAccepted"] == true
                    && result["actionPerformed"] == true
                    && result["actionOutcomeUnknown"] == false
                    && result["code"].is_null()
                    && result["observationPending"] != true
            });
        if view["observationId"] != observation
            || view["actionOutcomeUnknown"] == true
            || view["observationPending"] == true
            || (view["effectMayHaveOccurred"] == true && !verified_phone_result)
            || source["deliveryStatus"] == "uncertain"
        {
            return None;
        }
        let target = match field {
            "target_ref"
                if source["sessionId"] == view["sessionId"] && source["tabId"] == view["tabId"] =>
            {
                json!({"kind":"browser", "session_id":identity(&source["sessionId"])?, "tab_id":identity(&source["tabId"])?})
            }
            "element_id"
                if view["singleUseForControl"] == true
                    && view["window"]["id"] == source["windowId"] =>
            {
                json!({"kind":"window", "window_id":source["windowId"].as_u64()?})
            }
            "node_id"
                if source["deviceId"] == view["deviceId"]
                    && source["packageName"] == view["packageName"] =>
            {
                json!({"kind":"phone", "device_id":identity(&source["deviceId"])?, "package_name":identity(&source["packageName"])?})
            }
            _ => return None,
        };
        // Distinct generations across tabs, conversations and restarts. The
        // short name is a reference, never an approval or an access token.
        let nonce = offer_short_ids.then(|| uuid::Uuid::new_v4().simple().to_string());
        let mut references = BTreeMap::new();
        let mut phone_points = BTreeMap::new();
        let phone_grid = (field == "node_id"
            && identity(&source["frameId"]).is_some()
            && source["frameId"] == view["frameId"]
            && source["image"] == view["image"])
            .then(|| {
                source["image"]["width"]
                    .as_u64()
                    .zip(source["image"]["height"].as_u64())
            })
            .flatten();
        let mut named = false;
        for (i, item) in view[list].as_array_mut()?.iter_mut().enumerate() {
            if item["disabled"] == true
                || item["enabled"] == false
                || item["visible"] == false
                || item["inputType"]
                    .as_str()
                    .is_some_and(|kind| kind.eq_ignore_ascii_case("password"))
                || item["offscreen"] == true
                || item["sensitive"] == true
                || item["password"] == true
                || item.get("control").is_some()
            {
                continue;
            }
            let id = &item[key];
            let valid = if field == "node_id" {
                id.is_u64()
            } else {
                identity(id).is_some()
            };
            if !valid {
                continue;
            }
            named |= ["name", "text", "contentDescription", "description", "label"]
                .iter()
                .any(|key| item.get(*key).and_then(identity).is_some());
            let Some(nonce) = nonce.as_ref() else {
                if named {
                    break;
                }
                continue;
            };
            let alias = format!("{prefix}{}-{}", &nonce[..8], i + 1);
            if let Some((width, height)) = phone_grid {
                // Never synthesize a point from display bounds, a guessed
                // ancestor, an old frame or a provider-supplied coordinate.
                if item["clickNodeId"] == *id {
                    if let Ok([x, y]) = serde_json::from_value::<[u64; 2]>(item["tapPoint"].clone())
                    {
                        if x < width && y < height {
                            phone_points.insert(alias.clone(), [x, y]);
                        }
                    }
                }
            }
            references.insert(alias.clone(), id.clone());
            item["control"] = Value::String(alias);
        }
        let page_url = (field == "target_ref" && source["url"] == view["url"])
            .then(|| identity(&source["url"]).map(str::to_owned))
            .flatten();
        // A pixel-only native observation has no UIA names. Give the frame
        // its own one-step alias, subject to the exact same receipt and
        // message-revision checks as an element. Never infer a target.
        let mut image_control = nonce
            .filter(|_| {
                field == "element_id"
                    && !text_only
                    && view["semanticStatus"] == "disabled"
                    && view["imageSize"]["width"].as_u64().is_some_and(|n| n > 0)
                    && view["imageSize"]["height"].as_u64().is_some_and(|n| n > 0)
            })
            .map(|nonce| format!("W{}", &nonce[..8]));
        if let Some(alias) = &image_control {
            view["imageControl"] = Value::String(alias.clone());
        }
        if !references.is_empty() || image_control.is_some() {
            let end = start + json.byte_offset();
            let projected = if text_only && field == "target_ref" && named {
                text_browser_view(view)?
            } else {
                serde_json::to_string(&view).ok()?
            };
            if content.len() - (end - start) + projected.len()
                <= super::tool_scheduler::MAX_TOOL_RESULT_CONTEXT_CHARS
            {
                content.replace_range(start..end, &projected);
            } else {
                // Keep the original complete controls over aliases on large pages.
                references.clear();
                phone_points.clear();
                image_control = None;
            }
        }
        Some(Self {
            revision: 0,
            named,
            target,
            page_url,
            observation: observation.to_owned(),
            field,
            units: Default::default(),
            image_control,
            references,
            phone_points,
        })
    }

    pub(super) fn present_in(&self, messages: &[Message]) -> bool {
        (self.image_control.is_some() || !self.references.is_empty())
            && messages
                .iter()
                .rev()
                .any(|msg| msg.revision() == self.revision && msg.historical_screen().is_some())
    }

    /// Temporarily project the declaration, preserving all ordinary actions
    /// and the original registry schema for validation, discovery and approval.
    pub(super) fn offer(self, tools: &mut [ToolDefinition]) -> Option<ControlOffer> {
        let tool = tools.iter_mut().find(|d| d.name == TOOL_NAME)?;
        let properties = tool.parameters["properties"].as_object()?;
        if !properties.contains_key(self.field) || !properties.contains_key("observation_id") {
            return None;
        }
        let original = tool.clone();
        if let Some(token) = &self.image_control {
            let (description, parameters) =
                super::fast_window_action::declaration(token, &tool.parameters, self.units)?;
            tool.description = description;
            tool.parameters = parameters;
            return Some(ControlOffer {
                bindings: self,
                original,
            });
        }
        tool.description = r#"Use a visible control from the latest observation. Match the entire name. Example: {"action":"click","control":"<control>"}. Even for links or page changes, click the requested control. Never guess a URL. For other operations use the full target form. Verify results."#.into();
        if self.field == "node_id" {
            tool.description = if properties["action"]["enum"].as_array()?.iter().any(|v| v == "click") {
                "Use a current Android control for click, set_text, scroll_forward or scroll_backward. Add text only with set_text. Tap on a clickable control requires its current screenshot tapPoint. For other actions use the full phone target and observation_id. Verify the new result before continuing."
            } else {
                "For a guide use highlight with the current Android control. Do not send input."
            }.into();
        }
        let actions = tool.parameters["properties"]["action"]["enum"].as_array_mut();
        if let Some(actions) = actions {
            actions.sort_by_key(|action| match action.as_str() {
                Some("click") => 0,
                Some("type" | "set_text" | "set_value") => 1,
                _ => 2,
            });
            if actions.iter().any(|action| action == "highlight") {
                tool.description
                    .push_str(" For guidance use highlight without clicking.");
            }
        }
        tool.parameters["properties"]["control"] = json!({
            "type":"string","description":"Copy the control ID. Use only action and control. Add text only when typing."
        });
        tool.parameters["required"] = json!(["action"]);
        if let Some(variants) = tool.parameters["oneOf"].as_array_mut() {
            variants.push(json!({"type":"object","required":["action","control"],"not":{"required":["target"]}}));
        }
        Some(ControlOffer {
            bindings: self,
            original,
        })
    }

    pub(super) fn resolve(&self, calls: &[ToolCallRequest]) -> Option<BoundChoice> {
        let [call] = calls else { return None };
        if call.name != TOOL_NAME
            || call.arguments.len() > crate::tools::MAX_TOOL_CALL_ARGUMENT_BYTES
        {
            return None;
        }
        if let Some(token) = &self.image_control {
            let args = super::fast_window_action::bind(
                &call.arguments,
                token,
                &self.target,
                &self.observation,
                self.units,
            )?;
            return (args.len() <= crate::tools::MAX_TOOL_CALL_ARGUMENT_BYTES).then(|| {
                BoundChoice {
                    id: call.id.clone(),
                    args,
                }
            });
        }
        let choice: Choice = serde_json::from_str(&call.arguments).ok()?;
        if let Some(target) = choice.target {
            let repeated = serde_json::to_value(target).ok()?;
            if !repeated
                .as_object()?
                .iter()
                .all(|(key, value)| self.target.get(key) == Some(value))
            {
                return None;
            }
        }
        // A repeated address is only a consistency check. It never reaches
        // the browser as a navigation command or overrides the selected tab.
        if choice
            .url
            .as_ref()
            .is_some_and(|url| self.page_url.as_ref() != Some(url))
        {
            return None;
        }
        if choice
            .observation_id
            .as_deref()
            .is_some_and(|id| id != self.observation)
        {
            return None;
        }
        let writing = matches!(
            (self.field, choice.action.as_str()),
            ("target_ref" | "element_id", "type")
                | ("element_id", "set_value")
                | ("node_id", "set_text")
        );
        let phone = self.field == "node_id";
        let tap = phone && choice.action == "tap";
        let pointing = choice.action == "click"
            || (choice.action == "highlight" && (!phone || self.target["device_id"] == "local"))
            || (phone
                && matches!(
                    choice.action.as_str(),
                    "tap" | "scroll_forward" | "scroll_backward"
                ));
        if writing != choice.text.is_some()
            || (!writing && !pointing)
            || (phone && choice.guide_label.is_some())
            || choice
                .tap_count
                .is_some_and(|count| !tap || !matches!(count, 1 | 2))
            || (choice.action != "highlight"
                && (choice.highlight_style.is_some() || choice.guide_label.is_some()))
        {
            return None;
        }
        let mut args =
            json!({"action":choice.action,"target":self.target,"observation_id":self.observation});
        if tap {
            let [x, y] = self.phone_points.get(&choice.control)?;
            args["x"] = json!(x);
            args["y"] = json!(y);
            if let Some(count) = choice.tap_count {
                args["tap_count"] = json!(count);
            }
        } else {
            args[self.field] = self.references.get(&choice.control)?.clone();
        }
        if let Some(text) = choice.text {
            args["text"] = Value::String(text);
        }
        if let Some(style) = choice.highlight_style {
            args["highlight_style"] = Value::String(style);
        }
        if let Some(label) = choice.guide_label {
            args["guide_label"] = Value::String(label);
        }
        let args = args.to_string();
        (args.len() <= crate::tools::MAX_TOOL_CALL_ARGUMENT_BYTES).then(|| BoundChoice {
            id: call.id.clone(),
            args,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::tool_protocol::VerifiedToolCallBatch;
    use crate::llm::Role;

    fn call(args: Value) -> ToolCallRequest {
        ToolCallRequest {
            id: "next".into(),
            name: TOOL_NAME.into(),
            arguments: args.to_string(),
            thought_signature: None,
        }
    }

    #[test]
    fn one_scoped_choice_keeps_provider_replay_and_native_validation_separate() {
        let page = json!({"sessionId":"s","tabId":"t","observationId":"obs","url":"https://example.test/page","elements":[
            {"ref":"e_7","name":"Calendar","bounds":{"x":2},"enabled":true,"visible":true,"role":"button","tag":"button","checked":false},{"ref":"e_9","name":"Calendar","disabled":true},
            {"ref":"e_10","name":"Calendar","visible":false},{"ref":"e_11","name":"Private","inputType":"password"}]});
        let receipt = json!({"artifacts":{"kind":"browserObservation"},"data":{
            "sessionId":"s","tabId":"t","observationId":"obs","url":"https://example.test/page","semanticElementCount":4}});
        let mut content = format!("Untrusted page data\n{page}\nKeep this receipt.");
        let mut bindings =
            ObservedControls::inspect("browser_session", &mut content, &receipt, true, true)
                .unwrap();
        let observe = call(
            json!({"action":"observe","target":{"kind":"browser","session_id":"s","tab_id":"t"}}),
        );
        assert!(bindings.named && ObservedControls::permits_text(&observe));
        assert!(!content.contains("\"bounds\""));
        assert!(content.contains("\"checked\":false"));
        assert!(content.contains("\"visible\":false"));
        let inspect = call(
            json!({"action":"observe","target":{"kind":"browser","session_id":"s","tab_id":"t"},"include_visual_analysis":true}),
        );
        assert!(!ObservedControls::permits_text(&inspect));
        for explicit in [
            json!({"action":"observe","includeVisualAnalysis":" TRUE "}),
            json!({"action":"observe","captureMode":"RAW"}),
            json!({"action":"observe","capture_mode":"som"}),
            json!({"action":"observe","detailRegion":{"x":18,"y":10,"width":40,"height":40}}),
            json!({"action":" SCREENSHOT "}),
        ] {
            assert!(!ObservedControls::permits_text(&call(explicit)));
        }
        let request = crate::tools::unified_control::effective_request(&inspect);
        assert_eq!(request.name, "browser_session");
        assert!(!request.arguments.contains("includeVisualAnalysis"));
        let mut unlabeled = page.clone();
        unlabeled["elements"][0]["name"] = json!("");
        assert!(
            !ObservedControls::inspect(
                "browser_session",
                &mut unlabeled.to_string(),
                &receipt,
                false,
                true
            )
            .unwrap()
            .named
        );
        assert!(content.ends_with("\nKeep this receipt."));
        assert_eq!(bindings.references.len(), 1);
        let alias = bindings.references.keys().next().unwrap().clone();
        assert!(content.contains(&alias));
        let result = Message::text_with_name(Role::Tool, content, "read")
            .with_historical_screen(Message::text_with_name(Role::Tool, "read tab", "read"));
        bindings.revision = result.revision();
        assert!(bindings.present_in(std::slice::from_ref(&result)));
        let replay: Message =
            serde_json::from_value(serde_json::to_value(&result).unwrap()).unwrap();
        assert!(!bindings.present_in(&[replay]));
        let request = call(json!({"action":"click","control":alias}));
        let mut batch = VerifiedToolCallBatch::seal(vec![request.clone()], false, true).unwrap();
        let original = batch.clone();
        batch.bind_control(bindings.resolve(std::slice::from_ref(&request)).unwrap());
        assert_eq!(original.as_slice(), std::slice::from_ref(&request));
        let expanded = &batch.as_slice()[0];
        let route = crate::tools::unified_control::effective_request(expanded);
        assert_eq!(route.name, "browser_session");
        assert_eq!(
            serde_json::from_str::<Value>(&route.arguments).unwrap(),
            json!({
                "action":"click","sessionId":"s","tabId":"t","observationId":"obs","targetRef":"e_7"
            })
        );
        assert!(bindings
            .resolve(&[request.clone(), request.clone()])
            .is_none());
        let mut next = page.to_string();
        let newer =
            ObservedControls::inspect("browser_session", &mut next, &receipt, true, false).unwrap();
        assert!(next.contains("\"bounds\""));
        assert!(newer.resolve(&[request]).is_none());
        let mut conflicting = page.clone();
        conflicting["tabId"] = json!("another");
        assert!(ObservedControls::inspect(
            "browser_session",
            &mut conflicting.to_string(),
            &receipt,
            true,
            false
        )
        .is_none());
        assert!(bindings
            .resolve(&[call(json!({
                "action":"click","control":alias,"observation_id":"obs",
                "target":{"kind":"browser","session_id":"s","tab_id":"t"}
            }))])
            .is_some());
        assert!(bindings
            .resolve(&[call(json!({
                "action":"click","control":alias,"url":"https://example.test/page",
                "target":{"kind":"browser","tab_id":"t"}
            }))])
            .is_some());
        for args in [
            json!({"action":"click","control":alias,"url":"https://example.test/other"}),
            json!({"action":"navigate","control":alias,"url":"https://example.test/page"}),
            json!({"action":"click","control":alias,"target":{"kind":"browser","session_id":"s","tab_id":"different"}}),
            json!({"action":"click","control":alias,"observation_id":"old"}),
            json!({"action":"click","control":alias,"target":{"kind":"browser"}}),
            json!({"action":"click","control":alias,"approval_scope":"session"}),
            json!({"action":"click","control":alias,"guide_label":"unexpected"}),
            json!({"action":"click","control":"e_7"}),
            json!({"action":"type","control":alias}),
            json!({"action":"close_session","control":alias}),
        ] {
            assert!(bindings.resolve(&[call(args)]).is_none());
        }
    }

    #[test]
    fn losing_current_evidence_during_context_recovery_restores_the_registry_shape() {
        use crate::tools::{computer_use_tool::ComputerObserveTool, ToolRegistry};
        let mut read_only = ToolRegistry::new();
        read_only.register(Box::new(ComputerObserveTool));
        assert!(!ObservedControls::available(
            "computer_observe",
            &read_only.definitions()
        ));
        let result = Message::text_with_name(Role::Tool, "current controls", "read")
            .with_historical_screen(Message::text_with_name(Role::Tool, "receipt", "read"));
        let controls = ObservedControls {
            revision: result.revision(),
            named: true,
            target: json!({"kind":"browser","tab_id":"t","session_id":"s"}),
            field: "target_ref",
            page_url: None,
            observation: "obs".into(),
            units: Default::default(),
            image_control: None,
            references: BTreeMap::from([("B1".into(), json!("e_1"))]),
            phone_points: BTreeMap::new(),
        };
        let parameters = json!({"type":"object","required":["action","target"],"properties":{"action":{},"target":{},"target_ref":{},"observation_id":{}}});
        let mut defs = vec![ToolDefinition {
            name: TOOL_NAME.into(),
            description: "Full".into(),
            parameters: parameters.clone(),
        }];
        let mut offer = controls.offer(&mut defs);
        let mut request = CompletionRequest {
            tools: Some(defs.clone()),
            messages: vec![result.clone()],
            ..Default::default()
        };
        ControlOffer::reconcile(&mut offer, &mut request, &mut defs);
        assert!(offer.is_some());
        request.messages = vec![result.historical_screen().unwrap().clone()];
        ControlOffer::reconcile(&mut offer, &mut request, &mut defs);
        assert!(offer.is_none());
        assert_eq!(defs[0].parameters, parameters);
        assert_eq!(request.tools.unwrap()[0].parameters, parameters);
    }

    #[test]
    fn fast_computer_use_image_alias_is_numeric_single_and_observation_scoped() {
        let mut content =
            json!({"observationId":"fresh","window":{"id":47},"singleUseForControl":true,
            "imageSize":{"width":960,"height":540},"semanticStatus":"disabled","elements":[]})
            .to_string();
        let receipt = json!({"data":{"screenContentPersistence":"removed","windowId":47,"observationId":"fresh"}});
        let bindings =
            ObservedControls::inspect("computer_observe", &mut content, &receipt, true, false)
                .unwrap();
        let alias = serde_json::from_str::<Value>(&content).unwrap()["imageControl"].clone();
        let click = json!({"action":"click","control":alias,"x":773,"y":411});
        let choice = bindings.resolve(&[call(click.clone())]).unwrap();
        let args: Value = serde_json::from_str(&choice.args).unwrap();
        assert_eq!(args["target"], json!({"kind":"window","window_id":47}));
        assert_eq!(args["observation_id"], "fresh");
        assert_eq!(args["coordinate_space"], "captured_image_pixels");
        assert_eq!(args["x"], 773);
        assert_eq!(args["y"], 411);
        assert!(bindings
            .resolve(&[call(click.clone()), call(click.clone())])
            .is_none());
        for valid in [
            json!({"action":"drag","control":alias,"x":45,"y":75,"to_x":80,"to_y":100}),
            json!({"action":"scroll","control":alias,"x":45,"y":75,"scroll_y":3}),
            json!({"action":"type","control":alias,"text":"draft"}),
            json!({"action":"press","control":alias,"key_sequence":"ctrl+a"}),
            json!({"action":"observe","control":alias,"include_elements":true}),
        ] {
            let bound = bindings.resolve(&[call(valid)]).unwrap();
            let expanded: Value = serde_json::from_str(&bound.args).unwrap();
            assert_eq!(expanded["observation_id"], "fresh");
            assert_eq!(expanded["target"]["window_id"], 47);
        }
        assert!(bindings
            .resolve(&[call(
                json!({"action":"scroll","control":alias,"x":12,"y":15,"scroll_y":150})
            )])
            .is_none());
        for (field, value) in [
            ("control", json!("old")),
            ("x", json!(-1)),
            ("y", json!("411")),
            ("action", json!("type")),
            ("observation_id", json!("stale")),
            ("target", json!({"kind":"window","window_id":48})),
            ("point", json!("773,411")),
        ] {
            let mut invalid = click.clone();
            invalid[field] = value;
            assert!(bindings.resolve(&[call(invalid)]).is_none(), "{field}");
        }
    }

    #[test]
    fn phone_control_handles_bind_to_one_current_frame_and_reject_mixed_input() {
        let view = json!({"observationId":"fresh","deviceId":"local","packageName":"app.test",
            "frameId":"shot","image":{"width":320,"height":640},
            "nodes":[{"nodeId":3,"clickNodeId":3,"scrollNodeId":3,"tapPoint":[80,91]},
                     {"nodeId":4,"clickNodeId":3,"tapPoint":[12,99]}]});
        let receipt = json!({"kind":"phoneObservation","result":{
            "observationId":"fresh","deviceId":"local","packageName":"app.test",
            "frameId":"shot","image":{"width":320,"height":640}}});
        let inspect = |view: &Value, receipt: &Value| {
            ObservedControls::inspect("phone_control", &mut view.to_string(), receipt, true, false)
        };
        let controls = inspect(&view, &receipt).unwrap();
        let mut keys = controls.references.keys();
        let button = keys.next().unwrap();
        let label = keys.next().unwrap();
        for action in [
            "click",
            "scroll_forward",
            "scroll_backward",
            "highlight",
            "tap",
        ] {
            let bound = controls
                .resolve(&[call(json!({"control":button,"action":action}))])
                .unwrap();
            let args: Value = serde_json::from_str(&bound.args).unwrap();
            assert_eq!(args["target"]["package_name"], "app.test");
            assert_eq!(args["observation_id"], "fresh");
            if action == "tap" {
                assert_eq!(args["x"], 80);
                assert_eq!(args["y"], 91);
                assert!(args.get("node_id").is_none());
            } else {
                assert_eq!(args["node_id"], 3);
            }
        }
        for invalid in [
            json!({"action":"tap","control":label}),
            json!({"action":"tap","control":button,"x":9,"y":9}),
            json!({"action":"tap","control":button,"observation_id":"old"}),
            json!({"action":"tap","control":button,"tap_count":3}),
            json!({"action":"scroll_forward","control":button,"tap_count":1}),
            json!({"action":"highlight","control":button,"guide_label":"unsupported"}),
        ] {
            assert!(controls.resolve(&[call(invalid)]).is_none());
        }
        let mut action = view.clone();
        for (key, value) in [
            ("actionAccepted", true),
            ("actionPerformed", true),
            ("verified", true),
            ("actionOutcomeUnknown", false),
            ("effectMayHaveOccurred", true),
        ] {
            action[key] = json!(value);
        }
        assert!(inspect(&action, &receipt).is_none());
        let verified = json!({"kind":"phoneObservation","result":action});
        assert!(inspect(&action, &verified).is_some());
        action["actionOutcomeUnknown"] = json!(true);
        assert!(inspect(&action, &verified).is_none());
    }

    #[test]
    fn native_and_phone_bindings_pin_the_observed_window_or_package() {
        for (backend,mut content,receipt,action,target,field,expected) in [
            ("computer_observe",json!({"observationId":"win","window":{"id":47},"singleUseForControl":true,"elements":[{"id":"item"}]}).to_string(),
            json!({"data":{"screenContentPersistence":"removed","windowId":47,"observationId":"win"}}),"set_value",
            json!({"kind":"window","window_id":47}),"element_id",json!("item")),
            ("phone_control",json!({"observationId":"mobile","deviceId":"paired","packageName":"example.notes","nodes":[{"nodeId":4}]}).to_string(),
            json!({"kind":"phoneObservation","result":{"observationId":"mobile","deviceId":"paired","packageName":"example.notes"}}),"set_text",
            json!({"kind":"phone","device_id":"paired","package_name":"example.notes"}),"node_id",json!(4)),
        ] {
            let bindings=ObservedControls::inspect(backend,&mut content,&receipt,true,false).unwrap();
            let alias=bindings.references.keys().next().unwrap();
            let choice=bindings.resolve(&[call(json!({"action":action,"control":alias,"text":"你好"}))]).unwrap();
            let args=serde_json::from_str::<Value>(&choice.args).unwrap();
            assert_eq!(args["target"],target);
            assert_eq!(args[field],expected);
            assert_eq!(args["observation_id"],bindings.observation);
            assert_eq!(args["text"],"你好");
        }
    }
}
