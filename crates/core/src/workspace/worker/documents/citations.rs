use super::WorkerIsolationLease;
use crate::{citations::extract_citations_limited, db::Database, error::CoreError};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;

const MAX_CITATIONS: usize = 128;
const MAX_MARKER_BYTES: usize = 128;

#[derive(Serialize, Deserialize)]
struct Citation {
    id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    source: Option<String>,
}

/// Match only active index rows within the authorized scope. The result
/// contains no title, file path or excerpt from a cited document.
fn indexed(
    db: &Database,
    ids: &[String],
    sources: &[String],
) -> Result<HashMap<String, String>, CoreError> {
    if ids.is_empty() || sources.is_empty() {
        return Ok(HashMap::new());
    }
    let connection = db.conn();
    let mut statement = connection.prepare_cached(
        "SELECT c.id, d.source_id FROM chunks c JOIN documents d ON c.document_id=d.id
         WHERE c.id IN (SELECT value FROM json_each(?1))
           AND d.source_id IN (SELECT value FROM json_each(?2))",
    )?;
    let matches = statement
        .query_map(
            rusqlite::params![serde_json::to_string(ids)?, serde_json::to_string(sources)?],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?
        .collect::<Result<_, _>>()?;
    Ok(matches)
}

pub(super) fn capture(
    db: &Database,
    conversation: &str,
    lease: &WorkerIsolationLease,
    text: &str,
) -> Result<(Value, bool), CoreError> {
    let mut ids = extract_citations_limited(text, MAX_CITATIONS + 1);
    if ids.is_empty() {
        return Ok((Value::Null, false));
    }
    let partial = ids.len() > MAX_CITATIONS || ids.iter().any(|id| id.len() > MAX_MARKER_BYTES);
    ids.truncate(MAX_CITATIONS);
    ids.retain(|id| id.len() <= MAX_MARKER_BYTES);
    let mut sources = db.get_effective_conversation_source_scope(conversation)?;
    sources.retain(|id| lease.document_sources.contains(id));
    let mut matches = indexed(db, &ids, &sources)?;
    let snapshot = ids
        .into_iter()
        .map(|id| {
            let source = if lease
                .document_chunks
                .as_ref()
                .is_none_or(|allowed| allowed.contains(&id))
            {
                matches.remove(&id)
            } else {
                None
            };
            Citation { id, source }
        })
        .collect::<Vec<_>>();
    Ok((serde_json::to_value(snapshot)?, partial))
}

pub(super) fn review(
    db: &Database,
    conversation: &str,
    documents: &mut Value,
) -> Result<(), CoreError> {
    let Some(items) = documents["items"].as_array_mut() else {
        return Ok(());
    };
    for item in items {
        let Some(snapshot) = item
            .as_object_mut()
            .and_then(|obj| obj.remove("citationSnapshot"))
            .filter(|value| !value.is_null())
        else {
            continue;
        };
        let snapshot: Vec<Citation> = serde_json::from_value(snapshot)?;
        let granted: Vec<_> = snapshot
            .iter()
            .filter(|citation| citation.source.is_some())
            .map(|citation| citation.id.clone())
            .collect();
        let linked = db.get_effective_conversation_source_scope(conversation)?;
        let current = indexed(db, &granted, &linked)?;
        item["citations"] = serde_json::to_value(
            snapshot
                .into_iter()
                .map(|citation| {
                    let available = citation
                        .source
                        .as_ref()
                        .is_some_and(|source| current.get(&citation.id) == Some(source));
                    json!({"id":citation.id,"available":available})
                })
                .collect::<Vec<_>>(),
        )?;
    }
    Ok(())
}
