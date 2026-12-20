//! ManageSourceTool — add or remove knowledge source directories.

#[cfg(test)]
use crate::db::Database;

use std::sync::{Arc, OnceLock};

use async_trait::async_trait;
use serde::Deserialize;

use crate::error::CoreError;
use crate::sources::{CreateSourceInput, UpdateSourceInput};

use super::{Tool, ToolCategory, ToolDef, ToolResult};

static DEF: OnceLock<ToolDef> = OnceLock::new();
const DEF_JSON: &str = include_str!("../../prompts/tools/manage_source.json");

#[derive(Deserialize)]
struct ManageSourceArgs {
    action: String,
    path: Option<String>,
    source_id: Option<String>,
}

type SourceChanged = dyn Fn(&str, bool) -> String + Send + Sync;

#[derive(Default)]
pub struct ManageSourceTool {
    after_commit: Option<Arc<SourceChanged>>,
}

impl ManageSourceTool {
    /// The desktop owns its watcher and serialized job queue. Standalone
    /// callers without a host perform the initial scan on the blocking worker.
    pub fn with_host(after_commit: impl Fn(&str, bool) -> String + Send + Sync + 'static) -> Self {
        Self {
            after_commit: Some(Arc::new(after_commit)),
        }
    }
}

#[async_trait]
impl Tool for ManageSourceTool {
    fn name(&self) -> &str {
        "manage_source"
    }

    fn description(&self) -> &str {
        &ToolDef::from_json(&DEF, DEF_JSON).description
    }

    fn parameters_schema(&self) -> serde_json::Value {
        ToolDef::from_json(&DEF, DEF_JSON).parameters.clone()
    }

    fn categories(&self) -> &'static [ToolCategory] {
        &[ToolCategory::SourceManagement]
    }

    fn requires_confirmation(&self, args: &serde_json::Value) -> bool {
        matches!(
            args.get("action").and_then(|v| v.as_str()),
            Some("remove" | "update" | "refresh_path")
        )
    }

    fn confirmation_message(&self, args: &serde_json::Value) -> Option<String> {
        if self.requires_confirmation(args) {
            let id = args
                .get("source_id")
                .and_then(|v| v.as_str())
                .unwrap_or("<unknown>");
            if args["action"] == "remove" {
                Some(format!("Remove source: {id}"))
            } else {
                let path = args["path"].as_str().unwrap_or("<missing>");
                Some(format!("Move source {id} to {path}? This removes out-of-scope index entries and keeps the original files."))
            }
        } else {
            None
        }
    }

    async fn execute(
        &self,
        context: crate::tools::ToolExecutionContext<'_>,
    ) -> Result<ToolResult, CoreError> {
        let crate::tools::ToolExecutionContext {
            call_id,
            arguments,
            db,
            source_scope,
            ..
        } = context;
        let args: ManageSourceArgs = serde_json::from_str(arguments).map_err(|e| {
            CoreError::InvalidInput(format!("Invalid manage_source arguments: {e}"))
        })?;

        if let Some(id) = args.source_id.as_deref().filter(|_| args.action != "add") {
            super::ensure_source_in_scope(id, source_scope).map_err(CoreError::InvalidInput)?;
        }
        let after_commit = self.after_commit.clone();
        let db = db.clone();
        let call_id = call_id.to_string();

        tokio::task::spawn_blocking(move || {
            let changed = |id: &str, scan: bool| {
                if let Some(host) = &after_commit { return host(id, scan); }
                if !scan { return String::new(); }
                match crate::ingest::scan_source(&db, id) {
                    Ok(result) => format!("Scanned {} files. Added {}, updated {}, skipped {}, failed {}. {} diagnostics.",
                        result.files_scanned, result.files_added, result.files_updated, result.files_skipped, result.files_failed, result.errors.len()),
                    Err(error) => format!("Registration saved but indexing failed. Retry reindex_document with this source_id. {error}"),
                }
            };
            match args.action.as_str() {
            "add" => {
                let path = args.path.ok_or_else(|| {
                    CoreError::InvalidInput(
                        "'path' is required when action is 'add'".to_string(),
                    )
                })?;

                let input = CreateSourceInput {
                    root_path: path,
                    include_globs: vec![],
                    exclude_globs: vec![],
                    watch_enabled: true,
                };
                let source = db.add_source(input)?;

                Ok(ToolResult {
                    call_id,
                    content: format!(
                        "Source added successfully.\n  ID: {}\n  Path: {}\n  {}",
                        source.id, source.root_path, changed(&source.id, true)
                    ),
                    is_error: false,
                    artifacts: Some(serde_json::json!({
                        "id": source.id,
                        "root_path": source.root_path,
                        "kind": source.kind,
                    })),
                })
            }
            "remove" => {
                let source_id = args.source_id.ok_or_else(|| {
                    CoreError::InvalidInput(
                        "'source_id' is required when action is 'remove'".to_string(),
                    )
                })?;

                // get_source validates existence; delete_source cascades.
                let source = db.get_source(&source_id)?;
                db.delete_source(&source_id)?;

                Ok(ToolResult {
                    call_id,
                    content: format!(
                        "Source removed successfully.\n  ID: {}\n  Path: {}\n{}",
                        source.id, source.root_path, changed(&source.id, false)
                    ),
                    is_error: false,
                    artifacts: None,
                })
            }
            "update" | "refresh_path" => {
                let source_id = args.source_id.ok_or_else(|| {
                    CoreError::InvalidInput(
                        "'source_id' is required when action is 'update'".to_string(),
                    )
                })?;
                let path = args.path.ok_or_else(|| {
                    CoreError::InvalidInput(
                        "'path' is required when action is 'update'".to_string(),
                    )
                })?;

                let previous = db.get_source(&source_id)?;
                let source = db.update_source(
                    &source_id,
                    UpdateSourceInput {
                        root_path: Some(path),
                        include_globs: None,
                        exclude_globs: None,
                        watch_enabled: None,
                    },
                )?;

                Ok(ToolResult {
                    call_id,
                    content: format!(
                        "Source path updated successfully.\n  ID: {}\n  Previous path: {}\n  New path: {}\n  {}",
                        source.id, previous.root_path, source.root_path, changed(&source.id, true)
                    ),
                    is_error: false,
                    artifacts: Some(serde_json::json!({
                        "id": source.id,
                        "previous_root_path": previous.root_path,
                        "root_path": source.root_path,
                        "kind": source.kind,
                    })),
                })
            }
            other => Ok(ToolResult {
                call_id,
                content: format!("Unknown action '{other}'. Use 'add', 'remove', or 'update'."),
                is_error: true,
                artifacts: None,
            }),
            }
        })
        .await
        .map_err(|e| CoreError::Internal(format!("task join failed: {e}")))?
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_db() -> Database {
        Database::open_memory().expect("failed to open in-memory db")
    }

    #[tokio::test]
    async fn test_manage_source_add() {
        let db = test_db();
        let tool = ManageSourceTool::default();
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(
            dir.path().join("notes.md"),
            "Notes from the registered folder.",
        )
        .unwrap();

        let args = serde_json::json!({
            "action": "add",
            "path": dir.path().to_string_lossy()
        });
        let result = tool
            .execute(crate::tools::ToolExecutionContext::new(
                "c1",
                &args.to_string(),
                &db,
                &[],
            ))
            .await
            .expect("execute should succeed");

        assert!(
            !result.is_error,
            "result should not be error: {}",
            result.content
        );
        assert!(result.content.contains("Source added successfully"));
        assert_eq!(db.get_all_chunks().unwrap().len(), 1);
        assert!(result.artifacts.is_some());

        // Verify source is now in the database.
        let sources = db.list_sources().expect("list_sources");
        assert_eq!(sources.len(), 1);
        assert_eq!(
            sources[0].root_path,
            dir.path().to_string_lossy().to_string()
        );
    }

    #[tokio::test]
    async fn test_manage_source_add_duplicate() {
        let db = test_db();
        let tool = ManageSourceTool::default();
        let dir = tempfile::tempdir().expect("tempdir");

        let args = serde_json::json!({
            "action": "add",
            "path": dir.path().to_string_lossy()
        });
        tool.execute(crate::tools::ToolExecutionContext::new(
            "c1",
            &args.to_string(),
            &db,
            &[],
        ))
        .await
        .expect("first add should succeed");

        // Second add should fail (duplicate path).
        let result = tool
            .execute(crate::tools::ToolExecutionContext::new(
                "c2",
                &args.to_string(),
                &db,
                &[],
            ))
            .await;
        assert!(result.is_err(), "duplicate add should error");
    }

    #[tokio::test]
    async fn test_manage_source_remove() {
        let db = test_db();
        let tool = ManageSourceTool::default();
        let dir = tempfile::tempdir().expect("tempdir");

        // Add first.
        let add_args = serde_json::json!({
            "action": "add",
            "path": dir.path().to_string_lossy()
        });
        let add_result = tool
            .execute(crate::tools::ToolExecutionContext::new(
                "c1",
                &add_args.to_string(),
                &db,
                &[],
            ))
            .await
            .expect("add should succeed");

        let source_id = add_result.artifacts.as_ref().unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string();

        // Remove.
        let rm_args = serde_json::json!({
            "action": "remove",
            "source_id": source_id
        });
        let rm_result = tool
            .execute(crate::tools::ToolExecutionContext::new(
                "c2",
                &rm_args.to_string(),
                &db,
                &[],
            ))
            .await
            .expect("remove should succeed");

        assert!(!rm_result.is_error);
        assert!(rm_result.content.contains("Source removed successfully"));

        // Verify empty.
        let sources = db.list_sources().expect("list_sources");
        assert!(sources.is_empty());
    }

    #[tokio::test]
    async fn test_manage_source_update_path() {
        let db = test_db();
        let tool = ManageSourceTool::default();
        let old_dir = tempfile::tempdir().expect("old tempdir");
        let new_dir = tempfile::tempdir().expect("new tempdir");

        let add_args = serde_json::json!({
            "action": "add",
            "path": old_dir.path().to_string_lossy()
        });
        tool.execute(crate::tools::ToolExecutionContext::new(
            "c1",
            &add_args.to_string(),
            &db,
            &[],
        ))
        .await
        .expect("add should succeed");
        let source_id = db.list_sources().expect("list sources")[0].id.clone();

        let update_args = serde_json::json!({
            "action": "update",
            "source_id": source_id,
            "path": new_dir.path().to_string_lossy()
        });
        let result = tool
            .execute(crate::tools::ToolExecutionContext::new(
                "c2",
                &update_args.to_string(),
                &db,
                &[],
            ))
            .await
            .expect("update should succeed");

        assert!(
            !result.is_error,
            "result should not be error: {}",
            result.content
        );
        assert!(result.content.contains("Source path updated successfully"));
        let sources = db.list_sources().expect("list sources");
        assert_eq!(
            sources[0].root_path,
            new_dir.path().to_string_lossy().to_string()
        );
    }

    #[tokio::test]
    async fn test_manage_source_remove_nonexistent() {
        let db = test_db();
        let tool = ManageSourceTool::default();

        let args = serde_json::json!({
            "action": "remove",
            "source_id": "nonexistent-id"
        });
        let result = tool
            .execute(crate::tools::ToolExecutionContext::new(
                "c1",
                &args.to_string(),
                &db,
                &[],
            ))
            .await;
        assert!(result.is_err(), "removing nonexistent source should error");
    }

    #[tokio::test]
    async fn test_manage_source_add_missing_path() {
        let db = test_db();
        let tool = ManageSourceTool::default();

        let args = serde_json::json!({ "action": "add" });
        let result = tool
            .execute(crate::tools::ToolExecutionContext::new(
                "c1",
                &args.to_string(),
                &db,
                &[],
            ))
            .await;
        assert!(result.is_err(), "add without path should error");
    }
}
