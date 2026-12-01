use super::{invalid, ClaimPassage, CoreError, Database, EvidenceRef, HashSet};
use quick_xml::{events::Event, Reader};
use rusqlite::{params, OptionalExtension};
use serde::Serialize;
use std::{
    collections::HashMap,
    fs::File,
    io::{Read, Seek},
    path::Path,
};

const MAX_XML: u64 = 12 * 1024 * 1024;

#[derive(Debug, Serialize)]
pub struct ReportRegistration {
    pub id: String,
    pub path: String,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportInspection {
    pub identity_matches: bool,
    pub document_hash: String,
    pub claims: Vec<ReportClaim>,
    pub unavailable: usize,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportClaim {
    pub sentence: String,
    pub actual: Option<String>,
    pub paragraph: Option<usize>,
    pub anchor_status: String,
    pub sources: Vec<SourceChange>,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceChange {
    pub old: EvidenceRef,
    pub old_quote: String,
    pub current: Option<EvidenceRef>,
    pub candidate_text: Option<String>,
    pub status: String,
}

#[derive(Default)]
pub struct Anchors(HashMap<String, Option<(usize, String)>>);

/// Read only the selected OOXML part, cap actual decompressed bytes, and fail
/// closed for duplicate, broken or cross-paragraph anchors.
pub fn inspect_report<R: Read + Seek>(input: R) -> Result<Anchors, CoreError> {
    let mut zip = zip::ZipArchive::new(input).map_err(|_| invalid("Invalid Word document."))?;
    let part = zip
        .by_name("word/document.xml")
        .map_err(|_| invalid("Word document part is missing."))?;
    let mut xml = String::new();
    part.take(MAX_XML + 1).read_to_string(&mut xml)?;
    if xml.len() as u64 > MAX_XML {
        return Err(invalid("Word document exceeds the review limit."));
    }
    let mut reader = Reader::from_str(&xml);
    let mut out = HashMap::new();
    let mut active: HashMap<String, (String, usize, String)> = HashMap::new();
    let mut para = 0;
    let mut in_para = false;
    let mut paragraph_text = String::new();
    let mut closed = Vec::new();
    loop {
        let e = reader
            .read_event()
            .map_err(|_| invalid("Invalid Word document XML."))?;
        match e {
            Event::Start(ref t) | Event::Empty(ref t)
                if t.local_name().as_ref() == b"bookmarkStart" && in_para =>
            {
                let attr = |name: &[u8]| {
                    t.attributes()
                        .flatten()
                        .find(|a| a.key.local_name().as_ref() == name)
                        .map(|a| String::from_utf8_lossy(&a.value).into_owned())
                };
                if let (Some(id), Some(name)) = (attr(b"id"), attr(b"name")) {
                    if name.len() == 37
                        && (name.starts_with("NexaC") || name.starts_with("NexaR"))
                        && name.as_bytes()[5..].iter().all(u8::is_ascii_hexdigit)
                    {
                        if out.len() + active.len() >= 256 || active.len() > 4 {
                            return Err(invalid("Too many report bookmarks."));
                        }
                        let duplicate =
                            out.contains_key(&name) || active.values().any(|(n, _, _)| n == &name);
                        if duplicate {
                            active.retain(|_, v| v.0 != name);
                            out.insert(name, None);
                        } else {
                            match active.entry(id) {
                                std::collections::hash_map::Entry::Vacant(slot) => {
                                    slot.insert((name, para, String::new()));
                                }
                                std::collections::hash_map::Entry::Occupied(slot) => {
                                    let (other, _, _) = slot.remove();
                                    out.insert(other, None);
                                    out.insert(name, None);
                                }
                            }
                        }
                    }
                }
            }
            Event::Start(ref t) | Event::Empty(ref t)
                if t.local_name().as_ref() == b"bookmarkEnd" =>
            {
                if let Some(a) = t
                    .attributes()
                    .flatten()
                    .find(|a| a.key.local_name().as_ref() == b"id")
                {
                    if let Some((name, p, text)) =
                        active.remove(String::from_utf8_lossy(&a.value).as_ref())
                    {
                        closed.push(name.clone());
                        out.insert(name, Some((p, text)));
                    }
                }
            }
            Event::Start(t) if t.local_name().as_ref() == b"p" => {
                para += 1;
                in_para = true;
                paragraph_text.clear();
                closed.clear();
            }
            Event::End(t) if t.local_name().as_ref() == b"p" => {
                in_para = false;
                for name in closed.drain(..) {
                    if let Some(Some((_, text))) = out.get_mut(&name) {
                        if *text != paragraph_text {
                            *text = paragraph_text.clone();
                        }
                    }
                }
                for (_, (name, _, _)) in active.drain() {
                    out.insert(name, None);
                }
            }
            Event::Start(t) if t.local_name().as_ref() == b"t" && in_para => {
                let raw = reader
                    .read_text(t.name())
                    .map_err(|_| invalid("Invalid Word text."))?;
                let raw = raw
                    .decode()
                    .map_err(|_| invalid("Invalid Word text encoding."))?;
                let value = quick_xml::escape::unescape(&raw)
                    .map_err(|_| invalid("Invalid Word character entity."))?;
                append_preview(&mut paragraph_text, &value);
                for (_, _, text) in active.values_mut() {
                    append_preview(text, &value);
                }
            }
            Event::Empty(t) if matches!(t.local_name().as_ref(), b"tab" | b"br") => {
                paragraph_text.push(if t.local_name().as_ref() == b"tab" {
                    '\t'
                } else {
                    '\n'
                });
                for (_, _, text) in active.values_mut() {
                    text.push(if t.local_name().as_ref() == b"tab" {
                        '\t'
                    } else {
                        '\n'
                    });
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    Ok(Anchors(out))
}

fn append_preview(text: &mut String, value: &str) {
    // The creation contract limits sentences to 1,000 characters. Bound long
    // replacement paragraphs on a UTF-8 boundary before retaining previews.
    let mut count = (8192_usize.saturating_sub(text.len())).min(value.len());
    while !value.is_char_boundary(count) {
        count -= 1;
    }
    text.push_str(&value[..count]);
}

impl Database {
    pub fn register_collection_report(
        &self,
        collection_id: &str,
        report_id: &str,
        path: &Path,
        anchors: &Anchors,
        publish: impl FnOnce() -> Result<(), CoreError>,
    ) -> Result<(), CoreError> {
        if uuid::Uuid::parse_str(report_id).is_err()
            || !anchors
                .0
                .get(&format!("NexaR{report_id}"))
                .is_some_and(Option::is_some)
        {
            return Err(invalid("Report identity missing."));
        }
        let state = self.collection_review(collection_id)?;
        let by_id: HashMap<_, _> = state.claims.iter().map(|c| (c.id.as_str(), c)).collect();
        let mut ids = Vec::new();
        for (name, span) in &anchors.0 {
            let Some(id) = name.strip_prefix("NexaC") else {
                continue;
            };
            let Some(claim) = by_id.get(id) else {
                return Err(invalid(
                    "A report source was revoked. Refresh and export again.",
                ));
            };
            if !span
                .as_ref()
                .is_some_and(|(_, text)| text == &claim.sentence)
            {
                return Err(invalid("Report sentence differs from its confirmed claim."));
            }
            ids.push(id.to_string());
        }
        if ids.is_empty() {
            return Err(invalid("The report has no confirmed sentences."));
        }
        ids.sort();
        let current_collection = self.get_evidence_collection(collection_id)?;
        let path = path
            .to_str()
            .ok_or_else(|| invalid("Invalid report path."))?;
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        for id in &ids {
            if super::load_passages(&tx, &current_collection, id)?.is_none() {
                return Err(invalid(
                    "A report source was revoked. Refresh and export again.",
                ));
            }
        }
        tx.execute("INSERT INTO collection_reports(id,collection_id,path,claim_ids) VALUES(?1,?2,?3,?4) ON CONFLICT(path) DO UPDATE SET id=excluded.id,collection_id=excluded.collection_id,claim_ids=excluded.claim_ids",params![report_id,collection_id,path,serde_json::to_string(&ids)?])?;
        publish()?;
        tx.commit()?;
        Ok(())
    }

    pub fn check_collection_report(
        &self,
        collection_id: &str,
        id: &str,
    ) -> Result<ReportInspection, CoreError> {
        let (path, ids): (String, String) = self.conn().query_row(
            "SELECT path,claim_ids FROM collection_reports WHERE collection_id=?1 AND id=?2",
            params![collection_id, id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        let ids: HashSet<String> = serde_json::from_str(&ids)?;
        let file = File::open(&path)?;
        if file.metadata()?.len() > 64 * 1024 * 1024 {
            return Err(invalid("Word document exceeds 64 MiB."));
        }
        let mut bytes = Vec::new();
        file.take(64 * 1024 * 1024 + 1).read_to_end(&mut bytes)?;
        if bytes.len() > 64 * 1024 * 1024 {
            return Err(invalid("Word document exceeds 64 MiB."));
        }
        let document_hash = blake3::hash(&bytes).to_hex().to_string();
        let anchors = inspect_report(std::io::Cursor::new(bytes))?;
        let identity_matches = anchors
            .0
            .get(&format!("NexaR{id}"))
            .is_some_and(Option::is_some);
        let mut claims = Vec::new();
        let state = self.collection_review(collection_id)?;
        for claim in state.claims.into_iter().filter(|c| ids.contains(&c.id)) {
            let entry = identity_matches
                .then(|| anchors.0.get(&format!("NexaC{}", claim.id)))
                .flatten()
                .and_then(Option::as_ref);
            let status = match entry {
                None => "unlocated",
                Some((_, text)) if text == &claim.sentence => "intact",
                Some(_) => "edited",
            };
            let sources = claim
                .passages
                .iter()
                .map(|p| self.review_passage_change(p))
                .collect::<Result<_, _>>()?;
            claims.push(ReportClaim {
                anchor_status: status.into(),
                sentence: claim.sentence,
                actual: entry.map(|(_, text)| text.clone()),
                paragraph: entry.map(|(p, _)| *p),
                sources,
            });
        }
        Ok(ReportInspection {
            identity_matches,
            document_hash,
            unavailable: ids.len() - claims.len(),
            claims,
        })
    }

    pub(super) fn review_passage_change(
        &self,
        p: &ClaimPassage,
    ) -> Result<SourceChange, CoreError> {
        let mut out = SourceChange {
            old: p.reference.clone(),
            old_quote: p.quote.clone(),
            current: None,
            candidate_text: None,
            status: "unavailable".into(),
        };
        if p.comparison_missing {
            return Ok(out);
        }
        let target = p.comparison.as_ref().unwrap_or(&p.reference);
        let (matched, candidate) = {
            let conn = self.conn();
            let params = params![
                target.document_id.to_string(),
                target.source_id.to_string(),
                p.quote
            ];
            let mut stmt = conn.prepare(&format!(
                "SELECT c.id, c.content, {} FROM chunks c JOIN documents d ON d.id=c.document_id
                 WHERE d.id=?1 AND d.source_id=?2 AND c.kind!='summary' AND instr(c.content,?3)>0
                 ORDER BY c.chunk_index",
                crate::evidence::CHUNK_OVERLAP_SQL
            ))?;
            let mut rows = stmt.query(params)?;
            let mut matched = None;
            while let Some(row) = rows.next()? {
                let id: String = row.get(0)?;
                let content: String = row.get(1)?;
                let overlap: Option<String> = row.get(2)?;
                let Some(body) = crate::evidence::indexed_body_start(&content, overlap.as_deref())
                else {
                    return Ok(out);
                };
                for offset in source_quote_offsets(&content, &p.quote, body) {
                    if matched.is_some() {
                        out.status = "ambiguous".into();
                        return Ok(out);
                    }
                    matched = Some((id.clone(), offset));
                }
            }
            let candidate = if matched.is_none() {
                conn.query_row("SELECT c.id FROM chunks c JOIN documents d ON d.id=c.document_id WHERE d.id=?1 AND d.source_id=?2 AND c.kind!='summary' AND c.chunk_index=(SELECT chunk_index FROM evidence_records WHERE source_id=?2 AND chunk_id=?3 AND revision=?4 AND block_hash=?5 LIMIT 1) LIMIT 1",params![target.document_id.to_string(),target.source_id.to_string(),target.block_id.to_string(),target.revision,target.content_hash],|r|r.get::<_,String>(0)).optional()?
            } else {
                None
            };
            (matched, candidate)
        };
        let (id, offset, status) = if let Some((id, offset)) = matched {
            (id, Some(offset), "unchanged")
        } else if let Some(id) = candidate {
            (id, None, "compare")
        } else {
            return Ok(out);
        };
        let card = crate::search::get_evidence_card(self, &id)?;
        if !card.evidence_ref.as_ref().is_some_and(|r| {
            r.status == "current"
                && r.document_id == target.document_id
                && r.source_id == target.source_id
        }) {
            return Ok(out);
        }
        if offset.is_some_and(|pos| {
            !card
                .content
                .get(pos..)
                .is_some_and(|s| s.starts_with(&p.quote))
        }) {
            return Ok(out);
        }
        let mut current_context = None;
        let status = if let Some(current) = card.evidence_ref.as_ref().filter(|r| {
            status == "unchanged"
                && (r.document_id != p.reference.document_id || r.revision != p.reference.revision)
                && (r.document_hash != p.reference.document_hash
                    || r.content_hash != p.reference.content_hash)
        }) {
            let old = quotation_context(self, &p.reference, &p.quote, None)?;
            let new = quotation_context(self, current, &p.quote, offset)?;
            if old.is_none() || new.is_none() || old != new {
                current_context = new;
                "context"
            } else {
                status
            }
        } else {
            status
        };
        out.current = card.evidence_ref;
        out.candidate_text = Some(if status == "unchanged" {
            p.quote.clone()
        } else {
            current_context.unwrap_or(card.content)
        });
        out.status = status.into();
        Ok(out)
    }
}

// A quotation belongs to a chunk when its end extends into the original body.
// Searching up to one quotation length back retains matches across the boundary.
fn source_quote_offsets<'a>(
    text: &'a str,
    quote: &'a str,
    body: usize,
) -> impl Iterator<Item = usize> + 'a {
    let mut cursor = text.ceil_char_boundary(body.saturating_sub(quote.len().saturating_sub(1)));
    std::iter::from_fn(move || {
        let step = quote.chars().next()?.len_utf8();
        let offset = cursor + text.get(cursor..)?.find(quote)?;
        cursor = offset + step;
        Some(offset)
    })
}

fn quotation_context(
    db: &Database,
    reference: &EvidenceRef,
    quote: &str,
    offset: Option<usize>,
) -> Result<Option<String>, CoreError> {
    let evidence = crate::evidence::context(db, reference, 1)?;
    let Some(index) = evidence
        .cards
        .iter()
        .position(|card| card.chunk_id == reference.block_id)
    else {
        return Ok(None);
    };
    let cards = &evidence.cards;
    let Some(mut lines) = context_lines(&cards[index].content, quote, offset) else {
        return Ok(None);
    };
    // In native spreadsheets/PDFs a scope label can occupy the preceding
    // indexed block. Only pull context-looking labels across block boundaries.
    if let Some(prev) = index
        .checked_sub(1)
        .and_then(|i| cards.get(i))
        .and_then(|c| c.content.lines().rfind(|l| qualifier(l)))
    {
        lines.insert(0, prev.trim().into());
    }
    if let Some(next) = cards
        .get(index + 1)
        .and_then(|c| c.content.lines().find(|l| qualifier(l)))
    {
        lines.push(next.trim().into());
    }
    Ok(Some(lines.join("\n")))
}

fn qualifier(line: &str) -> bool {
    let s = line.trim();
    useful_neighbor(s)
        && s.chars().count() <= 160
        && (s.contains([':', '：']) || s.starts_with('#'))
}

fn useful_neighbor(line: &str) -> bool {
    let s = line.trim().to_lowercase();
    let page_label = s
        .strip_prefix("page ")
        .is_some_and(|rest| rest.chars().next().is_some_and(|c| c.is_ascii_digit()));
    !(s.is_empty()
        || page_label
        || (s.starts_with('第') && (s.ends_with('页') || s.ends_with('頁'))))
}

fn context_lines(text: &str, quote: &str, offset: Option<usize>) -> Option<Vec<String>> {
    let pos = offset.or_else(|| text.find(quote))?;
    if !text.get(pos..)?.starts_with(quote) {
        return None;
    }
    let start = text[..pos].rfind('\n').map_or(0, |i| i + 1);
    let end = pos + quote.len();
    let stop = text[end..].find('\n').map_or(text.len(), |i| end + i);
    let prev = text[..start].lines().rfind(|s| useful_neighbor(s));
    let next = text[stop..].lines().find(|s| useful_neighbor(s));
    Some(
        prev.into_iter()
            .chain([&text[start..stop]])
            .chain(next)
            .map(|line| line.split_whitespace().collect::<Vec<_>>().join(" "))
            .collect(),
    )
}

#[cfg(test)]
mod context_tests {
    use super::*;
    #[test]
    fn quotation_ownership_uses_utf8_end_positions_and_keeps_true_repetitions() {
        let offsets =
            |text, quote, body| source_quote_offsets(text, quote, body).collect::<Vec<_>>();
        assert_eq!(offsets("税税税", "税税", "税税".len()), vec!["税".len()]);
        assert!(offsets("税额付款", "税额", "税额".len()).is_empty());
        assert_eq!(
            offsets("税额付款", "付款", "税额".len()),
            vec!["税额".len()]
        );
        assert_eq!(offsets("税税税", "税税", 0), vec![0, "税".len()]);
        assert_eq!(offsets("费 23% / 23%", "23%", 0).len(), 2);
    }

    #[test]
    fn qualifiers_on_neighboring_lines_are_checked_but_pagination_is_ignored() {
        let sig = |s| context_lines(s, "23%", None).unwrap();
        assert_ne!(
            sig("Period: 2025\nReturn rate: 23%"),
            sig("Period: 2026\nReturn rate: 23%")
        );
        assert_ne!(
            sig("退货率：23%\n口径：全部订单"),
            sig("退货率：23%\n口径：已支付订单")
        );
        assert_eq!(
            sig("Page 1\nReturn rate: 23%"),
            sig("Page 2\n\nReturn rate: 23%")
        );
    }
}
