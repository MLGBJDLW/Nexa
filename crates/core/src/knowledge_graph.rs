//! Knowledge graph — entity relationship network with traversal and clustering.

mod explore;
pub use explore::{GraphExploreOptions, GraphPage};

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

use crate::compile::{parse_entity_type, Entity};
use crate::db::Database;
use crate::error::CoreError;

// The primary key already guarantees one link per (entity, document). Keep
// manual first-seen links without resurrecting stale compiled mentions or
// copying a global description into the scope of a single document.
const ENTITY_DOCUMENT_LINKS_CTE: &str = "WITH entity_document_links AS (
    SELECT de.entity_id, de.document_id, de.relevance, de.context_snippet,
           de.scoped_description,
           CASE WHEN json_valid(de.scoped_aliases_json) THEN de.scoped_aliases_json ELSE '[]' END AS scoped_aliases_json,
           de.entity_subtype, 0 AS is_legacy
    FROM document_entities de
    UNION ALL
    SELECT e.id, e.first_seen_doc, 1.0, '', '', '[]', '', 1
    FROM entities e
    WHERE e.first_seen_doc IS NOT NULL AND e.first_seen_doc <> ''
      AND NOT EXISTS (SELECT 1 FROM document_entities de WHERE de.entity_id=e.id AND de.document_id=e.first_seen_doc)
      AND (NOT EXISTS (
          SELECT 1 FROM document_summaries ds JOIN documents d ON d.id=ds.document_id
          WHERE ds.document_id=e.first_seen_doc AND ds.input_revision<>'' AND ds.input_revision<>d.index_revision
      ) OR EXISTS (
          SELECT 1 FROM entity_link_support support JOIN documents d ON d.id=support.document_id
          WHERE d.id=e.first_seen_doc AND d.index_revision=support.revision
            AND (support.source_entity_id=e.id OR support.target_entity_id=e.id)
      ))
)";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EntityLink {
    pub id: String,
    pub source_entity_id: String,
    pub target_entity_id: String,
    pub relation_type: String,
    pub strength: f64,
    pub evidence_doc_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EntityNode {
    pub entity: Entity,
    pub links: Vec<EntityLink>,
    pub depth: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KnowledgeMap {
    pub entities: Vec<Entity>,
    pub links: Vec<EntityLink>,
    pub total_entities: usize,
    pub total_links: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KnowledgeGraphDocumentRef {
    pub document_id: String,
    pub title: String,
    pub path: String,
    pub source_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KnowledgeGraphNode {
    pub id: String,
    pub label: String,
    pub aliases: Vec<String>,
    pub entity_type: String,
    #[serde(default)]
    pub subtypes: Vec<String>,
    pub description: String,
    pub mention_count: i64,
    pub document_count: i64,
    pub link_count: i64,
    pub first_seen_doc: Option<String>,
    pub documents: Vec<KnowledgeGraphDocumentRef>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KnowledgeGraphEdge {
    pub id: String,
    pub source: String,
    pub target: String,
    pub relation_type: String,
    pub strength: f64,
    pub confidence: Option<f64>,
    pub evidence_doc_id: Option<String>,
    pub evidence_title: Option<String>,
    pub evidence_path: Option<String>,
    pub evidence_snippet: Option<String>,
    pub evidence_count: i64,
    pub evidence_titles: Vec<String>,
    pub evidence_source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KnowledgeGraph {
    pub nodes: Vec<KnowledgeGraphNode>,
    pub edges: Vec<KnowledgeGraphEdge>,
    pub total_nodes: usize,
    pub total_edges: usize,
    pub scope_label: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct KnowledgeGraphQuery {
    pub limit: usize,
    pub source_id: Option<String>,
    pub source_ids: Vec<String>,
    pub path_prefix: Option<String>,
    pub entity_types: Vec<String>,
    pub relation_types: Vec<String>,
    pub min_strength: Option<f64>,
}

impl Database {
    /// Get entities related to a given entity, up to specified depth.
    pub fn get_related_entities(
        &self,
        entity_id: &str,
        max_depth: u32,
    ) -> Result<Vec<EntityNode>, CoreError> {
        let mut visited: std::collections::HashSet<String> = std::collections::HashSet::new();
        let mut result: Vec<EntityNode> = Vec::new();
        let mut frontier: Vec<(String, u32)> = vec![(entity_id.to_string(), 0)];

        while let Some((eid, depth)) = frontier.pop() {
            if depth > max_depth || visited.contains(&eid) {
                continue;
            }
            visited.insert(eid.clone());

            if let Ok(entity) = self.get_entity_by_id(&eid) {
                let links = self.get_entity_links(&eid)?;
                for link in &links {
                    let next = if link.source_entity_id == eid {
                        &link.target_entity_id
                    } else {
                        &link.source_entity_id
                    };
                    if !visited.contains(next) {
                        frontier.push((next.clone(), depth + 1));
                    }
                }
                result.push(EntityNode {
                    entity,
                    links,
                    depth,
                });
            }
        }

        Ok(result)
    }

    /// Find shortest path between two entities (BFS).
    pub fn find_entity_path(
        &self,
        from_id: &str,
        to_id: &str,
    ) -> Result<Option<Vec<Entity>>, CoreError> {
        use std::collections::{HashMap, VecDeque};
        let mut visited: HashMap<String, String> = HashMap::new(); // child -> parent
        let mut queue: VecDeque<String> = VecDeque::new();
        queue.push_back(from_id.to_string());
        visited.insert(from_id.to_string(), String::new());

        while let Some(current) = queue.pop_front() {
            if current == to_id {
                // Reconstruct path
                let mut path = Vec::new();
                let mut c = to_id.to_string();
                while !c.is_empty() {
                    if let Ok(entity) = self.get_entity_by_id(&c) {
                        path.push(entity);
                    }
                    c = visited.get(&c).cloned().unwrap_or_default();
                }
                path.reverse();
                return Ok(Some(path));
            }

            let links = self.get_entity_links(&current)?;
            for link in links {
                let next = if link.source_entity_id == current {
                    link.target_entity_id
                } else {
                    link.source_entity_id
                };
                if !visited.contains_key(&next) {
                    visited.insert(next.clone(), current.clone());
                    queue.push_back(next);
                }
            }
        }

        Ok(None)
    }

    /// Get the full knowledge map (limited to top N entities by mention count).
    pub fn get_knowledge_map(&self, limit: usize) -> Result<KnowledgeMap, CoreError> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT id, name, entity_type, description, first_seen_doc, mention_count, created_at FROM entities ORDER BY mention_count DESC LIMIT ?1",
        )?;
        let entities: Vec<Entity> = stmt
            .query_map(rusqlite::params![limit as i64], |row| {
                Ok(Entity {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    entity_type: parse_entity_type(&row.get::<_, String>(2)?),
                    description: row.get(3)?,
                    first_seen_doc: row.get(4)?,
                    mention_count: row.get(5)?,
                    created_at: row.get(6)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;

        let entity_ids: Vec<String> = entities.iter().map(|e| e.id.clone()).collect();
        let links = if entity_ids.is_empty() {
            Vec::new()
        } else {
            // Build query with the correct number of parameters
            let placeholders: Vec<String> =
                (1..=entity_ids.len()).map(|i| format!("?{i}")).collect();
            let ph = placeholders.join(",");
            let offset = entity_ids.len();
            let placeholders2: Vec<String> = (1..=entity_ids.len())
                .map(|i| format!("?{}", i + offset))
                .collect();
            let ph2 = placeholders2.join(",");
            let sql = format!(
                "SELECT id, source_entity_id, target_entity_id, relation_type, strength, evidence_doc_id FROM entity_links WHERE source_entity_id IN ({ph}) OR target_entity_id IN ({ph2})"
            );
            let mut stmt = conn.prepare(&sql)?;
            // Double the params for both IN clauses
            let mut all_params: Vec<&dyn rusqlite::types::ToSql> = Vec::new();
            for id in &entity_ids {
                all_params.push(id as &dyn rusqlite::types::ToSql);
            }
            for id in &entity_ids {
                all_params.push(id as &dyn rusqlite::types::ToSql);
            }
            let rows = stmt
                .query_map(all_params.as_slice(), |row| {
                    Ok(EntityLink {
                        id: row.get(0)?,
                        source_entity_id: row.get(1)?,
                        target_entity_id: row.get(2)?,
                        relation_type: row.get(3)?,
                        strength: row.get(4)?,
                        evidence_doc_id: row.get(5)?,
                    })
                })?
                .collect::<Result<Vec<_>, _>>()?;
            rows
        };

        let total_entities = entities.len();
        let total_links = links.len();
        Ok(KnowledgeMap {
            entities,
            links,
            total_entities,
            total_links,
        })
    }

    pub fn get_entity_by_id(&self, entity_id: &str) -> Result<Entity, CoreError> {
        let conn = self.conn();
        conn.query_row(
            "SELECT id, name, entity_type, description, first_seen_doc, mention_count, created_at FROM entities WHERE id = ?1",
            rusqlite::params![entity_id],
            |row| {
                Ok(Entity {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    entity_type: parse_entity_type(&row.get::<_, String>(2)?),
                    description: row.get(3)?,
                    first_seen_doc: row.get(4)?,
                    mention_count: row.get(5)?,
                    created_at: row.get(6)?,
                })
            },
        )
        .map_err(|_| CoreError::NotFound("Entity not found".into()))
    }

    pub fn get_entity_links(&self, entity_id: &str) -> Result<Vec<EntityLink>, CoreError> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT id, source_entity_id, target_entity_id, relation_type, strength, evidence_doc_id FROM entity_links WHERE source_entity_id = ?1 OR target_entity_id = ?1",
        )?;
        let links = stmt
            .query_map(rusqlite::params![entity_id], |row| {
                Ok(EntityLink {
                    id: row.get(0)?,
                    source_entity_id: row.get(1)?,
                    target_entity_id: row.get(2)?,
                    relation_type: row.get(3)?,
                    strength: row.get(4)?,
                    evidence_doc_id: row.get(5)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(links)
    }

    pub fn search_entities(&self, query: &str) -> Result<Vec<Entity>, CoreError> {
        let conn = self.conn();
        let pattern = format!("%{query}%");
        let mut stmt = conn.prepare(
            "SELECT DISTINCT e.id, e.name, e.entity_type, e.description, e.first_seen_doc, e.mention_count, e.created_at
             FROM entities e
             LEFT JOIN entity_aliases ea ON ea.entity_id = e.id
             WHERE e.name LIKE ?1 OR e.description LIKE ?1 OR ea.alias LIKE ?1
             ORDER BY e.mention_count DESC
             LIMIT 20",
        )?;
        let entities = stmt
            .query_map(rusqlite::params![pattern], |row| {
                Ok(Entity {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    entity_type: parse_entity_type(&row.get::<_, String>(2)?),
                    description: row.get(3)?,
                    first_seen_doc: row.get(4)?,
                    mention_count: row.get(5)?,
                    created_at: row.get(6)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(entities)
    }

    /// Get a UI-ready, evidence-scoped relationship graph.
    pub fn get_knowledge_graph(
        &self,
        query: KnowledgeGraphQuery,
    ) -> Result<KnowledgeGraph, CoreError> {
        let conn = self.conn();
        let tx = conn.unchecked_transaction()?;
        let graph = load_selected_graph(&tx, query, None)?;
        tx.commit()?;
        Ok(graph)
    }
}

/// Enrich the exact page chosen by the explorer in the same read snapshot.
/// An empty selection is a real empty page, never an unfiltered query.
pub(super) fn load_selected_graph(
    conn: &rusqlite::Connection,
    query: KnowledgeGraphQuery,
    selected: Option<&[String]>,
) -> Result<KnowledgeGraph, CoreError> {
    use rusqlite::types::Value;
    let limit = selected.map_or_else(|| query.limit.clamp(1, 250), <[String]>::len);
    let source_ids = normalize_graph_source_ids(&query);
    let source_roots = query_source_roots(conn, &source_ids)?;
    let source_root = if source_roots.len() == 1 {
        source_roots.first().cloned()
    } else {
        None
    };
    let path_patterns = scoped_path_patterns(source_root.as_deref(), query.path_prefix.as_deref());
    let scoped = !source_ids.is_empty() || !path_patterns.is_empty();

    // Only the global graph includes manual entities without a document.
    // With source predicates, outer joins can force SQLite to cross every
    // selected entity with every document before testing membership.
    let join = if scoped { "JOIN" } else { "LEFT JOIN" };
    let mut where_parts = Vec::new();
    if !scoped {
        where_parts.push(
            "(d.id IS NOT NULL OR EXISTS (
                SELECT 1 FROM entity_links manual
                WHERE manual.evidence_doc_id IS NULL
                  AND (manual.source_entity_id=e.id OR manual.target_entity_id=e.id)
            ))"
            .to_owned(),
        );
    }
    let mut params: Vec<Value> = Vec::new();
    if let Some(ids) = selected {
        where_parts.push("e.id IN (SELECT value FROM json_each(?))".into());
        params.push(Value::Text(serde_json::to_string(ids)?));
    }
    if !source_ids.is_empty() {
        where_parts.push(format!(
            "d.source_id IN ({})",
            repeat_placeholders(source_ids.len())
        ));
        params.extend(source_ids.iter().map(|value| Value::Text(value.clone())));
    }
    push_path_filter(&mut where_parts, &mut params, "d.path", &path_patterns);
    if !query.entity_types.is_empty() {
        let placeholders = repeat_placeholders(query.entity_types.len());
        where_parts.push(format!("e.entity_type IN ({placeholders})"));
        params.extend(
            query
                .entity_types
                .iter()
                .map(|value| Value::Text(value.clone())),
        );
    }

    let where_sql = format!("WHERE {}", where_parts.join(" AND "));

    let metadata = if scoped {
        "COALESCE(MIN(NULLIF(trim(json_extract(edl.scoped_aliases_json,'$[0]')),'')),e.name) AS label,
             e.entity_type,
             COALESCE(MAX(NULLIF(trim(edl.scoped_description),'')),MAX(edl.context_snippet),''),
             COALESCE(MAX(CASE WHEN e.first_seen_doc=d.id THEN d.id END), MIN(d.id)),
             COUNT(d.id) AS mentions"
    } else {
        "e.name AS label, e.entity_type, e.description, e.first_seen_doc, e.mention_count AS mentions"
    };
    let sql = format!(
        "{ENTITY_DOCUMENT_LINKS_CTE}
             SELECT e.id, {metadata}, COUNT(d.id) AS document_count,
                    json_group_array(DISTINCT trim(edl.entity_subtype))
                      FILTER (WHERE trim(edl.entity_subtype)<>'')
             FROM entities e
             {join} entity_document_links edl ON e.id = edl.entity_id
             {join} documents d ON d.id = edl.document_id
             {where_sql}
             GROUP BY e.id
             ORDER BY document_count DESC, mentions DESC, label COLLATE NOCASE, e.id
             LIMIT ?",
    );
    params.push(Value::Integer(limit as i64));

    let mut stmt = conn.prepare(&sql)?;
    let mut nodes: Vec<KnowledgeGraphNode> = stmt
        .query_map(rusqlite::params_from_iter(params.iter()), |row| {
            let mut subtypes: Vec<String> =
                serde_json::from_str(&row.get::<_, String>(7)?).unwrap_or_default();
            subtypes.sort_unstable();
            Ok(KnowledgeGraphNode {
                id: row.get(0)?,
                label: row.get(1)?,
                aliases: Vec::new(),
                entity_type: row.get(2)?,
                subtypes,
                description: row.get(3)?,
                first_seen_doc: row.get(4)?,
                mention_count: row.get(5)?,
                document_count: row.get(6)?,
                link_count: 0,
                documents: Vec::new(),
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;

    let node_ids: Vec<String> = nodes.iter().map(|node| node.id.clone()).collect();
    let edges = if node_ids.is_empty() {
        Vec::new()
    } else {
        let mut documents =
            query_entity_documents(conn, &node_ids, &source_ids, &path_patterns, 5)?;
        let mut aliases = if scoped {
            query_scoped_aliases(conn, &node_ids, &source_ids, &path_patterns)?
        } else {
            query_entity_aliases(conn, &node_ids, 8)?
        };
        for node in &mut nodes {
            node.documents = documents.remove(&node.id).unwrap_or_default();
            node.aliases = aliases.remove(&node.id).unwrap_or_default();
            node.aliases
                .retain(|alias| !alias.eq_ignore_ascii_case(&node.label));
            node.aliases.truncate(8);
        }
        let add_pairs = relation_filter_allows_cooccurrence(&query.relation_types);
        let threshold = query.min_strength.unwrap_or_default();
        let mut graph_edges = query_graph_edges(
            conn,
            &node_ids,
            &source_ids,
            &path_patterns,
            if add_pairs {
                &[]
            } else {
                &query.relation_types
            },
            if add_pairs { 0.0 } else { threshold },
        )?;
        if add_pairs {
            // Any in-scope explicit assertion suppresses a synthetic
            // co-occurrence, including assertions hidden by the UI filter.
            let pairs = query_cooccurrence_edges(
                conn,
                &node_ids,
                &source_ids,
                &path_patterns,
                threshold,
                &graph_edges,
            )?;
            graph_edges.retain(|edge| {
                edge.strength >= threshold
                    && (query.relation_types.is_empty()
                        || query.relation_types.contains(&edge.relation_type))
            });
            graph_edges.extend(pairs);
        }
        graph_edges
    };

    let mut degrees = HashMap::new();
    for edge in &edges {
        *degrees.entry(&edge.source).or_default() += 1;
        if edge.source != edge.target {
            *degrees.entry(&edge.target).or_default() += 1;
        }
    }
    for node in &mut nodes {
        node.link_count = degrees.get(&node.id).copied().unwrap_or_default();
    }

    let scope_label = graph_scope_label(&source_ids, query.path_prefix.as_deref());
    let total_nodes = nodes.len();
    let total_edges = edges.len();

    Ok(KnowledgeGraph {
        nodes,
        edges,
        total_nodes,
        total_edges,
        scope_label,
    })
}

fn repeat_placeholders(count: usize) -> String {
    std::iter::repeat_n("?", count)
        .collect::<Vec<_>>()
        .join(",")
}

fn normalize_graph_source_ids(query: &KnowledgeGraphQuery) -> Vec<String> {
    let mut ids: Vec<String> = if query.source_ids.is_empty() {
        query
            .source_id
            .iter()
            .map(|value| value.trim().to_string())
            .collect()
    } else {
        query
            .source_ids
            .iter()
            .map(|value| value.trim().to_string())
            .collect()
    };
    ids.retain(|value| !value.is_empty());
    ids.sort();
    ids.dedup();
    ids
}

fn query_source_roots(
    conn: &rusqlite::Connection,
    source_ids: &[String],
) -> Result<Vec<String>, CoreError> {
    if source_ids.is_empty() {
        return Ok(Vec::new());
    }
    let mut stmt = conn.prepare(
        "SELECT ids.value, s.root_path FROM json_each(?1) ids LEFT JOIN sources s ON s.id=ids.value",
    )?;
    let mut rows = stmt.query([serde_json::to_string(source_ids)?])?;
    let mut roots = Vec::with_capacity(source_ids.len());
    while let Some(row) = rows.next()? {
        if let Some(root) = row.get::<_, Option<String>>(1)? {
            roots.push(root);
        } else {
            let id: String = row.get(0)?;
            return Err(CoreError::NotFound(format!("Source not found: {id}")));
        }
    }
    Ok(roots)
}

fn graph_scope_label(source_ids: &[String], path_prefix: Option<&str>) -> Option<String> {
    let prefix = path_prefix.map(str::trim).filter(|value| !value.is_empty());
    match (source_ids.len(), prefix) {
        (0, None) => None,
        (0, Some(path)) => Some(path.to_string()),
        (1, None) => source_ids.first().cloned(),
        (1, Some(path)) => source_ids
            .first()
            .map(|source_id| format!("{source_id}:{path}")),
        (count, None) => Some(format!("{count} sources")),
        (count, Some(path)) => Some(format!("{count} sources:{path}")),
    }
}

fn scoped_path_patterns(source_root: Option<&str>, path_prefix: Option<&str>) -> Vec<String> {
    let Some(prefix) = path_prefix.map(str::trim).filter(|value| !value.is_empty()) else {
        return Vec::new();
    };
    let normalized = prefix.replace('\\', "/");
    let normalized = normalized.trim_end_matches('/').trim_start_matches("./");
    if normalized.is_empty() || normalized.split('/').any(|part| part == "..") {
        // Never turn an invalid scope into an unfiltered graph.
        return vec![String::new()];
    }
    let mut roots = vec![normalized.to_owned()];
    if !absolute_graph_path(normalized) {
        if let Some(root) = source_root {
            let root = root.replace('\\', "/");
            roots.push(format!("{}/{normalized}", root.trim_end_matches('/')));
        }
    }
    roots
}

fn absolute_graph_path(path: &str) -> bool {
    path.starts_with('/') || path.as_bytes().get(1..3) == Some(b":/")
}

fn push_path_filter(
    where_parts: &mut Vec<String>,
    params: &mut Vec<rusqlite::types::Value>,
    column: &str,
    path_patterns: &[String],
) {
    use rusqlite::types::Value;
    let Some(prefix) = path_patterns.first() else {
        return;
    };
    if prefix.is_empty() {
        where_parts.push("0".into());
        return;
    }
    // Compare literal path components. LIKE would expand '%' and '_', and a
    // bare prefix would leak adjacent directories such as notes-private.
    let path = format!("replace({column},char(92),'/') || '/'");
    let mut predicates = Vec::new();
    for pattern in path_patterns {
        predicates.push(format!("instr({path},?)=1"));
        params.push(Value::Text(format!("{pattern}/")));
    }
    if path_patterns.len() == 1 && !absolute_graph_path(prefix) {
        let table = column.strip_suffix(".path").expect("document path column");
        predicates.push(format!(
            "instr({path},(SELECT rtrim(replace(s.root_path,char(92),'/'),'/') || '/' || ?
            FROM sources s WHERE s.id={table}.source_id))=1"
        ));
        params.push(Value::Text(format!("{prefix}/")));
    }
    where_parts.push(format!("({})", predicates.join(" OR ")));
}

fn relation_filter_allows_cooccurrence(relation_types: &[String]) -> bool {
    relation_types.is_empty()
        || relation_types
            .iter()
            .any(|value| value.eq_ignore_ascii_case("co_occurs"))
}

fn query_entity_documents(
    conn: &rusqlite::Connection,
    entity_ids: &[String],
    source_ids: &[String],
    path_patterns: &[String],
    limit: usize,
) -> Result<HashMap<String, Vec<KnowledgeGraphDocumentRef>>, CoreError> {
    use rusqlite::types::Value;

    let mut where_parts = vec![format!(
        "edl.entity_id IN ({})",
        repeat_placeholders(entity_ids.len())
    )];
    let mut params: Vec<_> = entity_ids.iter().cloned().map(Value::Text).collect();
    if !source_ids.is_empty() {
        where_parts.push(format!(
            "d.source_id IN ({})",
            repeat_placeholders(source_ids.len())
        ));
        params.extend(source_ids.iter().map(|value| Value::Text(value.clone())));
    }
    push_path_filter(&mut where_parts, &mut params, "d.path", path_patterns);
    params.push(Value::Integer(limit as i64));

    let sql = format!(
        "{ENTITY_DOCUMENT_LINKS_CTE}, ranked AS (
            SELECT edl.entity_id, d.id,
                   row_number() OVER (PARTITION BY edl.entity_id
                       ORDER BY edl.relevance DESC, d.modified_at DESC, d.id) AS rank
            FROM entity_document_links edl JOIN documents d ON d.id = edl.document_id
            WHERE {}
         )
         SELECT ranked.entity_id, d.id, COALESCE(d.title,d.path), d.path, d.source_id
         FROM ranked JOIN documents d ON d.id=ranked.id
         WHERE rank <= ? ORDER BY entity_id, rank",
        where_parts.join(" AND "),
    );
    let mut stmt = conn.prepare(&sql)?;
    let mut rows = stmt.query(rusqlite::params_from_iter(params.iter()))?;
    let mut documents = HashMap::<_, Vec<_>>::new();
    while let Some(row) = rows.next()? {
        documents
            .entry(row.get(0)?)
            .or_default()
            .push(KnowledgeGraphDocumentRef {
                document_id: row.get(1)?,
                title: row.get(2)?,
                path: row.get(3)?,
                source_id: row.get(4)?,
            });
    }
    Ok(documents)
}

fn query_scoped_aliases(
    conn: &rusqlite::Connection,
    entity_ids: &[String],
    source_ids: &[String],
    path_patterns: &[String],
) -> Result<HashMap<String, Vec<String>>, CoreError> {
    use rusqlite::types::Value;
    let mut predicates = vec!["de.entity_id IN (SELECT value FROM json_each(?))".to_owned()];
    let mut params = vec![Value::Text(serde_json::to_string(entity_ids)?)];
    if !source_ids.is_empty() {
        predicates.push("d.source_id IN (SELECT value FROM json_each(?))".to_owned());
        params.push(Value::Text(serde_json::to_string(source_ids)?));
    }
    push_path_filter(&mut predicates, &mut params, "d.path", path_patterns);
    let mut stmt = conn.prepare(&format!(
        "SELECT de.entity_id, trim(a.value)
         FROM document_entities de JOIN documents d ON d.id=de.document_id
         CROSS JOIN json_each(CASE WHEN json_valid(de.scoped_aliases_json) THEN de.scoped_aliases_json ELSE '[]' END) a
         WHERE {} AND a.type='text' AND trim(a.value)<>''
         GROUP BY de.entity_id, trim(a.value) COLLATE NOCASE
         ORDER BY de.entity_id, MIN(a.key), trim(a.value) COLLATE NOCASE",
        predicates.join(" AND ")
    ))?;
    let mut aliases = HashMap::<String, Vec<String>>::new();
    let mut rows = stmt.query(rusqlite::params_from_iter(params))?;
    while let Some(row) = rows.next()? {
        let names = aliases.entry(row.get(0)?).or_default();
        // Include the primary name until the final scoped label is chosen.
        if names.len() < 9 {
            names.push(row.get(1)?);
        }
    }
    Ok(aliases)
}

fn query_entity_aliases(
    conn: &rusqlite::Connection,
    entity_ids: &[String],
    limit: usize,
) -> Result<HashMap<String, Vec<String>>, CoreError> {
    let mut stmt = conn.prepare(
        "WITH ranked AS (
            SELECT a.entity_id, a.alias, row_number() OVER (
                PARTITION BY a.entity_id ORDER BY a.alias COLLATE NOCASE, a.alias) AS rank
            FROM json_each(?1) ids JOIN entity_aliases a ON a.entity_id = ids.value
            JOIN entities e ON e.id = a.entity_id
            WHERE lower(trim(a.alias)) <> lower(trim(e.name))
         )
         SELECT entity_id, alias FROM ranked WHERE rank <= ?2 ORDER BY entity_id, rank",
    )?;
    let mut rows = stmt.query(rusqlite::params![
        serde_json::to_string(entity_ids)?,
        limit as i64
    ])?;
    let mut aliases = HashMap::<_, Vec<_>>::new();
    while let Some(row) = rows.next()? {
        aliases.entry(row.get(0)?).or_default().push(row.get(1)?);
    }
    Ok(aliases)
}

fn parse_evidence_titles(value: Option<String>) -> Vec<String> {
    value
        .unwrap_or_default()
        .split('\u{1f}')
        .map(str::trim)
        .filter(|title| !title.is_empty())
        .take(5)
        .map(str::to_string)
        .collect()
}

fn query_cooccurrence_edges(
    conn: &rusqlite::Connection,
    node_ids: &[String],
    source_ids: &[String],
    path_patterns: &[String],
    min_strength: f64,
    explicit: &[KnowledgeGraphEdge],
) -> Result<Vec<KnowledgeGraphEdge>, CoreError> {
    use rusqlite::types::Value;
    use std::rc::Rc;

    let n = node_ids.len();
    if n < 2 || min_strength > 1. {
        return Ok(Vec::new());
    }
    let mut ids: Vec<_> = node_ids.iter().map(String::as_str).collect();
    ids.sort_unstable();
    let positions: HashMap<_, _> = ids.iter().enumerate().map(|(i, id)| (*id, i)).collect();

    struct Evidence {
        id: String,
        title: String,
        path: String,
    }
    #[derive(Default)]
    struct Pair {
        explicit: bool,
        legacy: bool,
        count: i64,
        samples: Vec<Rc<Evidence>>,
    }
    // The table is bounded by the selected page, independent of the number
    // of documents. Avoid materializing a SQL self-join and concatenating an
    // entire library's titles for every pair before LIMIT.
    let mut pairs = Vec::new();
    pairs.resize_with(n * n, Pair::default);
    for edge in explicit {
        let a = positions[edge.source.as_str()];
        let b = positions[edge.target.as_str()];
        pairs[a.min(b) * n + a.max(b)].explicit = true;
    }

    let mut filters = vec!["edl.entity_id IN (SELECT value FROM json_each(?))".to_owned()];
    let mut params = vec![Value::Text(serde_json::to_string(node_ids)?)];
    if !source_ids.is_empty() {
        filters.push("d.source_id IN (SELECT value FROM json_each(?))".to_owned());
        params.push(Value::Text(serde_json::to_string(source_ids)?));
    }
    push_path_filter(&mut filters, &mut params, "d.path", path_patterns);
    let mut stmt = conn.prepare(&format!(
        "{ENTITY_DOCUMENT_LINKS_CTE}
         SELECT edl.document_id, COALESCE(d.title,d.path), d.path,
                json_group_array(json_array(edl.entity_id,edl.is_legacy))
         FROM entity_document_links edl JOIN documents d ON d.id=edl.document_id
         WHERE {} GROUP BY edl.document_id HAVING COUNT(*)>=2 ORDER BY edl.document_id",
        filters.join(" AND ")
    ))?;
    let mut rows = stmt.query(rusqlite::params_from_iter(params))?;
    let mut masks = vec![0u64; n];
    let mut legacy = vec![0u64; n];
    let mut docs = Vec::with_capacity(64);
    loop {
        // Pack up to 64 documents per word. One intersection gives the
        // exact count for a pair across the block, even in a dense graph.
        while docs.len() < 64 {
            let Some(row) = rows.next()? else { break };
            let members: String = row.get(3)?;
            for (id, historical) in serde_json::from_str::<Vec<(String, u8)>>(&members)? {
                let index = positions[id.as_str()];
                masks[index] |= 1 << docs.len();
                if historical != 0 {
                    legacy[index] |= 1 << docs.len();
                }
            }
            docs.push(Rc::new(Evidence {
                id: row.get(0)?,
                title: row.get(1)?,
                path: row.get(2)?,
            }));
        }
        if docs.is_empty() {
            break;
        }
        for (a, &left) in masks.iter().enumerate() {
            if left == 0 {
                continue;
            }
            for (b, &right) in masks.iter().enumerate().skip(a + 1) {
                let mut bits = left & right;
                if bits == 0 {
                    continue;
                }
                let pair = &mut pairs[a * n + b];
                if pair.explicit {
                    continue;
                }
                pair.legacy |= (legacy[a] | legacy[b]) & bits != 0;
                pair.count += i64::from(bits.count_ones());
                while bits != 0 && pair.samples.len() < 5 {
                    pair.samples
                        .push(Rc::clone(&docs[bits.trailing_zeros() as usize]));
                    bits &= bits - 1;
                }
            }
        }
        masks.fill(0);
        legacy.fill(0);
        docs.clear();
    }
    let mut ranked: Vec<_> = pairs
        .into_iter()
        .enumerate()
        .filter(|(_, p)| p.count > 0)
        .collect();
    ranked.sort_unstable_by_key(|(index, p)| (std::cmp::Reverse(p.count), *index));
    let mut edges = Vec::new();
    for (index, pair) in ranked.into_iter().take((n * 3).min(300)) {
        let strength = (0.35 + pair.count as f64 * 0.15).min(1.);
        if strength < min_strength {
            break;
        }
        let (source, target) = (ids[index / n], ids[index % n]);
        let first = &pair.samples[0];
        edges.push(KnowledgeGraphEdge {
            id: format!("co:{source}:{target}"),
            source: source.to_owned(),
            target: target.to_owned(),
            relation_type: "co_occurs".into(),
            strength,
            confidence: None,
            evidence_doc_id: Some(first.id.clone()),
            evidence_title: Some(first.title.clone()),
            evidence_path: Some(first.path.clone()),
            evidence_snippet: None,
            evidence_count: pair.count,
            evidence_titles: pair.samples.iter().map(|doc| doc.title.clone()).collect(),
            evidence_source: if pair.legacy {
                "legacy_cooccurrence"
            } else {
                "cooccurrence"
            }
            .into(),
        });
    }
    Ok(edges)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compile::{EntityLinkEvidence, EntityType};
    use crate::sources::CreateSourceInput;

    fn insert_doc(db: &Database, source_id: &str, path: &str, title: &str) -> String {
        let doc_id = uuid::Uuid::new_v4().to_string();
        db.conn()
            .execute(
                "INSERT INTO documents (id, source_id, path, title, mime_type, file_size, modified_at, content_hash)
                 VALUES (?1, ?2, ?3, ?4, 'text/markdown', 100, datetime('now'), ?5)",
                rusqlite::params![doc_id, source_id, path, title, format!("hash-{title}")],
            )
            .expect("insert document");
        doc_id
    }

    struct ScopedRelationFixture {
        db: Database,
        source_id: String,
        other_source_id: String,
        local_doc: String,
        folder_doc: String,
        other_doc: String,
        cooccurrence_doc: String,
        _directories: [tempfile::TempDir; 2],
    }

    fn scoped_relation_fixture() -> ScopedRelationFixture {
        let db = Database::open_memory().unwrap();
        let directories = [tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap()];
        let sources: Vec<_> = directories
            .iter()
            .map(|dir| {
                db.add_source(CreateSourceInput {
                    root_path: dir.path().to_string_lossy().into_owned(),
                    include_globs: vec![],
                    exclude_globs: vec![],
                    watch_enabled: true,
                })
                .unwrap()
            })
            .collect();
        let documents: Vec<_> = [
            (0, "root.md", "Local evidence"),
            (0, "folder/chapter.md", "Folder evidence"),
            (1, "root.md", "Other source evidence"),
            (0, "notes/chapter.md", "Co-occurrence only"),
        ]
        .into_iter()
        .map(|(source, path, title)| {
            insert_doc(
                &db,
                &sources[source].id,
                &directories[source].path().join(path).to_string_lossy(),
                title,
            )
        })
        .collect();
        let hero = db
            .upsert_entity("Lin", &EntityType::Person, "", &documents[0])
            .unwrap();
        let city = db
            .upsert_entity("Mirror City", &EntityType::Place, "", &documents[0])
            .unwrap();
        for document in &documents {
            for entity in [&hero, &city] {
                db.link_document_entity(document, &entity.id, 1.0, &entity.name)
                    .unwrap();
            }
        }
        for (index, strength, snippet, confidence) in [
            (0, 0.7, "Local relation", Some(0.6)),
            (1, 0.5, "Folder relation", None),
            (2, 0.95, "Other source relation", Some(0.9)),
        ] {
            db.upsert_entity_link_with_evidence(
                &hero.id,
                &city.id,
                "located_in",
                EntityLinkEvidence {
                    strength,
                    evidence_doc: Some(&documents[index]),
                    evidence_snippet: Some(snippet),
                    confidence,
                },
            )
            .unwrap();
        }
        ScopedRelationFixture {
            db,
            source_id: sources[0].id.clone(),
            other_source_id: sources[1].id.clone(),
            local_doc: documents[0].clone(),
            folder_doc: documents[1].clone(),
            other_doc: documents[2].clone(),
            cooccurrence_doc: documents[3].clone(),
            _directories: directories,
        }
    }

    #[test]
    fn graph_selects_relation_evidence_within_each_scope() {
        let fixture = scoped_relation_fixture();
        for (source_ids, path_prefix, document, strength, snippet, confidence, count) in [
            (
                vec![fixture.source_id.clone()],
                None,
                &fixture.local_doc,
                0.7,
                "Local relation",
                Some(0.6),
                2,
            ),
            (
                vec![fixture.source_id.clone()],
                Some("folder"),
                &fixture.folder_doc,
                0.5,
                "Folder relation",
                None,
                1,
            ),
            (
                vec![fixture.other_source_id.clone()],
                None,
                &fixture.other_doc,
                0.95,
                "Other source relation",
                Some(0.9),
                1,
            ),
            (
                vec![fixture.source_id.clone(), fixture.other_source_id.clone()],
                None,
                &fixture.other_doc,
                0.95,
                "Other source relation",
                Some(0.9),
                3,
            ),
        ] {
            let graph = fixture
                .db
                .get_knowledge_graph(KnowledgeGraphQuery {
                    limit: 20,
                    source_ids,
                    path_prefix: path_prefix.map(str::to_string),
                    relation_types: vec!["located_in".to_string()],
                    ..KnowledgeGraphQuery::default()
                })
                .unwrap();
            assert_eq!(graph.edges.len(), 1, "missing supported relation in scope");
            let edge = &graph.edges[0];
            assert_eq!(edge.evidence_doc_id.as_ref(), Some(document));
            assert_eq!(edge.strength, strength);
            assert_eq!(edge.evidence_snippet.as_deref(), Some(snippet));
            assert_eq!(edge.confidence, confidence);
            assert_eq!(edge.evidence_count, count);
            assert_eq!(edge.evidence_titles.len() as i64, count);
            let (title, path): (String, String) = fixture
                .db
                .conn()
                .query_row(
                    "SELECT title,path FROM documents WHERE id=?1",
                    [document],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .unwrap();
            assert_eq!(edge.evidence_title.as_ref(), Some(&title));
            assert_eq!(edge.evidence_path.as_ref(), Some(&path));
            assert!(graph.nodes.iter().all(|node| node.link_count == 1));
        }
        let filtered = fixture
            .db
            .get_knowledge_graph(KnowledgeGraphQuery {
                limit: 20,
                source_id: Some(fixture.source_id),
                path_prefix: Some("folder".to_string()),
                min_strength: Some(0.6),
                ..KnowledgeGraphQuery::default()
            })
            .unwrap();
        assert!(
            filtered.edges.is_empty(),
            "out-of-scope strength must not pass the filter"
        );
        assert!(filtered.nodes.iter().all(|node| node.link_count == 0));
    }

    #[test]
    fn scoped_pages_use_literal_folder_names_and_local_metadata() {
        let f = scoped_relation_fixture();
        let hero = f.db.find_entity_by_name("Lin").unwrap();
        let city = f.db.find_entity_by_name("Mirror City").unwrap();
        let folder = f._directories[0].path();
        let conn = f.db.conn();
        for (id, relative) in [
            (&f.folder_doc, "a_%/book.md"),
            (&f.local_doc, "ax1/book.md"),
            (&f.cooccurrence_doc, "a_%private/book.md"),
        ] {
            conn.execute(
                "UPDATE documents SET path=?1 WHERE id=?2",
                rusqlite::params![folder.join(relative).to_string_lossy(), id],
            )
            .unwrap();
        }
        conn.execute(
            "UPDATE entities SET description='foreign detail',mention_count=47 WHERE id=?1",
            [&hero.id],
        )
        .unwrap();
        conn.execute("UPDATE document_entities SET scoped_description='local detail',scoped_aliases_json='[\"Local name\",\"Local alias\"]',entity_subtype='local role' WHERE entity_id=?1 AND document_id=?2",rusqlite::params![hero.id,f.folder_doc]).unwrap();
        let query = KnowledgeGraphQuery {
            source_ids: vec![f.source_id.clone(), f.other_source_id.clone()],
            path_prefix: Some("a_%".into()),
            limit: 1,
            ..Default::default()
        };
        assert!(load_selected_graph(&conn, query.clone(), Some(&[]))
            .unwrap()
            .nodes
            .is_empty());
        let graph = load_selected_graph(&conn, query, Some(&[hero.id.clone(), city.id])).unwrap();
        assert_eq!((graph.nodes.len(), graph.edges.len()), (2, 1));
        let local = graph.nodes.iter().find(|n| n.id == hero.id).unwrap();
        assert_eq!(local.label, "Local name");
        assert_eq!(local.aliases, ["Local alias"]);
        assert_eq!(local.subtypes, ["local role"]);
        assert_eq!(local.description, "local detail");
        assert_eq!(local.first_seen_doc.as_ref(), Some(&f.folder_doc));
        assert_eq!((local.document_count, local.mention_count), (1, 1));
        assert_eq!(graph.edges[0].evidence_doc_id.as_ref(), Some(&f.folder_doc));
    }

    #[test]
    fn out_of_scope_relations_do_not_suppress_scoped_cooccurrence() {
        let fixture = scoped_relation_fixture();
        let graph = fixture
            .db
            .get_knowledge_graph(KnowledgeGraphQuery {
                limit: 20,
                source_id: Some(fixture.source_id),
                path_prefix: Some("notes".to_string()),
                ..KnowledgeGraphQuery::default()
            })
            .unwrap();
        assert_eq!(graph.edges.len(), 1);
        assert_eq!(graph.edges[0].relation_type, "co_occurs");
        assert_eq!(
            graph.edges[0].evidence_doc_id.as_ref(),
            Some(&fixture.cooccurrence_doc)
        );
        assert!(graph.nodes.iter().all(|node| node.link_count == 1));
    }

    #[test]
    fn scoped_compile_stats_count_supported_relations_once() {
        let fixture = scoped_relation_fixture();
        for source_ids in [
            vec![fixture.source_id.clone()],
            vec![fixture.other_source_id.clone()],
            vec![],
        ] {
            assert_eq!(
                fixture
                    .db
                    .get_compile_stats_scoped(&source_ids)
                    .unwrap()
                    .total_links,
                1
            );
        }
        fixture
            .db
            .conn()
            .execute(
                "UPDATE documents SET content_hash='changed' WHERE id=?1",
                [&fixture.local_doc],
            )
            .unwrap();
        fixture
            .db
            .conn()
            .execute("DELETE FROM documents WHERE id=?1", [&fixture.folder_doc])
            .unwrap();
        assert_eq!(
            fixture
                .db
                .get_compile_stats_scoped(std::slice::from_ref(&fixture.source_id))
                .unwrap()
                .total_links,
            0
        );
        assert_eq!(
            fixture
                .db
                .get_compile_stats_scoped(std::slice::from_ref(&fixture.other_source_id))
                .unwrap()
                .total_links,
            1
        );
        for (source_id, expected_document) in [
            (fixture.source_id, None),
            (fixture.other_source_id, Some(fixture.other_doc)),
        ] {
            let graph = fixture
                .db
                .get_knowledge_graph(KnowledgeGraphQuery {
                    limit: 20,
                    source_id: Some(source_id),
                    relation_types: vec!["located_in".to_string()],
                    ..KnowledgeGraphQuery::default()
                })
                .unwrap();
            assert_eq!(graph.edges.len(), usize::from(expected_document.is_some()));
            if let Some(document) = expected_document {
                assert_eq!(graph.edges[0].evidence_doc_id.as_ref(), Some(&document));
                assert_eq!(
                    graph.edges[0].evidence_snippet.as_deref(),
                    Some("Other source relation")
                );
            }
        }
    }

    #[test]
    fn scoped_relations_preserve_identity_and_unscoped_manual_edges() {
        let fixture = scoped_relation_fixture();
        let hero = fixture.db.find_entity_by_name("Lin").unwrap();
        let city = fixture.db.find_entity_by_name("Mirror City").unwrap();
        fixture
            .db
            .upsert_entity_link(
                &city.id,
                &hero.id,
                "located_in",
                0.8,
                Some(&fixture.local_doc),
            )
            .unwrap();
        fixture
            .db
            .upsert_entity_link(&hero.id, &city.id, "visits", 0.6, Some(&fixture.local_doc))
            .unwrap();
        fixture
            .db
            .upsert_entity_link(&hero.id, &city.id, "knows", 0.9, None)
            .unwrap();
        for (source_ids, expected_count) in [(vec![], 4), (vec![fixture.source_id.clone()], 3)] {
            let graph = fixture
                .db
                .get_knowledge_graph(KnowledgeGraphQuery {
                    limit: 20,
                    source_ids: source_ids.clone(),
                    ..KnowledgeGraphQuery::default()
                })
                .unwrap();
            assert_eq!(graph.edges.len(), expected_count);
            assert!(graph
                .nodes
                .iter()
                .all(|node| node.link_count == expected_count as i64));
            assert_eq!(
                fixture
                    .db
                    .get_compile_stats_scoped(&source_ids)
                    .unwrap()
                    .total_links,
                expected_count as i64
            );
            if source_ids.is_empty() {
                let manual = graph
                    .edges
                    .iter()
                    .find(|edge| edge.relation_type == "knows")
                    .unwrap();
                assert!(manual.evidence_doc_id.is_none());
                assert_eq!(manual.evidence_count, 0);
            }
        }

        fixture
            .db
            .upsert_entity_link(
                &hero.id,
                &city.id,
                "located_in",
                0.95,
                Some(&fixture.local_doc),
            )
            .unwrap();
        let graph = fixture
            .db
            .get_knowledge_graph(KnowledgeGraphQuery {
                limit: 20,
                relation_types: vec!["located_in".to_string()],
                ..KnowledgeGraphQuery::default()
            })
            .unwrap();
        let forward = graph
            .edges
            .iter()
            .find(|edge| edge.source == hero.id)
            .unwrap();
        assert_eq!(
            forward.evidence_doc_id.as_ref(),
            Some(std::cmp::min(&fixture.local_doc, &fixture.other_doc))
        );
    }

    #[test]
    fn scoped_graph_filters_nodes_edges_and_documents() {
        let db = Database::open_memory().expect("open memory");
        let dir = tempfile::tempdir().expect("tempdir");
        let other_dir = tempfile::tempdir().expect("tempdir");
        let source = db
            .add_source(CreateSourceInput {
                root_path: dir.path().to_string_lossy().to_string(),
                include_globs: vec![],
                exclude_globs: vec![],
                watch_enabled: true,
            })
            .expect("add source");
        let other_source = db
            .add_source(CreateSourceInput {
                root_path: other_dir.path().to_string_lossy().to_string(),
                include_globs: vec![],
                exclude_globs: vec![],
                watch_enabled: true,
            })
            .expect("add other source");

        let scoped_doc_path = dir.path().join("novel").join("chapter-1.md");
        let scoped_doc = insert_doc(
            &db,
            &source.id,
            &scoped_doc_path.to_string_lossy(),
            "Chapter 1",
        );
        let other_doc_path = other_dir.path().join("novel").join("outside.md");
        let other_doc = insert_doc(
            &db,
            &other_source.id,
            &other_doc_path.to_string_lossy(),
            "Outside Novel",
        );

        let hero = db
            .upsert_entity("Lin", &EntityType::Person, "Lead character", &scoped_doc)
            .expect("hero");
        let city = db
            .upsert_entity("Mirror City", &EntityType::Place, "Main city", &scoped_doc)
            .expect("city");
        let outside = db
            .upsert_entity(
                "External Topic",
                &EntityType::Concept,
                "Outside",
                &other_doc,
            )
            .expect("outside");

        db.link_document_entity(&scoped_doc, &hero.id, 1.0, "Lin arrives")
            .expect("link hero");
        db.link_document_entity(&scoped_doc, &city.id, 1.0, "Mirror City")
            .expect("link city");
        db.link_document_entity(&other_doc, &outside.id, 1.0, "External Topic")
            .expect("link outside");
        db.upsert_entity_link(&hero.id, &city.id, "located_in", 1.0, Some(&scoped_doc))
            .expect("edge");
        db.upsert_entity_link(&hero.id, &outside.id, "related_to", 1.0, Some(&other_doc))
            .expect("outside edge");

        let graph = db
            .get_knowledge_graph(KnowledgeGraphQuery {
                limit: 20,
                source_id: Some(source.id.clone()),
                path_prefix: Some("novel".to_string()),
                ..KnowledgeGraphQuery::default()
            })
            .expect("graph");

        assert_eq!(graph.total_nodes, 2);
        assert_eq!(graph.total_edges, 1);
        assert!(graph.nodes.iter().any(|node| node.label == "Lin"));
        assert!(graph.nodes.iter().any(|node| node.label == "Mirror City"));
        assert!(!graph
            .nodes
            .iter()
            .any(|node| node.label == "External Topic"));
        assert_eq!(graph.edges[0].relation_type, "located_in");
        assert_eq!(graph.nodes[0].documents.len(), 1);

        let multi_source_graph = db
            .get_knowledge_graph(KnowledgeGraphQuery {
                limit: 20,
                source_ids: vec![source.id.clone(), other_source.id.clone()],
                ..KnowledgeGraphQuery::default()
            })
            .expect("multi-source graph");
        assert_eq!(multi_source_graph.total_nodes, 3);
        assert_eq!(multi_source_graph.total_edges, 2);
        assert!(multi_source_graph
            .nodes
            .iter()
            .any(|node| node.label == "External Topic"));

        let global_prefix_graph = db
            .get_knowledge_graph(KnowledgeGraphQuery {
                limit: 20,
                path_prefix: Some("novel".to_string()),
                ..KnowledgeGraphQuery::default()
            })
            .expect("global folder graph");
        assert_eq!(global_prefix_graph.total_nodes, 3);
        assert_eq!(global_prefix_graph.total_edges, 2);
        assert!(global_prefix_graph
            .nodes
            .iter()
            .any(|node| node.label == "External Topic"));

        let missing_prefix_graph = db
            .get_knowledge_graph(KnowledgeGraphQuery {
                limit: 20,
                path_prefix: Some("missing-folder".to_string()),
                ..KnowledgeGraphQuery::default()
            })
            .expect("missing folder graph");
        assert_eq!(missing_prefix_graph.total_nodes, 0);
        assert_eq!(missing_prefix_graph.total_edges, 0);
    }

    #[test]
    fn graph_respects_entity_and_relation_filters() {
        let db = Database::open_memory().expect("open memory");
        let dir = tempfile::tempdir().expect("tempdir");
        let source = db
            .add_source(CreateSourceInput {
                root_path: dir.path().to_string_lossy().to_string(),
                include_globs: vec![],
                exclude_globs: vec![],
                watch_enabled: true,
            })
            .expect("add source");
        let doc_path = dir.path().join("chapter.md");
        let doc = insert_doc(&db, &source.id, &doc_path.to_string_lossy(), "Chapter");
        let character = db
            .upsert_entity("Ada", &EntityType::Person, "A person", &doc)
            .expect("person");
        let place = db
            .upsert_entity("Archive", &EntityType::Place, "A place", &doc)
            .expect("place");
        db.link_document_entity(&doc, &character.id, 1.0, "Ada")
            .expect("link character");
        db.link_document_entity(&doc, &place.id, 1.0, "Archive")
            .expect("link place");
        db.upsert_entity_link(&character.id, &place.id, "located_in", 1.0, Some(&doc))
            .expect("edge");

        let person_only = db
            .get_knowledge_graph(KnowledgeGraphQuery {
                limit: 20,
                entity_types: vec!["person".to_string()],
                ..KnowledgeGraphQuery::default()
            })
            .expect("person graph");
        assert_eq!(person_only.total_nodes, 1);
        assert_eq!(person_only.nodes[0].label, "Ada");
        assert_eq!(person_only.total_edges, 0);

        let no_matching_relation = db
            .get_knowledge_graph(KnowledgeGraphQuery {
                limit: 20,
                relation_types: vec!["enemy_of".to_string()],
                ..KnowledgeGraphQuery::default()
            })
            .expect("relation graph");
        assert_eq!(no_matching_relation.total_nodes, 2);
        assert_eq!(no_matching_relation.total_edges, 0);
    }

    #[test]
    fn graph_uses_first_seen_doc_when_document_entity_rows_are_missing() {
        let db = Database::open_memory().expect("open memory");
        let dir = tempfile::tempdir().expect("tempdir");
        let source = db
            .add_source(CreateSourceInput {
                root_path: dir.path().to_string_lossy().to_string(),
                include_globs: vec![],
                exclude_globs: vec![],
                watch_enabled: true,
            })
            .expect("add source");
        let doc_path = dir.path().join("chapter.md");
        let doc = insert_doc(&db, &source.id, &doc_path.to_string_lossy(), "Chapter");

        db.upsert_entity("Princess", &EntityType::Person, "A protagonist", &doc)
            .expect("princess");
        db.upsert_entity("Dragon", &EntityType::Person, "A rival", &doc)
            .expect("dragon");

        let graph = db
            .get_knowledge_graph(KnowledgeGraphQuery {
                limit: 20,
                source_id: Some(source.id.clone()),
                ..KnowledgeGraphQuery::default()
            })
            .expect("graph");

        assert_eq!(graph.total_nodes, 2);
        assert_eq!(graph.total_edges, 1);
        assert!(graph.nodes.iter().all(|node| node.document_count == 1));
        assert!(graph.nodes.iter().all(|node| node.documents.len() == 1));
        assert_eq!(graph.edges[0].relation_type, "co_occurs");
        assert_eq!(graph.edges[0].evidence_source, "legacy_cooccurrence");
        assert_eq!(
            graph.edges[0].evidence_doc_id.as_deref(),
            Some(doc.as_str())
        );
    }

    #[test]
    fn graph_supplements_explicit_edges_with_evidence_scored_cooccurrence() {
        let db = Database::open_memory().expect("open memory");
        let dir = tempfile::tempdir().expect("tempdir");
        let source = db
            .add_source(CreateSourceInput {
                root_path: dir.path().to_string_lossy().to_string(),
                include_globs: vec![],
                exclude_globs: vec![],
                watch_enabled: true,
            })
            .expect("add source");
        let doc_path = dir.path().join("chapter.md");
        let doc = insert_doc(&db, &source.id, &doc_path.to_string_lossy(), "Chapter");
        let ada = db
            .upsert_entity("Ada", &EntityType::Person, "A person", &doc)
            .expect("ada");
        let archive = db
            .upsert_entity("Archive", &EntityType::Place, "A place", &doc)
            .expect("archive");
        let protocol = db
            .upsert_entity("Protocol", &EntityType::Technology, "A technology", &doc)
            .expect("protocol");
        for entity in [&ada, &archive, &protocol] {
            db.link_document_entity(&doc, &entity.id, 1.0, &entity.name)
                .expect("link entity");
        }
        db.upsert_entity_link(&ada.id, &archive.id, "visits", 0.9, Some(&doc))
            .expect("explicit edge");

        let graph = db
            .get_knowledge_graph(KnowledgeGraphQuery {
                limit: 20,
                source_id: Some(source.id.clone()),
                ..KnowledgeGraphQuery::default()
            })
            .expect("graph");

        assert!(graph
            .edges
            .iter()
            .any(|edge| edge.relation_type == "visits" && edge.evidence_source == "explicit"));
        let cooccurs = graph
            .edges
            .iter()
            .find(|edge| edge.relation_type == "co_occurs")
            .expect("co-occurrence supplement");
        assert_eq!(cooccurs.evidence_source, "cooccurrence");
        assert_eq!(cooccurs.evidence_count, 1);
        assert!(cooccurs
            .evidence_titles
            .iter()
            .any(|title| title == "Chapter"));
    }
}

fn query_graph_edges(
    conn: &rusqlite::Connection,
    node_ids: &[String],
    source_ids: &[String],
    path_patterns: &[String],
    relation_types: &[String],
    min_strength: f64,
) -> Result<Vec<KnowledgeGraphEdge>, CoreError> {
    use rusqlite::types::Value;

    let mut where_parts = vec![
        "((els.document_id IS NOT NULL AND els.revision = ed.index_revision)
          OR (els.document_id IS NULL AND el.evidence_doc_id IS NULL))"
            .to_string(),
    ];
    let mut params = vec![Value::Text(serde_json::to_string(node_ids)?)];

    if !source_ids.is_empty() {
        where_parts.push(format!(
            "ed.source_id IN ({})",
            repeat_placeholders(source_ids.len())
        ));
        params.extend(source_ids.iter().map(|value| Value::Text(value.clone())));
    }
    push_path_filter(&mut where_parts, &mut params, "ed.path", path_patterns);
    if !relation_types.is_empty() {
        where_parts.push(format!(
            "el.relation_type IN ({})",
            repeat_placeholders(relation_types.len())
        ));
        params.extend(
            relation_types
                .iter()
                .map(|value| Value::Text(value.clone())),
        );
    }
    params.push(Value::Real(min_strength));

    let sql = format!(
        "WITH selected AS (SELECT value FROM json_each(?)), evidence_candidates AS (
            SELECT source_entity_id,target_entity_id,relation_type,document_id,revision,strength,snippet,confidence
            FROM entity_link_support
            WHERE source_entity_id IN selected AND target_entity_id IN selected
            UNION ALL
            SELECT source_entity_id,target_entity_id,relation_type,NULL,NULL,strength,evidence_snippet,confidence
            FROM entity_links WHERE evidence_doc_id IS NULL AND source_entity_id IN selected AND target_entity_id IN selected
         ), scoped_edges AS (
            SELECT el.id, el.source_entity_id, el.target_entity_id, el.relation_type,
                   COALESCE(els.strength, el.strength) AS strength,
                   els.document_id AS evidence_doc_id, ed.title, ed.path,
                   NULLIF(COALESCE(els.snippet, el.evidence_snippet), '') AS evidence_snippet,
                   CASE WHEN els.document_id IS NULL THEN el.confidence ELSE els.confidence END AS confidence,
                   ROW_NUMBER() OVER (PARTITION BY el.id ORDER BY COALESCE(els.strength, el.strength) DESC, els.document_id) AS evidence_rank,
                   COUNT(els.document_id) OVER (PARTITION BY el.id) AS evidence_count,
                   GROUP_CONCAT(COALESCE(ed.title, ed.path), char(31)) OVER (
                       PARTITION BY el.id ORDER BY els.strength DESC, els.document_id
                       ROWS BETWEEN CURRENT ROW AND 4 FOLLOWING) AS evidence_titles
            FROM entity_links el
            JOIN evidence_candidates els
              ON els.source_entity_id = el.source_entity_id
             AND els.target_entity_id = el.target_entity_id
             AND els.relation_type = el.relation_type
            LEFT JOIN documents ed ON ed.id = els.document_id
            WHERE {}
         )
         SELECT id, source_entity_id, target_entity_id, relation_type, strength,
                evidence_doc_id, title, path, evidence_snippet, confidence, evidence_count, evidence_titles
         FROM scoped_edges
         WHERE evidence_rank = 1 AND strength >= ?
         ORDER BY strength DESC, relation_type COLLATE NOCASE, id",
        where_parts.join(" AND "),
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt
        .query_map(rusqlite::params_from_iter(params.iter()), |row| {
            Ok(KnowledgeGraphEdge {
                id: row.get(0)?,
                source: row.get(1)?,
                target: row.get(2)?,
                relation_type: row.get(3)?,
                strength: row.get(4)?,
                confidence: row.get(9)?,
                evidence_doc_id: row.get(5)?,
                evidence_title: row.get(6)?,
                evidence_path: row.get(7)?,
                evidence_snippet: row.get(8)?,
                evidence_count: row.get(10)?,
                evidence_titles: parse_evidence_titles(row.get(11)?),
                evidence_source: "explicit".to_string(),
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}
