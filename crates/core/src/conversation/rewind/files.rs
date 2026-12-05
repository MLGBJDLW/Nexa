//! Stage verified file versions beside their targets so the database commit
//! and the file replacements can be rolled back together on failure.
use crate::error::CoreError;
use rusqlite::{params, Connection, OptionalExtension};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

pub(super) struct Change {
    pub first: i64,
    pub before: Option<String>,
    pub after: Option<String>,
}

// A branch can end between two writes in a single turn. Resolve the stored
// version by hash, including the next write's before-image, without consulting
// the current workspace or copying the source turn's final version.
fn summary_bytes(
    conn: &Connection,
    source: (&str, &str),
    path: &str,
    hash: Option<&str>,
) -> Result<Option<Vec<u8>>, CoreError> {
    let Some(hash) = hash else { return Ok(None) };
    let limit = crate::turn_file_changes::MAX_CONTENT_BYTES;
    let pair = conn.query_row(
        "SELECT bytes,packed FROM (
           SELECT before_content AS bytes,NULL AS packed FROM turn_file_changes
             WHERE conversation_id=?1 AND turn_id=?2 AND absolute_path=?3 AND before_hash=?4
           UNION ALL SELECT after_content,NULL FROM turn_file_changes
             WHERE conversation_id=?1 AND turn_id=?2 AND absolute_path=?3 AND after_hash=?4
           UNION ALL SELECT coalesce(e.rewind_before,f.content_before),f.compressed_before FROM turn_file_change_events e
             LEFT JOIN file_checkpoints f ON f.id=substr(e.mutation_id,-36) AND f.hash_before=?4 AND f.bytes_before<=?5
             WHERE e.conversation_id=?1 AND e.turn_id=?2 AND e.absolute_path=?3 AND e.before_hash=?4
         ) WHERE bytes IS NOT NULL OR packed IS NOT NULL LIMIT 1",
        params![source.0,source.1,path,hash,limit], |row| Ok((row.get::<_,Option<Vec<u8>>>(0)?,row.get::<_,Option<Vec<u8>>>(1)?)),
    ).optional()?;
    let bytes = match pair {
        Some((Some(bytes), _)) => Some(bytes),
        Some((None, Some(packed))) => crate::snapshot_store::unpack_bytes(&packed).ok(),
        _ => None,
    };
    Ok(bytes.filter(|b| b.len() <= limit && blake3::hash(b).to_hex().as_str() == hash))
}

pub(super) fn rebuild_summaries(
    conn: &Connection,
    source: (&str, &str),
    target: (&str, &str),
) -> Result<(), CoreError> {
    use crate::turn_file_changes::{upsert_change_summary, FileChangeContent};
    let mut stmt = conn.prepare(
        "WITH kept AS (SELECT absolute_path,MIN(id) AS first,MAX(id) AS last,MAX(partial) AS partial,COUNT(*) AS revisions
            FROM turn_file_change_events WHERE conversation_id=?1 AND turn_id=?2 AND absolute_path IS NOT NULL GROUP BY absolute_path)
         SELECT k.absolute_path,coalesce(s.display_path,k.absolute_path),a.before_hash,b.after_hash,k.partial,k.revisions
         FROM kept k JOIN turn_file_change_events a ON a.id=k.first JOIN turn_file_change_events b ON b.id=k.last
         LEFT JOIN turn_file_changes s ON s.conversation_id=?3 AND s.turn_id=?4 AND s.absolute_path=k.absolute_path")?;
    let mut rows = stmt.query(params![target.0, target.1, source.0, source.1])?;
    while let Some(row) = rows.next()? {
        let path: String = row.get(0)?;
        let display: String = row.get(1)?;
        let before: Option<String> = row.get(2)?;
        let after: Option<String> = row.get(3)?;
        let before_bytes = summary_bytes(conn, source, &path, before.as_deref())?;
        let after_bytes = summary_bytes(conn, source, &path, after.as_deref())?;
        upsert_change_summary(
            conn,
            target,
            &path,
            &display,
            &FileChangeContent {
                hash: before.as_deref(),
                bytes: before_bytes.as_deref(),
            },
            &FileChangeContent {
                hash: after.as_deref(),
                bytes: after_bytes.as_deref(),
            },
            row.get(4)?,
        )?;
        conn.execute("UPDATE turn_file_changes SET revision=?4 WHERE conversation_id=?1 AND turn_id=?2 AND absolute_path=?3",
            params![target.0,target.1,path,row.get::<_,i64>(5)?])?;
    }
    Ok(())
}

fn hash(path: &Path) -> Result<Option<String>, CoreError> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
        Ok(meta) if meta.is_file() => {
            let mut hasher = blake3::Hasher::new();
            io::copy(&mut fs::File::open(path)?, &mut hasher)?;
            Ok(Some(hasher.finalize().to_hex().to_string()))
        }
        Ok(_) => Err(CoreError::Conflict(format!(
            "Expected a regular file at {}",
            path.display()
        ))),
    }
}

fn check_scope(path: &Path, roots: &[PathBuf]) -> Result<(), CoreError> {
    let parent = path
        .parent()
        .ok_or_else(|| CoreError::InvalidInput("Invalid file journal path".into()))?;
    let canonical = crate::file_mutation::canonical_file_identity(path)?;
    if !parent.is_dir()
        || canonical != path
        || !roots.iter().any(|root| canonical.starts_with(root))
    {
        return Err(CoreError::Conflict(format!(
            "File is outside the available workspace or its location changed: {}",
            path.display()
        )));
    }
    Ok(())
}

fn before_bytes(
    conn: &Connection,
    change: &Change,
    path: &str,
) -> Result<Option<Vec<u8>>, CoreError> {
    let Some(wanted) = &change.before else {
        return Ok(None);
    };
    let (bytes,compressed): (Option<Vec<u8>>,Option<Vec<u8>>) = conn.query_row(
        "SELECT coalesce(e.rewind_before,f.content_before,
          CASE WHEN t.before_hash=e.before_hash THEN t.before_content END,
          CASE WHEN t.after_hash=e.before_hash THEN t.after_content END),f.compressed_before
         FROM turn_file_change_events e LEFT JOIN file_checkpoints f ON f.id=substr(e.mutation_id,-36) AND f.hash_before=e.before_hash
         LEFT JOIN turn_file_changes t ON t.conversation_id=e.conversation_id AND t.turn_id=e.turn_id AND t.absolute_path=e.absolute_path
         WHERE e.id=?1",params![change.first],|r|Ok((r.get(0)?,r.get(1)?)))?;
    let bytes = match compressed {
        Some(frame) => Some(crate::snapshot_store::unpack_bytes(&frame)?),
        None => bytes,
    };
    if !bytes
        .as_ref()
        .is_some_and(|b| blake3::hash(b).to_hex().as_str() == wanted)
    {
        return Err(CoreError::Conflict(format!(
            "The original file contents are unavailable: {path}"
        )));
    }
    Ok(bytes)
}

pub(super) fn preflight(
    conn: &Connection,
    path: &str,
    change: &Change,
    roots: &[PathBuf],
) -> Result<(), CoreError> {
    let target = Path::new(path);
    check_scope(target, roots)?;
    let actual = hash(target)?;
    if actual != change.before && actual != change.after {
        return Err(CoreError::Conflict(format!(
            "The file has been edited since this step: {path}"
        )));
    }
    if actual != change.before {
        before_bytes(conn, change, path)?;
    }
    Ok(())
}

pub(super) struct Staged {
    path: PathBuf,
    roots: Vec<PathBuf>,
    expected: Option<String>,
    restored: Option<String>,
    replacement: Option<NamedTempFile>,
    backup: Option<NamedTempFile>,
}

pub(super) fn stage(
    conn: &Connection,
    changes: &BTreeMap<String, Change>,
    roots: &[PathBuf],
) -> Result<Vec<Staged>, CoreError> {
    let mut staged = Vec::new();
    for (name, change) in changes {
        let path = Path::new(name);
        check_scope(path, roots)?;
        if hash(path)? == change.before {
            continue;
        }
        let parent = path.parent().expect("checked file parent");
        let mut backup = None;
        if let Some(expected) = &change.after {
            let saved = NamedTempFile::new_in(parent)?;
            fs::copy(path, saved.path())?;
            if hash(saved.path())?.as_ref() != Some(expected) {
                return Err(CoreError::Conflict(format!(
                    "File changed before rewind: {name}"
                )));
            }
            backup = Some(saved);
        }
        let replacement = if let Some(bytes) = before_bytes(conn, change, name)? {
            let mut file = NamedTempFile::new_in(parent)?;
            file.write_all(&bytes)?;
            if let Some(original) = &backup {
                file.as_file()
                    .set_permissions(original.as_file().metadata()?.permissions())?;
            }
            #[cfg(unix)]
            if backup.is_none() {
                use std::os::unix::fs::PermissionsExt;
                let mode: Option<u32> = conn.query_row(
                    "SELECT before_mode FROM turn_file_change_events WHERE id=?1",
                    [change.first],
                    |row| row.get(0),
                )?;
                if let Some(mode) = mode {
                    file.as_file()
                        .set_permissions(fs::Permissions::from_mode(mode & 0o777))?;
                }
            }
            file.as_file().sync_all()?;
            Some(file)
        } else {
            None
        };
        staged.push(Staged {
            path: path.into(),
            roots: roots.to_vec(),
            expected: change.after.clone(),
            restored: change.before.clone(),
            replacement,
            backup,
        });
    }
    Ok(staged)
}

fn replace(path: &Path, file: &mut Option<NamedTempFile>, existed: bool) -> Result<(), CoreError> {
    if let Some(temp) = file.take() {
        let result = if existed {
            temp.persist(path)
        } else {
            temp.persist_noclobber(path)
        };
        if let Err(error) = result {
            *file = Some(error.file);
            return Err(error.error.into());
        }
    } else {
        fs::remove_file(path)?;
    }
    Ok(())
}

pub(super) fn apply(
    staged: &mut [Staged],
    commit: impl FnOnce() -> Result<(), CoreError>,
) -> Result<(), CoreError> {
    let mut written = 0;
    let result = (|| {
        for change in staged.iter_mut() {
            check_scope(&change.path, &change.roots)?;
            if hash(&change.path)? != change.expected {
                return Err(CoreError::Conflict(format!(
                    "File changed before rewind: {}",
                    change.path.display()
                )));
            }
            replace(
                &change.path,
                &mut change.replacement,
                change.expected.is_some(),
            )?;
            written += 1;
        }
        commit()
    })();
    if let Err(error) = result {
        let mut failed = Vec::new();
        for change in staged[..written].iter_mut().rev() {
            let rollback = (|| -> Result<(), CoreError> {
                check_scope(&change.path, &change.roots)?;
                if hash(&change.path)? != change.restored {
                    return Err(CoreError::Conflict("File changed during recovery".into()));
                }
                replace(&change.path, &mut change.backup, change.restored.is_some())
            })();
            if let Err(cause) = rollback {
                let mut detail = format!("{} ({cause})", change.path.display());
                if let Some(backup) = change.backup.take() {
                    match backup.keep() {
                        Ok((_, path)) => {
                            detail.push_str(&format!(", recovery copy: {}", path.display()))
                        }
                        Err(error) => detail.push_str(&format!(
                            ", could not retain recovery copy: {}",
                            error.error
                        )),
                    }
                }
                failed.push(detail);
            }
        }
        if !failed.is_empty() {
            return Err(CoreError::Conflict(format!(
                "{error}. Check these files before retrying: {}",
                failed.join(", ")
            )));
        }
        return Err(error);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn staged_file(root: &Path, name: &str) -> Staged {
        let path = root.join(name);
        fs::write(&path, b"current").unwrap();
        let mut prior = NamedTempFile::new_in(root).unwrap();
        prior.write_all(b"prior").unwrap();
        let backup = NamedTempFile::new_in(root).unwrap();
        fs::copy(&path, backup.path()).unwrap();
        Staged {
            path,
            roots: vec![root.to_owned()],
            expected: Some(blake3::hash(b"current").to_hex().to_string()),
            restored: Some(blake3::hash(b"prior").to_hex().to_string()),
            replacement: Some(prior),
            backup: Some(backup),
        }
    }

    #[test]
    fn a_failed_chat_commit_restores_every_already_written_file() {
        let dir = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(dir.path()).unwrap();
        let mut work = [staged_file(&root, "one"), staged_file(&root, "two")];
        let result = apply(&mut work, || {
            assert_eq!(fs::read(root.join("one"))?, b"prior");
            assert_eq!(fs::read(root.join("two"))?, b"prior");
            Err(CoreError::Conflict("fixture commit failure".into()))
        });
        assert!(result.is_err());
        for file in work {
            assert_eq!(fs::read(file.path).unwrap(), b"current");
        }
    }

    #[test]
    fn concurrent_edits_during_rollback_keep_the_users_bytes_and_report_a_recovery_copy() {
        let dir = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(dir.path()).unwrap();
        let mut work = [staged_file(&root, "one")];
        let path = work[0].path.clone();
        let backup = work[0].backup.as_ref().unwrap().path().to_owned();
        let error = apply(&mut work, || {
            fs::write(&path, b"manual edit")?;
            Err(CoreError::Conflict("fixture commit failure".into()))
        })
        .unwrap_err();
        assert_eq!(fs::read(path).unwrap(), b"manual edit");
        assert_eq!(fs::read(&backup).unwrap(), b"current");
        assert!(error.to_string().contains(&backup.display().to_string()));
    }
}
