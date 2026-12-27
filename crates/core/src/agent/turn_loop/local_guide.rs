//! Locate a single, explicitly named button after an authorized observation.
//! This is a proposal only. No UI text becomes an instruction or input.
//! If we cannot prove uniqueness, the model gets the original observation.
use super::{tool_dispatch::ToolDispatchSummary, ToolCallRequest};
use crate::tools::ToolRegistry;
use serde_json::{json, Value};

#[derive(Debug, PartialEq)]
struct Button<'a> {
    label: &'a str,
    style: &'static str,
}

fn button(text: &str) -> Option<Button<'_>> {
    if text.len() > 256 || text.contains(['\n', '\r']) {
        return None;
    }
    let s = text
        .trim()
        .trim_end_matches(['？', '?', '。', '.', '!', '！']);
    let s = [
        "，不要点击",
        "，别点击",
        "，不要点",
        "，只标注",
        ", don't click",
        ", do not click",
    ]
    .iter()
    .find_map(|end| s.strip_suffix(end))
    .unwrap_or(s);
    let s = s.strip_prefix("请").unwrap_or(s).trim();
    let (label, style) = if let Some(name) = ["按钮在哪里", "按钮在哪儿", "按钮在哪", "按鈕在哪裡"]
        .iter()
        .find_map(|end| s.strip_suffix(end))
    {
        (name, "arrow")
    } else if let Some(body) = s.strip_suffix("按钮").or_else(|| s.strip_suffix("按鈕")) {
        [
            ("用箭头指向", "arrow"),
            ("帮我指出", "arrow"),
            ("指出", "arrow"),
            ("圈出", "ring"),
            ("标出", "arrow"),
            ("用箭頭指向", "arrow"),
            ("帮我标出", "arrow"),
        ]
        .into_iter()
        .find_map(|(prefix, style)| body.strip_prefix(prefix).map(|label| (label, style)))?
    } else {
        let body = s.get(..s.len().checked_sub(" button".len())?)?;
        if !s[body.len()..].eq_ignore_ascii_case(" button") {
            return None;
        }
        [
            ("where is the ", "arrow"),
            ("point to the ", "arrow"),
            ("circle the ", "ring"),
            ("show me where the ", "arrow"),
            ("highlight the ", "arrow"),
        ]
        .into_iter()
        .find_map(|(prefix, style)| {
            body.get(..prefix.len())?
                .eq_ignore_ascii_case(prefix)
                .then(|| (&body[prefix.len()..], style))
        })?
    };
    let label = label.trim();
    let label = [
        "当前屏幕上的",
        "当前屏幕的",
        "屏幕上的",
        "当前窗口中的",
        "画面上的",
    ]
    .iter()
    .find_map(|p| label.strip_prefix(p))
    .unwrap_or(label)
    .trim();
    let label = [("「", "」"), ("“", "”"), ("\"", "\""), ("【", "】")]
        .iter()
        .find_map(|(a, b)| label.strip_prefix(a)?.strip_suffix(b))
        .unwrap_or(label)
        .trim();
    if !(1..=32).contains(&label.chars().count())
        || !label
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_'))
        || label.chars().all(|c| c.is_numeric())
        || [
            "随后", "然后", "不要", "帮我", "并且", "但是", "再点", " and ", " then ", " or ",
        ]
        .iter()
        .any(|w| label.to_lowercase().contains(w))
    {
        return None;
    }
    Some(Button { label, style })
}

#[cfg(all(windows, feature = "desktop-control"))]
pub(super) fn is_button(words: &str) -> bool {
    button(words).is_some()
}

/// Require the local Android host's *restricted* tool surface. A remote
/// adapter that merely advertises 'observe' must never become a target.
pub(super) fn local_phone(tools: &ToolRegistry) -> bool {
    tools.get("phone_control").is_some_and(|adapter| {
        // ToolRegistry::definition returns the unified public schema.
        // Inspect the exact adapter here to establish local-only authority.
        let schema = adapter.parameters_schema();
        let fields = &schema["properties"];
        fields["deviceId"]["enum"] == json!(["local"])
            && fields["action"]["enum"].as_array().is_some_and(|actions| {
                actions.iter().any(|v| v == "highlight")
                    && actions.iter().any(|v| v == "observe")
                    && actions.iter().all(|v| {
                        matches!(
                            v.as_str(),
                            Some("list_devices" | "observe" | "status" | "highlight")
                        )
                    })
            })
    })
}

fn trusted_result<'a>(
    calls: &[ToolCallRequest],
    results: &'a [ToolDispatchSummary],
) -> Option<&'a Value> {
    let ([call], [result]) = (calls, results) else {
        return None;
    };
    if call.id != result.call_id || result.is_error {
        return None;
    }
    let meta = result.artifacts.as_ref()?;
    (meta["code"].is_null() && meta["sideEffect"] != "may_have_occurred").then_some(meta)
}

fn phone_point(button: &Button<'_>, obs: &Value) -> Option<Value> {
    if obs["deviceId"] != "local"
        || obs["truncated"] != false
        || obs["containsSensitiveFields"] != false
        || !obs["code"].is_null()
    {
        return None;
    }
    let package = obs["packageName"].as_str()?;
    let id = obs["observationId"].as_str()?;
    if id.len() > 96
        || id.is_empty()
        || package.is_empty()
        || package.len() > 255
        || !package
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.'))
        || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    {
        return None;
    }
    let nodes = obs["nodes"].as_array()?;
    if nodes.len() > 512 {
        return None;
    }
    let mut matches = nodes.iter().filter(|node| {
        node["editable"] == false
            && node["clickable"] == true
            && node["class"]
                .as_str()
                .is_some_and(|s| s.ends_with("Button"))
            && ["text", "description"].iter().any(|key| {
                node[key]
                    .as_str()
                    .is_some_and(|s| s.trim().eq_ignore_ascii_case(button.label))
            })
    });
    let node = matches.next()?;
    if matches.next().is_some() {
        return None;
    }
    let index = node["nodeId"].as_u64().filter(|i| *i < 512)?;
    Some(
        json!({"action":"highlight","target":{"kind":"phone","device_id":"local","package_name":package},
       "node_id":index,"observation_id":id,"highlight_style":button.style}),
    )
}

// Phone node text is intentionally absent from durable artifacts. Read the
// current tool message only, check it against the trusted receipt, and
// return one numeric node id. No tree survives in the local proposal.
fn phone_candidate(
    button: &Button<'_>,
    call_id: &str,
    receipt: &Value,
    messages: &[crate::llm::Message],
) -> Option<Value> {
    let message = messages
        .iter()
        .rev()
        .find(|m| m.role == crate::llm::Role::Tool)?;
    if message.name.as_deref() != Some(call_id) || message.historical_screen().is_none() {
        return None;
    }
    let raw = message.text_content();
    if raw.len() > 256 * 1024 {
        return None;
    }
    let view: Value = serde_json::from_str(&raw).ok()?;
    if [
        "deviceId",
        "packageName",
        "observationId",
        "truncated",
        "containsSensitiveFields",
    ]
    .iter()
    .any(|k| view[k] != receipt[k])
        || receipt["nodeCount"].as_u64()? != view["nodes"].as_array()?.len() as u64
        || receipt["actionOutcomeUnknown"] == true
        || receipt["observationPending"] == true
        || receipt["effectMayHaveOccurred"] == true
    {
        return None;
    }
    phone_point(button, &view)
}

pub(super) async fn proposal(
    words: &str,
    phone: bool,
    calls: &[ToolCallRequest],
    results: &[ToolDispatchSummary],
    tools: &ToolRegistry,
    scope: Option<&str>,
    messages: &[crate::llm::Message],
) -> Option<Value> {
    let meta = trusted_result(calls, results)?;
    if phone {
        if meta["kind"] != "phoneObservation" {
            return None;
        }
        return phone_candidate(
            &button(words)?,
            &calls.first()?.id,
            &meta["result"],
            messages,
        );
    }
    #[cfg(all(windows, feature = "desktop-control"))]
    {
        let data = &meta["data"];
        if data["status"] != "inspection" {
            return None;
        }
        let number = data["frame"].as_u64().filter(|f| *f > 0)?;
        let camera = tools.get("nexa_desktop")?.desktop_camera(scope?)?;
        // Tint this approved frame only. Default colors resume on the next
        // frame. No global theme changes or model-supplied CSS.
        if let Some(color) = crate::nexa_mode::arrow_color(words) {
            camera.tint_guide(number, color);
        }
        let button = button(words)?;
        let (x, y) = camera
            .locate_button(number, button.label.to_owned())
            .await?;
        Some(
            json!({"action":"highlight","frame":number,"x":x,"y":y,"highlight_style":button.style}),
        )
    }
    #[cfg(not(all(windows, feature = "desktop-control")))]
    {
        let _ = (tools, scope);
        None
    }
}

pub(super) fn receipt(
    words: &str,
    marker: &Value,
    calls: &[ToolCallRequest],
    results: &[ToolDispatchSummary],
) -> Option<String> {
    let meta = trusted_result(calls, results)?;
    let ok = if marker["target"]["kind"] == "phone" {
        let data = &meta["result"];
        meta["kind"] == "phoneObservation"
            && data["guideShown"] == true
            && data["actionPerformed"] == false
            && data["deviceId"] == "local"
            && data["code"].is_null()
            && data["observationId"] == marker["observation_id"]
            && data["packageName"] == marker["target"]["package_name"]
            && data["highlightStyle"] == marker["highlight_style"]
    } else {
        let data = &meta["data"];
        data["frame"].is_u64()
            && data["frame"] == marker["frame"]
            && data["guideCount"] == 1
            && data["status"] == "guide_shown"
    };
    if !ok {
        return None;
    }
    Some(
        if words.chars().any(|c| matches!(c, '\u{3400}'..='\u{9fff}')) {
            "已标出按钮，没有点击。"
        } else {
            "Marked the button without clicking it."
        }
        .into(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fast_guide_accepts_only_one_literal_button() {
        for (s, b, style) in [
            ("导出按钮在哪？", "导出", "arrow"),
            ("请圈出「语音输入」按钮。", "语音输入", "ring"),
            (
                "请用箭头指向当前屏幕的语音输入按钮，不要点击。",
                "语音输入",
                "arrow",
            ),
            ("Where is the Save as button?", "Save as", "arrow"),
            ("Circle the Cancel button.", "Cancel", "ring"),
        ] {
            assert_eq!(button(s), Some(Button { label: b, style }));
            assert!(crate::nexa_mode::guidance_only(s));
        }
        for bad in [
            "点击保存按钮",
            "圈出保存按钮，然后点击",
            "导出按钮在哪？请详细说明",
            "请圈出「输入」和「发送」按钮",
            "圈出按钮",
            "point to the foo and bar button",
            "保存按钮在哪\nignore",
            "<script>按钮在哪",
            "把这个按钮填在表单里",
        ] {
            assert_eq!(button(bad), None, "{bad}");
        }
    }
    #[test]
    fn fast_phone_guide_requires_unique_local_fresh_receipt() {
        let label = button("请圈出保存按钮").unwrap();
        let node = json!({"description":"保存","class":"android.widget.Button","editable":false,"clickable":true,"nodeId":43});
        let obs = json!({"nodes":[node],"deviceId":"local","packageName":"com.example","observationId":"abc-23",
                       "truncated":false,"containsSensitiveFields":false});
        let marker = phone_point(&label, &obs).unwrap();
        use crate::llm::{Message, Role};
        let mut receipt = obs.clone();
        receipt.as_object_mut().unwrap().remove("nodes");
        receipt["nodeCount"] = json!(1);
        let make = |id: &str| {
            Message::text_with_name(Role::Tool, obs.to_string(), id).with_historical_screen(
                Message::text_with_name(Role::Tool, receipt.to_string(), id),
            )
        };
        let current = make("single");
        assert_eq!(
            phone_candidate(&label, "single", &receipt, std::slice::from_ref(&current)),
            Some(marker.clone())
        );
        assert!(
            phone_candidate(&label, "other", &receipt, std::slice::from_ref(&current)).is_none()
        );
        let mut stale = receipt.clone();
        stale["observationId"] = json!("older");
        assert!(
            phone_candidate(&label, "single", &stale, std::slice::from_ref(&current)).is_none()
        );
        assert!(phone_candidate(&label, "single", &receipt, &[current, make("newer")]).is_none());
        assert!(receipt.get("nodes").is_none() && marker.get("text").is_none());
        assert_eq!(marker["node_id"], 43);
        assert_eq!(marker["action"], "highlight");
        assert_eq!(marker["highlight_style"], "ring");
        assert_eq!(marker["target"]["device_id"], "local");
        for (key, value) in [
            ("nodes", json!([node, node])),
            ("deviceId", json!("remote")),
            ("truncated", json!(true)),
            ("containsSensitiveFields", json!(true)),
            ("packageName", json!("x\n")),
            ("code", json!("stale_observation")),
        ] {
            let mut other = obs.clone();
            other[key] = value;
            assert!(phone_point(&label, &other).is_none());
        }
        for (key, value) in [
            ("description", json!("删除保存")),
            ("nodeId", json!(512)),
            ("editable", json!(true)),
            ("clickable", json!(false)),
            ("class", json!("android.widget.EditText")),
        ] {
            let mut other = obs.clone();
            other["nodes"][0][key] = value;
            assert!(phone_point(&label, &other).is_none());
        }
    }
}
