//! Source-owned saved field-extraction instructions, document membership and per-cell decisions.
use crate::{db::Database, error::CoreError};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExportRevision {
    id: String,
    revision: i64,
    documents: std::collections::BTreeMap<String, String>,
}

pub fn publish_if_current(
    db: &Database,
    expected: &ExportRevision,
    publish: impl FnOnce() -> Result<(), CoreError>,
) -> Result<(), CoreError> {
    let mut conn = db.conn();
    // Retain writer authority until the user-selected file has been atomically published.
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let saved: Option<(String, String)> = tx
        .query_row(
            "SELECT source_id, state_json FROM extraction_batches WHERE id=?1 AND revision=?2",
            params![expected.id, expected.revision],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let (source, raw) = saved.ok_or_else(|| {
        CoreError::Conflict("The extraction batch changed before export. Refresh it.".into())
    })?;
    let state: serde_json::Value = serde_json::from_str(&raw)?;
    let docs = state["documents"]
        .as_array()
        .ok_or_else(|| CoreError::InvalidInput("Invalid extraction batch".into()))?;
    if docs.len() != expected.documents.len() || docs.is_empty() {
        return Err(CoreError::Conflict(
            "Extraction membership changed before export".into(),
        ));
    }
    for doc in docs {
        let id = doc.as_str().unwrap_or_default();
        let revision: Option<String> = tx
            .query_row(
                "SELECT index_revision FROM documents WHERE source_id=?1 AND id=?2",
                params![source, id],
                |r| r.get(0),
            )
            .optional()?;
        if revision.is_none() || revision.as_ref() != expected.documents.get(id) {
            return Err(CoreError::Conflict(
                "An extraction source changed or was removed before export".into(),
            ));
        }
    }
    publish()?;
    tx.commit()?;
    Ok(())
}

#[derive(Deserialize, Serialize, Clone)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Batch {
    pub id: String,
    pub title: String,
    pub source_id: String,
    pub revision: i64,
    pub state: serde_json::Value,
}
pub fn list(db: &Database, source_id: &str) -> Result<Vec<Batch>, CoreError> {
    let conn = db.conn();
    let mut stmt=conn.prepare("SELECT id,title,source_id,revision,state_json FROM extraction_batches WHERE source_id=?1 ORDER BY updated_at DESC,id")?;
    let data = stmt
        .query_map([source_id], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get::<_, String>(4)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    data.into_iter()
        .map(|(id, title, source_id, revision, state)| {
            Ok(Batch {
                id,
                title,
                source_id,
                revision,
                state: serde_json::from_str(&state)?,
            })
        })
        .collect()
}
pub(crate) fn redact(
    conn: &rusqlite::Connection,
    config: &crate::privacy::PrivacyConfig,
) -> Result<(), CoreError> {
    let mut stmt = conn.prepare("SELECT id,title,state_json FROM extraction_batches")?;
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    for (id, title, json) in rows {
        let mut state: serde_json::Value = serde_json::from_str(&json)?;
        if let Some(fields) = state["fields"].as_array_mut() {
            for f in fields {
                for key in ["label", "unit"] {
                    if let Some(text) = f[key].as_str() {
                        f[key] =
                            crate::privacy::redact_content(text, &config.redact_patterns).into();
                    }
                }
                f["examples"] = serde_json::json!([]);
            }
        }
        state["decisions"] = serde_json::json!({});
        state["versions"] = serde_json::json!({});
        state["released"] = "".into();
        state["previewed"] = "".into();
        conn.execute(
            "UPDATE extraction_batches SET title=?2,state_json=?3,revision=revision+1 WHERE id=?1",
            params![
                id,
                crate::privacy::redact_content(&title, &config.redact_patterns),
                serde_json::to_string(&state)?
            ],
        )?;
    }
    Ok(())
}
pub fn save(db: &Database, mut batch: Batch) -> Result<Batch, CoreError> {
    let json = serde_json::to_string(&batch.state)?;
    let docs = batch
        .state
        .get("documents")
        .and_then(|d| d.as_array())
        .ok_or_else(|| CoreError::InvalidInput("Missing extraction documents".into()))?;
    let fields = batch
        .state
        .get("fields")
        .and_then(|d| d.as_array())
        .ok_or_else(|| CoreError::InvalidInput("Missing extraction fields".into()))?;
    if uuid::Uuid::parse_str(&batch.id).is_err()
        || batch.title.trim().is_empty()
        || batch.title.chars().count() > 120
        || json.len() > 512 * 1024
        || docs.is_empty()
        || docs.len() > 64
        || fields.is_empty()
        || fields.len() > 12
    {
        return Err(CoreError::InvalidInput(
            "Invalid extraction batch or size limit exceeded".into(),
        ));
    }
    let mut conn = db.conn();
    let tx = conn.transaction()?;
    for doc in docs {
        let Some(id) = doc.as_str() else {
            return Err(CoreError::InvalidInput("Invalid document ID".into()));
        };
        if !tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM documents WHERE id=?1 AND source_id=?2)",
            params![id, batch.source_id],
            |r| r.get::<_, bool>(0),
        )? {
            return Err(CoreError::Conflict(
                "Document was removed from the selected Source".into(),
            ));
        }
    }
    if batch.revision==0 {
        tx.execute("INSERT INTO extraction_batches(id,title,source_id,state_json) VALUES(?1,?2,?3,?4)",params![batch.id,batch.title.trim(),batch.source_id,json])?;
    } else if tx.execute("UPDATE extraction_batches SET title=?2,state_json=?3,revision=revision+1,updated_at=CURRENT_TIMESTAMP WHERE id=?1 AND source_id=?4 AND revision=?5",params![batch.id,batch.title.trim(),json,batch.source_id,batch.revision])?!=1 { return Err(CoreError::Conflict("Extraction batch changed; reload before saving".into())); }
    tx.commit()?;
    batch.revision += 1;
    Ok(batch)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn document_excludes_only_index_overlap_and_keeps_original_references() {
        let dir = tempfile::tempdir().unwrap();
        let db = Database::new(&dir.path().join("index.sqlite")).unwrap();
        let root = dir.path().join("docs");
        std::fs::create_dir(&root).unwrap();
        let sections = [
            "零件甲\n总价: 54 元",
            "中间信息\n税额: 3 元",
            "零件乙\n总价: 54 元",
        ];
        std::fs::write(root.join("quotes.txt"), sections.join("\n\n")).unwrap();
        let source = db
            .add_source(crate::sources::CreateSourceInput {
                root_path: root.display().to_string(),
                include_globs: vec!["**/*.txt".into()],
                exclude_globs: vec![],
                watch_enabled: false,
            })
            .unwrap()
            .id
            .to_string();
        crate::ingest::scan_source(&db, &source).unwrap();
        let id: String = db
            .conn()
            .query_row(
                "SELECT id FROM documents WHERE source_id=?1",
                [&source],
                |r| r.get(0),
            )
            .unwrap();
        let extracted = document(&db, &source, &id).unwrap();
        assert!(!extracted.incomplete);
        assert_eq!(
            extracted
                .cards
                .iter()
                .map(|c| c.content.as_str())
                .collect::<Vec<_>>(),
            sections
        );
        for (index, card) in extracted.cards.iter().enumerate() {
            let original =
                crate::search::get_evidence_card(&db, &card.chunk_id.to_string()).unwrap();
            assert_eq!(card.evidence_ref, original.evidence_ref);
            if index > 0 {
                assert!(original.content.contains(sections[index - 1]));
                assert_ne!(original.content, card.content);
            }
        }
        // Damage the recorded offset without changing the UTF-8 source bytes.
        let second = extracted.cards[1].chunk_id.to_string();
        db.conn().execute(
            "UPDATE chunks SET metadata_json=json_set(metadata_json,'$.overlap_start',1) WHERE id=?1",
            [&second],
        ).unwrap();
        let damaged = document(&db, &source, &id).unwrap();
        assert!(damaged.incomplete);
        assert_eq!(
            damaged.cards[1].content,
            crate::search::get_evidence_card(&db, &second)
                .unwrap()
                .content
        );
    }

    #[test]
    fn invalid_overlap_metadata_keeps_the_review_text() {
        for offset in ["-", "-1", "100", "1.5", "true", "\"3\"", "1"] {
            let mut text = String::from("税额");
            assert!(!strip_index_overlap(&mut text, Some(offset)));
            assert_eq!(text, "税额");
        }
        let mut text = String::from("税额");
        assert!(strip_index_overlap(&mut text, None));
        assert_eq!(text, "税额");
        assert!(strip_index_overlap(&mut text, Some("3")));
        assert_eq!(text, "额");
    }

    #[test]
    fn extraction_batch_round_trip_checks_source_and_competing_writes() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("docs");
        std::fs::create_dir(&root).unwrap();
        std::fs::write(root.join("quote.txt"), "Total: USD 54").unwrap();
        let path = dir.path().join("test.sqlite");
        let db = Database::new(&path).unwrap();
        let source = db
            .add_source(crate::sources::CreateSourceInput {
                root_path: root.display().to_string(),
                include_globs: vec!["**/*.txt".into()],
                exclude_globs: vec![],
                watch_enabled: false,
            })
            .unwrap();
        let source = source.id.to_string();
        crate::ingest::scan_source(&db, &source).unwrap();
        let id: String = db
            .conn()
            .query_row(
                "SELECT id FROM documents WHERE source_id=?1",
                [&source],
                |r| r.get(0),
            )
            .unwrap();
        let document = super::document(&db, &source, &id).unwrap();
        assert!(!document.incomplete);
        assert_eq!(document.cards.len(), 1);
        assert!(document.cards[0].content.contains("USD 54"));
        let batch = Batch {
            id: uuid::Uuid::new_v4().to_string(),
            title: "Quotes".into(),
            source_id: source.clone(),
            revision: 0,
            state: serde_json::json!({"fields":[{"id":"f","label":"Total","kind":"amount","unit":"USD","examples":[]}],"documents":[id],"decisions":{}}),
        };
        let saved = save(&db, batch).unwrap();
        drop(db);
        let db = Database::new(&path).unwrap();
        let mut resumed = list(&db, &source).unwrap().remove(0);
        assert_eq!(resumed.revision, saved.revision);
        let published = std::cell::Cell::new(0);
        let token = ExportRevision {
            id: resumed.id.clone(),
            revision: resumed.revision,
            documents: [(id.clone(), document.revision)].into_iter().collect(),
        };
        publish_if_current(&db, &token, || {
            published.set(published.get() + 1);
            Ok(())
        })
        .unwrap();
        resumed.title = "Updated".into();
        assert_eq!(save(&db, resumed).unwrap().revision, 2);
        assert!(save(&db, saved).is_err());
        assert!(publish_if_current(&db, &token, || {
            published.set(published.get() + 1);
            Ok(())
        })
        .is_err());
        assert_eq!(published.get(), 1);
        assert!(super::document(&db, "different-source", &id).is_err());
        db.conn()
            .execute("DELETE FROM sources WHERE id=?1", [&source])
            .unwrap();
        assert!(list(&db, &source).unwrap().is_empty());
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Document {
    pub id: String,
    pub title: String,
    pub path: String,
    pub revision: String,
    pub incomplete: bool,
    pub cards: Vec<crate::models::EvidenceCard>,
}
// The index records the UTF-8 byte length of the copied prefix. Absent metadata
// is normal for older documents and first chunks. Keep the original text for
// review if a recorded boundary is invalid.
fn strip_index_overlap(content: &mut String, recorded: Option<&str>) -> bool {
    let Some(recorded) = recorded else {
        return true;
    };
    let Ok(offset) = recorded.parse::<usize>() else {
        return false;
    };
    if !content.is_char_boundary(offset) {
        return false;
    }
    content.replace_range(..offset, "");
    true
}

pub fn document(db: &Database, source_id: &str, id: &str) -> Result<Document, CoreError> {
    let conn = db.conn();
    let (title,path,revision):(String,String,String)=conn.query_row("SELECT COALESCE(title,path),path,index_revision FROM documents WHERE id=?1 AND source_id=?2",params![id,source_id],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).optional()?.ok_or_else(||CoreError::NotFound("Extraction source document unavailable".into()))?;
    let mut stmt = conn.prepare(
        "SELECT id, length(content),
                CASE WHEN json_valid(metadata_json) THEN metadata_json -> '$.overlap_start'
                     WHEN metadata_json IS NOT NULL THEN 'invalid' END
         FROM chunks
         WHERE document_id=?1 AND kind NOT IN ('summary','visual_artifact')
         ORDER BY chunk_index LIMIT 257",
    )?;
    let rows = stmt
        .query_map([id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, usize>(1)?,
                r.get::<_, Option<String>>(2)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    drop(stmt);
    drop(conn);
    let mut cards = Vec::new();
    let mut chars = 0;
    let mut incomplete = rows.is_empty();
    for (index, (chunk, length, overlap)) in rows.into_iter().enumerate() {
        chars += length;
        if index >= 256 || chars > 500_000 {
            incomplete = true;
            break;
        }
        let mut card = crate::search::get_evidence_card(db, &chunk)?;
        if card.evidence_ref.as_ref().is_none_or(|r| {
            r.revision != revision
                || r.source_id.to_string() != source_id
                || r.document_id.to_string() != id
                || r.status != "current"
        }) {
            return Err(CoreError::Conflict(
                "Document changed during extraction".into(),
            ));
        }
        if !strip_index_overlap(&mut card.content, overlap.as_deref()) {
            incomplete = true;
        }
        cards.push(card);
    }
    let current: Option<String> = db
        .conn()
        .query_row(
            "SELECT index_revision FROM documents WHERE id=?1 AND source_id=?2",
            params![id, source_id],
            |r| r.get(0),
        )
        .optional()?;
    if current.as_deref() != Some(&revision) {
        return Err(CoreError::Conflict(
            "Document changed during extraction".into(),
        ));
    }
    Ok(Document {
        id: id.into(),
        title,
        path,
        revision,
        incomplete,
        cards,
    })
}
