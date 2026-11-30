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
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PassageAnchor {
    pub source_id: Option<String>,
    pub document_hash: Option<String>,
    pub page: Option<u32>,
}

impl Database {
    pub fn resolve_collection_passage(
        &self,
        document_id: Option<&str>,
        path: Option<&str>,
        quote: &str,
        anchor: &PassageAnchor,
    ) -> Result<Option<EvidenceRef>, CoreError> {
        let document = match (document_id, path, anchor.source_id.as_deref()) {
            (Some(id), _, _) => Some(id.to_owned()),
            (None, Some(path), Some(source)) => {
                self.get_document_in_source(source, path)?.map(|doc| doc.id)
            }
            (None, Some(path), None) => self.get_document_by_path(path)?.map(|doc| doc.0),
            _ => {
                return Err(CoreError::InvalidInput(
                    "Choose an indexed document.".into(),
                ))
            }
        };
        let Some(document) = document else {
            return Ok(None);
        };
        let sql = "SELECT c.id, d.index_revision, d.content_hash, c.content_hash FROM documents d JOIN chunks c ON c.document_id=d.id
            WHERE d.id=?1 AND (?2='' OR instr(c.content,?2)>0)
            AND (?3 IS NULL OR d.source_id=?3) AND (?4 IS NULL OR d.content_hash=?4)
            AND (?5 IS NULL OR CASE WHEN json_valid(c.metadata_json) THEN
                COALESCE(json_extract(c.metadata_json,'$.locator.page'), json_extract(c.metadata_json,'$.locator.slide')) END=?5)
            ORDER BY c.chunk_index,c.id LIMIT ?6";
        // A repeated quotation does not identify a unique passage. Open the
        // reader for manual selection instead of attributing it to the first hit.
        let matches = {
            let conn = self.conn();
            let mut stmt = conn.prepare(sql)?;
            let rows = stmt.query_map(
                params![
                    document,
                    quote,
                    anchor.source_id,
                    anchor.document_hash,
                    anchor.page,
                    if quote.is_empty() { 1 } else { 2 }
                ],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                    ))
                },
            )?;
            rows.collect::<Result<Vec<_>, _>>()?
        };
        match matches.as_slice() {
            [(id, revision, doc_hash, block_hash)] => {
                Ok(crate::search::get_evidence_card(self, id)?
                    .evidence_ref
                    .filter(|reference| {
                        &reference.revision == revision
                            && &reference.document_hash == doc_hash
                            && &reference.content_hash == block_hash
                    }))
            }
            _ => Ok(None),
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn repeated_quotes_require_a_matching_source_revision_and_page() {
        let db = Database::open_memory().unwrap();
        let source = uuid::Uuid::new_v4().to_string();
        let document = uuid::Uuid::new_v4().to_string();
        {
            let conn = db.conn();
            conn.execute(
                "INSERT INTO sources(id,root_path) VALUES(?1,'/test')",
                [&source],
            )
            .unwrap();
            conn.execute("INSERT INTO documents(id,source_id,path,modified_at,content_hash) VALUES(?1,?2,'/test/report.pdf','now','raw')", params![document, source]).unwrap();
            for page in 1..=2 {
                conn.execute("INSERT INTO chunks(id,document_id,chunk_index,content,start_offset,end_offset,line_start,line_end,content_hash,metadata_json)
                    VALUES(?1,?2,?3,'repeated text',0,13,1,1,'block',?4)",
                    params![uuid::Uuid::new_v4().to_string(), document, page, serde_json::json!({"locator": {"kind":"pdf","page":page}}).to_string()]).unwrap();
            }
        }
        let lookup = |anchor: &PassageAnchor| {
            db.resolve_collection_passage(Some(&document), None, "repeated", anchor)
                .unwrap()
        };
        let mut anchor = PassageAnchor {
            source_id: Some(source),
            document_hash: Some("raw".into()),
            page: None,
        };
        assert!(lookup(&anchor).is_none());
        anchor.page = Some(2);
        assert!(matches!(
            lookup(&anchor).unwrap().locator,
            crate::evidence::EvidenceLocator::Pdf { page: 2, .. }
        ));
        anchor.document_hash = Some("stale".into());
        assert!(lookup(&anchor).is_none());
    }
}
