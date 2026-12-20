//! Page a graph by matching nodes, with adjacent context outside the page.
use super::*;
use rusqlite::{types::Value, Connection};
use std::collections::{BTreeMap, BTreeSet, HashSet, VecDeque};

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct GraphExploreOptions {
    pub query: String,
    pub offset: usize,
    pub focus_id: Option<String>,
    pub layer: String,
    pub subtypes: Vec<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GraphPage {
    pub nodes: Vec<ExplorerNode>,
    pub edges: Vec<KnowledgeGraphEdge>,
    pub total_nodes: usize,
    pub total_edges: usize,
    pub scope_label: Option<String>,
    pub matched_nodes: usize,
    pub matched_node_ids: Vec<String>,
    pub type_counts: BTreeMap<String, usize>,
    pub subtype_counts: BTreeMap<String, BTreeMap<String, usize>>,
    pub relation_types: Vec<String>,
    pub has_more: bool,
}

#[derive(Debug, Serialize)]
pub struct ExplorerNode {
    #[serde(flatten)]
    pub node: KnowledgeGraphNode,
    pub subtype: Option<String>,
    pub legacy: bool,
}

/// Only keep the identifiers, ranking and matching fields for the working
/// scope. Full descriptions, excerpts and document lists are hydrated after
/// paging. No chunk bodies or embeddings are read to draw a graph.
#[derive(Default)]
struct Seed {
    id: String,
    label: String,
    kind: String,
    subtypes: BTreeSet<String>,
    semantic: bool,
    matched: bool,
    matched_terms: u8,
    names: Vec<String>,
    legacy_document: Option<usize>,
    documents: Vec<usize>,
    degree: usize,
}

// Agent search accepts natural-language input. Keep the literal explorer
// query and named path endpoints separate from this tokenized search.
fn search_terms(needle: &str) -> Vec<&str> {
    let mut terms = Vec::new();
    for word in needle.split(|ch: char| !ch.is_alphanumeric()) {
        if word.chars().nth(1).is_some() && !terms.contains(&word) {
            terms.push(word);
            if terms.len() == u8::BITS as usize {
                break;
            }
        }
    }
    terms
}

fn term_hits(lower: &str, terms: &[&str]) -> u8 {
    terms.iter().enumerate().fold(0, |mask, (i, &term)| {
        if lower.contains(term) {
            mask | (1 << i)
        } else {
            mask
        }
    })
}

struct Link {
    from: usize,
    to: usize,
    kind: String,
    // Structural links point to a current document. Semantic links are
    // hydrated by the same evidence query as the original graph.
    evidence: Option<usize>,
}

#[derive(Default)]
struct Catalog {
    ids: HashMap<String, usize>,
    nodes: Vec<Seed>,
    links: Vec<Link>,
    relations: BTreeSet<String>,
    files: HashMap<usize, KnowledgeGraphDocumentRef>,
    members: HashMap<usize, Vec<usize>>,
    adjacent: Vec<Vec<usize>>,
    explicit: HashSet<(usize, usize)>,
}

fn scope(
    conn: &Connection,
    query: &KnowledgeGraphQuery,
) -> Result<(String, Vec<Value>), CoreError> {
    let sources = normalize_graph_source_ids(query);
    let roots = query_source_roots(conn, &sources)?;
    let root = (roots.len() == 1).then(|| roots[0].as_str());
    let patterns = scoped_path_patterns(root, query.path_prefix.as_deref());
    let mut predicates = vec!["1".to_owned()];
    let mut params = Vec::new();
    if !sources.is_empty() {
        predicates.push("d.source_id IN (SELECT value FROM json_each(?))".into());
        params.push(Value::Text(serde_json::to_string(&sources)?));
    }
    push_path_filter(&mut predicates, &mut params, "d.path", &patterns);
    Ok((predicates.join(" AND "), params))
}

fn basename(path: &str) -> &str {
    path.trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(path)
}

fn file_kind(path: &str, mime: &str) -> String {
    if let Some((_, ext)) = basename(path).rsplit_once('.') {
        if ext.len() <= 16 && !ext.is_empty() && ext.chars().all(char::is_alphanumeric) {
            return match ext.to_ascii_lowercase().as_str() {
                "md" | "mdx" | "markdown" => "markdown".into(),
                other => other.to_owned(),
            };
        }
    }
    mime.to_owned()
}

fn tags(value: &str) -> Vec<String> {
    if let Ok(tags) = serde_json::from_str::<Vec<String>>(value) {
        return tags;
    }
    value.split([',', '，']).map(str::to_owned).collect()
}

// Match only existing nodes in this scope. Never open or canonicalize a
// path supplied by a Markdown file. Ambiguous Wiki names are not linked.
fn normalized_path(path: &str) -> String {
    let path = path.replace('\\', "/");
    if cfg!(windows) {
        path.to_lowercase()
    } else {
        path
    }
}

fn resolve_link(parent: &str, target: &str) -> Option<String> {
    if target.starts_with(['/', '\\']) || target.contains(':') {
        return None;
    }
    let target = normalized_path(target);
    let mut path = parent.split('/').collect::<Vec<_>>();
    path.pop();
    for part in target.split('/') {
        match part {
            "." | "" => {}
            ".." => {
                path.pop()?;
            }
            name => path.push(name),
        }
    }
    Some(path.join("/"))
}

impl Catalog {
    fn seed(&mut self, id: String, label: String, kind: String, semantic: bool) -> usize {
        if let Some(index) = self.ids.get(&id) {
            return *index;
        }
        let index = self.nodes.len();
        self.ids.insert(id.clone(), index);
        self.adjacent.push(Vec::new());
        self.nodes.push(Seed {
            id,
            label,
            kind,
            semantic,
            ..Seed::default()
        });
        index
    }

    fn link(
        &mut self,
        from: usize,
        to: usize,
        kind: &str,
        evidence: Option<usize>,
        query: &KnowledgeGraphQuery,
    ) {
        self.relations.insert(kind.to_owned());
        if !query.relation_types.is_empty()
            && !query.relation_types.iter().any(|value| value == kind)
        {
            return;
        }
        self.nodes[from].degree += 1;
        if from != to {
            self.nodes[to].degree += 1;
        }
        self.adjacent[from].push(to);
        self.adjacent[to].push(from);
        self.links.push(Link {
            from,
            to,
            kind: kind.to_owned(),
            evidence,
        });
    }

    fn load_files(
        &mut self,
        conn: &Connection,
        query: &KnowledgeGraphQuery,
        needle: &str,
    ) -> Result<(), CoreError> {
        let (conditions, params) = scope(conn, query)?;
        let sql = format!(
            "SELECT d.id, d.source_id, d.path, COALESCE(d.title,''), d.mime_type, s.root_path,
              CASE WHEN json_valid(d.metadata) THEN json_extract(d.metadata,'$.tags') END,
              CASE WHEN json_valid(ds.coverage_json) THEN CASE WHEN json_extract(ds.coverage_json,'$.complete') THEN ds.tags END END,
              CASE WHEN d.mime_type='text/markdown' AND json_valid(d.metadata)
                   THEN CASE WHEN json_extract(d.metadata,'$.nexaInternalLinksVersion')='1'
                   THEN json_extract(d.metadata,'$.nexa_internal_links') END END
             FROM documents d JOIN sources s ON d.source_id=s.id
             LEFT JOIN document_summaries ds ON ds.document_id=d.id AND ds.input_revision=d.index_revision
             WHERE {conditions} ORDER BY d.id"
        );
        let mut stmt = conn.prepare(&sql)?;
        let mut rows = stmt.query(rusqlite::params_from_iter(params))?;
        let mut paths = HashMap::new();
        let mut names = HashMap::new();
        let mut pending = Vec::new();
        while let Some(row) = rows.next()? {
            let document_id: String = row.get(0)?;
            let source_id: String = row.get(1)?;
            let path: String = row.get(2)?;
            let mut title: String = row.get(3)?;
            if title.trim().is_empty() {
                title = basename(&path).to_owned();
            }
            let mime: String = row.get(4)?;
            let root: String = row.get(5)?;
            let source = self.seed(
                format!("source-{source_id}"),
                basename(&root).to_owned(),
                "source".into(),
                false,
            );
            let file = self.seed(
                format!("document-{document_id}"),
                title.clone(),
                "document".into(),
                false,
            );
            self.nodes[file].subtypes.insert(file_kind(&path, &mime));
            self.nodes[file].matched = !needle.is_empty() && path.to_lowercase().contains(needle);
            self.nodes[file].documents.push(file);
            self.nodes[source].documents.push(file);
            self.link(source, file, "contains", Some(file), query);
            let mut seen = HashSet::new();
            for column in [6, 7] {
                let Ok(Some(raw)) = row.get::<_, Option<String>>(column) else {
                    continue;
                };
                for label in tags(&raw) {
                    let label = label.trim().trim_start_matches('#').trim();
                    let key = label.to_lowercase();
                    if label.is_empty() || !seen.insert(key.clone()) {
                        continue;
                    }
                    let tag = self.seed(
                        format!("tag-{}", blake3::hash(key.as_bytes())),
                        label.to_owned(),
                        "tag".into(),
                        false,
                    );
                    self.nodes[tag].documents.push(file);
                    self.nodes[tag].subtypes.insert(
                        if column == 6 {
                            "frontmatter"
                        } else {
                            "summary"
                        }
                        .to_owned(),
                    );
                    self.link(file, tag, "tagged", Some(file), query);
                }
            }
            if mime == "text/markdown" {
                let normalized = normalized_path(&path);
                let name = basename(&normalized);
                names
                    .entry((source, name.to_owned()))
                    .and_modify(|id| *id = None)
                    .or_insert(Some(file));
                if let Ok(Some(raw)) = row.get::<_, Option<String>>(8) {
                    if let Ok(targets) = serde_json::from_str::<Vec<String>>(&raw) {
                        pending.push((source, file, normalized.clone(), targets));
                    }
                }
                paths.insert((source, normalized), file);
            }
            self.files.insert(
                file,
                KnowledgeGraphDocumentRef {
                    document_id,
                    source_id,
                    path,
                    title,
                },
            );
        }
        for (source, file, parent, targets) in pending {
            let mut linked = HashSet::new();
            for target in targets {
                // Decode URL-escaped file names exactly once without treating
                // a literal plus sign as a space.
                let encoded = format!("path={}", target.replace('+', "%2B").replace('&', "%26"));
                let Some((_, decoded)) = url::form_urlencoded::parse(encoded.as_bytes()).next()
                else {
                    continue;
                };
                let target = normalized_path(&decoded);
                let Some(relative) = resolve_link(&parent, &target) else {
                    continue;
                };
                let to = paths
                    .get(&(source, relative.clone()))
                    .or_else(|| paths.get(&(source, format!("{relative}.md"))))
                    .copied()
                    .or_else(|| {
                        if target.contains('/') {
                            return None;
                        }
                        let name = if target.ends_with(".md") {
                            target
                        } else {
                            format!("{target}.md")
                        };
                        names.get(&(source, name)).copied().flatten()
                    });
                if let Some(to) = to.filter(|to| *to != file && linked.insert(*to)) {
                    self.link(file, to, "links_to", Some(file), query);
                }
            }
        }
        Ok(())
    }

    fn load_entities(
        &mut self,
        conn: &Connection,
        query: &KnowledgeGraphQuery,
        needle: &str,
        terms: &[&str],
        mixed: bool,
    ) -> Result<(), CoreError> {
        let (conditions, params) = scope(conn, query)?;
        let scoped = conditions != "1";
        let join = if scoped { "JOIN" } else { "LEFT JOIN" };
        let manual = if scoped {
            ""
        } else {
            "OR EXISTS (SELECT 1 FROM entity_links l WHERE l.evidence_doc_id IS NULL AND (l.source_entity_id=e.id OR l.target_entity_id=e.id))"
        };
        // Keep scope predicates outside the manual branch. A path filter never
        // authorizes a manual edge or a description from another document.
        let description = if needle.is_empty() {
            "''"
        } else if scoped {
            "COALESCE(NULLIF(edl.scoped_description,''),edl.context_snippet,'')"
        } else {
            "e.description"
        };
        let sql = format!("{ENTITY_DOCUMENT_LINKS_CTE}
            SELECT e.id,e.name,e.entity_type,d.id,edl.entity_subtype,edl.scoped_aliases_json,{description},edl.is_legacy
            FROM entities e
            {join} entity_document_links edl ON e.id=edl.entity_id
            {join} documents d ON d.id=edl.document_id
            WHERE (d.id IS NOT NULL {manual}) AND {conditions}
            ORDER BY e.id,d.id");
        let mut stmt = conn.prepare(&sql)?;
        let mut rows = stmt.query(rusqlite::params_from_iter(params.iter()))?;
        let mut members: HashMap<String, usize> = HashMap::new();
        while let Some(row) = rows.next()? {
            let id: String = row.get(0)?;
            let name: String = row.get(1)?;
            let kind: String = row.get(2)?;
            let local: Vec<String> = if scoped {
                row.get::<_, Option<String>>(5)?
                    .and_then(|v| serde_json::from_str(&v).ok())
                    .unwrap_or_default()
            } else {
                Vec::new()
            };
            let label = local.first().cloned().unwrap_or(name);
            let entity = self.seed(id, label, kind, true);
            let seed = &mut self.nodes[entity];
            if !needle.is_empty() {
                for value in local {
                    let name = value.to_lowercase();
                    seed.matched |= name.contains(needle);
                    seed.matched_terms |= term_hits(&name, terms);
                    seed.names.push(name);
                }
                if let Some(description) = row.get::<_, Option<String>>(6)? {
                    let lower = description.to_lowercase();
                    seed.matched |= lower.contains(needle);
                    seed.matched_terms |= term_hits(&lower, terms);
                }
            }
            if let Some(subtype) = row.get::<_, Option<String>>(4)?.filter(|s| !s.is_empty()) {
                seed.subtypes.insert(subtype);
            }
            if let Some(doc) = row.get::<_, Option<String>>(3)? {
                let file = if mixed {
                    let Some(file) = self.ids.get(&format!("document-{doc}")) else {
                        continue;
                    };
                    *file
                } else {
                    let next = members.len();
                    *members.entry(doc).or_insert(next)
                };
                if row.get::<_, bool>(7)? {
                    seed.legacy_document = Some(file);
                }
                seed.documents.push(file);
                self.members.entry(file).or_default().push(entity);
                if mixed {
                    self.link(file, entity, "mentions", Some(file), query);
                }
            }
        }
        if !scoped && !needle.is_empty() {
            let mut stmt = conn.prepare("SELECT entity_id,alias FROM entity_aliases")?;
            let mut rows = stmt.query([])?;
            while let Some(row) = rows.next()? {
                if let Some(id) = self.ids.get(&row.get::<_, String>(0)?) {
                    let alias = row.get::<_, String>(1)?.to_lowercase();
                    self.nodes[*id].matched |= alias.contains(needle);
                    self.nodes[*id].matched_terms |= term_hits(&alias, terms);
                    self.nodes[*id].names.push(alias);
                }
            }
        }
        let manual_edges = if scoped {
            ""
        } else {
            "UNION ALL SELECT source_entity_id,target_entity_id,relation_type,strength FROM entity_links WHERE evidence_doc_id IS NULL"
        };
        let sql = format!(
            "SELECT source_entity_id,target_entity_id,relation_type,MAX(strength) FROM (
            SELECT ls.source_entity_id,ls.target_entity_id,ls.relation_type,ls.strength
            FROM entity_link_support ls
            JOIN entity_links l USING(source_entity_id,target_entity_id,relation_type)
            JOIN documents d ON d.id=ls.document_id AND d.index_revision=ls.revision
            WHERE {conditions} {manual_edges}
        ) GROUP BY 1,2,3 ORDER BY 4 DESC,1,2,3"
        );
        let mut stmt = conn.prepare(&sql)?;
        let mut rows = stmt.query(rusqlite::params_from_iter(params.iter()))?;
        while let Some(row) = rows.next()? {
            let (Some(&from), Some(&to)) = (
                self.ids.get(&row.get::<_, String>(0)?),
                self.ids.get(&row.get::<_, String>(1)?),
            ) else {
                continue;
            };
            self.explicit.insert((from.min(to), from.max(to)));
            let kind: String = row.get(2)?;
            self.relations.insert(kind.clone());
            if row.get::<_, f64>(3)? >= query.min_strength.unwrap_or_default() {
                self.link(from, to, &kind, None, query);
            }
        }
        if self.members.values().any(|entities| entities.len() > 1) {
            self.relations.insert("co_occurs".into());
        }
        Ok(())
    }

    fn neighbors(&self, id: usize, query: &KnowledgeGraphQuery) -> Vec<usize> {
        let mut ids = self.adjacent[id].clone();
        if self.nodes[id].semantic && relation_filter_allows_cooccurrence(&query.relation_types) {
            let mut counts = HashMap::<usize, usize>::new();
            for doc in &self.nodes[id].documents {
                for &other in &self.members[doc] {
                    if other != id && !self.explicit.contains(&(id.min(other), id.max(other))) {
                        *counts.entry(other).or_default() += 1;
                    }
                }
            }
            ids.extend(counts.into_iter().filter_map(|(other, n)| {
                ((0.35 + n as f64 * 0.15).min(1.0) >= query.min_strength.unwrap_or_default())
                    .then_some(other)
            }));
        }
        ids.sort_unstable();
        ids.dedup();
        ids
    }

    fn select(
        &self,
        query: &KnowledgeGraphQuery,
        options: &GraphExploreOptions,
        needle: &str,
    ) -> (Vec<usize>, Vec<usize>, usize) {
        let focus = options
            .focus_id
            .as_ref()
            .and_then(|id| self.ids.get(id))
            .copied();
        let mut candidates: Vec<usize> = if let Some(id) = focus {
            self.neighbors(id, query)
        } else if options.focus_id.is_some() {
            Vec::new()
        } else {
            (0..self.nodes.len()).collect()
        };
        candidates.retain(|&i| {
            let node = &self.nodes[i];
            (query.entity_types.is_empty() || query.entity_types.contains(&node.kind))
                && (options.subtypes.is_empty()
                    || options.subtypes.iter().any(|t| node.subtypes.contains(t)))
                && (needle.is_empty()
                    || node.matched
                    || node.matched_terms != 0
                    || node.label.to_lowercase().contains(needle)
                    || node.kind.to_lowercase().contains(needle)
                    || node
                        .subtypes
                        .iter()
                        .any(|v| v.to_lowercase().contains(needle)))
                && (focus.is_some()
                    || query.relation_types.is_empty()
                    || node.degree > 0
                    || (node.semantic
                        && relation_filter_allows_cooccurrence(&query.relation_types)
                        && !self.neighbors(i, query).is_empty()))
        });
        let rank = |&i: &usize| {
            let node = &self.nodes[i];
            let quality = if needle.is_empty() {
                0
            } else {
                let label = node.label.to_lowercase();
                if label == needle {
                    0
                } else if label.starts_with(needle) {
                    1
                } else if label.contains(needle) {
                    2
                } else {
                    3
                }
            };
            (
                quality,
                std::cmp::Reverse(node.matched_terms.count_ones()),
                std::cmp::Reverse(node.degree),
                std::cmp::Reverse(node.documents.len()),
                i,
            )
        };
        candidates.sort_by_cached_key(rank);
        // Interleave types on the overview. Thousands of source/file edges
        // must not hide named entities, rare node classes or isolated files.
        if focus.is_none() && needle.is_empty() && query.entity_types.is_empty() {
            let mut groups = BTreeMap::<&str, VecDeque<usize>>::new();
            for id in candidates.drain(..) {
                groups
                    .entry(&self.nodes[id].kind)
                    .or_default()
                    .push_back(id);
            }
            while !groups.is_empty() {
                groups.retain(|_, bucket| {
                    if let Some(id) = bucket.pop_front() {
                        candidates.push(id);
                    }
                    !bucket.is_empty()
                });
            }
        }
        let count = candidates.len();
        let limit = query.limit.clamp(1, 250);
        let matched: Vec<_> = candidates
            .into_iter()
            .skip(options.offset)
            .take(limit)
            .collect();
        let mut display = matched.clone();
        if let Some(id) = focus {
            if !display.contains(&id) {
                display.insert(0, id);
            }
        } else {
            let matched_set: HashSet<_> = matched.iter().copied().collect();
            let mut context = HashMap::<usize, usize>::new();
            for edge in &self.links {
                if matched_set.contains(&edge.from) && !matched_set.contains(&edge.to) {
                    *context.entry(edge.to).or_default() += 1;
                }
                if matched_set.contains(&edge.to) && !matched_set.contains(&edge.from) {
                    *context.entry(edge.from).or_default() += 1;
                }
            }
            if !needle.is_empty()
                || !query.relation_types.is_empty()
                || !options.subtypes.is_empty()
                || !query.entity_types.is_empty()
            {
                for &id in &matched {
                    if !self.nodes[id].semantic {
                        continue;
                    }
                    for neighbor in self.neighbors(id, query) {
                        if !matched_set.contains(&neighbor) {
                            context.entry(neighbor).or_insert(1);
                        }
                    }
                }
            }
            let mut context: Vec<_> = context.into_iter().collect();
            context.sort_by_key(|(id, n)| {
                (
                    std::cmp::Reverse(*n),
                    std::cmp::Reverse(self.nodes[*id].degree),
                    *id,
                )
            });
            display.extend(
                context
                    .into_iter()
                    .take(limit.clamp(12, 80))
                    .map(|(id, _)| id),
            );
        }
        (matched, display, count)
    }

    fn hydrate(
        &self,
        conn: &Connection,
        mut query: KnowledgeGraphQuery,
        display: &[usize],
    ) -> Result<(Vec<ExplorerNode>, Vec<KnowledgeGraphEdge>), CoreError> {
        let selected: HashSet<_> = display.iter().copied().collect();
        let entity_ids: Vec<_> = display
            .iter()
            .filter(|&&id| self.nodes[id].semantic)
            .map(|&id| self.nodes[id].id.clone())
            .collect();
        // Type/subtype filters apply to seeds. Context nodes on the opposite
        // end of a matching edge can have a different type.
        query.entity_types.clear();
        let mut entities = HashMap::new();
        let mut edges = Vec::new();
        if !entity_ids.is_empty() {
            let graph = load_selected_graph(conn, query, Some(&entity_ids))?;
            entities.extend(graph.nodes.into_iter().map(|node| (node.id.clone(), node)));
            edges = graph.edges;
        }
        for link in &self.links {
            let Some(file) = link
                .evidence
                .filter(|_| selected.contains(&link.from) && selected.contains(&link.to))
            else {
                continue;
            };
            let doc = &self.files[&file];
            let source = self.nodes[link.from].id.clone();
            let target = self.nodes[link.to].id.clone();
            edges.push(KnowledgeGraphEdge {
                id: format!("index:{}:{source}:{target}", link.kind),
                source,
                target,
                relation_type: link.kind.clone(),
                strength: 1.0,
                confidence: None,
                evidence_doc_id: Some(doc.document_id.clone()),
                evidence_title: Some(doc.title.clone()),
                evidence_path: Some(doc.path.clone()),
                evidence_snippet: None,
                evidence_count: 1,
                evidence_titles: vec![doc.title.clone()],
                evidence_source: if self.nodes[link.to].legacy_document == Some(file) {
                    "legacy_mention"
                } else {
                    "index"
                }
                .into(),
            });
        }
        let mut degrees = HashMap::<&str, i64>::new();
        for edge in &edges {
            *degrees.entry(&edge.source).or_default() += 1;
            if edge.source != edge.target {
                *degrees.entry(&edge.target).or_default() += 1;
            }
        }
        let mut nodes = Vec::with_capacity(display.len());
        for &index in display {
            let seed = &self.nodes[index];
            let mut node = if seed.semantic {
                let Some(node) = entities.remove(&seed.id) else {
                    continue;
                };
                node
            } else {
                let documents: Vec<_> = seed
                    .documents
                    .iter()
                    .filter_map(|id| self.files.get(id))
                    .take(5)
                    .cloned()
                    .collect();
                KnowledgeGraphNode {
                    id: seed.id.clone(),
                    label: seed.label.clone(),
                    aliases: Vec::new(),
                    entity_type: seed.kind.clone(),
                    subtypes: seed.subtypes.iter().cloned().collect(),
                    description: String::new(),
                    mention_count: seed.documents.len() as i64,
                    document_count: seed.documents.len() as i64,
                    link_count: 0,
                    first_seen_doc: documents.first().map(|doc| doc.document_id.clone()),
                    documents,
                }
            };
            node.link_count = degrees.get(node.id.as_str()).copied().unwrap_or_default();
            nodes.push(ExplorerNode {
                node,
                legacy: seed.legacy_document.is_some() && seed.documents.len() == 1,
                subtype: seed.subtypes.first().cloned(),
            });
        }
        let actual: HashSet<_> = nodes.iter().map(|n| n.node.id.as_str()).collect();
        edges.retain(|e| actual.contains(e.source.as_str()) && actual.contains(e.target.as_str()));
        Ok((nodes, edges))
    }
}

impl Catalog {
    fn lookup(&self, name: &str, allowed: &impl Fn(usize) -> bool) -> Option<usize> {
        let needle = name.trim().to_lowercase();
        self.nodes
            .iter()
            .enumerate()
            .filter(|(i, _)| allowed(*i))
            .filter_map(|(id, node)| {
                let label = node.label.to_lowercase();
                let rank = if label == needle {
                    0
                } else if node.names.contains(&needle) {
                    1
                } else if label.contains(&needle) || node.names.iter().any(|v| v.contains(&needle))
                {
                    2
                } else {
                    return None;
                };
                Some((rank, std::cmp::Reverse(node.degree), id))
            })
            .min()
            .map(|(_, _, id)| id)
    }

    fn route(
        &self,
        start: usize,
        end: usize,
        query: &KnowledgeGraphQuery,
        allowed: &impl Fn(usize) -> bool,
        include_shared: bool,
    ) -> Option<Vec<usize>> {
        let mut previous = HashMap::from([(start, start)]);
        let mut queue = VecDeque::from([start]);
        while let Some(current) = queue.pop_front() {
            if current == end {
                let mut path = vec![end];
                let mut step = end;
                while step != start {
                    step = previous[&step];
                    path.push(step);
                }
                path.reverse();
                return Some(path);
            }
            let neighbors = if include_shared {
                self.neighbors(current, query)
            } else {
                self.adjacent[current].clone()
            };
            for neighbor in neighbors {
                if !allowed(neighbor) {
                    continue;
                }
                if let std::collections::hash_map::Entry::Vacant(entry) = previous.entry(neighbor) {
                    entry.insert(current);
                    if neighbor == end {
                        queue.clear();
                        queue.push_back(end);
                        break;
                    }
                    queue.push_back(neighbor);
                }
            }
        }
        None
    }
}

impl Database {
    /// Search, neighborhood and shortest-path tools share the explorer's
    /// scope. Traverse IDs first so rare nodes beyond the overview are reachable.
    pub(crate) fn graph_for_lookup(
        &self,
        query: KnowledgeGraphQuery,
        term: &str,
        related: bool,
        target: Option<&str>,
        subtypes: &[String],
    ) -> Result<KnowledgeGraph, CoreError> {
        let conn = self.conn();
        let tx = conn.unchecked_transaction()?;
        let mut catalog = Catalog::default();
        let needle = term.trim().to_lowercase();
        let search = !related && target.is_none();
        let terms = if search {
            search_terms(&needle)
        } else {
            Vec::new()
        };
        catalog.load_entities(&tx, &query, &needle, &terms, false)?;
        if !terms.is_empty() {
            for seed in &mut catalog.nodes {
                seed.matched_terms |= term_hits(&seed.label.to_lowercase(), &terms)
                    | term_hits(&seed.kind.to_lowercase(), &terms);
                for subtype in &seed.subtypes {
                    seed.matched_terms |= term_hits(&subtype.to_lowercase(), &terms);
                }
            }
        }
        let allowed = |id: usize| {
            (query.entity_types.is_empty() || query.entity_types.contains(&catalog.nodes[id].kind))
                && (subtypes.is_empty()
                    || subtypes
                        .iter()
                        .any(|subtype| catalog.nodes[id].subtypes.contains(subtype)))
        };
        let mut ids = Vec::new();
        if search {
            let options = GraphExploreOptions {
                query: needle.clone(),
                subtypes: subtypes.to_vec(),
                layer: "entities".into(),
                ..Default::default()
            };
            let (selected, _, _) = catalog.select(&query, &options, &needle);
            ids = selected;
        } else if let Some(start) = catalog.lookup(term, &allowed) {
            if let Some(target) = target {
                if let Some(end) = catalog.lookup(target, &allowed) {
                    ids = catalog
                        .route(start, end, &query, &allowed, false)
                        .or_else(|| catalog.route(start, end, &query, &allowed, true))
                        .unwrap_or_default();
                }
            } else {
                ids.push(start);
                let mut neighbors = catalog.neighbors(start, &query);
                neighbors.retain(|&id| id != start && allowed(id));
                neighbors.sort_by_key(|&id| {
                    (
                        !catalog.explicit.contains(&(id.min(start), id.max(start))),
                        std::cmp::Reverse(catalog.nodes[id].degree),
                        id,
                    )
                });
                ids.extend(neighbors.into_iter().take(query.limit.saturating_sub(1)));
            }
        }
        if ids.len() > query.limit {
            return Err(CoreError::InvalidInput(format!("This path contains {} nodes. Raise the requested limit or explore a shorter segment with related.",ids.len())));
        }
        let selected: Vec<_> = ids
            .into_iter()
            .map(|id| catalog.nodes[id].id.clone())
            .collect();
        let mut graph = load_selected_graph(&tx, query, Some(&selected))?;
        let order: HashMap<_, _> = selected.iter().enumerate().map(|(i, id)| (id, i)).collect();
        graph
            .nodes
            .sort_by_key(|node| order.get(&node.id).copied().unwrap_or(usize::MAX));
        tx.commit()?;
        Ok(graph)
    }

    pub fn explore_knowledge_graph(
        &self,
        query: KnowledgeGraphQuery,
        options: GraphExploreOptions,
    ) -> Result<GraphPage, CoreError> {
        let conn = self.conn();
        let tx = conn.unchecked_transaction()?;
        let mut catalog = Catalog::default();
        let needle = options.query.trim().to_lowercase();
        if options.layer != "entities" {
            catalog.load_files(&tx, &query, &needle)?;
        }
        if options.layer != "documents" {
            catalog.load_entities(&tx, &query, &needle, &[], options.layer != "entities")?;
        }
        let mut type_counts = BTreeMap::new();
        let mut subtype_counts = BTreeMap::<String, BTreeMap<String, usize>>::new();
        for node in &catalog.nodes {
            *type_counts.entry(node.kind.clone()).or_default() += 1;
            for subtype in &node.subtypes {
                *subtype_counts
                    .entry(node.kind.clone())
                    .or_default()
                    .entry(subtype.clone())
                    .or_default() += 1;
            }
        }
        let (matched, display, matched_nodes) = catalog.select(&query, &options, &needle);
        let scope_label = graph_scope_label(
            &normalize_graph_source_ids(&query),
            query.path_prefix.as_deref(),
        );
        let (nodes, edges) = catalog.hydrate(&tx, query, &display)?;
        tx.commit()?;
        Ok(GraphPage {
            total_nodes: catalog.nodes.len(),
            total_edges: edges.len(),
            nodes,
            edges,
            scope_label,
            matched_nodes,
            has_more: options.offset.saturating_add(matched.len()) < matched_nodes,
            matched_node_ids: matched
                .iter()
                .map(|&index| catalog.nodes[index].id.clone())
                .collect(),
            type_counts,
            subtype_counts,
            relation_types: catalog.relations.into_iter().collect(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_search_and_neighbors_include_rare_types_and_only_current_links() {
        let db = Database::open_memory().unwrap();
        db.conn().execute_batch(r#"
            INSERT INTO sources(id,kind,root_path) VALUES ('s','local_folder','/notes'),('b','local_folder','/excluded');
            INSERT INTO documents(id,source_id,path,title,mime_type,modified_at,content_hash,metadata) VALUES
              ('a','s','/notes/index.md','Index','text/markdown','2026','x','{"tags":"blue, green","nexaInternalLinksVersion":"1","nexa_internal_links":"[\"Weekly%20plan.md\",\"../excluded/private.md\"]"}'),
              ('z','s','/notes/Weekly plan.md','Weekly plan','text/markdown','2026','y','{}'),
              ('p','b','/excluded/private.md','Secret','text/markdown','2026','z','{}');
            WITH RECURSIVE ids(i) AS (SELECT 1 UNION ALL SELECT i+1 FROM ids WHERE i<300)
            INSERT INTO entities(id,name,entity_type) SELECT printf('e%03d',i),'Node '||i,'technology' FROM ids;
            INSERT INTO document_entities(document_id,entity_id,entity_subtype,scoped_aliases_json)
                SELECT 'a',id,CASE WHEN id='e300' THEN 'protocol' ELSE 'service' END,
                    CASE WHEN id='e300' THEN '["Rare","别名"]' ELSE '[]' END FROM entities;
            INSERT INTO document_entities(document_id,entity_id,entity_subtype,scoped_aliases_json)
                VALUES ('p','e300','secret_kind','["Secret"]');
            UPDATE document_entities SET scoped_description='Authentication using PKCE',
                scoped_aliases_json='["OAuth","别名"]' WHERE entity_id='e300' AND document_id='a';
            UPDATE document_entities SET scoped_description='OAuth client' WHERE entity_id='e001';
        "#).unwrap();
        let query = KnowledgeGraphQuery {
            source_id: Some("s".into()),
            limit: 10,
            ..Default::default()
        };
        let page = |options| db.explore_knowledge_graph(query.clone(), options).unwrap();
        let first = page(GraphExploreOptions::default());
        assert_eq!(first.total_nodes, 305);
        assert_eq!(first.subtype_counts["technology"]["protocol"], 1);
        assert_eq!(first.subtype_counts["technology"].len(), 2);
        assert!(first.has_more);
        let second = page(GraphExploreOptions {
            offset: 10,
            ..Default::default()
        });
        assert!(first
            .matched_node_ids
            .iter()
            .all(|id| !second.matched_node_ids.contains(id)));
        let rare = page(GraphExploreOptions {
            query: "别名".into(),
            subtypes: vec!["protocol".into()],
            ..Default::default()
        });
        assert_eq!(rare.matched_node_ids, ["e300"]);
        let result = db
            .graph_for_lookup(query.clone(), "别名", false, None, &["protocol".into()])
            .unwrap();
        assert_eq!(result.nodes[0].id, "e300");
        let result = db
            .graph_for_lookup(query.clone(), "OAuth PKCE", false, None, &[])
            .unwrap();
        assert_eq!(
            result
                .nodes
                .iter()
                .map(|n| n.id.as_str())
                .collect::<Vec<_>>(),
            ["e300", "e001"]
        );
        let scoped = db
            .graph_for_lookup(
                query.clone(),
                "secret PKCE",
                false,
                None,
                &["service".into()],
            )
            .unwrap();
        assert!(scoped.nodes.is_empty());
        assert!(rare.nodes.len() <= 23);
        assert!(rare.edges.iter().any(|e| e.relation_type == "mentions"));
        let focus = page(GraphExploreOptions {
            focus_id: Some("document-a".into()),
            layer: "documents".into(),
            ..Default::default()
        });
        assert_eq!(focus.matched_nodes, 4);
        assert!(focus
            .edges
            .iter()
            .any(|e| e.relation_type == "links_to" && e.target == "document-z"));
        assert!(page(GraphExploreOptions {
            query: "Secret".into(),
            ..Default::default()
        })
        .nodes
        .is_empty());
    }
}
