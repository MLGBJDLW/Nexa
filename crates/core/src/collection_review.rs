//! Per-claim evidence and reviewed observation origins. Store excerpt offsets
//! only. Resolve them against the collection ledger at each read.
use crate::{
    db::Database,
    error::CoreError,
    evidence::EvidenceRef,
    evidence_collections::{CollectedEvidence, EvidenceCollection},
};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

mod report;
#[cfg(test)]
mod tests;
pub use report::{inspect_report, ReportInspection, ReportRegistration};

fn invalid(msg: &str) -> CoreError {
    CoreError::InvalidInput(msg.into())
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClaimInput {
    pub sentence: String,
    pub passages: Vec<PassageInput>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PassageInput {
    pub block_id: String,
    pub revision: String,
    pub quote: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Claim {
    pub id: String,
    pub sentence: String,
    pub revision: i64,
    pub passages: Vec<ClaimPassage>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClaimPassage {
    pub reference: EvidenceRef,
    pub title: String,
    pub quote: String,
    /// Index of the reviewed original observation. A self-reference is first-hand.
    pub origin: Option<usize>,
    pub reason: Option<String>,
    pub comparison: Option<EvidenceRef>,
    pub comparison_missing: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ComparisonInput {
    pub claim_id: String,
    pub revision: i64,
    pub position: usize,
    pub passage: Option<PassageIdentity>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PassageIdentity {
    pub block_id: String,
    pub revision: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OriginInput {
    pub claim_id: String,
    pub revision: i64,
    pub position: usize,
    pub origin: Option<usize>,
    pub reason: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CollectionReview {
    pub claims: Vec<Claim>,
    pub reports: Vec<ReportRegistration>,
}

fn exact_span(source: &str, quote: &str) -> Result<(usize, usize), CoreError> {
    let quote = quote.trim();
    if quote.is_empty() || quote.len() > 48_000 {
        return Err(invalid("Choose a nonempty passage of at most 48 KB."));
    }
    let mut matches = source.match_indices(quote);
    let Some((start, _)) = matches.next() else {
        return Err(invalid("The quoted text was not found in the source."));
    };
    if matches.next().is_some() {
        return Err(invalid(
            "This quotation occurs more than once. Include surrounding words.",
        ));
    }
    Ok((start, start + quote.len()))
}

fn find_item<'a>(
    collection: &'a EvidenceCollection,
    block: &str,
    revision: &str,
) -> Option<&'a CollectedEvidence> {
    collection.items.iter().find(|i| {
        i.reference.block_id.to_string() == block
            && i.reference.revision == revision
            && !i.content.is_empty()
    })
}

impl Database {
    pub fn set_claim_comparison(
        &self,
        collection_id: &str,
        input: ComparisonInput,
    ) -> Result<(), CoreError> {
        let collection = self.get_evidence_collection(collection_id)?;
        if let Some(p) = &input.passage {
            find_item(&collection, &p.block_id, &p.revision)
                .ok_or_else(|| invalid("Comparison source unavailable."))?;
        }
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        if load_passages(&tx, &collection, &input.claim_id)?
            .and_then(|p| p.get(input.position).map(|_| ()))
            .is_none()
        {
            return Err(invalid("Source unavailable."));
        }
        let count=tx.execute("UPDATE collection_claims SET revision=revision+1 WHERE id=?1 AND collection_id=?2 AND revision=?3",params![input.claim_id,collection_id,input.revision])?;
        if count != 1 {
            return Err(invalid("The claim changed. Refresh before saving."));
        }
        tx.execute("UPDATE collection_claim_passages SET comparison_block=?3,comparison_revision=?4 WHERE claim_id=?1 AND position=?2",params![input.claim_id,input.position,input.passage.as_ref().map(|p|&p.block_id),input.passage.as_ref().map(|p|&p.revision)])?;
        tx.commit()?;
        Ok(())
    }
    pub fn add_collection_claim(
        &self,
        collection_id: &str,
        input: ClaimInput,
    ) -> Result<String, CoreError> {
        let sentence = input.sentence.trim();
        if sentence.is_empty()
            || sentence.chars().count() > 1000
            || sentence.contains(['\n', '\r'])
            || !(1..=12).contains(&input.passages.len())
        {
            return Err(invalid(
                "Enter one statement and select one to twelve passages.",
            ));
        }
        let collection = self.get_evidence_collection(collection_id)?;
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        let id = uuid::Uuid::new_v4().simple().to_string();
        let count: i64 = tx.query_row(
            "SELECT count(*) FROM collection_claims WHERE collection_id=?1",
            [collection_id],
            |r| r.get(0),
        )?;
        if count >= 100 {
            return Err(invalid(
                "This collection has reached its 100-statement limit.",
            ));
        }
        tx.execute(
            "INSERT INTO collection_claims(id,collection_id,sentence) VALUES(?1,?2,?3)",
            params![id, collection_id, sentence],
        )?;
        for (pos, p) in input.passages.iter().enumerate() {
            let item = find_item(&collection, &p.block_id, &p.revision)
                .ok_or_else(|| invalid("Source unavailable."))?;
            let (start, end) = exact_span(&item.content, &p.quote)?;
            let available:i64=tx.query_row("SELECT EXISTS(SELECT 1 FROM evidence_records WHERE chunk_id=?1 AND revision=?2 AND block_hash=?3 AND source_id=?4 AND document_hash=?5)",params![p.block_id,p.revision,item.reference.content_hash,item.reference.source_id.to_string(),item.reference.document_hash],|r|r.get(0))?;
            if available == 0 {
                return Err(invalid("Source unavailable."));
            }
            tx.execute("INSERT INTO collection_claim_passages(claim_id,position,collection_id,block_id,revision,quote_start,quote_end) VALUES(?1,?2,?3,?4,?5,?6,?7)",params![id,pos,collection_id,p.block_id,p.revision,start,end])?;
        }
        tx.commit()?;
        Ok(id)
    }

    pub fn collection_review(&self, collection_id: &str) -> Result<CollectionReview, CoreError> {
        let c = self.get_evidence_collection(collection_id)?;
        let conn = self.conn();
        let mut stmt=conn.prepare("SELECT id,sentence,revision FROM collection_claims WHERE collection_id=?1 ORDER BY rowid")?;
        let rows = stmt.query_map([collection_id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
            ))
        })?;
        let mut claims = Vec::new();
        for row in rows {
            let (id, sentence, revision) = row?;
            if let Some(passages) = load_passages(&conn, &c, &id)? {
                claims.push(Claim {
                    id,
                    sentence,
                    revision,
                    passages,
                });
            }
        }
        let mut stmt = conn.prepare(
            "SELECT id,path FROM collection_reports WHERE collection_id=?1 ORDER BY rowid DESC",
        )?;
        let reports = stmt
            .query_map([collection_id], |r| {
                Ok(ReportRegistration {
                    id: r.get(0)?,
                    path: r.get(1)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(CollectionReview { claims, reports })
    }

    pub fn set_observation_origin(
        &self,
        collection_id: &str,
        input: OriginInput,
    ) -> Result<(), CoreError> {
        let c = self.get_evidence_collection(collection_id)?;
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        let passages = load_passages(&tx, &c, &input.claim_id)?
            .ok_or_else(|| invalid("Source unavailable."))?;
        let p = passages
            .get(input.position)
            .ok_or_else(|| invalid("Invalid passage."))?;
        let mut span = None;
        if let Some(origin) = input.origin {
            let parent = passages
                .get(origin)
                .ok_or_else(|| invalid("Invalid original observation."))?;
            if origin != input.position && parent.origin != Some(origin) {
                return Err(invalid(
                    "First confirm the original observation and its supporting words.",
                ));
            }
            span = Some(exact_span(&p.quote, &input.reason)?);
        }
        let updated=tx.execute("UPDATE collection_claims SET revision=revision+1 WHERE id=?1 AND collection_id=?2 AND revision=?3",params![input.claim_id,collection_id,input.revision])?;
        if updated != 1 {
            return Err(invalid("The claim changed. Refresh before saving."));
        }
        // A changed root invalidates dependent decisions. Each derived observation
        // must reference a currently confirmed first-hand source.
        if input.origin != Some(input.position) {
            tx.execute("UPDATE collection_claim_passages SET origin=NULL,reason_start=NULL,reason_end=NULL WHERE claim_id=?1 AND origin=?2",params![input.claim_id,input.position])?;
        }
        tx.execute("UPDATE collection_claim_passages SET origin=?3,reason_start=?4,reason_end=?5 WHERE claim_id=?1 AND position=?2",params![input.claim_id,input.position,input.origin,span.map(|s|s.0),span.map(|s|s.1)])?;
        tx.commit()?;
        Ok(())
    }

    pub fn delete_collection_claim(&self, collection_id: &str, id: &str) -> Result<(), CoreError> {
        self.conn().execute(
            "DELETE FROM collection_claims WHERE collection_id=?1 AND id=?2",
            params![collection_id, id],
        )?;
        Ok(())
    }
}

fn load_passages(
    conn: &Connection,
    c: &EvidenceCollection,
    id: &str,
) -> Result<Option<Vec<ClaimPassage>>, CoreError> {
    let mut stmt=conn.prepare("SELECT p.block_id,p.revision,p.quote_start,p.quote_end,p.origin,p.reason_start,p.reason_end,p.comparison_block,p.comparison_revision FROM collection_claim_passages p JOIN collection_claims c ON c.id=p.claim_id WHERE p.claim_id=?1 AND c.collection_id=?2 ORDER BY p.position")?;
    let mut rows = stmt.query(params![id, c.summary.id])?;
    let mut passages = Vec::new();
    while let Some(row) = rows.next()? {
        let Some(item) = find_item(c, &row.get::<_, String>(0)?, &row.get::<_, String>(1)?) else {
            return Ok(None);
        };
        let exists:bool=conn.query_row("SELECT EXISTS(SELECT 1 FROM evidence_records WHERE source_id=?1 AND chunk_id=?2 AND revision=?3 AND block_hash=?4 AND document_hash=?5)",params![item.reference.source_id.to_string(),item.reference.block_id.to_string(),item.reference.revision,item.reference.content_hash,item.reference.document_hash],|r|r.get(0))?;
        if !exists {
            return Ok(None);
        }
        let Some(quote) = item
            .content
            .get(row.get::<_, usize>(2)?..row.get::<_, usize>(3)?)
        else {
            return Ok(None);
        };
        let reason = match (
            row.get::<_, Option<usize>>(5)?,
            row.get::<_, Option<usize>>(6)?,
        ) {
            (Some(s), Some(e)) => quote.get(s..e).map(str::to_owned),
            _ => None,
        };
        let target = row
            .get::<_, Option<String>>(7)?
            .zip(row.get::<_, Option<String>>(8)?);
        let comparison = target
            .as_ref()
            .and_then(|(block, rev)| find_item(c, block, rev))
            .map(|i| i.reference.clone());
        let comparison_missing = target.is_some() && comparison.is_none();
        passages.push(ClaimPassage {
            reference: item.reference.clone(),
            title: item.title.clone(),
            quote: quote.into(),
            origin: row.get(4)?,
            reason,
            comparison,
            comparison_missing,
        });
    }
    Ok((!passages.is_empty()).then_some(passages))
}
