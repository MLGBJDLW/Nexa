//! A bar's own five-turn dialogue, across microphone restarts and text input.
//! Non-tool voice replies live in memory only. No media, system prompt,
//! model tooling history or authority is transferred to the new session.
use nexa_core::{conversation::ConversationMessage, db::Database, error::CoreError, llm::Role};
use std::{
    collections::VecDeque,
    sync::Mutex,
    time::{Duration, Instant},
};

struct Spoken {
    workspace: String,
    id: String,
    after: i64,
    at: Instant,
    caller: String,
    reply: String,
}

static ANSWERS: Mutex<VecDeque<Spoken>> = Mutex::new(VecDeque::new());
const TTL: Duration = Duration::from_secs(600);

pub(super) fn remember(workspace: &str, after: i64, id: &str, words: &str, reply: &str) {
    if !workspace.starts_with("fast-control-")
        || !id.starts_with("duplex:")
        || words.trim().is_empty()
        || reply.trim().is_empty()
        || reply.trim() == "[WAIT]"
    {
        return;
    }
    let mut entries = ANSWERS.lock().unwrap();
    entries.retain(|entry| {
        entry.at.elapsed() < TTL && !(entry.workspace == workspace && entry.id == id)
    });
    if entries.iter().filter(|e| e.workspace == workspace).count() >= 5 {
        if let Some(i) = entries.iter().position(|e| e.workspace == workspace) {
            entries.remove(i);
        }
    }
    while entries.len() >= 20 {
        entries.pop_front();
    }
    entries.push_back(Spoken {
        workspace: workspace.into(),
        after,
        id: id.into(),
        at: Instant::now(),
        caller: words.chars().take(480).collect(),
        reply: reply.chars().take(480).collect(),
    });
}

pub(super) fn merge(
    workspace: &str,
    mut history: Vec<ConversationMessage>,
    before: i64,
) -> Vec<ConversationMessage> {
    if !workspace.starts_with("fast-control-") {
        return vec![];
    }
    history.retain(|m| m.conversation_id == workspace && m.sort_order < before);
    let mut entries = ANSWERS.lock().unwrap();
    entries.retain(|e| e.at.elapsed() < TTL);
    for item in entries
        .iter()
        .filter(|e| e.workspace == workspace && e.after < before)
    {
        let message = |role: Role, id: String, content: &str| ConversationMessage {
            id,
            conversation_id: workspace.to_owned(),
            role,
            content: content.to_owned(),
            tool_call_id: None,
            tool_calls: vec![],
            thinking: None,
            image_attachments: None,
            artifacts: Some(serde_json::json!({"kind":"fastComputerUse"})),
            sort_order: item.after,
            token_count: 0,
            created_at: String::new(),
        };
        if !history.iter().any(|m| m.id == item.id) {
            history.push(message(Role::User, item.id.clone(), &item.caller));
        }
        history.push(message(
            Role::Assistant,
            format!("reply:{}", item.id),
            &item.reply,
        ));
    }
    drop(entries);
    history.sort_by_key(|m| m.sort_order);
    super::agent_chat::recent_panel_dialogue(history, before)
}

pub(super) fn snapshot(
    db: &Database,
    workspace: &str,
) -> Result<(i64, Vec<(String, String)>), CoreError> {
    if !workspace.starts_with("fast-control-") {
        return Ok((-1, Vec::new()));
    }
    let before = db.next_message_sort_order(workspace)?;
    let history =
        nexa_core::context_maintenance::load_context_handoff_projection(db, workspace, 8192)?
            .messages;
    let mut previous = Vec::new();
    for m in merge(workspace, history, before) {
        let role = match m.role {
            Role::User => "caller",
            Role::Assistant => "assistant",
            _ => continue,
        };
        let text = db.preview_chat_disclosure(&m.content)?.0;
        previous.push((role.to_string(), text));
    }
    Ok((before.saturating_sub(1), previous))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn spoken_questions_and_edits_stay_in_the_same_bar_and_do_not_replay_tools() {
        let id = "fast-control-bridge-tests";
        for n in 0..6 {
            remember(id, -1, &format!("duplex:s:{n}"), &format!("题{n}"), "回答");
        }
        remember(id, -1, "duplex:s:5", "题5", "回答完成");
        let mut rows = merge(id, vec![], 0);
        assert_eq!(rows.len(), 10);
        assert_eq!(rows[0].content, "题1");
        assert_eq!(rows.last().unwrap().content, "回答完成");
        assert!(rows.iter().all(|m| m.artifacts.is_none()
            && m.image_attachments.is_none()
            && m.tool_calls.is_empty()));
        assert!(merge("other", rows.clone(), 10).is_empty());
        assert!(merge("fast-control-other", rows.clone(), 10).is_empty());
        let mut edit = rows.remove(0);
        edit.id = "duplex:b:edit".into();
        edit.sort_order = 1;
        edit.content = "改到周四".into();
        edit.artifacts = Some(
            serde_json::json!({"kind":"liveToolRequest","nexaMode":true,"llmContextContent":"private tool data"}),
        );
        let mut typed = edit.clone();
        typed.artifacts = Some(serde_json::json!({"kind":"fastComputerUse"}));
        typed.id = "typed".into();
        typed.sort_order = 0;
        typed.content = "帮我回复周五".into();
        let recent = merge(id, vec![typed, edit], 2);
        assert_eq!(recent[recent.len() - 2].content, "帮我回复周五");
        assert_eq!(recent.last().unwrap().content, "改到周四");
        assert!(recent.last().unwrap().artifacts.is_none());
    }
}
