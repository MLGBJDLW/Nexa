//! User-owned evidence baskets. Keep references in the basket and resolve text
//! from the evidence ledger so source removal and privacy changes take effect.
use crate::{db::Database, error::CoreError, evidence::EvidenceRef};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CollectionSummary {
    pub id: String,
    pub title: String,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CollectedEvidence {
    pub reference: EvidenceRef,
    pub title: String,
    pub path: String,
    pub content: String,
    pub assessment: EvidenceAssessment,
}
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum EvidenceAssessment {
    #[default]
    Unreviewed,
    Supports,
    Uncertain,
    Conflicts,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EvidenceCollection {
    pub summary: CollectionSummary,
    pub items: Vec<CollectedEvidence>,
}
impl Database {
    pub fn resolve_collection_passage(
        &self,
        document_id: Option<&str>,
        path: Option<&str>,
        quote: &str,
    ) -> Result<Option<EvidenceRef>, CoreError> {
        let (column, value) = match (document_id, path) {
            (Some(id), _) => ("d.id", id),
            (None, Some(path)) => ("d.path", path),
            _ => {
                return Err(CoreError::InvalidInput(
                    "Choose an indexed document.".into(),
                ))
            }
        };
        let sql = format!("SELECT c.id FROM documents d JOIN chunks c ON c.document_id=d.id
            WHERE {column}=?1 AND (?2='' OR instr(c.content,?2)>0) ORDER BY c.chunk_index,c.id LIMIT 1");
        let chunk: Option<String> = self
            .conn()
            .query_row(&sql, params![value, quote], |r| r.get(0))
            .optional()?;
        match chunk {
            Some(id) => Ok(crate::search::get_evidence_card(self, &id)?.evidence_ref),
            None => Ok(None),
        }
    }

    pub fn create_evidence_collection(&self, title: &str) -> Result<CollectionSummary, CoreError> {
        let title = title.trim();
        if title.is_empty() {
            return Err(CoreError::InvalidInput("Enter a collection title.".into()));
        }
        let summary = CollectionSummary {
            id: uuid::Uuid::new_v4().to_string(),
            title: title.into(),
        };
        self.conn().execute(
            "INSERT INTO evidence_collections(id,title) VALUES (?1,?2)",
            params![summary.id, summary.title],
        )?;
        Ok(summary)
    }
    pub fn list_evidence_collections(&self) -> Result<Vec<CollectionSummary>, CoreError> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT id,title FROM evidence_collections ORDER BY title COLLATE NOCASE,id",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(CollectionSummary {
                id: r.get(0)?,
                title: r.get(1)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
    pub fn get_evidence_collection(&self, id: &str) -> Result<EvidenceCollection, CoreError> {
        let conn = self.conn();
        let tx = conn.unchecked_transaction()?;
        let title = tx
            .query_row(
                "SELECT title FROM evidence_collections WHERE id=?1",
                [id],
                |r| r.get(0),
            )
            .optional()?
            .ok_or_else(|| CoreError::NotFound("Collection no longer exists.".into()))?;
        let mut stmt = tx.prepare("SELECT i.reference_json, i.assessment,
            (SELECT json_array(e.document_title,e.document_path,e.content,e.status)
             FROM evidence_records e WHERE e.chunk_id=i.block_id AND e.revision=i.revision
             AND e.source_id=i.source_id AND e.block_hash=json_extract(i.reference_json,'$.contentHash')
             ORDER BY (e.status='current') DESC,e.archived_at DESC LIMIT 1)
            FROM evidence_collection_items i WHERE i.collection_id=?1 ORDER BY i.rowid")?;
        let records = stmt.query_map([id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<String>>(2)?,
            ))
        })?;
        let mut items = Vec::new();
        for record in records {
            let (reference, assessment, resolved) = record?;
            let mut reference: EvidenceRef = serde_json::from_str(&reference)?;
            let (title, path, content, status): (Option<String>, String, String, String) =
                match resolved {
                    Some(value) => serde_json::from_str(&value)?,
                    None => (None, String::new(), String::new(), "missing".into()),
                };
            reference.status = status;
            items.push(CollectedEvidence {
                reference,
                title: title.unwrap_or_else(|| path.clone()),
                path,
                content,
                assessment: serde_json::from_value(assessment.into())?,
            });
        }
        drop(stmt);
        tx.commit()?;
        Ok(EvidenceCollection {
            summary: CollectionSummary {
                id: id.into(),
                title,
            },
            items,
        })
    }
    pub fn save_collection_evidence(
        &self,
        id: &str,
        reference: &EvidenceRef,
    ) -> Result<(), CoreError> {
        let card = crate::search::resolve_evidence_ref(self, reference)?;
        let canonical = card
            .evidence_ref
            .ok_or_else(|| CoreError::NotFound("Evidence unavailable.".into()))?;
        if canonical.document_hash != reference.document_hash {
            return Err(CoreError::InvalidInput(
                "The evidence revision changed.".into(),
            ));
        }
        self.conn().execute("INSERT INTO evidence_collection_items(collection_id,source_id,block_id,revision,reference_json)
            VALUES (?1,?2,?3,?4,?5) ON CONFLICT(collection_id,block_id,revision) DO NOTHING",
            params![id,canonical.source_id.to_string(),canonical.block_id.to_string(),canonical.revision,serde_json::to_string(&canonical)?])?;
        Ok(())
    }
    pub fn review_collection_evidence(
        &self,
        id: &str,
        reference: &EvidenceRef,
        assessment: Option<EvidenceAssessment>,
    ) -> Result<(), CoreError> {
        let key = params![id, reference.block_id.to_string(), reference.revision];
        let changed = if let Some(value) = assessment {
            let value = serde_json::to_value(value)?;
            self.conn().execute("UPDATE evidence_collection_items SET assessment=?4 WHERE collection_id=?1 AND block_id=?2 AND revision=?3",
                params![id,reference.block_id.to_string(),reference.revision,value.as_str()])?
        } else {
            self.conn().execute("DELETE FROM evidence_collection_items WHERE collection_id=?1 AND block_id=?2 AND revision=?3",key)?
        };
        if changed == 0 {
            return Err(CoreError::NotFound(
                "Collection item no longer exists.".into(),
            ));
        }
        Ok(())
    }
    pub fn delete_evidence_collection(&self, id: &str) -> Result<(), CoreError> {
        self.conn()
            .execute("DELETE FROM evidence_collections WHERE id=?1", [id])?;
        Ok(())
    }
}
