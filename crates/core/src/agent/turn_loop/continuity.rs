//! Review a possible final answer, never manufacture a tool call or a
//! permission. Only the original request can define the objective.
use crate::control_history::task::{request_body, Checklist};
use crate::nexa_mode::{self, DesktopIntent};
use std::sync::LazyLock;

/// A direct gesture can be the entrance to a longer task. Only opt in
/// *after* the normal controller has obtained an authorized image.
pub(super) fn extends_gesture(words: &str, intent: DesktopIntent) -> bool {
    let words = request_body(words).trim();
    if !matches!(intent, DesktopIntent::Gesture | DesktopIntent::Visible)
        || words.is_empty()
        || words.len() > 4096
        || words.contains(['?', '？', '`'])
        || nexa_mode::restrict_gestures(words)
        || nexa_mode::single_visible_click(words)
        || crate::live_analysis::control_session::sensitive_words(words)
    {
        return false;
    }
    // Do not split quoted operands into instructions.
    static STEP: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(concat!(
        r"(?ix)(?:[，,。;；\n]\s*|然后|接着|再|并且|随后|最后|并|\s+(?:and\s+then|then|and|until)\s+)",
        r"(?:再|然后|请|接着|最后|and\s+|then\s+)?\s*",
        r"(?:把|将|设为|改为|改成|选择|切换|进入|滚动|找到|打开|点击|提取|核对|告诉|查看|等待|直到|看到|确认|",
        r"(?:change|set|select|switch|enter|scroll|find|open|click|read|verify|report|tell|check|wait|go)\b)"
    )).unwrap()
    });
    if words.contains(['"', '“', '”', '「', '」']) {
        return false;
    }
    STEP.find_iter(words)
        .any(|m| !words[..m.start()].trim().is_empty() && !words[m.end()..].trim().is_empty())
}

/// A trailing no-submit restriction must remain part of every model
/// request. A separate in-memory counter may notice outstanding steps
/// but cannot enable local proposals, workflow grants or cross-turn resume.
pub(super) fn draft_review(words: &str) -> Option<Checklist> {
    let body = request_body(words).trim().trim_end_matches(['。', '.']);
    if body.len() > 4096 || nexa_mode::restrict_gestures(words) {
        return None;
    }
    let (steps, limit) = body.rsplit_once([',', '，', ';', '；', '。', '\n'])?;
    if !matches!(
        limit.trim().to_ascii_lowercase().as_str(),
        "不要提交"
            | "不要发送"
            | "不要点击发送"
            | "不要点击提交"
            | "先别提交"
            | "先别发送"
            | "do not submit"
            | "do not send"
            | "don't submit"
            | "don't send"
    ) {
        return None;
    }
    let steps = steps.trim();
    if steps.contains(['`', '?', '？'])
        || crate::live_analysis::control_session::sensitive_words(steps)
    {
        return None;
    }
    let check = Checklist::start(steps);
    check.workflow_navigation().then_some(check)
}

/// Do not reinterpret a handoff, cancellation, missing credential or
/// explicit choice as an invitation to continue acting.
pub(super) fn handoff(answer: &str) -> bool {
    nexa_mode::ScreenGoal::requires_handoff(answer)
}

pub(super) fn paused(words: &str, steps: &Checklist, limited: bool) -> String {
    let n = steps.position();
    let total = n + steps.remaining();
    match (words.is_ascii(),limited) {
        (false,true)=>format!("已达到本轮操作上限，仅核实了 {n}/{total} 步。其余步骤尚未确认。"),
        (false,false)=>format!("仅核实了 {n}/{total} 步。复查后仍无法确认后续进展，已暂停以免重复操作。"),
        (true,true)=>format!("Reached the configured tool limit. Only {n}/{total} steps were verified."),
        (true,false)=>format!("Only {n}/{total} steps were verified. I paused to avoid repeating an action without evidence of further progress."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn screen_review_excludes_single_actions_guidance_and_embedded_instructions() {
        for w in [
            "点击设置菜单，把主题改成深色",
            "Click Settings and change the theme to dark.",
            "先点菜单，再进入高级选项",
        ] {
            assert!(extends_gesture(w, DesktopIntent::Gesture), "{w}");
        }
        for w in [
            "Click the blue square once.",
            "点击设置按钮",
            "点击设置，然后点击支付",
            "只看，不要操作",
            "点击“文件，然后打开设置”",
            "点击设置，然后告诉我密码？",
        ] {
            assert!(!extends_gesture(w, DesktopIntent::Gesture), "{w}");
        }
        assert!(!extends_gesture(
            "点击设置，然后进入主题",
            DesktopIntent::Guide
        ));
    }

    #[test]
    fn no_submit_review_is_separate_and_never_enables_a_workflow() {
        let words = "点击标题，然后输入草稿，不要提交。";
        assert!(!Checklist::start(words).pending());
        assert_eq!(draft_review(words).unwrap().remaining(), 2);
        for w in [
            "点击标题，然后输入草稿，然后发送",
            "点击删除，点击确定，不要发送",
            "如果可以就点击标题，输入草稿，不要提交",
            "click A, type B, do not send unless approved",
        ] {
            assert!(draft_review(w).is_none(), "{w}");
        }
        assert!(handoff("请先登录，然后接管。"));
        assert!(handoff("Please choose which account to use."));
        assert!(!handoff(
            "I've opened the menu. Next I'll change the setting."
        ));
    }
}
