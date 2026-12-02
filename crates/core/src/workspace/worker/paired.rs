//! A paired reader sees changes only while every affected original is still
//! visible under the current conversation workspace and paired-file policy.
use super::{invalid, relative, single_root, CandidateDiff, WorkerCandidate};
use crate::{
    db::Database, error::CoreError, portable_workspace::open_paired_file, privacy::redact_content,
};
use serde_json::{json, Value};

fn files_visible(db: &Database, candidate: &WorkerCandidate) -> Result<bool, CoreError> {
    let Some(paths) = &candidate.affected_paths else {
        return Ok(false);
    };
    if paths.is_empty() || paths.len() > 256 {
        return Ok(false);
    }
    let Some(workspace) = db.conversation_workspace(&candidate.conversation_id)? else {
        return Ok(false);
    };
    if single_root(&workspace).ok().as_ref() != Some(&candidate.source) {
        return Ok(false);
    }
    for path in paths {
        let full = candidate.source.join(relative(path)?);
        let Some(full_str) = full.to_str() else {
            return Ok(false);
        };
        if !open_paired_file(db, full_str).is_ok_and(|(_, resolved)| resolved == full) {
            return Ok(false);
        }
    }
    Ok(true)
}

pub fn list(db: &Database, conversation: &str) -> Result<Value, CoreError> {
    db.require_remote_conversation(conversation)?;
    let rules = db.load_privacy_config()?.redact_patterns;
    let mut rows = Vec::new();
    for record in super::list(db, Some(conversation))? {
        if !matches!(record.status.as_str(), "ready" | "applying") {
            continue;
        }
        let visible = files_visible(db, &record)?;
        rows.push(json!({
            "id": record.id, "conversationId": conversation, "mode": record.mode, "status": record.status,
            "label": if visible { redact_content(&record.label, &rules) } else { String::new() },
            "summary": if visible { redact_content(&record.summary, &rules) } else { String::new() },
            "canPreview": visible,
        }));
    }
    Ok(json!(rows))
}

pub fn preview(db: &Database, conversation: &str, id: uuid::Uuid) -> Result<Value, CoreError> {
    db.require_remote_conversation(conversation)?;
    let record = super::list(db, Some(conversation))?
        .into_iter()
        .find(|row| row.id == id.to_string() && matches!(row.status.as_str(), "ready" | "applying"))
        .ok_or_else(|| invalid("Candidate unavailable"))?;
    let CandidateDiff { text, truncated } = super::preview(db, conversation, id)?;
    if !files_visible(db, &record)? {
        return Err(invalid("Open this candidate on the owning desktop"));
    }
    let rules = db.load_privacy_config()?.redact_patterns;
    // Encoded binary patch data cannot be inspected or redacted as text.
    let mut binary = false;
    let lines: Vec<_> = text
        .lines()
        .filter(|line| {
            if line.starts_with("diff --git ") {
                binary = false;
            }
            if *line == "GIT binary patch" {
                binary = true;
                return true;
            }
            !binary
        })
        .collect();
    Ok(json!({ "text": redact_content(&lines.join("\n"), &rules), "truncated": truncated }))
}
