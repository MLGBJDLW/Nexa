//! File mutation checkpoints for agent-managed disk writes.
//!
//! Conversation checkpoints archive chat context. File checkpoints snapshot
//! bytes immediately before a tool mutates a user file so the change can be
//! restored later.

use std::io::Read;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::db::Database;
use crate::error::CoreError;

#[derive(Debug, Clone)]
pub struct CreateFileCheckpointInput<'a> {
    pub conversation_id: Option<&'a str>,
    pub tool_call_id: &'a str,
    pub tool_name: &'a str,
    pub operation: &'a str,
    pub path: &'a str,
    pub absolute_path: &'a Path,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileCheckpoint {
    pub id: String,
    pub conversation_id: Option<String>,
    pub tool_call_id: String,
    pub tool_name: String,
    pub operation: String,
    pub path: String,
    pub absolute_path: String,
    pub existed_before: bool,
    pub bytes_before: u64,
    pub hash_before: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileCheckpointRestore {
    pub checkpoint: FileCheckpoint,
    pub action: String,
    pub bytes_written: u64,
}

fn normalize_absolute_path(path: &Path) -> Result<PathBuf, CoreError> {
    if path.is_absolute() {
        return Ok(path.to_path_buf());
    }
    Ok(std::env::current_dir()?.join(path))
}

pub(crate) fn access_mode(metadata: &std::fs::Metadata) -> Option<u32> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        Some(metadata.permissions().mode() & 0o777)
    }
    #[cfg(not(unix))]
    {
        let _ = metadata;
        None
    }
}

fn validate_restore_target_in_sources(db: &Database, target: &Path) -> Result<(), CoreError> {
    let sources = db.list_sources()?;
    if sources.is_empty() {
        return Err(CoreError::InvalidInput(
            "Cannot restore file checkpoint because no source directories are registered."
                .to_string(),
        ));
    }

    let resolved = if target.exists() {
        std::fs::canonicalize(target)?
    } else {
        let parent = target.parent().ok_or_else(|| {
            CoreError::InvalidInput(format!("Invalid checkpoint path: {}", target.display()))
        })?;
        let canonical_parent = std::fs::canonicalize(parent)?;
        let file_name = target.file_name().ok_or_else(|| {
            CoreError::InvalidInput(format!("Invalid checkpoint path: {}", target.display()))
        })?;
        canonical_parent.join(file_name)
    };

    let in_scope = sources.iter().any(|source| {
        std::fs::canonicalize(Path::new(&source.root_path))
            .map(|root| resolved.starts_with(root))
            .unwrap_or(false)
    });
    if !in_scope {
        return Err(CoreError::InvalidInput(format!(
            "Cannot restore '{}': path is no longer inside a registered source directory.",
            target.display()
        )));
    }
    Ok(())
}

fn map_checkpoint_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<FileCheckpoint> {
    Ok(FileCheckpoint {
        id: row.get(0)?,
        conversation_id: row.get(1)?,
        tool_call_id: row.get(2)?,
        tool_name: row.get(3)?,
        operation: row.get(4)?,
        path: row.get(5)?,
        absolute_path: row.get(6)?,
        existed_before: row.get::<_, i64>(7)? != 0,
        bytes_before: row.get::<_, i64>(8)? as u64,
        hash_before: row.get(9)?,
        created_at: row.get(10)?,
    })
}

impl Database {
    pub fn create_file_checkpoint(
        &self,
        input: CreateFileCheckpointInput<'_>,
    ) -> Result<FileCheckpoint, CoreError> {
        let id = Uuid::new_v4().to_string();
        let absolute = normalize_absolute_path(input.absolute_path)?;

        if absolute.exists() && !absolute.is_file() {
            return Err(CoreError::InvalidInput(format!(
                "Cannot checkpoint non-file path: {}",
                absolute.display()
            )));
        }

        let (existed_before, content_before, compressed_before, bytes_before, hash_before, mode) =
            if absolute.exists() {
                let mut file = std::fs::File::open(&absolute)?;
                let mode = access_mode(&file.metadata()?);
                let mut bytes = Vec::new();
                file.read_to_end(&mut bytes)?;
                let hash = blake3::hash(&bytes).to_hex().to_string();
                let size = bytes.len() as u64;
                let frame = crate::snapshot_store::pack_bytes(&bytes)?;
                let original = if frame.is_none() { Some(bytes) } else { None };
                (true, original, frame, size, Some(hash), mode)
            } else {
                (false, None, None, 0, None, None)
            };

        let conn = self.conn();
        conn.execute(
            "INSERT INTO file_checkpoints
             (id, conversation_id, tool_call_id, tool_name, operation, path, absolute_path,
              existed_before, content_before, bytes_before, hash_before, compressed_before,before_mode)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            rusqlite::params![
                &id,
                input.conversation_id,
                input.tool_call_id,
                input.tool_name,
                input.operation,
                input.path,
                absolute.to_string_lossy().to_string(),
                if existed_before { 1_i64 } else { 0_i64 },
                &content_before,
                bytes_before as i64,
                &hash_before,
                &compressed_before,
                mode,
            ],
        )?;
        drop(conn);
        self.get_file_checkpoint(&id)
    }

    pub fn get_file_checkpoint(&self, checkpoint_id: &str) -> Result<FileCheckpoint, CoreError> {
        let conn = self.conn();
        conn.query_row(
            "SELECT id, conversation_id, tool_call_id, tool_name, operation, path, absolute_path,
                    existed_before, bytes_before, hash_before, created_at
             FROM file_checkpoints
             WHERE id = ?1",
            rusqlite::params![checkpoint_id],
            map_checkpoint_row,
        )
        .map_err(|e| match e {
            rusqlite::Error::QueryReturnedNoRows => {
                CoreError::NotFound(format!("File checkpoint {checkpoint_id}"))
            }
            other => CoreError::Database(other),
        })
    }

    pub(crate) fn file_checkpoint_bytes(&self, id: &str) -> Result<Option<Vec<u8>>, CoreError> {
        // Drop the database lock before decoding a potentially large checkpoint.
        let (bytes, frame): (Option<Vec<u8>>, Option<Vec<u8>>) = self.conn().query_row(
            "SELECT content_before, compressed_before FROM file_checkpoints WHERE id=?1",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        match frame {
            Some(frame) => Ok(Some(crate::snapshot_store::unpack_bytes(&frame)?)),
            None => Ok(bytes),
        }
    }

    pub fn list_file_checkpoints(
        &self,
        conversation_id: Option<&str>,
    ) -> Result<Vec<FileCheckpoint>, CoreError> {
        let conn = self.conn();
        let mut results = Vec::new();
        if let Some(conversation_id) = conversation_id {
            let mut stmt = conn.prepare(
                "SELECT id, conversation_id, tool_call_id, tool_name, operation, path, absolute_path,
                        existed_before, bytes_before, hash_before, created_at
                 FROM file_checkpoints
                 WHERE conversation_id = ?1
                 ORDER BY created_at DESC
                 LIMIT 100",
            )?;
            let rows = stmt.query_map(rusqlite::params![conversation_id], map_checkpoint_row)?;
            for row in rows {
                results.push(row?);
            }
        } else {
            let mut stmt = conn.prepare(
                "SELECT id, conversation_id, tool_call_id, tool_name, operation, path, absolute_path,
                        existed_before, bytes_before, hash_before, created_at
                 FROM file_checkpoints
                 ORDER BY created_at DESC
                 LIMIT 100",
            )?;
            let rows = stmt.query_map([], map_checkpoint_row)?;
            for row in rows {
                results.push(row?);
            }
        }
        Ok(results)
    }

    pub fn restore_file_checkpoint(
        &self,
        checkpoint_id: &str,
    ) -> Result<FileCheckpointRestore, CoreError> {
        let checkpoint = self.get_file_checkpoint(checkpoint_id)?;
        let target = PathBuf::from(&checkpoint.absolute_path);
        let _mutation = crate::file_mutation::lock_file_mutation(&target, None)?;
        if checkpoint.tool_name == "ui_file_editor"
            && checkpoint.operation == "manual_save"
            && checkpoint.conversation_id.is_none()
            && checkpoint.tool_call_id.starts_with("ui-file-preview-")
        {
            // A trusted manual save authorizes restoration of that exact
            // canonical file, independently of indexing. A replaced symlink
            // must never redirect its checkpoint to another destination.
            let mut component = Some(target.as_path());
            while let Some(path) = component {
                match std::fs::symlink_metadata(path) {
                    Ok(metadata) if metadata.file_type().is_symlink() => {
                        return Err(CoreError::InvalidInput(
                            "The saved preview path now points to another location.".into(),
                        ));
                    }
                    Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                        return Err(error.into())
                    }
                    _ => {}
                }
                component = path.parent();
            }
            if crate::file_mutation::canonical_file_identity(&target)? != target {
                return Err(CoreError::InvalidInput(
                    "The saved preview path now points to another location.".into(),
                ));
            }
        } else {
            validate_restore_target_in_sources(self, &target)?;
        }
        let (previous_bytes, previous_mode) = if target.exists() {
            let mut f = std::fs::File::open(&target)?;
            let mut bytes = Vec::new();
            f.read_to_end(&mut bytes)?;
            (Some(bytes), access_mode(&f.metadata()?))
        } else {
            (None, None)
        };

        if checkpoint.existed_before {
            let bytes = self.file_checkpoint_bytes(checkpoint_id)?.ok_or_else(|| {
                CoreError::Internal(format!(
                    "File checkpoint {checkpoint_id} is missing its stored bytes."
                ))
            })?;
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(&target, &bytes)?;
            self.record_active_file_change_with_mode(
                &target,
                previous_bytes.as_deref(),
                Some(&bytes),
                previous_mode,
            );
            Ok(FileCheckpointRestore {
                checkpoint,
                action: "restored".to_string(),
                bytes_written: bytes.len() as u64,
            })
        } else {
            if target.exists() {
                if !target.is_file() {
                    return Err(CoreError::InvalidInput(format!(
                        "Cannot remove non-file path during checkpoint restore: {}",
                        target.display()
                    )));
                }
                std::fs::remove_file(&target)?;
            }
            self.record_active_file_change_with_mode(
                &target,
                previous_bytes.as_deref(),
                None,
                previous_mode,
            );
            Ok(FileCheckpointRestore {
                checkpoint,
                action: "deleted_created_file".to_string(),
                bytes_written: 0,
            })
        }
    }

    pub fn delete_file_checkpoint(&self, checkpoint_id: &str) -> Result<(), CoreError> {
        let conn = self.conn();
        conn.execute(
            "DELETE FROM file_checkpoints WHERE id = ?1",
            rusqlite::params![checkpoint_id],
        )?;
        Ok(())
    }
}

pub fn checkpoint_artifact(
    checkpoint: &FileCheckpoint,
    bytes_after: Option<u64>,
) -> serde_json::Value {
    serde_json::json!({
        "kind": "fileCheckpoint",
        "checkpoint": checkpoint,
        "bytesAfter": bytes_after,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sources::CreateSourceInput;

    #[test]
    fn trusted_preview_checkpoint_restores_only_its_saved_unindexed_path() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("manual.txt");
        std::fs::write(&path, b"before").unwrap();
        let canonical = std::fs::canonicalize(&path).unwrap();
        let db = Database::open_memory().unwrap();
        let input = CreateFileCheckpointInput {
            conversation_id: None,
            tool_call_id: "ui-file-preview-test",
            tool_name: "ui_file_editor",
            operation: "manual_save",
            path: "manual.txt",
            absolute_path: &canonical,
        };
        let preview = db.create_file_checkpoint(input.clone()).unwrap();
        let agent = db
            .create_file_checkpoint(CreateFileCheckpointInput {
                tool_name: "edit_file",
                ..input
            })
            .unwrap();
        std::fs::write(&path, b"after").unwrap();
        assert!(db.restore_file_checkpoint(&agent.id).is_err());
        db.restore_file_checkpoint(&preview.id).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"before");
        assert!(db.list_sources().unwrap().is_empty());

        #[cfg(unix)]
        {
            let other = directory.path().join("other.txt");
            std::fs::write(&other, b"unrelated").unwrap();
            std::fs::remove_file(&path).unwrap();
            std::os::unix::fs::symlink(&other, &path).unwrap();
            assert!(db
                .restore_file_checkpoint(&preview.id)
                .unwrap_err()
                .to_string()
                .contains("another location"));
            assert_eq!(std::fs::read(&other).unwrap(), b"unrelated");
            std::fs::remove_file(&other).unwrap();
            assert!(db.restore_file_checkpoint(&preview.id).is_err());
            assert!(
                !other.exists(),
                "a dangling symlink must not create another target"
            );
        }
    }

    fn db_with_source(root: &Path) -> Database {
        let db = Database::open_memory().expect("open memory db");
        db.add_source(CreateSourceInput {
            root_path: root.to_string_lossy().to_string(),
            include_globs: vec![],
            exclude_globs: vec![],
            watch_enabled: false,
        })
        .expect("register source");
        db
    }

    #[test]
    fn restores_previous_bytes_for_existing_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("notes.txt");
        std::fs::write(&file, b"before").unwrap();
        let db = db_with_source(dir.path());

        let checkpoint = db
            .create_file_checkpoint(CreateFileCheckpointInput {
                conversation_id: None,
                tool_call_id: "call-1",
                tool_name: "edit_file",
                operation: "str_replace",
                path: "notes.txt",
                absolute_path: &file,
            })
            .unwrap();

        std::fs::write(&file, b"after").unwrap();
        let restored = db.restore_file_checkpoint(&checkpoint.id).unwrap();

        assert_eq!(restored.action, "restored");
        assert_eq!(std::fs::read(&file).unwrap(), b"before");
        assert_eq!(restored.bytes_written, 6);
    }

    #[test]
    fn compressed_checkpoint_restores_binary_content_and_checks_integrity() {
        let dir = tempfile::tempdir().unwrap();
        let db = db_with_source(dir.path());
        let file = dir.path().join("data.bin");
        let original = [0xff, 0, 0x80, 42].repeat(32_768);
        std::fs::write(&file, &original).unwrap();
        let checkpoint = db
            .create_file_checkpoint(CreateFileCheckpointInput {
                conversation_id: None,
                tool_call_id: "binary",
                tool_name: "edit_file",
                operation: "write",
                path: "data.bin",
                absolute_path: &file,
            })
            .unwrap();
        let compressed: usize = db.conn().query_row(
            "SELECT length(compressed_before) FROM file_checkpoints WHERE id=?1 AND content_before IS NULL",
            [&checkpoint.id], |row| row.get(0)).unwrap();
        assert!(compressed < original.len() / 8);
        assert_eq!(
            db.file_checkpoint_bytes(&checkpoint.id).unwrap().unwrap(),
            original
        );
        std::fs::write(&file, b"edited").unwrap();
        db.restore_file_checkpoint(&checkpoint.id).unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), original);
        db.conn()
            .execute(
                "UPDATE file_checkpoints SET compressed_before=x'00' WHERE id=?1",
                [&checkpoint.id],
            )
            .unwrap();
        std::fs::write(&file, b"keep").unwrap();
        assert!(db.restore_file_checkpoint(&checkpoint.id).is_err());
        assert_eq!(std::fs::read(&file).unwrap(), b"keep");
    }

    #[test]
    fn restoring_created_file_removes_it() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("new.md");
        let db = db_with_source(dir.path());

        let checkpoint = db
            .create_file_checkpoint(CreateFileCheckpointInput {
                conversation_id: None,
                tool_call_id: "call-1",
                tool_name: "create_file",
                operation: "create",
                path: "new.md",
                absolute_path: &file,
            })
            .unwrap();

        std::fs::write(&file, b"created").unwrap();
        let restored = db.restore_file_checkpoint(&checkpoint.id).unwrap();

        assert_eq!(restored.action, "deleted_created_file");
        assert!(!file.exists());
    }
}
