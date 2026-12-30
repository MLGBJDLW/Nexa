//! Three adjacent readings of one live button. Retain no page text other than
//! the transient label needed to compare with the user's literal instruction.
use super::*;
use crate::tools::unified_control::BROWSER_ALIAS_PREFIX;
use std::collections::HashSet;

#[derive(Debug, PartialEq)]
pub(super) struct Button {
    label: String,
    native: String,
    bounds: [f64; 4],
    pressed: bool,
}

#[derive(Debug)]
pub(super) struct Transition {
    initial: String,
    initial_call: String,
    native: String,
}

fn native_ref(row: &Value, index: usize) -> Option<&str> {
    let reference = id(&row["ref"])?;
    let raw = if let Some(full) = row.get("fullRef") {
        // Only the standard host projection removes true enabled/visible
        // flags and substitutes an observation-specific one-use alias.
        let (nonce, suffix) = reference
            .strip_prefix(BROWSER_ALIAS_PREFIX)?
            .strip_prefix('B')?
            .split_once('-')?;
        if nonce.len() != 8
            || !nonce.bytes().all(|b| b.is_ascii_hexdigit())
            || suffix != (index + 1).to_string()
        {
            return None;
        }
        id(full)?
    } else {
        reference
    };
    let number = raw.strip_prefix("e_")?;
    (number.parse::<u64>().ok()? > 0 && number.bytes().all(|b| b.is_ascii_digit())).then_some(raw)
}

// Durable artifacts omit DOM rows. The current Tool message still holds
// the host projection. Bind its exact coverage, geometry and screenshot to
// both host copies before considering any button state.
pub(super) fn read(data: &Value, mirror: &Value, message: &Message) -> Option<Vec<Button>> {
    let coverage = &data["observationCoverage"];
    let frames = &data["frameLimitations"];
    let viewport = &data["viewport"];
    if coverage["query"] != ""
        || coverage["offset"] != 0
        || coverage["hasMore"] != false
        || !coverage["nextOffset"].is_null()
        || frames["unavailableCount"] != 0
        || frames["detailsOmitted"] != false
        || !frames["frames"].as_array()?.is_empty()
        || viewport["elementRefInputAvailable"] != true
        || viewport["privateInputVisible"] != false
        || !viewport["opaqueAreas"].as_array()?.is_empty()
    {
        return None;
    }
    let width = viewport["width"].as_f64()?;
    let height = viewport["height"].as_f64()?;
    let content = message.text_content();
    let page = serde_json::Deserializer::from_str(&content[content.find('{')?..])
        .into_iter::<Value>()
        .next()?
        .ok()?;
    for key in [
        "sessionId",
        "tabId",
        "url",
        "observationId",
        "capturedAtMs",
        "screenshot",
        "observationCoverage",
        "frameLimitations",
        "viewport",
    ] {
        if page[key] != data[key] || page[key] != mirror[key] {
            return None;
        }
    }
    let rows = page["elements"].as_array()?;
    if !(1..=300).contains(&rows.len())
        || coverage["returned"] != rows.len()
        || coverage["totalMatches"] != rows.len()
        || data
            .get("semanticElementCount")
            .is_some_and(|n| n != rows.len())
        || page["actionOutcomeUnknown"] == true
        || page["observationPending"] == true
        || page["effectMayHaveOccurred"] == true
    {
        return None;
    }
    let mut buttons = Vec::new();
    let mut refs = HashSet::new();
    let mut names = HashSet::new();
    let mut duplicates = HashSet::new();
    for (index, row) in rows.iter().enumerate() {
        let native = native_ref(row, index)?;
        if !refs.insert(native) {
            return None;
        }
        let Some(label) = id(&row["name"]) else {
            continue;
        };
        let name = label.trim().to_lowercase();
        if !names.insert(name.clone()) {
            duplicates.insert(name);
        }
        let Some(pressed) = row["pressed"].as_bool() else {
            continue;
        };
        let projected = row.get("fullRef").is_some();
        let available = |key: &str| row[key] == true || (projected && row.get(key).is_none());
        if row["role"] != "button"
            || !available("visible")
            || !available("enabled")
            || !row["href"].is_null()
            || row["inputType"] == "password"
            || [
                "disabled",
                "sensitive",
                "offscreen",
                "password",
                "occluded",
                "obscured",
            ]
            .iter()
            .any(|key| row[*key] == true)
        {
            continue;
        }
        let b = &row["bounds"];
        let (x, y, w, h) = (
            b["x"].as_f64()?,
            b["y"].as_f64()?,
            b["width"].as_f64()?,
            b["height"].as_f64()?,
        );
        if x < 0. || y < 0. || w <= 0. || h <= 0. || x + w > width || y + h > height {
            continue;
        }
        buttons.push(Button {
            label: label.to_owned(),
            native: native.to_owned(),
            bounds: [x, y, w, h],
            pressed,
        });
    }
    buttons.retain(|b| !duplicates.contains(&b.label.trim().to_lowercase()));
    Some(buttons)
}

pub(super) fn transition(
    prior: &View,
    after: &View,
    args: &Value,
    data: &Value,
) -> Option<Transition> {
    let interaction = &data["interaction"];
    let native = id(&args["target_ref"])?;
    if prior.call == after.call
        || interaction["delivery"] != "inputSent"
        || interaction["observationConsumed"] != true
        || interaction["evidence"] != "changed"
        || interaction["condition"] != "notRequested"
        || interaction
            .get("targetRef")
            .is_some_and(|value| value != native)
        || data.get("targetRef").is_some_and(|value| value != native)
        || data.get("actionReceipt").is_some()
    {
        return None;
    }
    let initial = prior.buttons.iter().find(|b| b.native == native)?;
    let sent = after.buttons.iter().find(|b| b.native == native)?;
    (initial.label == sent.label
        && initial.bounds == sent.bounds
        && initial.pressed != sent.pressed)
        .then(|| Transition {
            initial: prior.observation.clone(),
            initial_call: prior.call.clone(),
            native: native.to_owned(),
        })
}

impl View {
    pub(in crate::agent::turn_loop) fn verified_button_reply(
        &self,
        results: &[ToolDispatchSummary],
        messages: &[Message],
        tab: &Tab,
        label: &str,
        words: &str,
    ) -> Option<String> {
        let proof = self.transition.as_ref()?;
        let [result] = results else {
            return None;
        };
        let next = Self::from_receipt(result, messages, tab)?;
        let data = &result.artifacts.as_ref()?["data"];
        if single_button(words)? != label
            || !next.follows(self)
            || next.observation == proof.initial
            || next.call == proof.initial_call
            || next.call == self.call
            || data.get("interaction").is_some()
            || data.get("actionReceipt").is_some()
        {
            return None;
        }
        let button = self.buttons.iter().find(|b| b.native == proof.native)?;
        if !button.label.trim().eq_ignore_ascii_case(label) || !next.buttons.contains(button) {
            return None;
        }
        let chinese = words
            .split_once(['，', ',', '。', '.', '；', ';'])?
            .0
            .contains("浏览器");
        Some(
            match (chinese, button.pressed) {
                (true, true) => "已单击一次。复核时按钮显示为按下状态。",
                (true, false) => "已单击一次。复核时按钮显示为未按下状态。",
                (false, true) => "Clicked once. The button now shows as pressed.",
                (false, false) => "Clicked once. The button now shows as unpressed.",
            }
            .into(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const WORDS: &str = "Use computer_use to observe the current browser tab. Click the Notes button once, verify the result and stop.";

    fn outcome(initial: bool, mutate: impl Fn(usize, &mut Value)) -> Option<String> {
        let tab = ("s".into(), "t".into(), 42);
        let mut review = Review::default();
        for step in 1..=3 {
            let call_id = format!("call-{step}");
            let mut page = json!({
                "sessionId":"s","tabId":"t","url":"https://fixture.invalid/",
                "capturedAtMs":step, "observationId":format!("obs_{step}"),
                "screenshot":{"contentHash":if step==1 {"before"} else {"after"}},
                "observationCoverage":{"query":"","offset":0,"returned":1,"totalMatches":1,"hasMore":false,"nextOffset":null},
                "frameLimitations":{"unavailableCount":0,"detailsOmitted":false,"frames":[]},
                "viewport":{"width":200,"height":150,"elementRefInputAvailable":true,"privateInputVisible":false,"opaqueAreas":[]},
                "elements":[{"ref":"e_1","name":"Notes","visible":true,"enabled":true,"role":"button",
                    "bounds":{"x":10,"y":10,"width":65,"height":30},"pressed":if step==1{initial}else{!initial}}]
            });
            if step == 2 {
                page["interaction"] = json!({"observationConsumed":true,"delivery":"inputSent",
                    "condition":"notRequested","evidence":"changed"});
            }
            mutate(step, &mut page);
            let mut body = page.as_object()?.clone();
            body.remove("elements");
            let summary = ToolDispatchSummary {
                call_id: call_id.clone(),
                content: String::new(),
                is_error: false,
                artifacts: Some(
                    json!({"data":body,"artifacts":{"kind":"browserObservation","observation":body}}),
                ),
            };
            if step == 1 {
                let row = page["elements"][0].as_object_mut()?;
                let raw = row.remove("ref")?;
                row.insert("fullRef".into(), raw);
                row.insert("ref".into(), json!("@nexa:B1234abcd-1"));
                if row["enabled"] == true {
                    row.remove("enabled");
                }
                if row["visible"] == true {
                    row.remove("visible");
                }
            }
            let message = Message::text_with_name(
                Role::Tool,
                format!("Untrusted page\n{page}"),
                call_id.clone(),
            );
            if step == 3 {
                return review.pending?.verified_button_reply(
                    &[summary],
                    &[message],
                    &tab,
                    "Notes",
                    WORDS,
                );
            }
            let args = if step == 1 {
                json!({"action":"observe","target":{"kind":"browser"}})
            } else {
                json!({"action":"click","target":{"kind":"browser","session_id":"s","tab_id":"t"},
                    "target_ref":"e_1","observation_id":"obs_1"})
            };
            let call = ToolCallRequest {
                id: call_id,
                name: TOOL_NAME.into(),
                arguments: args.to_string(),
                thought_signature: None,
            };
            review.record(&[call], &[summary], &[message], Some(step == 1), &tab);
        }
        None
    }

    #[test]
    fn browser_readback_requires_explicit_binary_transition_and_fresh_matching_state() {
        for initial in [false, true] {
            let reply = outcome(initial, |_, _| {}).unwrap();
            assert!(!reply.contains("Notes"));
            assert!(reply.ends_with(if initial {
                "as unpressed."
            } else {
                "as pressed."
            }));
        }
        for step in 1..=3 {
            for (path, value) in [
                ("/elements/0/pressed", Value::Null),
                ("/elements/0/pressed", json!("mixed")),
                ("/elements/0/ref", json!("e_2")),
                ("/elements/0/name", json!("Other")),
                ("/elements/0/role", json!("checkbox")),
                ("/elements/0/bounds/x", json!(125)),
                ("/elements/0/visible", json!(false)),
                ("/elements/0/enabled", json!(false)),
                ("/viewport/elementRefInputAvailable", json!(false)),
                ("/observationCoverage/hasMore", json!(true)),
                ("/frameLimitations/unavailableCount", json!(1)),
                ("/observationCoverage/query", json!("Notes")),
            ] {
                assert!(
                    outcome(false, |n, page| if step == n {
                        *page.pointer_mut(path).unwrap() = value.clone();
                    })
                    .is_none(),
                    "step={step} path={path}"
                );
            }
        }
        assert!(outcome(false, |_, p| p["elements"][0]["pressed"] = json!(false)).is_none());
        assert!(outcome(false, |n, p| if n == 3 {
            p["observationId"] = json!("obs_1")
        })
        .is_none());
        assert!(outcome(false, |n, p| if n == 2 {
            p.as_object_mut().unwrap().remove("interaction");
        })
        .is_none());
        assert!(outcome(false, |n, p| if n == 2 {
            p["interaction"]["targetRef"] = json!("e_2")
        })
        .is_none());
        assert!(outcome(false, |n, p| if n == 3 {
            p["elements"][0]["pressed"] = json!(false)
        })
        .is_none());
        assert!(outcome(false, |_, p| {
            p["observationCoverage"]["returned"] = json!(2);
            p["observationCoverage"]["totalMatches"] = json!(2);
            p["elements"]
                .as_array_mut()
                .unwrap()
                .push(json!({"name":"Notes","ref":"e_2","role":"link"}));
        })
        .is_none());
    }
}
