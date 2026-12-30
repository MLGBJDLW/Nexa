//! A per-request view of the existing controller. No new tools, inferred
//! coordinates, shorter approval path, or synthetic success receipt.
use crate::llm::{ContentPart, Message, Role, ToolCallRequest, ToolDefinition};
use crate::nexa_mode::{CLICK, OPEN_ACTIONS, TEXT};
use crate::tools::unified_control::{effective_request, TOOL_NAME};
use serde_json::Value;
pub(super) mod visual;

pub(super) struct Profile {
    policy: (u64, Message),
    controller: Option<(u64, Message)>,
    pub(super) sent: bool,
    pub(super) check: Option<visual::Check>,
}

fn rewrite(m: &Message, text: String) -> (u64, Message) {
    let mut p = m.clone();
    p.parts = vec![ContentPart::Text { text }];
    (m.revision(), p)
}

impl Profile {
    pub(super) fn new(messages: &[Message], controller_sections: &[&str]) -> Option<Self> {
        let first = messages.first()?;
        let [ContentPart::Text { text }] = first.parts.as_slice() else {
            return None;
        };
        let tail = text.strip_prefix(TEXT.trim())?;
        if first.role != Role::System || (!tail.is_empty() && !tail.starts_with("\n\n")) {
            return None;
        }
        // Only replace the built-in policy. Keep generated and user-provided
        // sections, privacy settings and tool approval instructions verbatim.
        let policy = rewrite(first, format!("{}{tail}", CLICK.trim()));
        let sections = controller_sections
            .iter()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>();
        let controller = sections
            .split_last()
            .filter(|(last, rest)| **last == OPEN_ACTIONS.trim() && !rest.is_empty())
            .and_then(|(_, rest)| {
                let whole = sections.join("\n\n");
                let mut matches = messages
                    .iter()
                    .filter(|m| m.role == Role::System && m.text_content() == whole);
                let m = matches.next()?;
                if matches.next().is_some() {
                    return None;
                }
                Some(rewrite(m, rest.join("\n\n")))
            });
        Some(Self {
            policy,
            controller,
            sent: false,
            check: None,
        })
    }

    pub(super) fn project(&self, messages: &mut [Message]) {
        for m in messages {
            for (rev, short) in std::iter::once(&self.policy).chain(self.controller.as_ref()) {
                if m.revision() == *rev {
                    *m = short.clone();
                    break;
                }
            }
        }
    }

    pub(super) fn surface(&self, tools: &[ToolDefinition]) -> Option<Vec<ToolDefinition>> {
        let [tool] = tools else { return None };
        if tool.name != TOOL_NAME {
            return None;
        }
        let mut reduced = tool.clone();
        let schema = &mut reduced.parameters;
        if schema.get("oneOf").is_some() || schema.get("anyOf").is_some() {
            return None;
        }
        let properties = schema["properties"].as_object_mut()?;
        if !["action", "x", "y", "frame"]
            .iter()
            .all(|k| properties.contains_key(*k))
        {
            return None;
        }
        let actions = properties
            .get_mut("action")?
            .get_mut("enum")?
            .as_array_mut()?;
        if !actions.iter().any(|a| a == "observe")
            || (!self.sent && !actions.iter().any(|a| a == "click"))
        {
            return None;
        }
        actions.retain(|a| a == "look" || a == "observe" || (!self.sent && a == "click"));
        properties.retain(|k, _| allowed_field(k));
        if schema["required"]
            .as_array()
            .is_some_and(|r| r.iter().any(|k| !k.as_str().is_some_and(allowed_field)))
        {
            return None;
        }
        reduced.description = if self.sent {
            "The previous input may have been delivered. Inspect the attached result. Only observe if necessary."
        }else{
            "Click once using action, frame, x and y. Use the latest image. Observe only for missing, unclear or stale evidence."
        }.into();
        Some(vec![reduced])
    }

    pub(super) fn permits(&self, calls: &[ToolCallRequest]) -> bool {
        let [call] = calls else { return false };
        if call.name != TOOL_NAME {
            return false;
        }
        let call = effective_request(call);
        if call.name != "nexa_desktop" {
            return false;
        }
        let Ok(args) = serde_json::from_str::<Value>(&call.arguments) else {
            return false;
        };
        args.as_object()
            .is_some_and(|o| o.keys().all(|k| allowed_field(k)))
            && (matches!(args["action"].as_str(), Some("look" | "observe"))
                || (!self.sent
                    && args["action"] == "click"
                    && !self
                        .check
                        .as_ref()
                        .is_some_and(|check| check.conflicts(&args))))
    }
}

fn allowed_field(key: &str) -> bool {
    matches!(
        key,
        "action" | "frame" | "x" | "y" | "view" | "display_index" | "wait_ms" | "wait_for"
    )
}

pub(super) fn observation_only(calls: &[ToolCallRequest]) -> bool {
    let [call] = calls else { return false };
    if call.name != TOOL_NAME {
        return false;
    }
    let routed = effective_request(call);
    routed.name == "nexa_desktop"
        && serde_json::from_str::<Value>(&routed.arguments).is_ok_and(|args| {
            matches!(args["action"].as_str(), Some("observe" | "look"))
                && args
                    .as_object()
                    .is_some_and(|o| o.keys().all(|k| allowed_field(k)))
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn click_projection_is_reversible_and_never_adds_capabilities() {
        let original = vec![
            Message::text(Role::System, format!("{}\n\nprivate policy", TEXT.trim())),
            Message::text(
                Role::System,
                format!("approval required\n\n{}", OPEN_ACTIONS.trim()),
            ),
            Message::text(Role::User, "Click the blue circle."),
        ];
        let mut p = Profile::new(&original, &["approval required", OPEN_ACTIONS]).unwrap();
        let mut projected = original.clone();
        p.project(&mut projected);
        assert!(projected[0].text_content().ends_with("private policy"));
        assert_eq!(projected[1].text_content(), "approval required");
        assert_eq!(projected[2], original[2]);
        assert!(original[0].text_content().contains(TEXT.trim()));
        assert!(Profile::new(&[Message::text(Role::System, "manual policy")], &[]).is_none());
        let mut def = crate::live_analysis::fast_control::desktop_definition(
            crate::live_analysis::fast_control::definition(),
            false,
            true,
        );
        def.name = TOOL_NAME.into();
        let one = std::slice::from_ref(&def);
        let before = p.surface(one).unwrap();
        let fields = &before[0].parameters["properties"];
        assert!(fields.get("text").is_none() && fields.get("key_sequence").is_none());
        assert!(!fields["action"]["enum"]
            .as_array()
            .unwrap()
            .contains(&json!("press")));
        assert!(fields["action"]["enum"]
            .as_array()
            .unwrap()
            .contains(&json!("click")));
        let permitted = |p: &Profile, args: Value| {
            p.permits(&[ToolCallRequest {
                name: TOOL_NAME.into(),
                id: "c".into(),
                arguments: args.to_string(),
                thought_signature: None,
            }])
        };
        let click = json!({"action":"click","frame":2,"x":450,"y":640});
        assert!(permitted(&p, click.clone()));
        for (field, v) in [
            ("text", json!("unrequested")),
            ("click_count", json!(2)),
            ("submit", json!(true)),
            ("button", json!("right")),
        ] {
            let mut invalid = click.clone();
            invalid[field] = v;
            assert!(!permitted(&p, invalid));
        }
        p.sent = true;
        assert!(!permitted(&p, click));
        assert!(
            !p.surface(one).unwrap()[0].parameters["properties"]["action"]["enum"]
                .as_array()
                .unwrap()
                .contains(&json!("click"))
        );
        p.sent = false;
        def.parameters["properties"]["action"]["enum"] = json!(["observe"]);
        assert!(p.surface(&[def]).is_none());
    }
}
