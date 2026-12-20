//! Page a graph by matching nodes, with adjacent context outside the page.
use super::*;
use std::collections::BTreeMap;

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
    pub subtypes: Vec<String>,
}
