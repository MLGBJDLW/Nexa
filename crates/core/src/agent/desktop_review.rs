//! Transient, user-owned preflight and post-action review. A pending view
//! retains its original receiver and input epoch throughout the pause.
use super::AgentEvent;
use crate::approval::{ApprovalCallback, ApprovalDecision, ApprovalRequest, ApprovalRisk};
use serde_json::{json, Value};
use tokio::sync::mpsc::Sender;
use tokio_util::sync::CancellationToken;

/// First pass is local. A positive classification only *restricts* a call.
/// The second pass requires an explicit choice, followed by normal revalidation.
pub(super) fn classify(
    name: &str,
    words: &str,
    args: &Value,
    host_sensitive: bool,
) -> Option<&'static str> {
    use crate::live_analysis::control_session;
    let action = args["action"].as_str()?;
    if name == "phone_control" {
        if !matches!(action, "tap" | "click" | "click_node" | "long_click") {
            return None;
        }
        return (host_sensitive || control_session::sensitive_words(words)).then_some("submit");
    }
    if name != "nexa_desktop" || !matches!(action, "press" | "click" | "type" | "drag") {
        return None;
    }
    if control_session::closes_tab(args) || args["intent"] == "close" {
        return Some("close");
    }
    if args["intent"] == "submit" || (host_sensitive && control_session::submission(args)) {
        return Some("submit");
    }
    if host_sensitive
        || (args["intent"] != "local_save" && control_session::sensitive_action(words, args))
    {
        return Some("sensitive");
    }
    None
}

fn request(args: &Value, stage: &str, reason: &str) -> ApprovalRequest {
    let after = stage == "after";
    let action = args["action"]
        .as_str()
        .filter(|s| {
            matches!(
                *s,
                "click" | "press" | "type" | "tap" | "click_node" | "long_click" | "drag"
            )
        })
        .unwrap_or("input");
    let mut preview = json!({"stage":stage,"reason":reason,"action":action});
    if let Some(n) = args["frame"].as_u64() {
        preview["frame"] = json!(n)
    }
    let mut req = ApprovalRequest::new(
        uuid::Uuid::new_v4().to_string(),
        "desktop_review",
        &preview,
        ApprovalRisk::High,
        if after {
            "The action was sent. Continue with the next step or take over?"
        } else {
            "Review the target and effect before this one action."
        },
    )
    .with_default_deadline();
    req.target_kind = if after {
        "desktop_after_review"
    } else {
        "desktop_before_review"
    }
    .into();
    req.target_value = req.id.clone();
    req.permission_key = format!("{}:{}", req.target_kind, req.id);
    req.arguments_preview = preview.to_string();
    req.choices = vec![
        if after {
            "Continue"
        } else {
            "Approve this action"
        }
        .into(),
        "Take over".into(),
    ];
    req
}

pub(super) async fn review(
    callback: Option<&ApprovalCallback>,
    tx: &Sender<AgentEvent>,
    cancel: &CancellationToken,
    args: &Value,
    stage: &str,
    reason: &str,
) -> bool {
    let Some(callback) = callback else {
        return false;
    };
    if cancel.is_cancelled() {
        return false;
    }
    let req = request(args, stage, reason);
    if tx
        .send(AgentEvent::ApprovalRequested {
            request: req.clone(),
        })
        .await
        .is_err()
    {
        return false;
    }
    let choice = tokio::select! {
        biased;
        _=cancel.cancelled()=>ApprovalDecision::Deny,
        _=tokio::time::sleep(req.remaining_timeout())=>ApprovalDecision::Deny,
        value=callback(req.clone())=>value,
    };
    let approved = choice == ApprovalDecision::SelectOption(0) && !cancel.is_cancelled();
    let decision = if approved {
        choice
    } else {
        ApprovalDecision::Deny
    };
    tx.send(AgentEvent::ApprovalResolved {
        request_id: req.id,
        decision,
    })
    .await
    .is_ok()
        && approved
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn desktop_review_redacts_and_separates_effects() {
        let args =
            json!({"action":"click","intent":"submit","text":"private","frame":8,"x":50,"y":40});
        assert_eq!(
            classify("nexa_desktop", "test", &args, false),
            Some("submit")
        );
        let before = request(&args, "before", "submit");
        let after = request(&args, "after", "submit");
        assert_ne!(before.permission_key, after.permission_key);
        assert!(!serde_json::to_string(&before).unwrap().contains("private"));
        assert_eq!(
            classify("nexa_desktop", "send", &json!({"action":"observe"}), true),
            None
        );
        assert_eq!(
            classify("phone_control", "tap", &json!({"action":"tap"}), true),
            Some("submit")
        );
        assert_eq!(
            classify(
                "nexa_desktop",
                "read",
                &json!({"action":"press","key_sequence":"ctrl+w"}),
                false
            ),
            Some("close")
        );
    }
    #[tokio::test]
    async fn desktop_review_rejects_generic_and_cancelled_decisions() {
        for answer in [
            ApprovalDecision::AllowSession,
            ApprovalDecision::AllowOnce,
            ApprovalDecision::SelectOption(1),
            ApprovalDecision::SelectOption(0),
        ] {
            let cb: ApprovalCallback =
                std::sync::Arc::new(move |_| Box::pin(async move { answer }));
            let (tx, _rx) = tokio::sync::mpsc::channel(4);
            let cancel = CancellationToken::new();
            assert_eq!(
                review(Some(&cb), &tx, &cancel, &json!({}), "before", "close").await,
                answer == ApprovalDecision::SelectOption(0)
            );
            cancel.cancel();
            assert!(!review(Some(&cb), &tx, &cancel, &json!({}), "after", "close").await);
        }
    }
}
