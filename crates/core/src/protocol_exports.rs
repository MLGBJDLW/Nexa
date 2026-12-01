//! Protocol exits for exposing selected Nexa capabilities to other agents.
//!
//! Protocol exits are not plugins. They are host-owned interfaces that let
//! external agents call bounded Nexa capabilities under source scope and
//! approval policy.

use crate::{
    db::Database,
    error::CoreError,
    llm::ToolDefinition,
    models::Source,
    tools::{
        document_info_tool::GetDocumentInfoTool, list_sources_tool::ListSourcesTool,
        search_tool::SearchTool, summarize_tool::RetrieveEvidenceTool, Tool, ToolExecutionContext,
        ToolResult,
    },
};
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

/// Held by the host for the lifetime of one approved, read-only MCP connection.
pub struct KnowledgeExport {
    db: Database,
    source_ids: Vec<String>,
    roots: Arc<Vec<(String, String)>>,
    cancellation: CancellationToken,
}

impl KnowledgeExport {
    pub fn scoped(db: &Database, requested: &[String]) -> Result<(Self, Vec<Source>), CoreError> {
        if requested.is_empty() {
            return Err(CoreError::InvalidInput(
                "Select at least one source to share.".into(),
            ));
        }
        let mut source_ids = requested
            .iter()
            .map(|id| parse_source_id(id).map(|uuid| uuid.to_string()))
            .collect::<Result<Vec<_>, _>>()?;
        source_ids.sort();
        source_ids.dedup();
        let db = db.read_only_lane()?;
        let sources = source_ids
            .iter()
            .map(|id| db.get_source(id))
            .collect::<Result<Vec<_>, _>>()?;
        let roots = Arc::new(
            sources
                .iter()
                .map(|source| (source.id.clone(), source.root_path.clone()))
                .collect(),
        );
        Ok((
            Self {
                db,
                source_ids,
                roots,
                cancellation: CancellationToken::new(),
            },
            sources,
        ))
    }

    pub fn definitions(&self) -> Vec<ToolDefinition> {
        NEXA_MCP_SERVER_EXPORT
            .exported_capabilities
            .iter()
            .filter_map(|name| export_tool(name))
            .map(|tool| {
                let mut parameters = tool.parameters_schema();
                parameters["additionalProperties"] = false.into();
                ToolDefinition {
                    name: tool.name().into(),
                    description: tool.description().into(),
                    parameters,
                }
            })
            .collect()
    }

    pub fn cancellation(&self) -> CancellationToken {
        self.cancellation.clone()
    }

    async fn check_roots(&self) -> Result<(), CoreError> {
        let db = self.db.clone();
        let roots = self.roots.clone();
        let current = tokio::task::spawn_blocking(move || -> Result<bool, CoreError> {
            let conn = db.conn();
            let mut query = conn.prepare_cached(
                "SELECT EXISTS(SELECT 1 FROM sources WHERE id=?1 AND root_path=?2)",
            )?;
            for (id, path) in roots.iter() {
                if !query.query_row([id, path], |row| row.get::<_, bool>(0))? {
                    return Ok(false);
                }
            }
            Ok(true)
        })
        .await
        .map_err(|e| CoreError::Internal(e.to_string()))??;
        if !current {
            self.cancellation.cancel();
            return Err(CoreError::Cancelled(
                "An approved knowledge source changed. Grant access again.".into(),
            ));
        }
        Ok(())
    }

    pub async fn execute(
        &self,
        call_id: &str,
        name: &str,
        arguments: &str,
    ) -> Result<ToolResult, CoreError> {
        let tool = export_tool(name)
            .ok_or_else(|| CoreError::InvalidInput("Unknown knowledge tool.".into()))?;
        let args: serde_json::Map<String, serde_json::Value> = serde_json::from_str(arguments)?;
        let schema = tool.parameters_schema();
        if args
            .keys()
            .any(|key| schema["properties"].get(key).is_none())
        {
            return Err(CoreError::InvalidInput(
                "Unknown knowledge tool argument.".into(),
            ));
        }
        if let Some(requested) = args.get("source_ids") {
            let ids = requested
                .as_array()
                .filter(|ids| !ids.is_empty())
                .ok_or_else(|| {
                    CoreError::InvalidInput("A source filter must contain valid source IDs.".into())
                })?;
            for id in ids {
                parse_source_id(id.as_str().unwrap_or_default())?;
            }
        }
        let mut ctx = ToolExecutionContext::new(call_id, arguments, &self.db, &self.source_ids);
        ctx.cancel_token = Some(&self.cancellation);
        tokio::select! {
            biased;
            _ = self.cancellation.cancelled() => Err(CoreError::Cancelled("Knowledge export revoked.".into())),
            outcome = async {
                self.check_roots().await?;
                let result = if name == SearchTool.name() {
                    // External readers are authorized for the local index, not the user's
                    // cloud embedding account. Retain the same filters and result formatting.
                    SearchTool.search_indexed(ctx).await?
                } else {
                    tool.execute(ctx).await?
                };
                self.check_roots().await?;
                Ok(result)
            } => outcome,
        }
    }
}

fn parse_source_id(id: &str) -> Result<uuid::Uuid, CoreError> {
    uuid::Uuid::parse_str(id)
        .ok()
        .filter(|uuid| !uuid.is_nil())
        .ok_or_else(|| CoreError::InvalidInput("Invalid knowledge source ID.".into()))
}

fn export_tool(name: &str) -> Option<&'static dyn Tool> {
    Some(match name {
        "search_knowledge_base" => &SearchTool,
        "retrieve_evidence" => &RetrieveEvidenceTool,
        "list_sources" => &ListSourcesTool,
        "get_document_info" => &GetDocumentInfoTool,
        _ => return None,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProtocolExitKind {
    McpServer,
    AcpAgent,
    A2aAgent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ProtocolExitMaturity {
    Design,
    Candidate,
    Stable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProtocolExitDefinition {
    pub id: &'static str,
    pub kind: ProtocolExitKind,
    pub maturity: ProtocolExitMaturity,
    pub label: &'static str,
    pub description: &'static str,
    pub source_scope_required: bool,
    pub approval_required: bool,
    pub exported_capabilities: &'static [&'static str],
}

pub const NEXA_MCP_SERVER_EXPORT: ProtocolExitDefinition = ProtocolExitDefinition {
    id: "nexa-mcp-server",
    kind: ProtocolExitKind::McpServer,
    maturity: ProtocolExitMaturity::Candidate,
    label: "Nexa MCP Server",
    description:
        "Expose selected local knowledge and document capabilities to external agents through MCP.",
    source_scope_required: true,
    approval_required: true,
    exported_capabilities: &[
        "search_knowledge_base",
        "retrieve_evidence",
        "list_sources",
        "get_document_info",
    ],
};

pub const NEXA_ACP_AGENT_EXPORT: ProtocolExitDefinition = ProtocolExitDefinition {
    id: "nexa-acp-agent",
    kind: ProtocolExitKind::AcpAgent,
    maturity: ProtocolExitMaturity::Design,
    label: "Nexa ACP Agent",
    description:
        "Allow IDE or editor hosts to delegate tasks to Nexa after MCP server export stabilizes.",
    source_scope_required: true,
    approval_required: true,
    exported_capabilities: &[],
};

pub const NEXA_A2A_AGENT_EXPORT: ProtocolExitDefinition = ProtocolExitDefinition {
    id: "nexa-a2a-agent",
    kind: ProtocolExitKind::A2aAgent,
    maturity: ProtocolExitMaturity::Design,
    label: "Nexa A2A Agent",
    description: "Allow agent-to-agent task exchange after a stable scoped protocol export exists.",
    source_scope_required: true,
    approval_required: true,
    exported_capabilities: &[],
};

pub const PROTOCOL_EXITS: &[ProtocolExitDefinition] = &[
    NEXA_MCP_SERVER_EXPORT,
    NEXA_ACP_AGENT_EXPORT,
    NEXA_A2A_AGENT_EXPORT,
];

pub fn protocol_exit_by_id(id: &str) -> Option<&'static ProtocolExitDefinition> {
    PROTOCOL_EXITS.iter().find(|exit| exit.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn knowledge_export_reads_only_approved_sources_and_revokes() {
        let temp = tempfile::tempdir().unwrap();
        let db = Database::new(temp.path().join("knowledge.sqlite")).unwrap();
        let mut entries = Vec::new();
        for label in ["public-notes", "private-notes"] {
            let source = uuid::Uuid::new_v4().to_string();
            let doc = uuid::Uuid::new_v4().to_string();
            let chunk = uuid::Uuid::new_v4().to_string();
            let conn = db.conn();
            conn.execute(
                "INSERT INTO sources (id, kind, root_path) VALUES (?1,'local_folder',?2)",
                rusqlite::params![source, label],
            )
            .unwrap();
            conn.execute("INSERT INTO documents (id,source_id,path,title,mime_type,file_size,modified_at,content_hash) VALUES (?1,?2,?3,?3,'text/plain',20,'2026-01-01T00:00:00Z',?3)", rusqlite::params![doc,source,label]).unwrap();
            conn.execute("INSERT INTO chunks (id,document_id,chunk_index,kind,content,start_offset,end_offset,line_start,line_end,content_hash) VALUES (?1,?2,0,'text',?3,0,12,1,1,?3)", rusqlite::params![chunk,doc,label]).unwrap();
            entries.push((source, doc, chunk));
        }
        let (allowed, hidden) = (&entries[0], &entries[1]);
        assert!(KnowledgeExport::scoped(&db, &[]).is_err());
        assert!(KnowledgeExport::scoped(&db, &["*".into()]).is_err());
        assert!(KnowledgeExport::scoped(&db, &[uuid::Uuid::new_v4().to_string()]).is_err());
        let (grant, _) = KnowledgeExport::scoped(&db, std::slice::from_ref(&allowed.0)).unwrap();
        let query_only: bool = grant
            .db
            .conn()
            .query_row("PRAGMA query_only", [], |row| row.get(0))
            .unwrap();
        assert!(query_only);
        assert_eq!(grant.definitions().len(), 4);
        for (name, args) in [
            ("list_sources", serde_json::json!({})),
            (
                "search_knowledge_base",
                serde_json::json!({"query":"notes"}),
            ),
            (
                "retrieve_evidence",
                serde_json::json!({"chunk_ids":[allowed.2,hidden.2]}),
            ),
            (
                "get_document_info",
                serde_json::json!({"document_id":allowed.1}),
            ),
        ] {
            let reply = grant.execute("1", name, &args.to_string()).await.unwrap();
            assert!(
                !reply.is_error && reply.content.contains("public-notes"),
                "{name}: {}",
                reply.content
            );
            assert!(!reply.content.contains("private-notes"));
        }
        let reply = grant
            .execute(
                "2",
                "get_document_info",
                &serde_json::json!({"document_id":hidden.1}).to_string(),
            )
            .await
            .unwrap();
        assert!(!reply.content.contains("private-notes"));
        assert!(!reply.content.contains(&hidden.0));
        let absent = grant
            .execute(
                "2b",
                "get_document_info",
                &serde_json::json!({"document_id":uuid::Uuid::new_v4()}).to_string(),
            )
            .await
            .unwrap();
        assert_eq!(reply.content, absent.content);
        let reply = grant
            .execute(
                "3",
                "search_knowledge_base",
                &serde_json::json!({"query":"notes","source_ids":[hidden.0]}).to_string(),
            )
            .await
            .unwrap();
        assert!(reply.content.contains("None of the requested source_ids"));
        for filter in [
            serde_json::json!([]),
            serde_json::json!(["bad-id"]),
            serde_json::json!([uuid::Uuid::nil()]),
        ] {
            let args = serde_json::json!({"query":"notes","source_ids":filter});
            assert!(grant
                .execute("3b", "search_knowledge_base", &args.to_string())
                .await
                .is_err());
        }
        assert!(grant
            .execute("4", "list_sources", r#"{"source_scope":[]}"#)
            .await
            .is_err());
        assert!(grant.execute("5", "not_an_export", "{}").await.is_err());
        grant.cancellation().cancel();
        assert!(grant.execute("6", "list_sources", "{}").await.is_err());
        let (moved, _) = KnowledgeExport::scoped(&db, std::slice::from_ref(&hidden.0)).unwrap();
        db.conn()
            .execute(
                "UPDATE sources SET root_path='replacement-folder' WHERE id=?1",
                [&hidden.0],
            )
            .unwrap();
        assert!(moved.execute("7", "list_sources", "{}").await.is_err());
        assert!(moved.cancellation().is_cancelled());
    }

    #[test]
    fn mcp_server_export_is_the_first_candidate_and_requires_scope() {
        let export = protocol_exit_by_id("nexa-mcp-server").expect("missing MCP server export");

        assert_eq!(export.kind, ProtocolExitKind::McpServer);
        assert_eq!(export.maturity, ProtocolExitMaturity::Candidate);
        assert!(export.source_scope_required);
        assert!(export.approval_required);
        assert!(export
            .exported_capabilities
            .contains(&"search_knowledge_base"));
        assert!(export.exported_capabilities.contains(&"retrieve_evidence"));
    }

    #[test]
    fn acp_and_a2a_do_not_advance_before_mcp_server_export() {
        let mcp = protocol_exit_by_id("nexa-mcp-server").expect("missing MCP server export");

        for export in PROTOCOL_EXITS
            .iter()
            .filter(|export| export.kind != ProtocolExitKind::McpServer)
        {
            assert!(export.maturity < ProtocolExitMaturity::Stable);
            assert!(export.maturity <= mcp.maturity);
            assert!(export.exported_capabilities.is_empty());
        }
    }
}
