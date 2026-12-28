//! A paired reader sees changes only while every affected original is still
//! visible under the current conversation workspace and paired-file policy.
use super::{invalid, primary_root, relative, CandidateDiff, WorkerCandidate};
use crate::{
    db::Database, error::CoreError, portable_workspace::open_paired_file, privacy::redact_content,
};
use serde_json::{json, Value};

pub fn worktrees(db: &Database, conversation: &str) -> Result<Value, CoreError> {
    let _privacy = db.privacy_policy_guard();
    db.require_remote_conversation(conversation)?;
    let project: Option<String> = db.conn().query_row(
        "SELECT CASE WHEN archived_at IS NULL THEN project_id END FROM conversations WHERE id=?1",
        [conversation],
        |row| row.get(0),
    )?;
    let Some(project) = project else {
        return Ok(json!([]));
    };
    let rules = db.load_privacy_config()?.redact_patterns;
    let rows = db
        .project_worktree_bindings(&project)?
        .into_iter()
        .map(|row| {
            json!({"conversationId":row.conversation_id,"title":redact_content(&row.title, &rules)})
        })
        .collect::<Vec<_>>();
    Ok(json!(rows))
}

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
    if primary_root(&workspace).ok().as_ref() != Some(&candidate.source) {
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
    let _privacy = db.privacy_policy_guard();
    db.require_remote_conversation(conversation)?;
    let privacy = db.load_privacy_config()?;
    let revision = crate::privacy::config_fingerprint(&privacy)?;
    let rules = privacy.redact_patterns;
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
            "canPreview": visible, "privacyRevision": revision,
        }));
    }
    Ok(json!(rows))
}

pub fn preview(db: &Database, conversation: &str, id: uuid::Uuid) -> Result<Value, CoreError> {
    let _privacy = db.privacy_policy_guard();
    db.require_remote_conversation(conversation)?;
    let record = super::list(db, Some(conversation))?
        .into_iter()
        .find(|row| row.id == id.to_string() && matches!(row.status.as_str(), "ready" | "applying"))
        .ok_or_else(|| invalid("Candidate unavailable"))?;
    let dir = super::storage(db, conversation)?.join(id.to_string());
    let CandidateDiff {
        text, truncated, ..
    } = super::preview_patch(&dir)?;
    if !files_visible(db, &record)? {
        return Err(invalid("Open this candidate on the owning desktop"));
    }
    let rules = db.load_privacy_config()?.redact_patterns;
    Ok(json!({ "text": redact_content(&text, &rules), "truncated": truncated }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paired_candidates_require_every_original_and_the_current_privacy_policy() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("source");
        std::fs::create_dir(&root).unwrap();
        std::fs::write(root.join("report notes.md"), "before").unwrap();
        let db = Database::new(tmp.path().join("nexa.db")).unwrap();
        let project = db
            .create_project(
                &serde_json::from_value(json!({"name":"Fleet","workspaceRoots":[root]})).unwrap(),
            )
            .unwrap();
        let chat = db
            .create_conversation(
                &serde_json::from_value(
                    json!({"provider":"open_ai","model":"test","projectId":project.id}),
                )
                .unwrap(),
            )
            .unwrap();
        let id = uuid::Uuid::new_v4();
        let dir = super::super::storage(&db, &chat.id)
            .unwrap()
            .join(id.to_string());
        std::fs::create_dir_all(&dir).unwrap();
        let mut record = json!({
            "id":id, "conversationId":chat.id, "label":"worker", "mode":"git_worktree", "status":"ready",
            "summary":"report notes.md | 1", "source":std::fs::canonicalize(&root).unwrap(),
        });
        let save =
            |record: &Value| std::fs::write(dir.join("record.json"), record.to_string()).unwrap();
        save(&record);
        std::fs::write(
            dir.join("candidate.patch"),
            "+confidentialPhrase\nGIT binary patch\nliteral 1234\nencodedbytes",
        )
        .unwrap();
        assert_eq!(list(&db, &chat.id).unwrap()[0]["canPreview"], false);
        assert!(preview(&db, &chat.id, id).is_err());
        record["affectedPaths"] = json!(["report notes.md"]);
        save(&record);
        let mut privacy = db.load_privacy_config().unwrap();
        privacy.redact_patterns.push(crate::privacy::RedactRule {
            name: "test".into(),
            pattern: "confidentialPhrase".into(),
            replacement: "[PRIVATE]".into(),
        });
        db.save_privacy_config(&privacy).unwrap();
        let visible = list(&db, &chat.id).unwrap();
        assert_eq!(visible[0]["canPreview"], true);
        assert!(visible[0].get("source").is_none());
        let diff = preview(&db, &chat.id, id).unwrap();
        assert!(diff["text"].as_str().unwrap().contains("[PRIVATE]"));
        assert!(!diff["text"].as_str().unwrap().contains("encodedbytes"));
        privacy.exclude_patterns.push("**/report notes.md".into());
        db.save_privacy_config(&privacy).unwrap();
        let hidden = list(&db, &chat.id).unwrap();
        assert_eq!(hidden[0]["canPreview"], false);
        assert_eq!(hidden[0]["summary"], "");
        assert!(preview(&db, &chat.id, id).is_err());
    }
}
