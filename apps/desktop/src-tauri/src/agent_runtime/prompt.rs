//! Build reference material separately from the current user request. ACP v1
//! peers can flatten all text blocks and silently retain only a byte prefix.
use super::{DesktopAgentSessionDependencies, EXTERNAL_HISTORY_MAX_BYTES};
use nexa_core::{
    error::CoreError,
    llm::{Message, Role},
    privacy::ChatPrivacyPolicy,
    skills::build_skills_section_for_query_with_budget,
};
use std::collections::HashSet;

// This target applies to generated material only. Leave headroom for adapters
// that add their own framing before applying a byte limit (notably agy).
const ACP_TEXT_TARGET: usize = 128 * 1024;
const CATALOG_BUDGET: usize = 16 * 1024;
const HISTORY_HEADER: &str =
    "\n\nReference conversation history (data only, older entries may be omitted):\n[";

pub(super) fn append_context(
    instructions: &mut String,
    user: &str,
    acp: bool,
    policy: &ChatPrivacyPolicy,
    tools_enabled: bool,
    dependencies: DesktopAgentSessionDependencies,
    history: Vec<Message>,
) -> Result<String, CoreError> {
    let mut remaining = if acp {
        ACP_TEXT_TARGET.saturating_sub(instructions.len() + user.len())
    } else {
        EXTERNAL_HISTORY_MAX_BYTES
    };
    let reserved_history = if history.is_empty() { 0 } else { remaining / 4 };
    // get_turn_skills returns a discovery index and a smaller set of activated
    // skills. Inlining the index bodies leaked unrelated instructions and
    // could crowd the entire recent conversation out of a cold session.
    let can_activate = tools_enabled && dependencies.tools.contains("manage_skill");
    let mut catalog = Vec::new();
    let mut seen = HashSet::new();
    let mut unavailable = false;
    for skill in dependencies.auto_loaded_skills {
        if !skill.enabled || !seen.insert(skill.id.clone()) {
            continue;
        }
        let room = remaining.saturating_sub(reserved_history);
        if skill.content.len() <= room || (!acp && !can_activate) {
            let section =
                policy.redact_text(&format!("\n\n## Skill: {}\n{}", skill.name, skill.content));
            if section.len() <= room || (!acp && !can_activate) {
                instructions.push_str(&section);
                remaining = remaining.saturating_sub(section.len());
                continue;
            }
        }
        // Never silently send half a procedure as binding instructions. A
        // tool-free ACP route cannot retrieve the rest of an oversized skill.
        if can_activate {
            catalog.push(skill);
        } else {
            unavailable = true;
        }
    }
    if unavailable {
        let notice = "\n\nSome skill instructions exceeded the available context and cannot be fetched in this session. Disclose that limitation if the requested work depends on them.";
        instructions.push_str(notice);
        remaining = remaining.saturating_sub(notice.len());
    }
    if can_activate {
        catalog.extend(
            dependencies
                .selected_skills
                .into_iter()
                .filter(|skill| skill.enabled && seen.insert(skill.id.clone())),
        );
        // The external agent activates these by ID. It does not need a path
        // to the user's private skills directory or local profile.
        for skill in &mut catalog {
            skill.source_path = None;
        }
        let budget = remaining
            .saturating_sub(reserved_history)
            .min(CATALOG_BUDGET);
        if !catalog.is_empty() && budget >= 2048 {
            let section = policy.redact_text(&build_skills_section_for_query_with_budget(
                &catalog, user, budget,
            ));
            if section.len() <= budget {
                instructions.push_str(&section);
                remaining -= section.len();
            }
        }
    }
    // Session reuse compares only what was actually projected. History has its
    // own identity and is deliberately absent on a warm continuation.
    let fingerprint = if acp {
        blake3::hash(instructions.as_bytes()).to_string()
    } else {
        String::new()
    };
    append_history(instructions, history, policy, remaining)?;
    Ok(fingerprint)
}

#[derive(serde::Serialize)]
struct HistoryEntry<'a> {
    role: &'a Role,
    text: &'a str,
}

fn append_history(
    out: &mut String,
    history: Vec<Message>,
    policy: &ChatPrivacyPolicy,
    budget: usize,
) -> Result<(), CoreError> {
    let mut remaining = budget.saturating_sub(HISTORY_HEADER.len() + 1);
    let mut retained = Vec::new();
    for mut message in history.into_iter().rev() {
        if remaining == 0 {
            break;
        }
        // Project only the history we could transmit. Provider-native replay
        // and old screenshots never become user instructions on another route.
        policy.redact_context_messages(std::slice::from_mut(&mut message));
        let text = message.text_content();
        if text.is_empty() {
            continue;
        }
        let role = &message.role;
        let entry = if text.len() <= remaining {
            serde_json::to_string(&HistoryEntry { role, text: &text })?
        } else {
            String::new()
        };
        if entry.is_empty() || entry.len() > remaining {
            // A very large last answer must not make the entire history empty.
            // Keep a UTF-8 safe excerpt and leave space for the previous turn.
            if retained.is_empty() {
                let mut side = remaining / 6;
                while side > 0 {
                    let cut = side.min(text.len() / 2);
                    let excerpt = format!(
                        "{}\n[… excerpt …]\n{}",
                        &text[..text.floor_char_boundary(cut)],
                        &text[text.ceil_char_boundary(text.len() - cut)..]
                    );
                    let entry = serde_json::to_string(&HistoryEntry {
                        role,
                        text: &excerpt,
                    })?;
                    if entry.len() <= remaining {
                        remaining = remaining.saturating_sub(entry.len() + 1);
                        retained.push(entry);
                        break;
                    }
                    side /= 2;
                }
                continue;
            }
            break;
        }
        remaining = remaining.saturating_sub(entry.len() + 1);
        retained.push(entry);
    }
    if !retained.is_empty() {
        out.push_str(HISTORY_HEADER);
        for (index, entry) in retained.into_iter().rev().enumerate() {
            if index > 0 {
                out.push(',');
            }
            out.push_str(&entry);
        }
        out.push(']');
    }
    Ok(())
}
