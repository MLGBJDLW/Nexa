//! Search module — query execution and result ranking.

use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap, HashSet};
use std::time::Instant;

use rusqlite::params;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::db::Database;
use crate::embed::{create_embedder, Embedder, TfIdfEmbedder};
use crate::error::CoreError;
use crate::graph_retrieval::{self, GraphDocumentHit, GraphRetrievalReport};
use crate::models::{EvidenceCard, FileType, Highlight, SearchFilters, SearchQuery};
use crate::personalization;
use crate::rag;

// ---------------------------------------------------------------------------
// Search settings and query boundaries
// ---------------------------------------------------------------------------

fn search_result_limit(db: &Database, requested: u32) -> Result<u32, CoreError> {
    if requested == 0 {
        Ok(db.load_app_config()?.default_search_limit.clamp(1, 100) as u32)
    } else {
        Ok(requested.min(200))
    }
}

pub(crate) fn configured_min_similarity(db: &Database) -> Result<f32, CoreError> {
    let configured = db.load_app_config()?.min_search_similarity;
    Ok(if configured.is_finite() {
        configured.clamp(0.0, 1.0)
    } else {
        crate::app_settings::AppConfig::default().min_search_similarity
    })
}

/// A query-stable horizon; page size and offset never change candidate ranking.
const SEARCH_CANDIDATE_LIMIT: usize = 200;
const GRAPH_DOCUMENT_LIMIT: usize = 120;

/// Maximum length for the snippet preview field.
const SNIPPET_MAX_LEN: usize = 150;

fn truncate_to_char_boundary(content: &str, max_len: usize) -> &str {
    if content.len() <= max_len {
        return content;
    }

    let mut end = max_len;
    while end > 0 && !content.is_char_boundary(end) {
        end -= 1;
    }
    &content[..end]
}

/// Generate a short snippet from full content for preview display.
fn make_snippet(content: &str) -> Option<String> {
    let trimmed = content.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.len() <= SNIPPET_MAX_LEN {
        Some(trimmed.to_string())
    } else {
        // Break at a word boundary if possible.
        let slice = truncate_to_char_boundary(trimmed, SNIPPET_MAX_LEN);
        let end = slice.rfind(' ').unwrap_or(slice.len());
        let snippet = if end == 0 { slice } else { &slice[..end] };
        Some(format!("{}…", snippet))
    }
}

/// Pack finalized, ranked cards by document while preferring direct evidence
/// over supporting summaries and retaining the selected cards' rank order.
fn deduplicate_by_document(cards: Vec<EvidenceCard>) -> Vec<EvidenceCard> {
    let mut best: HashMap<Uuid, (usize, EvidenceCard)> = HashMap::new();
    for (rank, card) in cards.into_iter().enumerate() {
        best.entry(card.document_id)
            .and_modify(|(existing_rank, existing)| {
                let existing_is_summary = rag::is_supporting_summary_card(existing);
                let card_is_summary = rag::is_supporting_summary_card(&card);
                let should_replace = (existing_is_summary && !card_is_summary)
                    || (existing_is_summary == card_is_summary && card.score > existing.score);
                if should_replace {
                    *existing_rank = rank;
                    *existing = card.clone();
                }
            })
            .or_insert((rank, card));
    }
    // Preserve the finalized ordering, including the unscored reranker tail.
    let mut result: Vec<_> = best.into_values().collect();
    result.sort_by_key(|(rank, _)| *rank);
    result.into_iter().map(|(_, card)| card).collect()
}

// ---------------------------------------------------------------------------
// Public types
// ---------------------------------------------------------------------------

/// Result of a search operation.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchResult {
    pub query: String,
    /// Final packed cards available for pagination within the bounded horizon.
    pub total_matches: usize,
    #[serde(default)]
    pub candidate_limit_reached: bool,
    pub evidence_cards: Vec<EvidenceCard>,
    pub search_time_ms: u64,
    pub search_mode: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub graph_retrieval: Option<GraphRetrievalReport>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ranking: Option<crate::knowledge_services::RankingReport>,
}

// ---------------------------------------------------------------------------
// Public API
// ---------------------------------------------------------------------------

/// Execute a full-text search and return ranked evidence cards.
///
/// Builds an FTS5 MATCH query from the user text, joins through
/// `fts_chunks → chunks → documents → sources`, applies any filters,
/// ranks by BM25, expands or boosts graph-linked evidence when available,
/// and assembles [`EvidenceCard`]s with highlights.
pub fn search(db: &Database, query: &SearchQuery) -> Result<SearchResult, CoreError> {
    search_internal(db, query, true)
}

fn search_internal(
    db: &Database,
    query: &SearchQuery,
    apply_graph: bool,
) -> Result<SearchResult, CoreError> {
    let start = Instant::now();

    let trimmed = query.text.trim();
    if trimmed.is_empty() {
        return Ok(SearchResult {
            query: query.text.clone(),
            total_matches: 0,
            candidate_limit_reached: false,
            evidence_cards: Vec::new(),
            search_time_ms: start.elapsed().as_millis() as u64,
            search_mode: "fts".to_string(),
            graph_retrieval: None,
            ranking: None,
        });
    }

    let base_fts = build_fts_query(trimmed);
    if base_fts.is_empty() {
        return Ok(SearchResult {
            query: query.text.clone(),
            total_matches: 0,
            candidate_limit_reached: false,
            evidence_cards: Vec::new(),
            search_time_ms: start.elapsed().as_millis() as u64,
            search_mode: "fts".to_string(),
            graph_retrieval: None,
            ranking: None,
        });
    }

    // Query expansion from feedback history.
    let extra_terms = db
        .get_related_feedback_terms(trimmed, 5)
        .unwrap_or_default();
    let fts_query = if extra_terms.is_empty() {
        base_fts
    } else {
        let extras = extra_terms
            .iter()
            .map(|t| build_fts_query(t))
            .collect::<Vec<_>>()
            .join(" OR ");
        format!("({}) OR ({})", base_fts, extras)
    };

    let limit = search_result_limit(db, query.limit)?;
    // All pages rank the same bounded prefix before applying their offset.
    let internal_limit = SEARCH_CANDIDATE_LIMIT;
    let question = QuestionTerms::parse(trimmed);
    let terms = highlight_terms(trimmed, question.as_ref());

    // -- build dynamic SQL ------------------------------------------------

    let mut sql = String::from(
        "SELECT c.id, c.document_id, c.content, c.chunk_index, c.kind, c.metadata_json,
                d.path, d.title, d.source_id, s.root_path,
                fts.rank, COALESCE(d.metadata, '{}')
         FROM fts_chunks fts
         JOIN chunks c ON c.rowid = fts.rowid
         JOIN documents d ON d.id = c.document_id
         JOIN sources s ON s.id = d.source_id
         WHERE fts_chunks MATCH ?1",
    );

    let mut values = vec![rusqlite::types::Value::Text(fts_query)];
    append_document_filters(&mut sql, &mut values, &query.filters);
    sql.push_str(" ORDER BY fts.rank, c.id LIMIT ?");
    values.push(((internal_limit + 1) as i64).into());

    // -- execute ----------------------------------------------------------

    let mut cards = {
        let conn = db.conn();
        let mut stmt = conn.prepare_cached(&sql)?;
        let mut read = |values: &[rusqlite::types::Value]| -> rusqlite::Result<Vec<EvidenceCard>> {
            stmt.query_map(rusqlite::params_from_iter(values), |row| {
                let chunk_id: String = row.get(0)?;
                let document_id: String = row.get(1)?;
                let content: String = row.get(2)?;
                let chunk_index: i64 = row.get(3)?;
                let chunk_kind: String = row.get(4)?;
                let metadata_json: String = row.get(5)?;
                let doc_path: String = row.get(6)?;
                let doc_title: Option<String> = row.get(7)?;
                let _source_id: String = row.get(8)?;
                let source_root: String = row.get(9)?;
                let rank: f64 = row.get(10)?;
                let doc_metadata: String = row.get(11)?;

                let heading_path = parse_heading_path(&metadata_json);
                let source_name = extract_source_name(&source_root);
                let highlights = compute_highlights(&content, &terms);

                let snippet = make_snippet(&content);
                Ok(EvidenceCard {
                    evidence_ref: None,
                    chunk_id: Uuid::parse_str(&chunk_id).unwrap_or_default(),
                    document_id: Uuid::parse_str(&document_id).unwrap_or_default(),
                    source_id: Uuid::parse_str(&_source_id).unwrap_or_default(),
                    source_name,
                    document_path: doc_path,
                    document_title: doc_title.unwrap_or_default(),
                    chunk_index,
                    chunk_kind,
                    content,
                    heading_path,
                    score: -rank, // negate: FTS5 BM25 is negative
                    highlights,
                    snippet,
                    document_date: extract_document_date(&doc_metadata),
                    credibility: None,
                    freshness_days: None,
                })
            })?
            .collect()
        };
        let mut cards = read(&values)?;
        // A natural question rarely occurs verbatim in the document. Keep
        // strict phrase semantics for ordinary queries and only relax a miss.
        if cards.is_empty() {
            if let Some(question) = &question {
                values[0] = question.fts().into();
                cards = read(&values)?;
                cards.retain(|card| question.supported_by(&card.content));
            }
        }
        cards
    };

    if looks_like_filename(trimmed) {
        let mut files = named_document_cards(db, trimmed, &query.filters)?;
        if !files.is_empty() {
            let ids: HashSet<_> = files.iter().map(|card| card.chunk_id).collect();
            cards.retain(|card| !ids.contains(&card.chunk_id));
            let score = cards.first().map_or(1.0, |card| card.score * 1.25);
            for file in &mut files {
                file.score = score;
            }
            files.extend(cards);
            cards = files;
        }
    }
    let candidate_limit_reached = cards.len() > internal_limit;
    cards.truncate(internal_limit);

    if apply_graph {
        return finalize_search_result(
            db,
            query,
            cards,
            candidate_limit_reached,
            start,
            "fts",
            limit as usize,
            1,
        );
    }

    Ok(SearchResult {
        query: query.text.clone(),
        total_matches: cards.len(),
        candidate_limit_reached,
        evidence_cards: cards,
        search_time_ms: start.elapsed().as_millis() as u64,
        search_mode: "fts".to_string(),
        graph_retrieval: None,
        ranking: None,
    })
}

// Search the document path only for filename-shaped queries. The source,
// document, MIME and date restrictions are applied before picking one real,
// non-summary block per matching document, just as for content hits.
fn looks_like_filename(text: &str) -> bool {
    !text.contains(['/', '\\', '\n'])
        && text.rsplit_once('.').is_some_and(|(base, ext)| {
            !base.is_empty()
                && (1..=10).contains(&ext.len())
                && ext.bytes().all(|c| c.is_ascii_alphanumeric())
                && ext.as_bytes()[0].is_ascii_alphabetic()
        })
}

fn named_document_cards(
    db: &Database,
    name: &str,
    filters: &SearchFilters,
) -> Result<Vec<EvidenceCard>, CoreError> {
    let mut sql = String::from(
        "SELECT (SELECT c.id FROM chunks c WHERE c.document_id=d.id AND c.chunk_index>=0
                 AND c.kind <> 'summary' ORDER BY c.chunk_index LIMIT 1) AS hit
         FROM documents d WHERE substr('/' || replace(d.path, char(92), '/'), -length(?1)-1) = '/' || ?1 COLLATE NOCASE",
    );
    let mut values = vec![rusqlite::types::Value::Text(name.into())];
    append_document_filters(&mut sql, &mut values, filters);
    sql.push_str(" AND hit IS NOT NULL ORDER BY d.id LIMIT ?");
    values.push(((SEARCH_CANDIDATE_LIMIT + 1) as i64).into());
    let ids = {
        let conn = db.conn();
        let mut stmt = conn.prepare_cached(&sql)?;
        let ids = stmt
            .query_map(rusqlite::params_from_iter(values), |row| {
                row.get::<_, String>(0)
            })?
            .collect::<Result<Vec<_>, _>>()?;
        ids
    };
    let mut cards =
        current_evidence_cards(db, &ids.iter().map(String::as_str).collect::<Vec<_>>())?;
    Ok(ids.iter().filter_map(|id| cards.remove(id)).collect())
}

struct QuestionTerms {
    words: Vec<String>,
    identifiers: Vec<String>,
}

impl QuestionTerms {
    fn parse(input: &str) -> Option<Self> {
        if !input.chars().any(crate::lexical::is_han)
            || input.contains(['"', '“', '”', '*'])
            || !(input.ends_with(['?', '？', '吗', '呢'])
                || ["什么", "哪", "多少", "怎么", "如何", "何时", "是否", "请问"]
                    .iter()
                    .any(|word| input.contains(word)))
        {
            return None;
        }
        // Only the query projection changes. The original evidence, positions,
        // feedback key and embedding input are never rewritten.
        let mut subject = input.to_owned();
        for noise in [
            "请问",
            "是多少",
            "多少钱",
            "多少",
            "是什么",
            "什么",
            "何时",
            "哪一天",
            "哪些",
            "哪个",
            "哪里",
            "如何",
            "怎么",
            "是否",
            "可以",
            "的",
            "吗",
            "呢",
        ] {
            subject = subject.replace(noise, " ");
        }
        let words = crate::lexical::han_keywords(&subject);
        let identifiers: Vec<_> = subject
            .split(|ch: char| !ch.is_ascii_alphanumeric() && !matches!(ch, '-' | '_' | '.'))
            .map(|term| term.trim_matches(['-', '_', '.']))
            .filter(|term| term.len() >= 2)
            .take(6)
            .map(str::to_lowercase)
            .collect();
        (!words.is_empty() || !identifiers.is_empty()).then_some(Self { words, identifiers })
    }

    fn fts(&self) -> String {
        // Numeric codes and identifiers must survive query expansion intact.
        if !self.identifiers.is_empty() {
            self.identifiers
                .iter()
                .map(|word| build_fts_query(word))
                .collect::<Vec<_>>()
                .join(" AND ")
        } else {
            build_fts_query(&self.words.join(" "))
        }
    }

    fn supported_by(&self, content: &str) -> bool {
        if !self.identifiers.is_empty() {
            let lower = content.to_ascii_lowercase();
            return self.identifiers.iter().all(|id| lower.contains(id));
        }
        let minimum = self.words.len().div_ceil(4).max(2).min(self.words.len());
        self.words
            .iter()
            .filter(|word| content.contains(word.as_str()))
            .take(minimum)
            .count()
            >= minimum
    }
}

fn highlight_terms(text: &str, question: Option<&QuestionTerms>) -> Vec<String> {
    let mut terms = extract_terms(text);
    if let Some(question) = question {
        terms.extend(question.words.iter().chain(&question.identifiers).cloned());
    }
    terms
}

/// BM25 is corpus-dependent and RRF depends on the number of contributing
/// lists. Preserve within-query score ratios and ties before blending priors.
pub(crate) fn normalize_candidate_scores(cards: &mut [EvidenceCard]) {
    let peak = cards.iter().map(|card| card.score).fold(0.0_f64, f64::max);
    if peak > 0.0 {
        for card in cards {
            card.score /= peak;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn finalize_search_result(
    db: &Database,
    query: &SearchQuery,
    mut cards: Vec<EvidenceCard>,
    candidate_limit_reached: bool,
    start: Instant,
    base_mode: &str,
    limit: usize,
    blocks_per_document: usize,
) -> Result<SearchResult, CoreError> {
    normalize_candidate_scores(&mut cards);
    let graph_retrieval = apply_graph_retrieval(db, query, &mut cards, GRAPH_DOCUMENT_LIMIT)?;
    let candidate_limit_reached = candidate_limit_reached
        || graph_retrieval
            .as_ref()
            .is_some_and(|report| report.candidate_limit_reached);
    let allowed = scoped_chunk_ids(
        db,
        &cards
            .iter()
            .map(|card| card.chunk_id.to_string())
            .collect::<Vec<_>>(),
        &query.filters,
    )?;
    cards.retain(|card| allowed.contains(&card.chunk_id.to_string()));

    // Apply feedback-based re-ranking after graph expansion so graph-added
    // evidence benefits from the same user-feedback and freshness layers.
    apply_feedback_reranking(&mut cards, db, query.text.trim())?;
    apply_credibility_scoring(&mut cards);
    rag::rerank_evidence_cards(&mut cards, query.text.trim());
    apply_graph_final_boost(&mut cards, graph_retrieval.as_ref());

    let ranking = Some(crate::knowledge_services::rerank(
        db,
        query.text.trim(),
        &mut cards,
    )?);
    let cards = if blocks_per_document == 1 {
        deduplicate_by_document(cards)
    } else {
        let mut counts = HashMap::new();
        let mut seen = HashSet::new();
        cards
            .into_iter()
            .filter(|card| {
                let count = counts.entry(card.document_id).or_insert(0usize);
                if *count >= blocks_per_document
                    || !seen.insert(card.chunk_id)
                    || rag::is_supporting_summary_card(card)
                {
                    return false;
                }
                *count += 1;
                true
            })
            .collect()
    };
    let total_matches = cards.len();
    let mut cards: Vec<EvidenceCard> = cards
        .into_iter()
        .skip(query.offset as usize)
        .take(limit)
        .collect();
    crate::evidence::hydrate_references(db, &mut cards)?;
    let graph_active = graph_retrieval
        .as_ref()
        .map(|report| {
            !report.expanded_chunk_ids.is_empty()
                || !report.boosted_chunk_ids.is_empty()
                || !report.candidate_documents.is_empty()
        })
        .unwrap_or(false);
    let search_mode = if graph_active {
        format!("{base_mode}+graph")
    } else {
        base_mode.to_string()
    };

    Ok(SearchResult {
        query: query.text.clone(),
        total_matches,
        candidate_limit_reached,
        evidence_cards: cards,
        search_time_ms: start.elapsed().as_millis() as u64,
        search_mode,
        graph_retrieval,
        ranking,
    })
}

fn apply_graph_final_boost(cards: &mut [EvidenceCard], report: Option<&GraphRetrievalReport>) {
    let Some(report) = report else {
        return;
    };
    if report.expanded_chunk_ids.is_empty() && report.boosted_chunk_ids.is_empty() {
        return;
    }
    let expanded: HashSet<String> = report.expanded_chunk_ids.iter().cloned().collect();
    let boosted: HashSet<String> = report.boosted_chunk_ids.iter().cloned().collect();
    for card in cards.iter_mut() {
        let chunk_id = card.chunk_id.to_string();
        if expanded.contains(&chunk_id) {
            card.score += 0.06;
        } else if boosted.contains(&chunk_id) {
            card.score += 0.04;
        }
    }
    cards.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then_with(|| a.chunk_id.cmp(&b.chunk_id))
    });
}

fn apply_graph_retrieval(
    db: &Database,
    query: &SearchQuery,
    cards: &mut Vec<EvidenceCard>,
    limit: usize,
) -> Result<Option<GraphRetrievalReport>, CoreError> {
    let Some(plan) = graph_retrieval::build_plan(db, &query.text, &query.filters, limit.max(4))?
    else {
        return Ok(None);
    };
    if plan.documents.is_empty() {
        return Ok(None);
    }

    let mut report = GraphRetrievalReport::from_plan(&query.text, &plan);
    let mut existing_docs: HashMap<String, usize> = HashMap::new();
    for (idx, card) in cards.iter().enumerate() {
        existing_docs
            .entry(card.document_id.to_string())
            .or_insert(idx);
    }

    let mut added_docs = 0usize;
    for doc in &plan.documents {
        if let Some(idx) = existing_docs.get(&doc.document_id).copied() {
            let boost = 0.05 + doc.score.min(1.0) * 0.12;
            cards[idx].score = (cards[idx].score + boost).max(0.0);
            push_unique_string(
                &mut report.boosted_chunk_ids,
                cards[idx].chunk_id.to_string(),
            );
            continue;
        }

        if added_docs >= limit {
            continue;
        }

        if let Some((chunk_id, chunk_score)) = best_graph_chunk_for_document(db, doc, &plan)? {
            let mut card = get_evidence_card(db, &chunk_id)?;
            card.score = (0.28 + doc.score.min(1.0) * 0.32 + chunk_score * 0.18).min(0.78);
            let highlight_terms = graph_highlight_terms(&plan.query_terms, &doc.matched_entities);
            card.highlights = compute_highlights(&card.content, &highlight_terms);
            cards.push(card);
            push_unique_string(&mut report.expanded_chunk_ids, chunk_id);
            added_docs += 1;
        }
    }

    if report.expanded_chunk_ids.is_empty() && report.boosted_chunk_ids.is_empty() {
        return Ok(None);
    }

    Ok(Some(report))
}

fn best_graph_chunk_for_document(
    db: &Database,
    doc: &GraphDocumentHit,
    plan: &graph_retrieval::GraphRetrievalPlan,
) -> Result<Option<(String, f64)>, CoreError> {
    let conn = db.conn();
    let mut stmt = conn.prepare_cached(
        "WITH matching AS (
             SELECT c.chunk_index FROM fts_chunks JOIN chunks c ON c.rowid=fts_chunks.rowid
             WHERE c.document_id=?1 AND fts_chunks MATCH ?2 ORDER BY rank LIMIT 12
         )
         SELECT id, content, metadata_json, chunk_index FROM chunks
         WHERE document_id=?1 AND (chunk_index IN (
             SELECT chunk_index FROM chunks WHERE document_id=?1 ORDER BY chunk_index LIMIT 2
         ) OR chunk_index IN (
             SELECT matching.chunk_index + delta FROM matching CROSS JOIN
             (SELECT 0 AS delta UNION ALL SELECT 1 UNION ALL SELECT -1)
         )) ORDER BY chunk_index",
    )?;
    let terms = plan
        .query_terms
        .iter()
        .chain(&doc.matched_entities)
        .filter(|term| term.chars().any(char::is_alphanumeric))
        .take(24)
        .map(|term| crate::lexical::query(term))
        .filter(|term| !term.is_empty())
        .collect::<Vec<_>>();
    if terms.is_empty() {
        return Ok(None);
    }
    let rows = stmt
        .query_map(params![&doc.document_id, terms.join(" OR ")], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, i64>(3)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;

    let mut best: Option<(String, f64, i64)> = None;
    for (chunk_id, content, metadata_json, chunk_index) in rows {
        let heading = parse_heading_path(&metadata_json).join(" ");
        let haystack = format!("{heading} {content}").to_lowercase();
        let score = score_graph_chunk(&haystack, &plan.query_terms, &doc.matched_entities);
        match &best {
            Some((_, best_score, best_index))
                if *best_score > score
                    || ((*best_score - score).abs() <= f64::EPSILON
                        && *best_index <= chunk_index) => {}
            _ => best = Some((chunk_id, score, chunk_index)),
        }
    }

    Ok(best.map(|(chunk_id, score, _)| (chunk_id, score)))
}

fn score_graph_chunk(haystack: &str, query_terms: &[String], entities: &[String]) -> f64 {
    let query_hits = query_terms
        .iter()
        .filter(|term| haystack.contains(term.as_str()))
        .count();
    let entity_hits = entities
        .iter()
        .filter(|entity| haystack.contains(&entity.to_lowercase()))
        .count();
    let query_score = if query_terms.is_empty() {
        0.0
    } else {
        query_hits as f64 / query_terms.len() as f64
    };
    let entity_score = if entities.is_empty() {
        0.0
    } else {
        entity_hits as f64 / entities.len() as f64
    };
    (query_score * 0.65 + entity_score * 0.35).clamp(0.0, 1.0)
}

fn graph_highlight_terms(query_terms: &[String], entities: &[String]) -> Vec<String> {
    let mut terms = Vec::new();
    for term in query_terms.iter().take(8) {
        push_unique_string(&mut terms, term.clone());
    }
    for entity in entities.iter().take(6) {
        push_unique_string(&mut terms, entity.clone());
    }
    terms
}

fn push_unique_string(values: &mut Vec<String>, value: String) {
    if value.trim().is_empty() || values.iter().any(|item| item.eq_ignore_ascii_case(&value)) {
        return;
    }
    values.push(value);
}

/// Retrieve a single evidence card by chunk ID (for playbook citation lookups).
pub fn get_evidence_card(db: &Database, chunk_id: &str) -> Result<EvidenceCard, CoreError> {
    read_evidence_record(db, chunk_id, None)
}

pub fn resolve_evidence_ref(
    db: &Database,
    reference: &crate::evidence::EvidenceRef,
) -> Result<EvidenceCard, CoreError> {
    read_evidence_record(db, &reference.block_id.to_string(), Some(reference))
}

const EVIDENCE_CARD_QUERY: &str =
    "SELECT chunk_id, document_id, content, chunk_index, kind, metadata_json,
                document_path, document_title, source_id, root_path, document_metadata,
                revision, block_hash, status, document_hash
         FROM evidence_records";

fn evidence_card_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<EvidenceCard> {
    let cid: String = row.get(0)?;
    let did: String = row.get(1)?;
    let content: String = row.get(2)?;
    let chunk_index: i64 = row.get(3)?;
    let chunk_kind: String = row.get(4)?;
    let metadata_json: String = row.get(5)?;
    let doc_path: String = row.get(6)?;
    let doc_title: Option<String> = row.get(7)?;
    let _source_id: String = row.get(8)?;
    let source_root: String = row.get(9)?;
    let doc_metadata: String = row.get(10)?;

    let snippet = make_snippet(&content);
    let mut card = EvidenceCard {
        evidence_ref: None,
        chunk_id: Uuid::parse_str(&cid).unwrap_or_default(),
        document_id: Uuid::parse_str(&did).unwrap_or_default(),
        source_id: Uuid::parse_str(&_source_id).unwrap_or_default(),
        source_name: extract_source_name(&source_root),
        document_path: doc_path,
        document_title: doc_title.unwrap_or_default(),
        chunk_index,
        chunk_kind,
        content,
        heading_path: parse_heading_path(&metadata_json),
        score: 0.0,
        highlights: Vec::new(),
        snippet,
        document_date: extract_document_date(&doc_metadata),
        credibility: None,
        freshness_days: None,
    };
    card.evidence_ref = Some(crate::evidence::from_record(
        &card,
        row.get(11)?,
        row.get(14)?,
        row.get(12)?,
        &metadata_json,
        &card.chunk_kind,
        row.get(13)?,
    ));
    Ok(card)
}

fn read_evidence_record(
    db: &Database,
    chunk_id: &str,
    reference: Option<&crate::evidence::EvidenceRef>,
) -> Result<EvidenceCard, CoreError> {
    let conn = db.conn();
    conn.query_row(
        &format!(
            "{EVIDENCE_CARD_QUERY} WHERE chunk_id = ?1
           AND (?2 IS NULL OR source_id=?2) AND (?3 IS NULL OR document_id=?3)
           AND (?4 IS NULL OR revision=?4) AND (?5 IS NULL OR block_hash=?5)
         ORDER BY (status='current') DESC, archived_at DESC LIMIT 1"
        ),
        params![
            chunk_id,
            reference.map(|r| r.source_id.to_string()),
            reference.map(|r| r.document_id.to_string()),
            reference.map(|r| &r.revision),
            reference.map(|r| &r.content_hash)
        ],
        evidence_card_from_row,
    )
    .map_err(|e| match e {
        rusqlite::Error::QueryReturnedNoRows => {
            CoreError::NotFound(format!("Chunk not found: {chunk_id}"))
        }
        other => CoreError::Database(other),
    })
}

fn current_evidence_cards(
    db: &Database,
    ids: &[&str],
) -> Result<HashMap<String, EvidenceCard>, CoreError> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let conn = db.conn();
    let mut statement = conn.prepare_cached(&format!(
        "{EVIDENCE_CARD_QUERY} WHERE status='current' AND chunk_id IN (SELECT value FROM json_each(?1))"
    ))?;
    let cards = statement
        .query_map([serde_json::to_string(ids)?], |row| {
            Ok((row.get(0)?, evidence_card_from_row(row)?))
        })?
        .collect::<Result<_, _>>()?;
    Ok(cards)
}

/// Retrieve multiple evidence cards by chunk ID, preserving input order.
pub fn get_evidence_cards(
    db: &Database,
    chunk_ids: &[String],
) -> Result<Vec<EvidenceCard>, CoreError> {
    let ids = chunk_ids.iter().map(String::as_str).collect::<Vec<_>>();
    let mut current = current_evidence_cards(db, &ids)?;
    let mut first_index: HashMap<&str, usize> = HashMap::new();
    let mut cards: Vec<EvidenceCard> = Vec::with_capacity(ids.len());
    for id in ids {
        let card = if let Some(index) = first_index.get(id) {
            cards[*index].clone()
        } else if let Some(card) = current.remove(id) {
            card
        } else {
            // Older citations may still resolve to a historical snapshot.
            get_evidence_card(db, id)?
        };
        first_index.entry(id).or_insert(cards.len());
        cards.push(card);
    }
    Ok(cards)
}

// ---------------------------------------------------------------------------
// Hybrid search
// ---------------------------------------------------------------------------

/// Execute a hybrid search combining FTS5 BM25 and TF-IDF vector cosine
/// similarity via Reciprocal Rank Fusion (RRF).
///
/// Falls back to graph-aware FTS5 when no embeddings or embedder state exist.
pub fn hybrid_search(db: &Database, query: &SearchQuery) -> Result<SearchResult, CoreError> {
    hybrid_search_packed(db, query, 1)
}
/// Research retains complementary blocks within each selected document.
pub fn research_search(db: &Database, query: &SearchQuery) -> Result<SearchResult, CoreError> {
    hybrid_search_packed(db, query, 3)
}
fn hybrid_search_packed(
    db: &Database,
    query: &SearchQuery,
    blocks_per_document: usize,
) -> Result<SearchResult, CoreError> {
    let start = Instant::now();
    let trimmed = query.text.trim();

    if trimmed.is_empty() {
        return Ok(SearchResult {
            query: query.text.clone(),
            total_matches: 0,
            candidate_limit_reached: false,
            evidence_cards: Vec::new(),
            search_time_ms: start.elapsed().as_millis() as u64,
            search_mode: "hybrid".to_string(),
            graph_retrieval: None,
            ranking: None,
        });
    }

    let user_limit = search_result_limit(db, query.limit)? as usize;
    let internal_limit = SEARCH_CANDIDATE_LIMIT;
    let terms = highlight_terms(trimmed, QuestionTerms::parse(trimmed).as_ref());

    // Step 1: FTS5 search with larger internal limit.
    let fts_query = SearchQuery {
        text: query.text.clone(),
        filters: query.filters.clone(),
        limit: internal_limit as u32,
        offset: 0,
    };
    let fts_result = search_internal(db, &fts_query, false)?;

    let mut vector_mode = "hybrid";
    // Step 2: Vector search — use the configured embedder model.
    // Cloud adapters share the same 200-candidate maximum.
    let vector_limit = internal_limit;
    let mut vec_results = {
        let mut config = db.get_embedder_config()?;
        match config.provider.as_str() {
            "local" | "api" => {
                match db
                    .resolve_embedder_credential(&mut config)
                    .and_then(|()| create_embedder(&config))
                {
                    Ok(embedder) => {
                        let model_name = embedder.vector_space_id();
                        // If create_embedder fell back to an empty TF-IDF
                        // (e.g. ONNX not downloaded), its dimensions will be 0.
                        if embedder.dimensions() == 0 {
                            vector_mode = "hybrid+tfidf-fallback";
                            tracing::warn!(
                                "Configured embedder ({}) returned empty dimensions, \
                                 falling back to TF-IDF state from DB",
                                config.provider
                            );
                            tfidf_vector_search_scoped(db, trimmed, vector_limit, &query.filters)
                        } else if !db.has_embeddings_for_space(model_name)? {
                            // A new/migrated space has no useful vector query
                            // yet. Preserve FTS results without a paid API call.
                            Vec::new()
                        } else {
                            match embedder.embed_query(trimmed) {
                                Ok(query_vec) => {
                                    if query_vec.iter().all(|&v| v == 0.0) {
                                        Vec::new()
                                    } else {
                                        crate::vector_store::ranked_candidates(
                                            db,
                                            model_name,
                                            &query_vec,
                                            &query.filters,
                                            vector_limit,
                                        )
                                        .map(|(hits, mode)| {
                                            vector_mode = mode;
                                            hits
                                        })
                                        .unwrap_or_else(
                                            |e| {
                                                vector_mode = "hybrid+tfidf-fallback";
                                                tracing::warn!(
                                                    "Vector search with {} failed: {e}, \
                                                 trying TF-IDF fallback",
                                                    model_name
                                                );
                                                tfidf_vector_search_scoped(
                                                    db,
                                                    trimmed,
                                                    vector_limit,
                                                    &query.filters,
                                                )
                                            },
                                        )
                                    }
                                }
                                Err(e) => {
                                    vector_mode = "hybrid+tfidf-fallback";
                                    tracing::warn!(
                                        "Failed to embed query with {}: {e}, \
                                         trying TF-IDF fallback",
                                        config.provider
                                    );
                                    tfidf_vector_search_scoped(
                                        db,
                                        trimmed,
                                        vector_limit,
                                        &query.filters,
                                    )
                                }
                            }
                        }
                    }
                    Err(e) => {
                        vector_mode = "hybrid+tfidf-fallback";
                        tracing::warn!(
                            "Failed to create embedder ({}): {e}, \
                             trying TF-IDF fallback",
                            config.provider
                        );
                        tfidf_vector_search_scoped(db, trimmed, vector_limit, &query.filters)
                    }
                }
            }
            _ => {
                // TF-IDF or unknown provider — use TF-IDF from DB state.
                if config.provider != "tfidf" {
                    vector_mode = "hybrid+tfidf-fallback";
                }
                tfidf_vector_search_scoped(db, trimmed, vector_limit, &query.filters)
            }
        }
    };

    // Fallback: no embeddings available → return pure FTS.
    if vec_results.is_empty() {
        return finalize_search_result(
            db,
            query,
            fts_result.evidence_cards,
            fts_result.candidate_limit_reached,
            start,
            "fts",
            user_limit,
            blocks_per_document,
        );
    }

    let mut candidate_limit_reached =
        fts_result.candidate_limit_reached || vec_results.len() >= internal_limit;
    vec_results.truncate(internal_limit);

    // Step 3: Build ranked ID lists for RRF.
    let fts_ranked: Vec<(String, f32)> = fts_result
        .evidence_cards
        .iter()
        .map(|card| (card.chunk_id.to_string(), card.score as f32))
        .collect();

    // Step 4: RRF merge (with optional feedback-based query expansion as third signal).
    let mut merged = rrf_merge(&fts_ranked, &vec_results, 60.0);

    // Query expansion: add feedback-derived terms as a third RRF signal.
    let extra_terms = db
        .get_related_feedback_terms(trimmed, 5)
        .unwrap_or_default();
    if !extra_terms.is_empty() {
        let expansion_text = extra_terms.join(" ");
        let expansion_query = SearchQuery {
            text: expansion_text,
            filters: query.filters.clone(),
            limit: internal_limit as u32,
            offset: 0,
        };
        if let Ok(exp_result) = search_internal(db, &expansion_query, false) {
            candidate_limit_reached |= exp_result.candidate_limit_reached;
            if !exp_result.evidence_cards.is_empty() {
                let k = 60.0_f32;
                let mut score_map: HashMap<String, f32> = merged.into_iter().collect();
                for (rank, card) in exp_result.evidence_cards.iter().enumerate() {
                    let r = (rank + 1) as f32;
                    *score_map.entry(card.chunk_id.to_string()).or_insert(0.0) += 1.0 / (k + r);
                }
                merged = score_map.into_iter().collect();
                merged.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            }
        }
    }

    candidate_limit_reached |= merged.len() > internal_limit;
    // Step 5: Assemble EvidenceCards for the same bounded pool on every page.
    let mut candidate_cards: HashMap<String, EvidenceCard> = fts_result
        .evidence_cards
        .into_iter()
        .map(|card| (card.chunk_id.to_string(), card))
        .collect();

    let missing_ids = merged
        .iter()
        .take(internal_limit)
        .map(|(id, _)| id.as_str())
        .filter(|id| !candidate_cards.contains_key(*id))
        .collect::<Vec<_>>();
    candidate_cards.extend(current_evidence_cards(db, &missing_ids)?);
    let mut cards = Vec::new();
    for (chunk_id, rrf_score) in merged.iter().take(internal_limit) {
        let Some(mut card) = candidate_cards.remove(chunk_id) else {
            continue;
        };
        card.score = *rrf_score as f64;
        card.highlights = compute_highlights(&card.content, &terms);
        cards.push(card);
    }

    finalize_search_result(
        db,
        query,
        cards,
        candidate_limit_reached,
        start,
        vector_mode,
        user_limit,
        blocks_per_document,
    )
}

/// Try TF-IDF vector search using saved embedder state from the DB.
///
/// Returns an empty vec if no TF-IDF state exists (graceful degradation).
#[cfg(test)]
fn tfidf_vector_search(db: &Database, query_text: &str, limit: usize) -> Vec<(String, f32)> {
    tfidf_vector_search_scoped(db, query_text, limit, &SearchFilters::default())
}

fn tfidf_vector_search_scoped(
    db: &Database,
    query_text: &str,
    limit: usize,
    filters: &SearchFilters,
) -> Vec<(String, f32)> {
    match db.load_embedder_state("tfidf-v1") {
        Ok(Some((vocab, idf))) => {
            let embedder = TfIdfEmbedder::from_vocabulary(vocab, idf);
            match embedder.embed_query(query_text) {
                Ok(query_vec) => {
                    if query_vec.iter().all(|&v| v == 0.0) {
                        return Vec::new();
                    }
                    vector_search_top_k_scoped(db, &query_vec, "tfidf-v1", limit, None, filters)
                        .unwrap_or_else(|e| {
                            tracing::warn!("TF-IDF vector search failed: {e}");
                            Vec::new()
                        })
                }
                Err(e) => {
                    tracing::warn!("TF-IDF query embedding failed: {e}");
                    Vec::new()
                }
            }
        }
        Ok(None) => {
            tracing::debug!("No TF-IDF embedder state in DB, skipping vector search");
            Vec::new()
        }
        Err(e) => {
            tracing::warn!("Failed to load TF-IDF embedder state: {e}");
            Vec::new()
        }
    }
}

/// Vector search optimized for large datasets using batched loading and a
/// min-heap to maintain top-k results without loading all embeddings at once.
///
/// Returns `(chunk_id, cosine_similarity)` pairs sorted by similarity DESC.
pub fn vector_search_top_k(
    db: &Database,
    query_vec: &[f32],
    model: &str,
    k: usize,
    min_sim: Option<f32>,
) -> Result<Vec<(String, f32)>, CoreError> {
    vector_search_top_k_scoped(db, query_vec, model, k, min_sim, &SearchFilters::default())
}

fn append_document_filters(
    sql: &mut String,
    values: &mut Vec<rusqlite::types::Value>,
    filters: &SearchFilters,
) {
    let mut add_in = |column: &str, items: Vec<String>| {
        if items.is_empty() {
            return;
        }
        let placeholders = items
            .iter()
            .enumerate()
            .map(|(i, _)| format!("?{}", values.len() + i + 1))
            .collect::<Vec<_>>()
            .join(",");
        sql.push_str(&format!(" AND {column} IN ({placeholders})"));
        values.extend(items.into_iter().map(rusqlite::types::Value::Text));
    };
    add_in(
        "d.source_id",
        filters.source_ids.iter().map(ToString::to_string).collect(),
    );
    add_in(
        "d.id",
        filters
            .document_ids
            .iter()
            .map(ToString::to_string)
            .collect(),
    );
    add_in(
        "d.mime_type",
        filters
            .file_types
            .iter()
            .flat_map(file_type_to_mimes)
            .collect(),
    );
    for (operator, date) in [(">=", &filters.date_from), ("<=", &filters.date_to)] {
        if let Some(date) = date {
            values.push(date.to_rfc3339().into());
            sql.push_str(&format!(
                " AND julianday(d.indexed_at) {operator} julianday(?{})",
                values.len()
            ));
        }
    }
}

pub(crate) fn scoped_chunk_ids(
    db: &Database,
    ids: &[String],
    filters: &SearchFilters,
) -> Result<HashSet<String>, CoreError> {
    if ids.is_empty() {
        return Ok(HashSet::new());
    }
    let placeholders = (1..=ids.len())
        .map(|i| format!("?{i}"))
        .collect::<Vec<_>>()
        .join(",");
    let mut sql = format!("SELECT c.id FROM chunks c JOIN documents d ON d.id=c.document_id WHERE c.id IN ({placeholders})");
    let mut values: Vec<rusqlite::types::Value> = ids.iter().cloned().map(Into::into).collect();
    append_document_filters(&mut sql, &mut values, filters);
    let conn = db.conn();
    let mut statement = conn.prepare(&sql)?;
    let ids = statement
        .query_map(rusqlite::params_from_iter(values), |row| row.get(0))?
        .collect::<Result<HashSet<String>, _>>()?;
    Ok(ids)
}

pub(crate) mod quantized;

// The heap root is the least desirable hit: lowest score, then largest ID.
struct VectorHit {
    chunk_id: String,
    score: f32,
}

impl Ord for VectorHit {
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .score
            .total_cmp(&self.score)
            .then_with(|| self.chunk_id.cmp(&other.chunk_id))
    }
}
impl PartialOrd for VectorHit {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl PartialEq for VectorHit {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}
impl Eq for VectorHit {}

fn record_vector_hit(heap: &mut BinaryHeap<VectorHit>, k: usize, chunk_id: &str, score: f32) {
    if heap.len() == k {
        let mut worst = heap.peek_mut().expect("nonempty top-k heap");
        if score > worst.score || (score == worst.score && chunk_id < worst.chunk_id.as_str()) {
            *worst = VectorHit {
                chunk_id: chunk_id.to_string(),
                score,
            };
        }
    } else {
        heap.push(VectorHit {
            chunk_id: chunk_id.to_string(),
            score,
        });
    }
}

pub(crate) struct CosineQuery<'a> {
    vector: &'a [f32],
    norm: f32,
    sparse: Option<Vec<(usize, f32)>>,
}

impl<'a> CosineQuery<'a> {
    pub(crate) fn new(vector: &'a [f32]) -> Self {
        // TF-IDF queries typically touch just a few dimensions. Dense model
        // output keeps sequential access and needs no additional allocation.
        let sparse =
            (vector.iter().filter(|v| **v != 0.0).count() <= vector.len() / 8).then(|| {
                vector
                    .iter()
                    .copied()
                    .enumerate()
                    .filter(|(_, v)| *v != 0.0)
                    .collect()
            });
        Self {
            vector,
            norm: crate::embed::vector_norm(vector),
            sparse,
        }
    }

    pub(crate) fn score(&self, bytes: &[u8], stored_norm: Option<f32>) -> Option<f32> {
        let (components, trailing) = bytes.as_chunks::<4>();
        if !trailing.is_empty() || components.len() != self.vector.len() {
            return None;
        }
        let (dot, norm) = if let Some(norm) = stored_norm.filter(|n| n.is_finite()) {
            let dot: f32 = match &self.sparse {
                Some(entries) => entries
                    .iter()
                    .map(|(i, q)| q * f32::from_le_bytes(components[*i]))
                    .sum(),
                None => components
                    .iter()
                    .zip(self.vector)
                    .map(|(v, q)| q * f32::from_le_bytes(*v))
                    .sum(),
            };
            (dot, norm)
        } else {
            // Legacy rows, including vector replacements made by an older
            // writer, retain the original exact cosine without a startup rebuild.
            let (mut dot, mut squared_norm) = (0.0_f32, 0.0_f32);
            for (bytes, q) in components.iter().zip(self.vector) {
                let value = f32::from_le_bytes(*bytes);
                dot += q * value;
                squared_norm += value * value;
            }
            (dot, squared_norm.sqrt())
        };
        let score = dot / (self.norm * norm);
        score.is_finite().then_some(score)
    }
}

pub(crate) fn vector_search_top_k_scoped(
    db: &Database,
    query_vec: &[f32],
    model: &str,
    k: usize,
    min_sim: Option<f32>,
    filters: &SearchFilters,
) -> Result<Vec<(String, f32)>, CoreError> {
    if k == 0 || query_vec.iter().all(|&v| v == 0.0) {
        return Ok(Vec::new());
    }

    const BATCH_SIZE: i64 = 512;
    let min_similarity = match min_sim {
        Some(explicit) => explicit,
        None => configured_min_similarity(db)?,
    };
    let query = CosineQuery::new(query_vec);
    let mut top_k = BinaryHeap::<VectorHit>::new();
    let mut values = vec![rusqlite::types::Value::Text(model.to_owned())];
    let mut filters_sql = String::new();
    append_document_filters(&mut filters_sql, &mut values, filters);
    if let Some(hits) =
        quantized::indexed_search(db, model, &query, k, min_similarity, &filters_sql, &values)?
    {
        return Ok(hits);
    }
    let joins = if filters_sql.is_empty() {
        ""
    } else {
        " JOIN chunks c ON c.id=e.chunk_id JOIN documents d ON d.id=c.document_id"
    };
    // SQLite's existing model index orders equal model keys by rowid. Seek
    // to the last row without sorting or walking previously scored vectors.
    // Bound the scan to the rows present at admission. An active ingest can
    // keep appending new rows while this search releases the lock between pages.
    let last: Option<i64> = db.conn().query_row(
        "SELECT max(rowid) FROM embeddings WHERE model=?1",
        [model],
        |row| row.get(0),
    )?;
    let Some(last) = last else {
        return Ok(Vec::new());
    };
    values.push(last.into());
    let upper = values.len();
    values.push(i64::MIN.into());
    let lower = values.len();
    let sql = format!(
        "SELECT e.rowid,e.chunk_id,e.vector,CASE WHEN e.norm_revision=e.revision THEN e.vector_norm END FROM embeddings e{joins}
        WHERE e.model=?1 {filters_sql} AND e.rowid BETWEEN ?{lower} AND ?{upper}
        ORDER BY e.rowid LIMIT {BATCH_SIZE}"
    );
    loop {
        let conn = db.conn();
        let mut statement = conn.prepare_cached(&sql)?;
        let mut rows = statement.query(rusqlite::params_from_iter(&values))?;
        let mut count = 0;
        let mut last_rowid = 0;
        while let Some(row) = rows.next()? {
            count += 1;
            last_rowid = row.get(0)?;
            let bytes = row.get_ref(2)?.as_blob().map_err(rusqlite::Error::from)?;
            let Some(score) = query
                .score(bytes, row.get(3)?)
                .filter(|score| *score >= min_similarity)
            else {
                continue;
            };
            let chunk_id = row.get_ref(1)?.as_str().map_err(rusqlite::Error::from)?;
            record_vector_hit(&mut top_k, k, chunk_id, score);
        }
        if count < BATCH_SIZE || last_rowid == last {
            break;
        }
        *values.last_mut().expect("rowid parameter") = (last_rowid + 1).into();
    }
    Ok(top_k
        .into_sorted_vec()
        .into_iter()
        .map(|hit| (hit.chunk_id, hit.score))
        .collect())
}

// ---------------------------------------------------------------------------
// Internal helpers
// ---------------------------------------------------------------------------

/// Returns a small score boost based on document recency.
/// < 3 days: +0.08, < 7 days: +0.05, < 30 days: +0.02, older: 0.0
fn recency_boost(modified_at: &str) -> f64 {
    if let Ok(ts) = chrono::DateTime::parse_from_rfc3339(modified_at) {
        let age = chrono::Utc::now().signed_duration_since(ts);
        if age.num_days() < 3 {
            0.08
        } else if age.num_days() < 7 {
            0.05
        } else if age.num_days() < 30 {
            0.02
        } else {
            0.0
        }
    } else {
        // Try parsing as SQLite datetime format (YYYY-MM-DD HH:MM:SS)
        if let Ok(naive) = chrono::NaiveDateTime::parse_from_str(modified_at, "%Y-%m-%d %H:%M:%S") {
            let ts = naive.and_utc();
            let age = chrono::Utc::now().signed_duration_since(ts);
            if age.num_days() < 3 {
                0.08
            } else if age.num_days() < 7 {
                0.05
            } else if age.num_days() < 30 {
                0.02
            } else {
                0.0
            }
        } else {
            0.0
        }
    }
}

/// Query document modified_at timestamps and compute per-document recency boosts.
fn get_document_recency_boosts(
    db: &Database,
    doc_ids: &[String],
) -> Result<HashMap<String, f64>, CoreError> {
    if doc_ids.is_empty() {
        return Ok(HashMap::new());
    }
    let conn = db.conn();
    let placeholders: Vec<String> = (1..=doc_ids.len()).map(|i| format!("?{i}")).collect();
    let sql = format!(
        "SELECT id, modified_at FROM documents WHERE id IN ({})",
        placeholders.join(", ")
    );
    let mut stmt = conn.prepare_cached(&sql)?;
    let params: Vec<Box<dyn rusqlite::types::ToSql>> = doc_ids
        .iter()
        .map(|id| Box::new(id.clone()) as Box<dyn rusqlite::types::ToSql>)
        .collect();
    let param_refs: Vec<&dyn rusqlite::types::ToSql> = params.iter().map(|p| p.as_ref()).collect();
    let mut boosts = HashMap::new();
    let rows = stmt.query_map(&*param_refs, |row| {
        let id: String = row.get(0)?;
        let modified_at: String = row.get(1)?;
        Ok((id, modified_at))
    })?;
    for row in rows {
        let (id, modified_at) = row?;
        let boost = recency_boost(&modified_at);
        if boost > 0.0 {
            boosts.insert(id, boost);
        }
    }
    Ok(boosts)
}

/// Query the `playbook_citations` table and return a map of chunk_id → number of
/// distinct playbooks citing that chunk. Used by Layer 5 of feedback reranking.
fn get_playbook_cited_chunks(
    db: &Database,
    ids: &[String],
) -> Result<HashMap<String, usize>, CoreError> {
    let conn = db.conn();
    let mut stmt = conn.prepare_cached(
        "SELECT chunk_id, COUNT(DISTINCT playbook_id) FROM playbook_citations
         WHERE chunk_id IN (SELECT value FROM json_each(?1)) GROUP BY chunk_id",
    )?;
    let mut map = HashMap::new();
    let rows = stmt.query_map([serde_json::to_string(ids)?], |row| {
        let chunk_id: String = row.get(0)?;
        let count: i64 = row.get(1)?;
        Ok((chunk_id, count as usize))
    })?;
    for row in rows {
        let (chunk_id, count) = row?;
        map.insert(chunk_id, count);
    }
    Ok(map)
}

/// Compute a credibility score for a document based on its path/source.
///
/// Returns a value in \[0.0, 1.0\]:
/// - Official/authoritative domains (gov, edu, org, major news) → 0.9–1.0
/// - Known tech sources (stackoverflow, github, MDN, docs sites) → 0.8–0.9
/// - General web pages → 0.5–0.7
/// - Local files → 0.7 (user-curated content)
/// - Unknown/low-quality → 0.3–0.5
fn compute_credibility(document_path: &str) -> f64 {
    let Ok(url) = url::Url::parse(document_path) else {
        return 0.7;
    };
    if !matches!(url.scheme(), "http" | "https") {
        return 0.7;
    }
    let Some(host) = url.host_str() else {
        return 0.5;
    };
    let host = host.trim_end_matches('.');
    let matches_domain = |domain: &str| {
        host == domain
            || host
                .strip_suffix(domain)
                .is_some_and(|prefix| prefix.ends_with('.'))
    };
    if host.ends_with(".gov")
        || host.ends_with(".edu")
        || ["reuters.com", "apnews.com", "bbc.com", "nytimes.com"]
            .into_iter()
            .any(matches_domain)
    {
        0.95
    } else if [
        "stackoverflow.com",
        "github.com",
        "developer.mozilla.org",
        "docs.rs",
        "docs.python.org",
        "docs.microsoft.com",
        "learn.microsoft.com",
        "dev.to",
    ]
    .into_iter()
    .any(matches_domain)
    {
        0.85
    } else if host.ends_with(".org") {
        0.7
    } else {
        0.5
    }
}

/// Compute freshness in days from a document date string, and return
/// `(freshness_days, freshness_bonus)`.
///
/// Bonus: within 30 days → +0.1, within 1 year → +0.05, older → 0.0.
fn compute_freshness(document_date: &Option<String>) -> (Option<i64>, f64) {
    let date_str = match document_date {
        Some(d) if !d.is_empty() => d,
        _ => return (None, 0.0),
    };
    // Try RFC 3339
    if let Ok(ts) = chrono::DateTime::parse_from_rfc3339(date_str) {
        let days = chrono::Utc::now().signed_duration_since(ts).num_days();
        let bonus = if days <= 30 {
            0.1
        } else if days <= 365 {
            0.05
        } else {
            0.0
        };
        return (Some(days), bonus);
    }
    // Try YYYY-MM-DD
    if let Ok(naive) = chrono::NaiveDate::parse_from_str(date_str, "%Y-%m-%d") {
        let days = (chrono::Utc::now().date_naive() - naive).num_days();
        let bonus = if days <= 30 {
            0.1
        } else if days <= 365 {
            0.05
        } else {
            0.0
        };
        return (Some(days), bonus);
    }
    // Try SQLite datetime format
    if let Ok(naive) = chrono::NaiveDateTime::parse_from_str(date_str, "%Y-%m-%d %H:%M:%S") {
        let days = chrono::Utc::now()
            .signed_duration_since(naive.and_utc())
            .num_days();
        let bonus = if days <= 30 {
            0.1
        } else if days <= 365 {
            0.05
        } else {
            0.0
        };
        return (Some(days), bonus);
    }
    (None, 0.0)
}

/// Enrich evidence cards with credibility and freshness scores, and blend
/// them into the final ranking score.
///
/// `final_score = bm25_score * 0.7 + credibility * 0.2 + freshness * 0.1`
fn apply_credibility_scoring(cards: &mut [EvidenceCard]) {
    for card in cards.iter_mut() {
        let credibility = compute_credibility(&card.document_path);
        let (freshness_days, freshness_bonus) = compute_freshness(&card.document_date);

        card.credibility = Some(credibility);
        card.freshness_days = freshness_days;

        card.score = card.score * 0.7 + credibility * 0.2 + freshness_bonus * 0.1;
    }
    cards.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then_with(|| a.chunk_id.cmp(&b.chunk_id))
    });
}

/// Apply feedback-based score adjustments, document-level feedback propagation,
/// recency boost, source preference injection, playbook citation boost, and re-sort.
///
/// Layers applied:
/// 1. Direct chunk/query feedback (upvote +0.15, downvote −0.15, pin +0.25, clamped ±0.5)
/// 2. Document-level feedback propagation (+0.03*N/-0.02*N, only if no direct feedback)
/// 3. Recency boost based on document modified_at
/// 4. Source preference boost (+0.05 for preferred sources)
/// 5. Playbook citation boost (+0.10 single playbook, +0.15 multiple playbooks)
fn apply_feedback_reranking(
    cards: &mut [EvidenceCard],
    db: &Database,
    query_text: &str,
) -> Result<(), CoreError> {
    if cards.is_empty() {
        return Ok(());
    }
    let chunk_ids: Vec<String> = cards.iter().map(|c| c.chunk_id.to_string()).collect();

    // Layer 1: Direct chunk/query feedback
    let adjustments = db.get_feedback_adjustments(query_text, &chunk_ids)?;

    // Layer 2: Document-level feedback propagation
    let doc_adjustments = db.get_document_feedback_adjustments(&chunk_ids)?;

    // Layer 3: Recency boost
    let doc_ids: Vec<String> = cards.iter().map(|c| c.document_id.to_string()).collect();
    let recency_boosts = get_document_recency_boosts(db, &doc_ids)?;

    // Layer 4: Source preference
    let mut source_ids: Vec<_> = cards.iter().map(|card| card.source_id).collect();
    source_ids.sort_unstable();
    source_ids.dedup();
    let preferred_sources =
        personalization::preferred_source_ids(db, &source_ids, 5).unwrap_or_default();

    // Layer 5: Playbook citation boost
    let playbook_cited = get_playbook_cited_chunks(db, &chunk_ids)?;

    for card in cards.iter_mut() {
        let id = card.chunk_id.to_string();
        let mut adj = adjustments.get(&id).copied().unwrap_or(0.0);

        // Only add doc-level boost if this chunk has no direct feedback
        if !adjustments.contains_key(&id) {
            adj += doc_adjustments.get(&id).copied().unwrap_or(0.0);
        }

        // Add recency boost
        let doc_id = card.document_id.to_string();
        adj += recency_boosts.get(&doc_id).copied().unwrap_or(0.0);

        // Add source preference boost
        if preferred_sources.contains(&card.source_id) {
            adj += 0.05;
        }

        // Add playbook citation boost
        if let Some(&count) = playbook_cited.get(&id) {
            adj += if count > 1 { 0.15 } else { 0.10 };
        }

        if adj.abs() > 1e-9 {
            card.score = (card.score + adj).max(0.0);
        }
    }
    cards.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then_with(|| a.chunk_id.cmp(&b.chunk_id))
    });
    Ok(())
}

/// Build an FTS5 MATCH expression from raw user input.
///
/// Each whitespace-separated token is double-quoted to escape FTS5 special
/// characters. A trailing `*` on the last token is preserved for prefix
/// search (e.g. `"depl"*`).
fn build_fts_query(input: &str) -> String {
    crate::lexical::query(input)
}

/// Extract search terms from the user query for highlight computation.
///
/// Strips trailing `*` from tokens and lowercases them.
fn extract_terms(input: &str) -> Vec<String> {
    input
        .split_whitespace()
        .map(|t| t.trim_end_matches('*').to_lowercase())
        .filter(|t| !t.is_empty())
        .collect()
}

/// Find all case-insensitive occurrences of each term in `content`.
///
/// Returns highlights sorted by start position.
fn compute_highlights(content: &str, terms: &[String]) -> Vec<Highlight> {
    let mut highlights = Vec::new();
    let mut content_lower = String::new();
    let mut positions = Vec::new();
    let mut utf16_offset = 0;
    for ch in content.chars() {
        let end = utf16_offset + ch.len_utf16();
        for lower in ch.to_lowercase() {
            content_lower.push(lower);
            positions.extend(std::iter::repeat_n((utf16_offset, end), lower.len_utf8()));
        }
        utf16_offset = end;
    }

    for term in terms {
        if term.is_empty() {
            continue;
        }
        let mut start = 0;
        while let Some(pos) = content_lower[start..].find(term.as_str()) {
            let abs_start = start + pos;
            let abs_end = abs_start + term.len();
            highlights.push(Highlight {
                start: positions[abs_start].0,
                end: positions[abs_end - 1].1,
                term: term.clone(),
            });
            start = abs_end;
        }
    }

    highlights.sort_by_key(|h| (h.start, h.end));
    let mut merged: Vec<Highlight> = Vec::new();
    for highlight in highlights {
        if let Some(previous) = merged
            .last_mut()
            .filter(|previous| previous.end > highlight.start)
        {
            previous.end = previous.end.max(highlight.end);
        } else {
            merged.push(highlight);
        }
    }
    merged
}

/// Extract `heading_context` from the chunk's `metadata_json`.
///
/// The ingest module stores it as `{"heading_context":"Some Heading"}`.
/// We return it as a single-element `Vec<String>` (or empty if absent).
fn parse_heading_path(metadata_json: &str) -> Vec<String> {
    #[derive(Deserialize)]
    struct Meta {
        heading_context: Option<String>,
    }

    serde_json::from_str::<Meta>(metadata_json)
        .ok()
        .and_then(|m| m.heading_context)
        .map(|h| vec![h])
        .unwrap_or_default()
}

/// Derive a human-readable source name from a root path.
///
/// Uses the last path component (directory name).
fn extract_source_name(root_path: &str) -> String {
    std::path::Path::new(root_path)
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| root_path.to_string())
}

/// Extract a document date from serialized metadata JSON.
///
/// Checks for `date`, `created`, `modified`, `fs_created_at`, `fs_modified_at`
/// keys (in that priority order) and returns the first found.
fn extract_document_date(metadata_json: &str) -> Option<String> {
    let map: HashMap<String, String> = serde_json::from_str(metadata_json).unwrap_or_default();
    map.get("date")
        .or_else(|| map.get("created"))
        .or_else(|| map.get("modified"))
        .or_else(|| map.get("fs_created_at"))
        .or_else(|| map.get("fs_modified_at"))
        .cloned()
}

/// Convert a [`FileType`] enum variant to the MIME string(s) stored in the DB.
fn file_type_to_mimes(ft: &FileType) -> Vec<String> {
    match ft {
        FileType::Markdown => vec!["text/markdown".to_string()],
        FileType::PlainText => vec!["text/plain".to_string()],
        FileType::Log => vec!["text/x-log".to_string()],
        FileType::Pdf => vec!["application/pdf".to_string()],
        FileType::Docx => {
            vec![
                "application/vnd.openxmlformats-officedocument.wordprocessingml.document"
                    .to_string(),
            ]
        }
        FileType::Excel => {
            vec!["application/vnd.openxmlformats-officedocument.spreadsheetml.sheet".to_string()]
        }
        FileType::Pptx => {
            vec![
                "application/vnd.openxmlformats-officedocument.presentationml.presentation"
                    .to_string(),
            ]
        }
        FileType::Image => vec![
            "image/jpeg".to_string(),
            "image/png".to_string(),
            "image/gif".to_string(),
            "image/webp".to_string(),
        ],
        FileType::Video => {
            #[cfg(feature = "video")]
            {
                crate::video::VIDEO_MIME_TYPES
                    .iter()
                    .map(|s| s.to_string())
                    .collect()
            }
            #[cfg(not(feature = "video"))]
            {
                vec![
                    "video/mp4".to_string(),
                    "video/webm".to_string(),
                    "video/quicktime".to_string(),
                    "video/x-matroska".to_string(),
                ]
            }
        }
        FileType::Audio => {
            #[cfg(feature = "video")]
            {
                crate::video::AUDIO_MIME_TYPES
                    .iter()
                    .map(|s| s.to_string())
                    .collect()
            }
            #[cfg(not(feature = "video"))]
            {
                vec![
                    "audio/mpeg".to_string(),
                    "audio/wav".to_string(),
                    "audio/flac".to_string(),
                    "audio/ogg".to_string(),
                    "audio/aac".to_string(),
                    "audio/mp4".to_string(),
                    "audio/x-ms-wma".to_string(),
                    "audio/opus".to_string(),
                ]
            }
        }
    }
}

/// Reciprocal Rank Fusion merge of two ranked result lists.
///
/// `k` is the RRF constant (typically 60). Ranks are 1-indexed.
/// Returns `(chunk_id, rrf_score)` sorted by score DESC.
fn rrf_merge(
    fts_results: &[(String, f32)],
    vec_results: &[(String, f32)],
    k: f32,
) -> Vec<(String, f32)> {
    let mut scores: HashMap<String, f32> = HashMap::new();

    for (rank, (chunk_id, _)) in fts_results.iter().enumerate() {
        let r = (rank + 1) as f32;
        *scores.entry(chunk_id.clone()).or_insert(0.0) += 1.0 / (k + r);
    }

    for (rank, (chunk_id, _)) in vec_results.iter().enumerate() {
        let r = (rank + 1) as f32;
        *scores.entry(chunk_id.clone()).or_insert(0.0) += 1.0 / (k + r);
    }

    let mut merged: Vec<(String, f32)> = scores.into_iter().collect();
    merged.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    merged
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compile::EntityType;
    use crate::models::SearchFilters;
    use rusqlite::params;

    // ── helpers ──────────────────────────────────────────────────────────

    fn test_db() -> Database {
        let db = Database::open_memory().expect("open in-memory db");
        db.save_embedder_config(&crate::embed::EmbedderConfig {
            provider: "tfidf".into(),
            ..crate::embed::EmbedderConfig::default()
        })
        .expect("set tfidf config for test");
        db
    }

    #[test]
    fn knowledge_bilingual_lexical_update_delete_and_rebuild() {
        let db = test_db();
        let (source, chunk) = {
            let conn = db.conn();
            let source = insert_source(&conn);
            let document = insert_document(&conn, &source, "text/plain");
            let chunk = insert_chunk(&conn, &document, "公司差旅报销标准规定员工每日住宿上限为五百元。English retry_guard uses ERR-429 with backoff.");
            (source, chunk)
        };
        let query = |text: &str| SearchQuery {
            text: text.into(),
            filters: SearchFilters::default(),
            limit: 10,
            offset: 0,
        };
        for text in [
            "报销标准",
            "住宿上限",
            "员工每日住宿上限是多少？",
            "ERR-429表示什么？",
            "差旅",
            "元",
            "retry_guard",
            "ERR-429",
            "backo*",
        ] {
            assert_eq!(
                search_internal(&db, &query(text), false)
                    .unwrap()
                    .evidence_cards
                    .len(),
                1,
                "missing {text}"
            );
        }
        let filename = db
            .conn()
            .query_row("SELECT path FROM documents", [], |row| {
                row.get::<_, String>(0)
            })
            .unwrap();
        let filename = filename.rsplit('/').next().unwrap();
        for text in ["员工每日住宿上限是多少？", filename] {
            let result = hybrid_search(&db, &query(text)).unwrap();
            assert_eq!(result.evidence_cards[0].chunk_id.to_string(), chunk);
            assert!(result.evidence_cards[0].evidence_ref.is_some());
            let mut excluded = query(text);
            excluded.filters.source_ids = vec![Uuid::new_v4()];
            assert!(hybrid_search(&db, &excluded)
                .unwrap()
                .evidence_cards
                .is_empty());
        }
        for text in ["员工海外年假是多少天？", "ERR-204表示什么？"] {
            assert!(search_internal(&db, &query(text), false)
                .unwrap()
                .evidence_cards
                .is_empty());
        }
        let mut scoped = query("报销标准");
        scoped.filters.source_ids = vec![Uuid::new_v4()];
        assert!(search_internal(&db, &scoped, false)
            .unwrap()
            .evidence_cards
            .is_empty());
        db.conn()
            .execute(
                "UPDATE chunks SET content='新版差旅报销规范规定住宿限额为六百元。' WHERE id=?1",
                [&chunk],
            )
            .unwrap();
        assert!(search_internal(&db, &query("住宿上限"), false)
            .unwrap()
            .evidence_cards
            .is_empty());
        assert_eq!(
            search_internal(&db, &query("住宿限额"), false)
                .unwrap()
                .evidence_cards
                .len(),
            1
        );
        db.rebuild_fts_index().unwrap();
        assert!(db.integrity_check().unwrap());
        assert_eq!(
            search_internal(&db, &query("住宿限额"), false)
                .unwrap()
                .evidence_cards
                .len(),
            1
        );
        db.conn()
            .execute("DELETE FROM sources WHERE id=?1", [source])
            .unwrap();
        assert!(search_internal(&db, &query("住宿限额"), false)
            .unwrap()
            .evidence_cards
            .is_empty());
        assert!(db.integrity_check().unwrap());
    }

    #[test]
    fn knowledge_highlights_use_utf16_offsets_and_merge_overlaps() {
        let content = "😀中文报销标准和报销";
        let spans = compute_highlights(content, &["报销".into(), "报销标准".into()]);
        let utf16: Vec<u16> = content.encode_utf16().collect();
        let highlighted = spans
            .iter()
            .map(|span| String::from_utf16(&utf16[span.start..span.end]).unwrap())
            .collect::<Vec<_>>();
        assert_eq!(highlighted, ["报销标准", "报销"]);
        assert_eq!(spans[0].start, 4);
    }

    fn new_id() -> String {
        uuid::Uuid::new_v4().to_string()
    }

    fn insert_source(conn: &std::sync::MutexGuard<'_, rusqlite::Connection>) -> String {
        let id = new_id();
        conn.execute(
            "INSERT INTO sources (id, kind, root_path) VALUES (?1, 'local_folder', ?2)",
            params![&id, format!("/tmp/src-{}", &id[..8])],
        )
        .expect("insert source");
        id
    }

    fn insert_document(
        conn: &std::sync::MutexGuard<'_, rusqlite::Connection>,
        source_id: &str,
        mime_type: &str,
    ) -> String {
        let id = new_id();
        conn.execute(
            "INSERT INTO documents (id, source_id, path, title, mime_type, file_size, modified_at, content_hash)
             VALUES (?1, ?2, ?3, 'Test Doc', ?4, 1234, datetime('now'), ?5)",
            params![
                &id,
                source_id,
                format!("/tmp/doc-{}.md", &id[..8]),
                mime_type,
                format!("hash-{}", &id[..8]),
            ],
        )
        .expect("insert document");
        id
    }

    /// Auto-incrementing chunk index for tests with multiple chunks per document.
    static CHUNK_INDEX: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

    fn insert_chunk(
        conn: &std::sync::MutexGuard<'_, rusqlite::Connection>,
        document_id: &str,
        content: &str,
    ) -> String {
        let id = new_id();
        let idx = CHUNK_INDEX.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        conn.execute(
            "INSERT INTO chunks (id, document_id, chunk_index, kind, content,
                                 start_offset, end_offset, line_start, line_end,
                                 content_hash, metadata_json)
             VALUES (?1, ?2, ?3, 'text', ?4, 0, ?5, 1, 10, ?6, '{}')",
            params![
                &id,
                document_id,
                idx,
                content,
                content.len() as i64,
                format!("hash-{}", &id[..8])
            ],
        )
        .expect("insert chunk");
        id
    }

    fn insert_chunk_with_heading(
        conn: &std::sync::MutexGuard<'_, rusqlite::Connection>,
        document_id: &str,
        content: &str,
        heading: &str,
    ) -> String {
        let id = new_id();
        let idx = CHUNK_INDEX.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let metadata = format!(
            r#"{{"heading_context":{}}}"#,
            serde_json::to_string(heading).unwrap()
        );
        conn.execute(
            "INSERT INTO chunks (id, document_id, chunk_index, kind, content,
                                 start_offset, end_offset, line_start, line_end,
                                 content_hash, metadata_json)
             VALUES (?1, ?2, ?3, 'text', ?4, 0, ?5, 1, 10, ?6, ?7)",
            params![
                &id,
                document_id,
                idx,
                content,
                content.len() as i64,
                format!("hash-{}", &id[..8]),
                &metadata
            ],
        )
        .expect("insert chunk");
        id
    }

    fn default_query(text: &str) -> SearchQuery {
        SearchQuery {
            text: text.to_string(),
            filters: SearchFilters::default(),
            limit: 20,
            offset: 0,
        }
    }

    struct PaginationInferenceService {
        url: String,
        requests: std::sync::Arc<std::sync::Mutex<Vec<Vec<String>>>>,
        stopped: std::sync::Arc<std::sync::atomic::AtomicBool>,
        mode: std::sync::Arc<std::sync::atomic::AtomicUsize>,
        worker: Option<std::thread::JoinHandle<()>>,
    }

    impl PaginationInferenceService {
        fn new() -> Self {
            use std::io::{Read, Write};
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let address = listener.local_addr().unwrap();
            let stopped = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let worker_stopped = stopped.clone();
            let requests = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
            let worker_requests = requests.clone();
            let mode = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
            let worker_mode = mode.clone();
            let worker = std::thread::spawn(move || loop {
                let (mut stream, _) = listener.accept().unwrap();
                if worker_stopped.load(std::sync::atomic::Ordering::SeqCst) {
                    break;
                }
                stream
                    .set_read_timeout(Some(std::time::Duration::from_secs(5)))
                    .unwrap();
                let mut bytes = Vec::new();
                let mut buffer = [0; 8192];
                let request: serde_json::Value = loop {
                    let length = stream.read(&mut buffer).unwrap();
                    assert!(length > 0);
                    bytes.extend_from_slice(&buffer[..length]);
                    if let Some(end) = bytes.windows(4).position(|part| part == b"\r\n\r\n") {
                        let headers = String::from_utf8_lossy(&bytes[..end]).to_ascii_lowercase();
                        let size: usize = headers
                            .lines()
                            .find_map(|line| {
                                line.strip_prefix("content-length:")
                                    .map(|value| value.trim().parse().unwrap())
                            })
                            .unwrap();
                        if bytes.len() >= end + 4 + size {
                            break serde_json::from_slice(&bytes[end + 4..end + 4 + size]).unwrap();
                        }
                    }
                };
                let response_mode = worker_mode.load(std::sync::atomic::Ordering::SeqCst);
                if response_mode >= 3 {
                    let inputs: Vec<String> =
                        serde_json::from_value(request["input"].clone()).unwrap();
                    worker_requests.lock().unwrap().push(inputs);
                    let (status, payload) = if response_mode == 3 {
                        (
                            "200 OK",
                            serde_json::json!({"data":[{"index":0,"embedding":[1.0,0.0]}]}),
                        )
                    } else {
                        (
                            "400 Bad Request",
                            serde_json::json!({"error":{"message":"fixture embedding provider failure"}}),
                        )
                    };
                    let response = payload.to_string();
                    write!(stream, "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", response.len(), response).unwrap();
                    continue;
                }
                let texts: Vec<String> = serde_json::from_value(request["texts"].clone()).unwrap();
                let mut scores: Vec<_> = texts
                    .iter()
                    .enumerate()
                    .map(|(index, text)| {
                        let rank = text
                            .split_whitespace()
                            .find_map(|word| {
                                word.strip_prefix("rank_")
                                    .and_then(|rank| rank.parse::<f64>().ok())
                            })
                            .unwrap();
                        serde_json::json!({"index":index,"score":if response_mode == 1 {0.5} else {rank / 1000.0}})
                    })
                    .collect();
                if response_mode == 2 {
                    scores.clear();
                }
                worker_requests.lock().unwrap().push(texts);
                let response = serde_json::to_string(&scores).unwrap();
                write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", response.len(), response).unwrap();
            });
            Self {
                url: format!("http://{address}/rerank"),
                requests,
                stopped,
                mode,
                worker: Some(worker),
            }
        }
    }

    impl Drop for PaginationInferenceService {
        fn drop(&mut self) {
            self.stopped
                .store(true, std::sync::atomic::Ordering::SeqCst);
            let address = reqwest::Url::parse(&self.url).unwrap();
            let _ = std::net::TcpStream::connect(("127.0.0.1", address.port().unwrap()));
            self.worker.take().unwrap().join().unwrap();
        }
    }

    fn pagination_fixture(documents: usize, chunks: usize) -> Database {
        let db = test_db();
        {
            let conn = db.conn();
            let source = insert_source(&conn);
            for index in 0..documents {
                let document = insert_document(&conn, &source, "text/plain");
                for block in 0..chunks {
                    insert_chunk(
                        &conn,
                        &document,
                        &format!("pagination evidence rank_{index:03} block_{block:03}"),
                    );
                }
            }
        }
        db
    }

    fn assert_pagination_matches_whole(
        db: &Database,
        search_fn: fn(&Database, &SearchQuery) -> Result<SearchResult, CoreError>,
        expected_cards: usize,
    ) {
        let query = SearchQuery {
            text: "pagination".into(),
            limit: 200,
            ..default_query("pagination")
        };
        let all = search_fn(db, &query).unwrap();
        let expected: Vec<_> = all
            .evidence_cards
            .iter()
            .map(|card| card.chunk_id)
            .collect();
        assert_eq!(expected.len(), expected_cards);
        let mut pages = Vec::new();
        for offset in (0..expected_cards).step_by(20) {
            let page = search_fn(
                db,
                &SearchQuery {
                    limit: 20,
                    offset: offset as u32,
                    ..query.clone()
                },
            )
            .unwrap();
            assert_eq!(page.total_matches, all.total_matches);
            pages.extend(page.evidence_cards.into_iter().map(|card| card.chunk_id));
        }
        assert_eq!(
            pages.iter().collect::<HashSet<_>>().len(),
            pages.len(),
            "adjacent pages must not repeat evidence"
        );
        assert_eq!(
            pages, expected,
            "page concatenation must equal the same complete ranking"
        );
        assert_eq!(pages.iter().collect::<HashSet<_>>().len(), expected_cards);
        assert_eq!(
            all.total_matches, expected_cards,
            "total must describe pageable cards after packing"
        );
        let beyond = search_fn(
            db,
            &SearchQuery {
                limit: 20,
                offset: u32::MAX,
                ..query
            },
        )
        .unwrap();
        assert!(beyond.evidence_cards.is_empty());
        assert_eq!(beyond.total_matches, expected_cards);
    }

    #[test]
    fn semantic_pagination_ranks_one_pool_before_document_and_research_packing() {
        let db = pagination_fixture(65, 2);
        let service = PaginationInferenceService::new();
        for (max_candidates, mode) in [(128, 0), (1, 1), (64, 1), (128, 2)] {
            service
                .mode
                .store(mode, std::sync::atomic::Ordering::SeqCst);
            db.save_knowledge_services_config(
                &crate::knowledge_services::KnowledgeServicesConfig {
                    reranker_url: service.url.clone(),
                    max_candidates,
                    ..Default::default()
                },
            )
            .unwrap();
            for (search_fn, expected) in [
                (search as fn(&Database, &SearchQuery) -> _, 65),
                (hybrid_search, 65),
                (research_search, 130),
            ] {
                service.requests.lock().unwrap().clear();
                assert_pagination_matches_whole(&db, search_fn, expected);
                let ranking = search_fn(&db, &default_query("pagination"))
                    .unwrap()
                    .ranking
                    .unwrap();
                assert_eq!(
                    ranking.method,
                    if mode == 2 {
                        "lexical_rules"
                    } else {
                        "semantic_cross_encoder"
                    }
                );
                assert_eq!(ranking.fallback_reason.is_some(), mode == 2);
                let requests = service.requests.lock().unwrap();
                assert!(requests.len() > 1);
                assert!(requests
                    .iter()
                    .all(|request| request == &requests[0] && request.len() <= max_candidates));
            }
        }
    }

    #[test]
    fn rule_and_vector_pagination_have_stable_ties_and_packed_totals() {
        let db = pagination_fixture(24, 3);
        let promoted: String = db
            .conn()
            .query_row(
                "SELECT id FROM chunks ORDER BY id DESC LIMIT 1",
                [],
                |row| row.get(0),
            )
            .unwrap();
        db.add_feedback(
            &promoted,
            "pagination",
            crate::feedback::FeedbackAction::Pin,
        )
        .unwrap();
        assert_eq!(
            search(&db, &default_query("pagination"))
                .unwrap()
                .evidence_cards[0]
                .chunk_id
                .to_string(),
            promoted
        );
        assert_pagination_matches_whole(&db, search, 24);
        assert_pagination_matches_whole(&db, hybrid_search, 24);
        db.save_embedder_state(
            "tfidf-v1",
            &HashMap::from([("pagination".to_string(), 0)]),
            &[1.0],
        )
        .unwrap();
        let chunks: Vec<String> = {
            let conn = db.conn();
            let mut stmt = conn.prepare("SELECT id FROM chunks").unwrap();
            stmt.query_map([], |row| row.get(0))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap()
        };
        for chunk in chunks {
            db.store_embedding(&chunk, "tfidf-v1", &[1.0]).unwrap();
        }
        let result = hybrid_search(&db, &default_query("pagination")).unwrap();
        assert!(result.search_mode.starts_with("hybrid"));
        assert_pagination_matches_whole(&db, hybrid_search, 24);
        assert_pagination_matches_whole(&db, research_search, 72);
        let service = PaginationInferenceService::new();
        db.save_knowledge_services_config(&crate::knowledge_services::KnowledgeServicesConfig {
            reranker_url: service.url.clone(),
            max_candidates: 64,
            ..Default::default()
        })
        .unwrap();
        assert_pagination_matches_whole(&db, hybrid_search, 24);
        assert_pagination_matches_whole(&db, research_search, 72);
    }

    #[test]
    fn graph_only_pagination_uses_one_expansion_budget() {
        let db = test_db();
        let documents: Vec<_> = {
            let conn = db.conn();
            let source = insert_source(&conn);
            (0..45)
                .map(|index| {
                    let document = insert_document(&conn, &source, "text/plain");
                    insert_chunk(
                        &conn,
                        &document,
                        &format!("Original paragraph for record {index}"),
                    );
                    document
                })
                .collect()
        };
        let entity = db
            .upsert_entity(
                "Pagination concept",
                &EntityType::Concept,
                "pagination",
                &documents[0],
            )
            .unwrap();
        for document in &documents {
            db.link_document_entity(document, &entity.id, 1.0, "pagination")
                .unwrap();
        }
        assert_pagination_matches_whole(&db, search, 45);
        assert_pagination_matches_whole(&db, hybrid_search, 45);
    }

    #[test]
    fn embedding_failure_changes_pagination_basis_before_returning_tfidf_evidence() {
        let db = pagination_fixture(2, 1);
        let service = PaginationInferenceService::new();
        service.mode.store(3, std::sync::atomic::Ordering::SeqCst);
        let config = crate::embed::EmbedderConfig {
            provider: "api".into(),
            api_base_url: format!("{}/v1", service.url.trim_end_matches("/rerank")),
            api_model: "pagination-fixture".into(),
            vector_dimensions: 2,
            ..Default::default()
        };
        db.save_embedder_config(&config).unwrap();
        let space = crate::embed::ApiEmbedder::configured_space_id(&config);
        let chunks: Vec<String> = {
            let conn = db.conn();
            let mut statement = conn.prepare("SELECT id FROM chunks ORDER BY id").unwrap();
            statement
                .query_map([], |row| row.get(0))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap()
        };
        db.store_embedding(&chunks[0], &space, &[1.0, 0.0]).unwrap();
        db.store_embedding(&chunks[1], &space, &[0.0, 1.0]).unwrap();
        db.save_embedder_state(
            "tfidf-v1",
            &HashMap::from([("pagination".into(), 0)]),
            &[1.0],
        )
        .unwrap();
        db.store_embedding(&chunks[0], "tfidf-v1", &[0.0]).unwrap();
        db.store_embedding(&chunks[1], "tfidf-v1", &[1.0]).unwrap();
        let query = SearchQuery {
            limit: 1,
            ..default_query("pagination")
        };
        let first = hybrid_search(&db, &query).unwrap();
        service.mode.store(4, std::sync::atomic::Ordering::SeqCst);
        let next = hybrid_search(
            &db,
            &SearchQuery {
                offset: 1,
                ..query.clone()
            },
        )
        .unwrap();
        let restarted = hybrid_search(&db, &query).unwrap();
        assert_eq!(first.evidence_cards[0].chunk_id.to_string(), chunks[0]);
        assert_eq!(restarted.evidence_cards[0].chunk_id.to_string(), chunks[1]);
        assert_eq!(
            next.evidence_cards[0].chunk_id,
            first.evidence_cards[0].chunk_id
        );
        assert_eq!(first.search_mode, "hybrid");
        assert_eq!(next.search_mode, "hybrid+tfidf-fallback");
        assert_eq!(restarted.search_mode, next.search_mode);
    }

    #[test]
    fn pagination_horizon_is_bounded_after_filters() {
        let db = pagination_fixture(SEARCH_CANDIDATE_LIMIT + 3, 1);
        let query = default_query("pagination");
        let first = search(&db, &query).unwrap();
        assert_eq!(first.total_matches, SEARCH_CANDIDATE_LIMIT);
        assert!(first.candidate_limit_reached);
        let beyond = search(
            &db,
            &SearchQuery {
                offset: u32::MAX,
                ..query.clone()
            },
        )
        .unwrap();
        assert!(beyond.evidence_cards.is_empty());
        assert_eq!(beyond.total_matches, SEARCH_CANDIDATE_LIMIT);
        assert!(beyond.candidate_limit_reached);
        let document: String = db
            .conn()
            .query_row(
                "SELECT document_id FROM chunks ORDER BY id DESC LIMIT 1",
                [],
                |row| row.get(0),
            )
            .unwrap();
        let scoped = search(
            &db,
            &SearchQuery {
                filters: SearchFilters {
                    document_ids: vec![Uuid::parse_str(&document).unwrap()],
                    ..Default::default()
                },
                ..query
            },
        )
        .unwrap();
        assert_eq!(scoped.total_matches, 1);
        assert_eq!(scoped.evidence_cards[0].document_id.to_string(), document);
        assert!(!scoped.candidate_limit_reached);
    }

    fn test_card(path: &str, title: &str, content: &str, score: f64) -> EvidenceCard {
        EvidenceCard {
            evidence_ref: None,
            chunk_id: Uuid::new_v4(),
            document_id: Uuid::new_v4(),
            source_id: Uuid::new_v4(),
            source_name: extract_source_name(path),
            document_path: path.to_string(),
            document_title: title.to_string(),
            chunk_index: 0,
            chunk_kind: "text".to_string(),
            content: content.to_string(),
            heading_path: Vec::new(),
            score,
            highlights: Vec::new(),
            snippet: make_snippet(content),
            document_date: None,
            credibility: None,
            freshness_days: None,
        }
    }

    // ── tests ───────────────────────────────────────────────────────────

    #[test]
    fn test_basic_fts_search() {
        let db = test_db();
        {
            let conn = db.conn();
            let sid = insert_source(&conn);
            let did = insert_document(&conn, &sid, "text/markdown");
            insert_chunk(&conn, &did, "the quick brown fox jumps over the lazy dog");
        }

        let result = search(&db, &default_query("quick")).unwrap();
        assert_eq!(result.total_matches, 1);
        assert!(result.evidence_cards[0].content.contains("quick"));
        assert!(result.evidence_cards[0].score > 0.0);
    }

    #[test]
    fn test_search_counts_multiple_matching_chunks_as_one_pageable_document() {
        let db = test_db();
        {
            let conn = db.conn();
            let sid = insert_source(&conn);
            let did = insert_document(&conn, &sid, "text/plain");
            insert_chunk(&conn, &did, "rust is a systems programming language");
            insert_chunk(
                &conn,
                &did,
                "rust guarantees memory safety without garbage collection",
            );
            insert_chunk(&conn, &did, "python is an interpreted language");
        }

        let result = search(&db, &default_query("rust")).unwrap();
        assert_eq!(result.total_matches, 1);
        assert_eq!(result.evidence_cards.len(), 1);
        assert!(result.evidence_cards[0].content.contains("rust"));
    }

    #[test]
    fn test_search_no_results() {
        let db = test_db();
        {
            let conn = db.conn();
            let sid = insert_source(&conn);
            let did = insert_document(&conn, &sid, "text/plain");
            insert_chunk(&conn, &did, "hello world from test document");
        }

        let result = search(&db, &default_query("nonexistentxyzterm")).unwrap();
        assert_eq!(result.total_matches, 0);
        assert!(result.evidence_cards.is_empty());
    }

    #[test]
    fn test_search_empty_query() {
        let db = test_db();

        let result = search(&db, &default_query("")).unwrap();
        assert_eq!(result.total_matches, 0);
        assert!(result.evidence_cards.is_empty());

        let result = search(&db, &default_query("   ")).unwrap();
        assert_eq!(result.total_matches, 0);
    }

    #[test]
    fn test_make_snippet_preserves_utf8_boundaries() {
        let content = "测试条目甲乙丙丁戊己庚辛壬癸".repeat(20);

        let snippet = make_snippet(&content).expect("snippet should be generated");

        assert!(snippet.ends_with('…'));
        assert!(snippet.is_char_boundary(snippet.len() - '…'.len_utf8()));
        assert!(!snippet.contains('\u{fffd}'));
    }

    #[test]
    fn test_search_filter_by_source_id() {
        let db = test_db();
        let sid1;
        let sid2;
        {
            let conn = db.conn();
            sid1 = insert_source(&conn);
            sid2 = insert_source(&conn);
            let did1 = insert_document(&conn, &sid1, "text/plain");
            let did2 = insert_document(&conn, &sid2, "text/plain");
            insert_chunk(&conn, &did1, "deploy the application to production server");
            insert_chunk(&conn, &did2, "deploy the service to staging server");
        }

        let mut query = default_query("deploy");
        query.filters.source_ids = vec![Uuid::parse_str(&sid1).unwrap()];

        let result = search(&db, &query).unwrap();
        assert_eq!(result.total_matches, 1);
        assert!(result.evidence_cards[0].content.contains("production"));
    }

    #[test]
    fn test_search_filter_by_file_type() {
        let db = test_db();
        {
            let conn = db.conn();
            let sid = insert_source(&conn);
            let did_md = insert_document(&conn, &sid, "text/markdown");
            let did_txt = insert_document(&conn, &sid, "text/plain");
            insert_chunk(&conn, &did_md, "kubernetes deployment configuration guide");
            insert_chunk(&conn, &did_txt, "kubernetes cluster monitoring setup");
        }

        let mut query = default_query("kubernetes");
        query.filters.file_types = vec![FileType::Markdown];

        let result = search(&db, &query).unwrap();
        assert_eq!(result.total_matches, 1);
        assert!(result.evidence_cards[0].content.contains("deployment"));
    }

    #[test]
    fn test_highlight_generation() {
        let content = "The Rust programming language is blazingly fast. Rust is safe.";
        let terms = vec!["rust".to_string()];
        let highlights = compute_highlights(content, &terms);

        assert_eq!(highlights.len(), 2);
        assert_eq!(highlights[0].start, 4);
        assert_eq!(highlights[0].end, 8);
        assert_eq!(highlights[0].term, "rust");
        assert_eq!(highlights[1].start, 49);
        assert_eq!(highlights[1].end, 53);
    }

    #[test]
    fn test_highlight_case_insensitive() {
        let content = "RUST and rust and Rust";
        let terms = vec!["rust".to_string()];
        let highlights = compute_highlights(content, &terms);

        assert_eq!(highlights.len(), 3);
    }

    #[test]
    fn test_highlight_multiple_terms() {
        let content = "the quick brown fox jumps over the lazy dog";
        let terms = vec!["quick".to_string(), "fox".to_string()];
        let highlights = compute_highlights(content, &terms);

        assert_eq!(highlights.len(), 2);
        // sorted by start
        assert_eq!(highlights[0].term, "quick");
        assert_eq!(highlights[1].term, "fox");
    }

    #[test]
    fn test_get_evidence_card() {
        let db = test_db();
        let chunk_id;
        {
            let conn = db.conn();
            let sid = insert_source(&conn);
            let did = insert_document(&conn, &sid, "text/markdown");
            chunk_id =
                insert_chunk_with_heading(&conn, &did, "evidence card test content", "Setup");
        }

        let card = get_evidence_card(&db, &chunk_id).unwrap();
        assert_eq!(card.chunk_id.to_string(), chunk_id);
        assert_eq!(card.content, "evidence card test content");
        assert_eq!(card.heading_path, vec!["Setup".to_string()]);
        assert_eq!(card.document_title, "Test Doc");
    }

    #[test]
    fn test_get_evidence_card_not_found() {
        let db = test_db();
        let result = get_evidence_card(&db, "nonexistent-id");
        assert!(result.is_err());
        match result.unwrap_err() {
            CoreError::NotFound(msg) => assert!(msg.contains("nonexistent-id")),
            other => panic!("expected NotFound, got: {other:?}"),
        }
    }

    #[test]
    fn test_build_fts_query_basic() {
        assert_eq!(build_fts_query("hello world"), r#""hello" OR "world""#);
    }

    #[test]
    fn test_build_fts_query_prefix() {
        assert_eq!(build_fts_query("depl*"), r#""depl"*"#);
        assert_eq!(build_fts_query("hello depl*"), r#""hello" OR "depl"*"#);
    }

    #[test]
    fn test_build_fts_query_special_chars() {
        assert_eq!(build_fts_query("c++"), r#""c++""#);
        assert_eq!(build_fts_query("NOT this"), r#""NOT" OR "this""#);
    }

    #[test]
    fn test_extract_source_name() {
        assert_eq!(extract_source_name("/home/user/notes"), "notes");
        assert_eq!(extract_source_name("/tmp/src-abc"), "src-abc");
    }

    #[test]
    fn test_search_with_limit() {
        let db = test_db();
        {
            let conn = db.conn();
            let sid = insert_source(&conn);
            // Each chunk in its own document so dedup doesn't collapse them.
            for i in 0..5 {
                let did = insert_document(&conn, &sid, "text/plain");
                let id = new_id();
                conn.execute(
                    "INSERT INTO chunks (id, document_id, chunk_index, kind, content,
                                         start_offset, end_offset, line_start, line_end,
                                         content_hash, metadata_json)
                     VALUES (?1, ?2, ?3, 'text', ?4, 0, 100, 1, 10, ?5, '{}')",
                    params![
                        &id,
                        &did,
                        i,
                        format!("searchable term number {i}"),
                        format!("hash{i}"),
                    ],
                )
                .expect("insert chunks");
            }
        }

        let mut query = default_query("searchable");
        query.limit = 2;

        let result = search(&db, &query).unwrap();
        assert_eq!(result.evidence_cards.len(), 2);

        let mut config = db.load_app_config().unwrap();
        config.default_search_limit = 3;
        db.save_app_config(&config).unwrap();
        query.limit = 0;
        assert_eq!(search(&db, &query).unwrap().evidence_cards.len(), 3);
        assert_eq!(hybrid_search(&db, &query).unwrap().evidence_cards.len(), 3);
        // An explicit caller limit still takes precedence over the saved default.
        query.limit = 1;
        assert_eq!(hybrid_search(&db, &query).unwrap().evidence_cards.len(), 1);
        config.default_search_limit = 4;
        db.save_app_config(&config).unwrap();
        query.limit = 0;
        assert_eq!(search(&db, &query).unwrap().evidence_cards.len(), 4);
    }

    #[test]
    fn test_search_time_recorded() {
        let db = test_db();
        let result = search(&db, &default_query("anything")).unwrap();
        // search_time_ms should be set (may be 0 if very fast, but field exists)
        assert!(result.search_time_ms < 5000);
    }

    #[test]
    fn test_search_result_has_highlights() {
        let db = test_db();
        {
            let conn = db.conn();
            let sid = insert_source(&conn);
            let did = insert_document(&conn, &sid, "text/markdown");
            insert_chunk(&conn, &did, "Rust is fast and Rust is safe");
        }

        let result = search(&db, &default_query("rust")).unwrap();
        assert_eq!(result.total_matches, 1);

        let card = &result.evidence_cards[0];
        assert_eq!(card.highlights.len(), 2);
        assert_eq!(card.highlights[0].term, "rust");
    }

    #[test]
    fn test_search_lone_star_does_not_crash() {
        let db = test_db();
        {
            let conn = db.conn();
            let sid = insert_source(&conn);
            let did = insert_document(&conn, &sid, "text/plain");
            insert_chunk(&conn, &did, "test content for star search");
        }
        // A lone "*" now produces an empty FTS query → returns empty result
        let result = search(&db, &default_query("*")).unwrap();
        assert_eq!(result.total_matches, 0);
        assert!(result.evidence_cards.is_empty());
    }

    // ── RRF merge tests ─────────────────────────────────────────────

    #[test]
    fn test_rrf_merge_basic() {
        let fts = vec![
            ("a".to_string(), 10.0),
            ("b".to_string(), 8.0),
            ("c".to_string(), 6.0),
        ];
        let vec = vec![
            ("b".to_string(), 0.9),
            ("d".to_string(), 0.8),
            ("a".to_string(), 0.7),
        ];
        let merged = rrf_merge(&fts, &vec, 60.0);

        // All 4 unique IDs present.
        assert_eq!(merged.len(), 4);

        let score_map: HashMap<String, f32> = merged.into_iter().collect();
        let score_a = score_map["a"]; // FTS rank 1 + vec rank 3
        let score_b = score_map["b"]; // FTS rank 2 + vec rank 1
        let score_c = score_map["c"]; // FTS rank 3 only
        let score_d = score_map["d"]; // vec rank 2 only

        // Items in both lists beat items in only one.
        assert!(score_b > score_c);
        assert!(score_a > score_d);
        assert!(score_b > score_d);
        assert!(score_a > score_c);
    }

    #[test]
    fn test_rrf_merge_disjoint() {
        let fts = vec![("a".to_string(), 10.0), ("b".to_string(), 8.0)];
        let vec = vec![("c".to_string(), 0.9), ("d".to_string(), 0.8)];
        let merged = rrf_merge(&fts, &vec, 60.0);

        assert_eq!(merged.len(), 4);
        let score_map: HashMap<String, f32> = merged.into_iter().collect();
        // Same-rank items from different lists get the same score.
        assert!((score_map["a"] - score_map["c"]).abs() < 1e-6);
        assert!((score_map["b"] - score_map["d"]).abs() < 1e-6);
    }

    #[test]
    fn test_rrf_merge_empty_inputs() {
        let fts: Vec<(String, f32)> = vec![];
        let vec: Vec<(String, f32)> = vec![];
        let merged = rrf_merge(&fts, &vec, 60.0);
        assert!(merged.is_empty());
    }

    // ── Hybrid search tests ─────────────────────────────────────────

    #[test]
    fn test_hybrid_search_empty_query() {
        let db = test_db();
        let result = hybrid_search(&db, &default_query("")).unwrap();
        assert_eq!(result.total_matches, 0);
        assert!(result.evidence_cards.is_empty());
        assert_eq!(result.search_mode, "hybrid");
    }

    #[test]
    fn test_hybrid_search_fallback_no_embeddings() {
        let db = test_db();
        {
            let conn = db.conn();
            let sid = insert_source(&conn);
            let did = insert_document(&conn, &sid, "text/markdown");
            insert_chunk(&conn, &did, "rust is a great programming language");
        }

        // No embeddings stored → should fall back to FTS.
        let result = hybrid_search(&db, &default_query("rust")).unwrap();
        assert_eq!(result.search_mode, "fts");
        assert!(!result.evidence_cards.is_empty());
        assert!(result.evidence_cards[0].content.contains("rust"));
    }

    #[test]
    fn test_hybrid_search_expands_with_graph_document_when_text_misses() {
        let db = test_db();
        let (graph_doc_id, graph_chunk_id) = {
            let conn = db.conn();
            let source_id = insert_source(&conn);
            let graph_doc_id = insert_document(&conn, &source_id, "text/markdown");
            let graph_chunk_id =
                insert_chunk(&conn, &graph_doc_id, "PKCE is required for mobile clients.");
            let keyword_doc_id = insert_document(&conn, &source_id, "text/markdown");
            insert_chunk(
                &conn,
                &keyword_doc_id,
                "Authentication decision notes should be reviewed by security.",
            );
            (graph_doc_id, graph_chunk_id)
        };
        let entity = db
            .upsert_entity(
                "Mobile Login",
                &EntityType::Concept,
                "authentication decision for mobile clients",
                &graph_doc_id,
            )
            .expect("entity");
        db.link_document_entity(&graph_doc_id, &entity.id, 1.0, "PKCE rationale")
            .expect("document entity");

        let result = hybrid_search(&db, &default_query("authentication decision")).unwrap();

        assert!(result.search_mode.contains("+graph"));
        assert!(result
            .evidence_cards
            .iter()
            .any(|card| card.document_id.to_string() == graph_doc_id));
        let graph = result.graph_retrieval.expect("graph retrieval report");
        assert!(graph.expanded_chunk_ids.contains(&graph_chunk_id));
        assert!(graph
            .entities
            .iter()
            .any(|entity| entity.label == "Mobile Login"));
    }

    #[test]
    fn test_hybrid_search_with_embeddings() {
        let db = test_db();
        let chunk_id_1;
        let chunk_id_2;
        let chunk_id_3;
        // Extra chunks so "rust" (in 2/7 docs) gets non-zero IDF.
        let chunk_id_4;
        let chunk_id_5;
        let chunk_id_6;
        let chunk_id_7;
        {
            let conn = db.conn();
            let sid = insert_source(&conn);
            let did = insert_document(&conn, &sid, "text/markdown");
            chunk_id_1 = insert_chunk(&conn, &did, "rust programming language systems");
            chunk_id_2 = insert_chunk(&conn, &did, "python scripting dynamic typing");
            chunk_id_3 = insert_chunk(&conn, &did, "rust compiler memory safety performance");
            chunk_id_4 = insert_chunk(
                &conn,
                &did,
                "javascript web frontend development frameworks",
            );
            chunk_id_5 = insert_chunk(&conn, &did, "database sql query optimization indexes");
            chunk_id_6 = insert_chunk(&conn, &did, "networking protocols http server requests");
            chunk_id_7 = insert_chunk(&conn, &did, "testing integration unit coverage reports");
        }

        // Build embedder from corpus and persist state + embeddings.
        let corpus: Vec<&str> = vec![
            "rust programming language systems",
            "python scripting dynamic typing",
            "rust compiler memory safety performance",
            "javascript web frontend development frameworks",
            "database sql query optimization indexes",
            "networking protocols http server requests",
            "testing integration unit coverage reports",
        ];
        let embedder = TfIdfEmbedder::build_from_corpus(&corpus);
        db.save_embedder_state("tfidf-v1", &embedder.vocabulary, &embedder.idf)
            .unwrap();

        for (cid, text) in [
            (&chunk_id_1, corpus[0]),
            (&chunk_id_2, corpus[1]),
            (&chunk_id_3, corpus[2]),
            (&chunk_id_4, corpus[3]),
            (&chunk_id_5, corpus[4]),
            (&chunk_id_6, corpus[5]),
            (&chunk_id_7, corpus[6]),
        ] {
            let v = embedder.embed(text).unwrap();
            db.store_embedding(cid, "tfidf-v1", &v).unwrap();
        }

        let result = hybrid_search(&db, &default_query("rust")).unwrap();
        assert_eq!(result.search_mode, "hybrid");
        assert!(!result.evidence_cards.is_empty());

        // Rust-related chunks should appear in the results.
        let ids: Vec<String> = result
            .evidence_cards
            .iter()
            .map(|c| c.chunk_id.to_string())
            .collect();
        assert!(
            ids.contains(&chunk_id_1) || ids.contains(&chunk_id_3),
            "expected at least one rust chunk in results"
        );
    }

    #[test]
    fn test_hybrid_search_includes_both_sources() {
        let db = test_db();
        let chunk_fts;
        let chunk_vec;
        let chunk_3;
        let chunk_4;
        let chunk_5;
        {
            let conn = db.conn();
            let sid = insert_source(&conn);
            let did = insert_document(&conn, &sid, "text/markdown");
            chunk_fts = insert_chunk(&conn, &did, "deploy application to production server");
            chunk_vec = insert_chunk(&conn, &did, "release software to live environment");
            // Extra chunks so "deploy" (in 1/5 docs) gets non-zero IDF.
            chunk_3 = insert_chunk(&conn, &did, "database schema migration strategy planning");
            chunk_4 = insert_chunk(&conn, &did, "monitoring alerts dashboards observability");
            chunk_5 = insert_chunk(&conn, &did, "authentication security oauth tokens sessions");
        }

        let corpus: Vec<&str> = vec![
            "deploy application to production server",
            "release software to live environment",
            "database schema migration strategy planning",
            "monitoring alerts dashboards observability",
            "authentication security oauth tokens sessions",
        ];
        let embedder = TfIdfEmbedder::build_from_corpus(&corpus);
        db.save_embedder_state("tfidf-v1", &embedder.vocabulary, &embedder.idf)
            .unwrap();

        for (cid, text) in [
            (&chunk_fts, corpus[0]),
            (&chunk_vec, corpus[1]),
            (&chunk_3, corpus[2]),
            (&chunk_4, corpus[3]),
            (&chunk_5, corpus[4]),
        ] {
            let v = embedder.embed(text).unwrap();
            db.store_embedding(cid, "tfidf-v1", &v).unwrap();
        }

        let result = hybrid_search(&db, &default_query("deploy")).unwrap();
        assert_eq!(result.search_mode, "hybrid");

        // The FTS-matched chunk must always be present.
        let ids: Vec<String> = result
            .evidence_cards
            .iter()
            .map(|c| c.chunk_id.to_string())
            .collect();
        assert!(
            ids.contains(&chunk_fts),
            "FTS-matched chunk must be in hybrid results"
        );
    }

    #[test]
    fn test_vector_search_no_embedder_state() {
        let db = test_db();
        let result = tfidf_vector_search(&db, "test query", 50);
        assert!(result.is_empty());
    }

    #[test]
    fn exact_cosine_handles_sparse_queries_and_legacy_vector_updates() {
        let db = test_db();
        let chunk = {
            let conn = db.conn();
            let source = insert_source(&conn);
            let doc = insert_document(&conn, &source, "text/plain");
            insert_chunk(&conn, &doc, "indexed fixture")
        };
        let mut query = [0.0; 32];
        query[1] = 7.5;
        let model = "norm-fixture";
        let mut vector = [0.25; 32];
        let verify = |expected: &[f32]| {
            let hits = vector_search_top_k(&db, &query, model, 1, Some(-1.0)).unwrap();
            assert_eq!(hits[0].1, crate::embed::cosine_similarity(&query, expected));
        };
        db.store_embedding(&chunk, model, &vector).unwrap();
        verify(&vector);
        for legacy_sql in [
            "UPDATE embeddings SET revision=revision+1,vector=? WHERE model='norm-fixture'",
            "UPDATE embeddings SET vector=? WHERE model='norm-fixture'",
        ] {
            db.batch_store_embeddings(&[(chunk.clone(), model.into(), vector.to_vec())])
                .unwrap();
            vector[1] *= 3.0;
            db.conn()
                .execute(legacy_sql, [crate::embed::vector_to_blob(&vector)])
                .unwrap();
            verify(&vector);
        }
        let dense = [0.75; 32];
        let blob = crate::embed::vector_to_blob(&vector);
        let scorer = CosineQuery::new(&dense);
        assert_eq!(
            scorer.score(&blob, None),
            scorer.score(&blob, Some(crate::embed::vector_norm(&vector)))
        );
    }

    #[test]
    fn quantized_index_preserves_exact_order_scope_and_replacements() {
        exercise_quantized_index(1120, 64, 4);
    }

    #[test]
    #[ignore = "local file-backed warm latency benchmark"]
    fn benchmark_quantized_index_against_full_precision() {
        exercise_quantized_index(16_384, 384, 12);
    }

    fn exercise_quantized_index(count: usize, dimensions: usize, repetitions: usize) {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("vectors.db");
        let db = Database::new(&path).unwrap();
        let mut seed = 232_313u32;
        let mut uniform = || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed as i32) as f32 / i32::MAX as f32
        };
        let vectors: Vec<_> = (0..count)
            .map(|n| {
                (
                    format!("v{n:06}"),
                    "sq8-fixture".to_owned(),
                    (0..dimensions).map(|_| uniform()).collect::<Vec<_>>(),
                )
            })
            .collect();
        let source = {
            let conn = db.conn();
            let sources = [insert_source(&conn), insert_source(&conn)];
            let docs = sources
                .each_ref()
                .map(|id| insert_document(&conn, id, "text/plain"));
            conn.execute_batch("BEGIN").unwrap();
            let mut insert = conn.prepare("INSERT INTO chunks(id,document_id,chunk_index,content,start_offset,end_offset,line_start,line_end,content_hash) VALUES(?1,?2,?3,'text',0,4,1,1,'h')").unwrap();
            for (n, (id, _, _)) in vectors.iter().enumerate() {
                insert
                    .execute(rusqlite::params![id, docs[n % 2], n as i64])
                    .unwrap();
            }
            conn.execute_batch("COMMIT").unwrap();
            sources[0].clone()
        };
        db.batch_store_embeddings(&vectors).unwrap();
        db.store_embedding("v000001", "sq8-other", &vectors[0].2)
            .unwrap();
        let other = vector_search_top_k(&db, &vectors[0].2, "sq8-other", 10, Some(-1.)).unwrap();
        assert_eq!(other.len(), 1);
        assert_eq!(other[0].0, "v000001");
        let filters = SearchFilters {
            source_ids: vec![source.parse().unwrap()],
            ..Default::default()
        };
        let reader = db.read_only_lane().unwrap();
        let search = |database: &Database, q: &[f32], scope: &SearchFilters| {
            vector_search_top_k_scoped(database, q, "sq8-fixture", 10, Some(-1.), scope).unwrap()
        };
        let no_index = || {
            db.conn().execute_batch("CREATE TEMP VIEW embedding_search_codes AS SELECT * FROM main.embedding_search_codes WHERE 0").unwrap()
        };
        let restore = || {
            db.conn()
                .execute_batch("DROP VIEW temp.embedding_search_codes")
                .unwrap()
        };
        let mut times = [Vec::new(), Vec::new()];
        for i in 0..=repetitions {
            let q = if i == 1 {
                vec![0.125; dimensions]
            } else {
                vectors[(i * 787) % count].2.clone()
            };
            let scope = if i % 2 == 0 {
                SearchFilters::default()
            } else {
                filters.clone()
            };
            no_index();
            let start = std::time::Instant::now();
            let exact = search(&db, &q, &scope);
            let baseline = start.elapsed();
            restore();
            let start = std::time::Instant::now();
            let indexed = search(&reader, &q, &scope);
            let latency = start.elapsed();
            assert_eq!(indexed, exact);
            if i > 0 {
                times[0].push(baseline);
                times[1].push(latency);
            }
        }
        times.iter_mut().for_each(|samples| samples.sort());
        eprintln!(
            "file-backed {count}x{dimensions}, {repetitions} exact top-10 matches; warm median full precision {:?}, SQ8 {:?}",
            times[0][repetitions/2], times[1][repetitions/2],
        );
        let q = vectors[0].2.clone();
        db.store_embedding("v000000", "sq8-fixture", &vec![0.; dimensions])
            .unwrap();
        db.conn()
            .execute(
                "UPDATE embeddings SET vector=?1 WHERE chunk_id='v000002'",
                [crate::embed::vector_to_blob(&q)],
            )
            .unwrap();
        assert_eq!(search(&reader, &q, &filters)[0].0, "v000002");
        assert_eq!(quantized::backfill_batch(&db.conn()).unwrap(), 1);
        db.conn()
            .execute("DELETE FROM chunks WHERE id='v000002'", [])
            .unwrap();
        assert!(!search(&reader, &q, &filters)
            .iter()
            .any(|(id, _)| id == "v000002"));
        no_index();
        let exact = search(&db, &q, &filters);
        restore();
        assert_eq!(search(&reader, &q, &filters), exact);
        {
            let conn = db.conn();
            conn.execute_batch(
                "DROP TRIGGER embedding_search_codes_insert;
                DROP TRIGGER embedding_search_codes_update; DROP TRIGGER embedding_search_codes_delete;
                DROP TABLE embedding_search_codes; DROP TABLE embedding_search_backfill;
                DELETE FROM _migrations WHERE name='v171_embedding_search_codes';",
            ).unwrap();
            crate::migrations::run_migrations(&conn).unwrap();
            let rows: i64 = conn
                .query_row("SELECT count(*) FROM embedding_search_codes", [], |r| {
                    r.get(0)
                })
                .unwrap();
            assert_eq!(rows, 0, "startup must not scan or encode the legacy corpus");
            quantized::backfill_batch(&conn).unwrap();
            conn.execute_batch("VACUUM").unwrap();
        }
        assert_eq!(search(&reader, &q, &filters), exact);
        let reopened = Database::new(&path).unwrap();
        let start = std::time::Instant::now();
        while reopened
            .conn()
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM embedding_search_backfill)",
                [],
                |r| r.get::<_, bool>(0),
            )
            .unwrap()
        {
            assert!(
                start.elapsed() < std::time::Duration::from_secs(60),
                "legacy codes must fill after reopen"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let missing: i64 = reopened.conn().query_row(
            "SELECT count(*) FROM embeddings e WHERE NOT EXISTS
                (SELECT 1 FROM embedding_search_codes c WHERE c.chunk_id=e.chunk_id AND c.model=e.model AND c.code IS NOT NULL)",
            [], |r| r.get(0),
        ).unwrap();
        assert_eq!(missing, 0);
        assert_eq!(search(&reader, &q, &filters), exact);
        reopened
            .conn()
            .execute("DELETE FROM sources WHERE id=?1", [&source])
            .unwrap();
        assert!(search(&reader, &q, &filters).is_empty());
        assert!(!search(&reader, &q, &SearchFilters::default()).is_empty());
    }

    #[test]
    fn test_vector_search_top_k_basic() {
        let db = test_db();
        let chunk_ids;
        let embedder;
        {
            let conn = db.conn();
            let sid = insert_source(&conn);
            let did = insert_document(&conn, &sid, "text/markdown");
            let texts = vec![
                "rust programming language systems",
                "python scripting dynamic typing",
                "javascript web frontend development",
                "database sql query optimization",
                "networking protocols http server",
            ];
            let mut ids = Vec::new();
            for text in &texts {
                ids.push(insert_chunk(&conn, &did, text));
            }
            chunk_ids = ids;
            let refs: Vec<&str> = texts.to_vec();
            embedder = TfIdfEmbedder::build_from_corpus(&refs);
        }

        // Store embeddings.
        db.save_embedder_state("tfidf-v1", &embedder.vocabulary, &embedder.idf)
            .unwrap();
        let corpus = [
            "rust programming language systems",
            "python scripting dynamic typing",
            "javascript web frontend development",
            "database sql query optimization",
            "networking protocols http server",
        ];
        for (cid, text) in chunk_ids.iter().zip(corpus.iter()) {
            let v = embedder.embed(text).unwrap();
            db.store_embedding(cid, "tfidf-v1", &v).unwrap();
        }

        let query_vec = embedder.embed("rust systems programming").unwrap();
        let results = vector_search_top_k(&db, &query_vec, "tfidf-v1", 3, None).unwrap();
        assert!(!results.is_empty());
        assert!(results.len() <= 3);

        // Results should be sorted by similarity DESC.
        for i in 1..results.len() {
            assert!(results[i - 1].1 >= results[i].1);
        }

        // First result should be the rust-related chunk.
        assert_eq!(results[0].0, chunk_ids[0]);

        let mut config = db.load_app_config().unwrap();
        config.min_search_similarity = 1.0;
        db.save_app_config(&config).unwrap();
        db.store_embedding(&chunk_ids[0], "boundary-fixture", &[1.0, 0.0])
            .unwrap();
        assert_eq!(
            vector_search_top_k(&db, &[1.0, 0.0], "boundary-fixture", 1, None)
                .unwrap()
                .len(),
            1
        );
        config.min_search_similarity = 0.99;
        db.save_app_config(&config).unwrap();
        assert!(vector_search_top_k(&db, &query_vec, "tfidf-v1", 3, None)
            .unwrap()
            .is_empty());
        assert!(
            !vector_search_top_k(&db, &query_vec, "tfidf-v1", 3, Some(0.0))
                .unwrap()
                .is_empty()
        );
        config.min_search_similarity = 0.0;
        db.save_app_config(&config).unwrap();
        assert!(!vector_search_top_k(&db, &query_vec, "tfidf-v1", 3, None)
            .unwrap()
            .is_empty());
    }

    #[test]
    fn vector_candidates_are_filtered_before_ranking_and_hydration() {
        let db = test_db();
        let (allowed_source, allowed, forbidden, wrong_type) = {
            let conn = db.conn();
            let allowed_source = insert_source(&conn);
            let forbidden_source = insert_source(&conn);
            let a = insert_document(&conn, &allowed_source, "text/markdown");
            let b = insert_document(&conn, &forbidden_source, "text/markdown");
            let c = insert_document(&conn, &allowed_source, "application/pdf");
            (
                allowed_source,
                insert_chunk(&conn, &a, "permitted"),
                insert_chunk(&conn, &b, "private"),
                insert_chunk(&conn, &c, "other type"),
            )
        };
        db.store_embedding(&allowed, "fixture", &[0.8, 0.2])
            .unwrap();
        db.store_embedding(&forbidden, "fixture", &[1., 0.])
            .unwrap();
        db.store_embedding(&wrong_type, "fixture", &[1., 0.])
            .unwrap();
        let filters = SearchFilters {
            source_ids: vec![Uuid::parse_str(&allowed_source).unwrap()],
            file_types: vec![FileType::Markdown],
            ..Default::default()
        };
        let results =
            vector_search_top_k_scoped(&db, &[1., 0.], "fixture", 1, None, &filters).unwrap();
        assert_eq!(results[0].0, allowed);
        assert_eq!(
            scoped_chunk_ids(&db, &[allowed.clone(), forbidden, wrong_type], &filters).unwrap(),
            HashSet::from([allowed])
        );
    }

    #[test]
    fn test_vector_search_top_k_empty() {
        let db = test_db();
        let zero_vec = vec![0.0; 10];
        let results = vector_search_top_k(&db, &zero_vec, "tfidf-v1", 5, None).unwrap();
        assert!(results.is_empty());
    }

    #[test]
    fn test_vector_search_top_k_zero_k() {
        let db = test_db();
        let query = vec![1.0, 0.0];
        let results = vector_search_top_k(&db, &query, "tfidf-v1", 0, None).unwrap();
        assert!(results.is_empty());
    }

    // ── Feedback re-ranking tests ───────────────────────────────────

    #[test]
    fn vector_search_top_k_breaks_ties_independently_of_insertion_order() {
        let db = pagination_fixture(3, 175);
        let ids: Vec<String> = {
            let conn = db.conn();
            let mut statement = conn
                .prepare("SELECT id FROM chunks ORDER BY id DESC")
                .unwrap();
            statement
                .query_map([], |row| row.get(0))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap()
        };
        for id in &ids {
            db.store_embedding(id, "ties", &[1.0]).unwrap();
        }
        let ranked = vector_search_top_k(&db, &[1.0], "ties", 7, None).unwrap();
        assert_eq!(
            ranked.into_iter().map(|(id, _)| id).collect::<Vec<_>>(),
            ids.into_iter().rev().take(7).collect::<Vec<_>>()
        );
    }

    #[test]
    fn test_feedback_boosts_search_ranking() {
        use crate::feedback::FeedbackAction;

        let db = test_db();
        let chunk_b;
        {
            let conn = db.conn();
            let sid = insert_source(&conn);
            // Separate documents so dedup keeps both cards.
            let did_a = insert_document(&conn, &sid, "text/markdown");
            let _chunk_a = insert_chunk(&conn, &did_a, "deploy application to production server");
            let did_b = insert_document(&conn, &sid, "text/markdown");
            chunk_b = insert_chunk(&conn, &did_b, "deploy service to staging environment");
        }

        // Search without feedback — record baseline score for chunk_b.
        let result_before = search(&db, &default_query("deploy")).unwrap();
        assert_eq!(result_before.evidence_cards.len(), 2);
        let score_b_before = result_before
            .evidence_cards
            .iter()
            .find(|c| c.chunk_id.to_string() == chunk_b)
            .unwrap()
            .score;

        // Upvote + pin chunk_b (+0.15 + 0.25 = +0.40 adjustment).
        db.add_feedback(&chunk_b, "deploy", FeedbackAction::Upvote)
            .unwrap();
        db.add_feedback(&chunk_b, "deploy", FeedbackAction::Pin)
            .unwrap();

        // Search again — chunk_b should have a higher score.
        let result_after = search(&db, &default_query("deploy")).unwrap();
        assert_eq!(result_after.evidence_cards.len(), 2);
        let score_b_after = result_after
            .evidence_cards
            .iter()
            .find(|c| c.chunk_id.to_string() == chunk_b)
            .unwrap()
            .score;

        assert!(
            score_b_after > score_b_before,
            "upvoted chunk score should increase: before={score_b_before}, after={score_b_after}"
        );

        // chunk_b should now rank first (it received a boost, chunk_a did not).
        assert_eq!(
            result_after.evidence_cards[0].chunk_id.to_string(),
            chunk_b,
            "upvoted chunk should rank first"
        );
    }

    #[test]
    fn test_feedback_penalizes_downvoted() {
        use crate::feedback::FeedbackAction;

        let db = test_db();
        {
            let conn = db.conn();
            let sid = insert_source(&conn);
            // Separate documents so dedup keeps both cards.
            let did_a = insert_document(&conn, &sid, "text/markdown");
            insert_chunk(&conn, &did_a, "configure server networking rules");
            let did_b = insert_document(&conn, &sid, "text/markdown");
            insert_chunk(&conn, &did_b, "configure network firewall settings");
        }

        // Search without feedback — record baseline score for chunk_a.
        let result_before = search(&db, &default_query("configure")).unwrap();
        assert_eq!(result_before.evidence_cards.len(), 2);
        let first_id_before = result_before.evidence_cards[0].chunk_id.to_string();
        let score_first_before = result_before.evidence_cards[0].score;

        // Downvote whichever chunk ranked first.
        db.add_feedback(&first_id_before, "configure", FeedbackAction::Downvote)
            .unwrap();
        db.add_feedback(&first_id_before, "configure", FeedbackAction::Downvote)
            .unwrap();

        // Search again — the downvoted chunk's score should decrease.
        let result_after = search(&db, &default_query("configure")).unwrap();
        let score_first_after = result_after
            .evidence_cards
            .iter()
            .find(|c| c.chunk_id.to_string() == first_id_before)
            .unwrap()
            .score;

        assert!(
            score_first_after < score_first_before,
            "downvoted chunk score should decrease: before={score_first_before}, after={score_first_after}"
        );
    }

    #[test]
    fn test_apply_feedback_reranking_direct() {
        use crate::feedback::FeedbackAction;

        let db = test_db();
        let chunk_a;
        let chunk_b;
        let chunk_c;
        {
            let conn = db.conn();
            let sid = insert_source(&conn);
            let did = insert_document(&conn, &sid, "text/markdown");
            chunk_a = insert_chunk(&conn, &did, "alpha content");
            chunk_b = insert_chunk(&conn, &did, "beta content");
            chunk_c = insert_chunk(&conn, &did, "gamma content");
        }

        // Seed feedback for query "test".
        db.add_feedback(&chunk_c, "test", FeedbackAction::Pin)
            .unwrap(); // +0.25
        db.add_feedback(&chunk_a, "test", FeedbackAction::Downvote)
            .unwrap(); // -0.15

        // Build cards with known scores.
        let mut cards = vec![
            EvidenceCard {
                evidence_ref: None,
                chunk_id: Uuid::parse_str(&chunk_a).unwrap(),
                document_id: Uuid::nil(),
                source_id: Uuid::nil(),
                source_name: String::new(),
                document_path: String::new(),
                document_title: String::new(),
                chunk_index: 0,
                chunk_kind: "text".to_string(),
                content: String::new(),
                heading_path: Vec::new(),
                score: 0.80,
                highlights: Vec::new(),
                snippet: None,
                document_date: None,
                credibility: None,
                freshness_days: None,
            },
            EvidenceCard {
                evidence_ref: None,
                chunk_id: Uuid::parse_str(&chunk_b).unwrap(),
                document_id: Uuid::nil(),
                source_id: Uuid::nil(),
                source_name: String::new(),
                document_path: String::new(),
                document_title: String::new(),
                chunk_index: 0,
                chunk_kind: "text".to_string(),
                content: String::new(),
                heading_path: Vec::new(),
                score: 0.50,
                highlights: Vec::new(),
                snippet: None,
                document_date: None,
                credibility: None,
                freshness_days: None,
            },
            EvidenceCard {
                evidence_ref: None,
                chunk_id: Uuid::parse_str(&chunk_c).unwrap(),
                document_id: Uuid::nil(),
                source_id: Uuid::nil(),
                source_name: String::new(),
                document_path: String::new(),
                document_title: String::new(),
                chunk_index: 0,
                chunk_kind: "text".to_string(),
                content: String::new(),
                heading_path: Vec::new(),
                score: 0.40,
                highlights: Vec::new(),
                snippet: None,
                document_date: None,
                credibility: None,
                freshness_days: None,
            },
        ];

        apply_feedback_reranking(&mut cards, &db, "test").unwrap();

        // chunk_a: 0.80 + (-0.15) = 0.65
        // chunk_b: 0.50 + doc-level(0.03*1 - 0.02*1 = 0.01) = 0.51
        //   (doc has 1 pin on chunk_c + 1 downvote on chunk_a; chunk_b has no direct feedback)
        // chunk_c: 0.40 + 0.25 = 0.65
        // Sorted DESC: chunk_a(0.65), chunk_c(0.65), then chunk_b(0.51)
        assert!(
            (cards[0].score - 0.65).abs() < 1e-6,
            "first score: {}",
            cards[0].score
        );
        assert!(
            (cards[1].score - 0.65).abs() < 1e-6,
            "second score: {}",
            cards[1].score
        );
        assert!(
            (cards[2].score - 0.51).abs() < 1e-6,
            "third score: {}",
            cards[2].score
        );
        // chunk_b should be last
        assert_eq!(cards[2].chunk_id.to_string(), chunk_b);
    }

    #[test]
    fn priors_preserve_retrieval_order_across_bm25_and_rrf_scales() {
        let db = test_db();
        let (recent_id, old_id) = {
            let conn = db.conn();
            let source = insert_source(&conn);
            let recent = insert_document(&conn, &source, "text/markdown");
            let old = insert_document(&conn, &source, "text/markdown");
            conn.execute(
                "UPDATE documents SET modified_at='2010-01-01 00:00:00' WHERE id=?1",
                [&old],
            )
            .unwrap();
            (
                Uuid::parse_str(&recent).unwrap(),
                Uuid::parse_str(&old).unwrap(),
            )
        };
        for (top, tail) in [(8.5, 2.4), (0.0328, 0.0091)] {
            let mut cards = vec![
                test_card("local.md", "Relevant", "", top),
                test_card("https://www.nasa.gov/", "Peripheral", "", tail),
            ];
            cards[0].document_id = recent_id;
            cards[1].document_id = old_id;
            normalize_candidate_scores(&mut cards);
            apply_feedback_reranking(&mut cards, &db, "query").unwrap();
            assert!(
                cards[0].score > 1.0,
                "positive signals must not lower or saturate the top hit"
            );
            apply_credibility_scoring(&mut cards);
            assert_eq!(cards[0].document_id, recent_id);
        }
    }

    #[test]
    fn test_feedback_adjustment_clamped_to_half() {
        use crate::feedback::FeedbackAction;

        let db = test_db();
        let chunk_id;
        {
            let conn = db.conn();
            let sid = insert_source(&conn);
            let did = insert_document(&conn, &sid, "text/markdown");
            chunk_id = insert_chunk(&conn, &did, "clamp test content");
        }

        // 4 upvotes = 4 * 0.15 = 0.60 → clamped to 0.50
        for _ in 0..4 {
            db.add_feedback(&chunk_id, "clamp", FeedbackAction::Upvote)
                .unwrap();
        }

        let adjustments = db
            .get_feedback_adjustments("clamp", std::slice::from_ref(&chunk_id))
            .unwrap();
        let adj = adjustments.get(&chunk_id).copied().unwrap_or(0.0);
        assert!(
            (adj - 0.5).abs() < 1e-6,
            "adjustment should be clamped to 0.5, got {adj}"
        );
    }

    #[test]
    fn test_recency_boost_values() {
        use chrono::{Duration, Utc};

        // Less than 3 days old → +0.08
        let recent = (Utc::now() - Duration::hours(24)).to_rfc3339();
        assert!(
            (recency_boost(&recent) - 0.08).abs() < 1e-6,
            "1-day-old doc"
        );

        // 5 days old → +0.05
        let five_days = (Utc::now() - Duration::days(5)).to_rfc3339();
        assert!(
            (recency_boost(&five_days) - 0.05).abs() < 1e-6,
            "5-day-old doc"
        );

        // 15 days old → +0.02
        let fifteen_days = (Utc::now() - Duration::days(15)).to_rfc3339();
        assert!(
            (recency_boost(&fifteen_days) - 0.02).abs() < 1e-6,
            "15-day-old doc"
        );

        // 60 days old → 0.0
        let old = (Utc::now() - Duration::days(60)).to_rfc3339();
        assert!((recency_boost(&old)).abs() < 1e-6, "60-day-old doc");

        // Invalid date → 0.0
        assert!((recency_boost("not-a-date")).abs() < 1e-6, "invalid date");
    }

    #[test]
    fn lexical_bonus_preserves_semantic_matches() {
        let mut cards = vec![
            test_card(
                "/tmp/planning.md",
                "Planning Notes",
                "quarterly budget approval and forecast notes",
                0.8,
            ),
            test_card(
                "/tmp/random.md",
                "Unrelated Notes",
                "deployment checklist for database migration",
                0.8,
            ),
        ];

        rag::rerank_evidence_cards(&mut cards, "budget forecast");

        assert_eq!(cards[0].document_title, "Planning Notes");
        assert!(
            cards[0].score > cards[1].score,
            "matched evidence should outrank unrelated evidence"
        );
        assert_eq!(
            cards[1].score, 0.8,
            "semantic-only evidence retains its retrieval score"
        );
    }

    #[test]
    fn test_query_relevance_uses_source_title_and_url() {
        let mut cards = vec![
            test_card(
                "https://developer.mozilla.org/en-US/docs/Web/API/Fetch_API",
                "Fetch API",
                "Request and response interfaces for web applications",
                0.5,
            ),
            test_card(
                "/tmp/api-notes.md",
                "Meeting Notes",
                "Follow-up items from the team sync",
                0.5,
            ),
        ];

        rag::rerank_evidence_cards(&mut cards, "fetch api");

        assert!(cards[0].document_path.starts_with("https://"));
        assert!(cards[0].score > cards[1].score);
    }

    #[test]
    fn test_deduplicate_prefers_direct_chunk_over_summary_chunk() {
        let document_id = Uuid::new_v4();
        let mut summary = test_card(
            "/tmp/rag.md",
            "RAG Notes",
            "Compiled summary for retrieval architecture",
            0.95,
        );
        summary.document_id = document_id;
        summary.chunk_index = -1;
        summary.chunk_kind = "summary".to_string();

        let mut direct = test_card(
            "/tmp/rag.md",
            "RAG Notes",
            "Direct source chunk for retrieval architecture",
            0.70,
        );
        direct.document_id = document_id;

        let cards = deduplicate_by_document(vec![summary, direct.clone()]);

        assert_eq!(cards.len(), 1);
        assert_eq!(cards[0].chunk_id, direct.chunk_id);
        assert_eq!(cards[0].chunk_kind, "text");
    }

    #[test]
    fn test_compute_credibility_recognizes_web_urls() {
        assert!(compute_credibility("https://developer.mozilla.org/en-US/") > 0.8);
        assert_eq!(compute_credibility("/tmp/local-notes.md"), 0.7);
        assert_eq!(compute_credibility("https://docs.nasa.gov./"), 0.95);
        for url in [
            "https://untrusted.example/path.gov",
            "https://notgithub.com/",
            "https://bbc.com.untrusted.example/?github.com",
            "https://reuters.com@untrusted.example/",
        ] {
            assert_eq!(compute_credibility(url), 0.5, "{url}");
        }
    }
}
