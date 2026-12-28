//! Original file bytes are kept outside the user's folder. Publish each verified
//! postimage by rename so an interrupted document save never exposes half a ZIP.
use super::{apply_patch_at, invalid, primary_root, relative, storage, Database, WorkerCandidate};
use crate::error::CoreError;
use crate::portable_workspace::{open_registered_file, open_workspace_root};
use cap_primitives::fs as cap;
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    io::{Read, Write},
    path::Path,
};
use zip::{write::SimpleFileOptions, CompressionMethod, ZipWriter};

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Fingerprint {
    hash: String,
    executable: bool,
}

#[derive(Serialize, Deserialize)]
struct Entry {
    path: String,
    before: Option<Fingerprint>,
    after: Option<Fingerprint>,
}

fn ordinary_file(root: &Path, path: &Path) -> Result<Option<fs::File>, CoreError> {
    match open_registered_file(root, path) {
        Ok(file) if file.metadata()?.is_file() => Ok(Some(file)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Ok(_) => Err(invalid(format!(
            "Document path is not a regular file: {}",
            path.display()
        ))),
        Err(e) => Err(e.into()),
    }
}

fn fingerprint(mut file: fs::File) -> Result<Fingerprint, CoreError> {
    let mut hash = blake3::Hasher::new();
    hash.update_reader(&mut file)?;
    Ok(file_identity(hash, &file.metadata()?.permissions()))
}

fn file_identity(hash: blake3::Hasher, _permissions: &fs::Permissions) -> Fingerprint {
    #[cfg(unix)]
    let executable = {
        use std::os::unix::fs::PermissionsExt;
        _permissions.mode() & 0o111 != 0
    };
    #[cfg(not(unix))]
    let executable = false;
    Fingerprint {
        hash: hash.finalize().to_hex().to_string(),
        executable,
    }
}

fn identity(root: &Path, path: &Path) -> Result<Option<Fingerprint>, CoreError> {
    ordinary_file(root, path)?.map(fingerprint).transpose()
}

fn zip_error(error: zip::result::ZipError) -> CoreError {
    io::Error::other(error).into()
}

fn copy_and_hash(
    input: &mut fs::File,
    mut write: impl FnMut(&[u8]) -> io::Result<()>,
) -> io::Result<blake3::Hasher> {
    let mut buffer = vec![0u8; 64 * 1024];
    let mut hash = blake3::Hasher::new();
    loop {
        let count = input.read(&mut buffer)?;
        if count == 0 {
            return Ok(hash);
        }
        write(&buffer[..count])?;
        hash.update(&buffer[..count]);
    }
}

/// Stream exact bytes into a private mirror before running git apply, including
/// unrelated user edits in the same document that a contextual patch can retain.
fn snapshot(source: &Path, paths: &[String], stage: &Path) -> Result<Vec<Entry>, CoreError> {
    let image = stage.join("result");
    fs::create_dir(&image)?;
    let mut archive = ZipWriter::new(fs::File::create_new(stage.join("originals.zip"))?);
    let mut entries = Vec::new();
    for name in paths {
        let path = relative(name)?;
        let mut before = None;
        if let Some(mut input) = ordinary_file(source, path)? {
            let copy = image.join(path);
            fs::create_dir_all(copy.parent().unwrap())?;
            let mut out = fs::File::create_new(&copy)?;
            let permissions = input.metadata()?.permissions();
            let options = SimpleFileOptions::default()
                .compression_method(CompressionMethod::Stored)
                .large_file(true);
            archive
                .start_file_from_path(Path::new("files").join(path), options)
                .map_err(zip_error)?;
            let hash = copy_and_hash(&mut input, |chunk| {
                out.write_all(chunk)?;
                archive.write_all(chunk)
            })?;
            before = Some(file_identity(hash, &permissions));
            out.set_permissions(permissions)?;
        }
        entries.push(Entry {
            path: name.clone(),
            before,
            after: None,
        });
    }
    archive
        .start_file("manifest.json", SimpleFileOptions::default())
        .map_err(zip_error)?;
    let originals: Vec<_> = entries
        .iter()
        .map(|entry| serde_json::json!({"path":entry.path,"original":entry.before}))
        .collect();
    serde_json::to_writer(&mut archive, &originals)?;
    archive.finish().map_err(zip_error)?.sync_all()?;
    Ok(entries)
}

pub(super) async fn prepare(
    directory: &Path,
    meta: &Path,
    record: &WorkerCandidate,
) -> Result<(), CoreError> {
    let destination = directory.join("promotion");
    // A ready receipt means no source write started. Rebuild an orphaned
    // preparation against the current files if the host exited in this gap.
    if destination.is_dir() {
        tokio::fs::remove_dir_all(&destination).await?;
    }
    let stage = tempfile::Builder::new()
        .prefix(".preparing-promotion-")
        .tempdir_in(directory)?;
    let source = record.source.clone();
    let paths = record
        .affected_paths
        .clone()
        .ok_or_else(|| invalid("The candidate has no document list"))?;
    let (stage, mut entries) = tokio::task::spawn_blocking(move || {
        snapshot(&source, &paths, stage.path()).map(|entries| (stage, entries))
    })
    .await
    .map_err(|e| invalid(e.to_string()))??;
    let image = stage.path().join("result");
    apply_patch_at(meta, &image, &directory.join("candidate.patch"), &[]).await?;
    tokio::task::spawn_blocking(move || -> Result<(), CoreError> {
        for entry in &mut entries {
            entry.after = identity(&image, relative(&entry.path)?)?;
        }
        let mut journal = fs::File::create_new(stage.path().join("files.json"))?;
        serde_json::to_writer(&mut journal, &entries)?;
        journal.flush()?;
        journal.sync_all()?;
        drop(journal);
        fs::rename(stage.path(), destination).map_err(|error| {
            io::Error::new(
                error.kind(),
                format!("Could not publish the document recovery journal: {error}"),
            )
        })?;
        Ok(())
    })
    .await
    .map_err(|e| invalid(e.to_string()))?
}

fn destination_parent(root: &Path, path: &Path) -> Result<fs::File, CoreError> {
    let mut directory = open_workspace_root(root)?;
    for part in path.parent().unwrap().components() {
        let name = Path::new(part.as_os_str());
        match cap::create_dir(&directory, name, &cap::DirOptions::new()) {
            Err(e) if e.kind() != io::ErrorKind::AlreadyExists => return Err(e.into()),
            _ => {}
        }
        directory = cap::open_dir_nofollow(&directory, name)?;
    }
    Ok(directory)
}

fn current(entry: &Entry, source: &Path, path: &Path) -> Result<bool, CoreError> {
    let observed = identity(source, path)?;
    if observed == entry.after {
        return Ok(true);
    }
    if observed != entry.before {
        return Err(invalid(format!(
            "Document changed since promotion began: {}",
            path.display()
        )));
    }
    Ok(false)
}

fn create_replacement(parent: &fs::File, temp: &Path, _existing: bool) -> io::Result<fs::File> {
    let mut options = cap::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    cap::OpenOptionsExt::mode(&mut options, 0o600);
    #[cfg(windows)]
    if _existing {
        use windows::Win32::{Foundation::GENERIC_WRITE, Storage::FileSystem::WRITE_DAC};
        cap::OpenOptionsExt::access_mode(&mut options, GENERIC_WRITE.0 | WRITE_DAC.0);
    }
    cap::open(parent, temp, &options)
}

fn preserve_permissions(
    file: &fs::File,
    original: Option<&fs::File>,
    image: &fs::File,
) -> Result<(), CoreError> {
    let mut permissions = image.metadata()?.permissions();
    if let Some(original) = original {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let original_mode = original.metadata()?.permissions().mode();
            let execute_bits = if permissions.mode() & 0o111 == 0 {
                0
            } else if original_mode & 0o111 != 0 {
                original_mode & 0o111
            } else {
                (original_mode & 0o444) >> 2
            };
            permissions = fs::Permissions::from_mode((original_mode & 0o666) | execute_bits);
        }
        #[cfg(windows)]
        {
            copy_access_rules(original, file)?;
            permissions = original.metadata()?.permissions();
        }
    }
    file.set_permissions(permissions)?;
    Ok(())
}

#[cfg(windows)]
fn copy_access_rules(source: &fs::File, destination: &fs::File) -> io::Result<()> {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::{
        Foundation::HANDLE,
        Security::{
            GetKernelObjectSecurity, SetKernelObjectSecurity, DACL_SECURITY_INFORMATION,
            PSECURITY_DESCRIPTOR,
        },
    };
    let mut bytes = 0;
    let source = HANDLE(source.as_raw_handle());
    let destination = HANDLE(destination.as_raw_handle());
    // SAFETY: both handles are borrowed. The initial query sizes an aligned
    // self-relative descriptor; it stays alive through the write to this new file.
    unsafe {
        let size =
            GetKernelObjectSecurity(source, DACL_SECURITY_INFORMATION.0, None, 0, &mut bytes);
        if bytes == 0 {
            return size.map_err(io::Error::from);
        }
        let mut storage = vec![0usize; (bytes as usize).div_ceil(size_of::<usize>())];
        let descriptor = PSECURITY_DESCRIPTOR(storage.as_mut_ptr().cast());
        GetKernelObjectSecurity(
            source,
            DACL_SECURITY_INFORMATION.0,
            Some(descriptor),
            bytes,
            &mut bytes,
        )?;
        SetKernelObjectSecurity(destination, DACL_SECURITY_INFORMATION, descriptor)?;
    }
    Ok(())
}

pub(super) fn publish(directory: &Path, source: &Path) -> Result<(), CoreError> {
    let promotion = directory.join("promotion");
    let entries: Vec<Entry> =
        serde_json::from_reader(fs::File::open(promotion.join("files.json"))?)?;
    for entry in &entries {
        current(entry, source, relative(&entry.path)?)?;
    }
    for entry in &entries {
        let path = relative(&entry.path)?;
        if current(entry, source, path)? {
            continue;
        }
        let parent = destination_parent(source, path)?;
        let name = Path::new(path.file_name().unwrap());
        let Some(expected) = &entry.after else {
            if !current(entry, source, path)? {
                cap::remove_file(&parent, name)?;
            }
            continue;
        };
        let original = promotion.join("result");
        let mut input = ordinary_file(&original, path)?
            .ok_or_else(|| invalid("Candidate postimage is missing"))?;
        let temp = format!(".nexa-save-{}", uuid::Uuid::new_v4());
        let temp = Path::new(&temp);
        let original = ordinary_file(source, path)?;
        let mut out = create_replacement(&parent, temp, original.is_some())?;
        let result = (|| -> Result<(), CoreError> {
            preserve_permissions(&out, original.as_ref(), &input)?;
            drop(original);
            let hash = copy_and_hash(&mut input, |chunk| out.write_all(chunk))?;
            if hash.finalize().to_hex().as_str() != expected.hash {
                return Err(invalid(format!(
                    "The saved candidate bytes for {} have changed",
                    path.display()
                )));
            }
            out.sync_all()?;
            drop(out);
            if !current(entry, source, path)? {
                cap::rename(&parent, temp, &parent, name)?;
            }
            Ok(())
        })();
        let _ = cap::remove_file(&parent, temp);
        result?;
    }
    Ok(())
}

pub(super) async fn release_postimages(directory: &Path) {
    if let Err(error) = tokio::fs::remove_dir_all(directory.join("promotion/result")).await {
        if error.kind() != io::ErrorKind::NotFound {
            tracing::warn!(%error, "Could not clear the accepted document staging files");
        }
    }
}

pub fn open_backup(
    db: &Database,
    conversation: &str,
    id: uuid::Uuid,
) -> Result<fs::File, CoreError> {
    let dir = storage(db, conversation)?.join(id.to_string());
    let record: WorkerCandidate =
        serde_json::from_reader(fs::File::open(dir.join("record.json"))?)?;
    let workspace = db
        .conversation_workspace(conversation)?
        .ok_or_else(|| invalid("The owning workspace is unavailable"))?;
    if record.id != id.to_string()
        || record.conversation_id != conversation
        || record.mode != super::WorkerIsolationMode::ArtifactStaging
        || !matches!(record.status.as_str(), "applying" | "accepted")
        || !record.has_backup
        || primary_root(&workspace)? != record.source
    {
        return Err(invalid(
            "This workspace has no available backup for that candidate",
        ));
    }
    Ok(fs::File::open(dir.join("promotion/originals.zip"))?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interrupted_promotion_preserves_originals_and_concurrent_edits() {
        let candidate = tempfile::tempdir().unwrap();
        let source = tempfile::tempdir().unwrap();
        let promotion = candidate.path().join("promotion");
        fs::create_dir(&promotion).unwrap();
        let paths = [
            "report.docx",
            "tables.xlsx",
            "obsolete.txt",
            "new/summary.txt",
        ]
        .map(String::from);
        for name in &paths[..3] {
            fs::write(source.path().join(name), b"old\0bytes").unwrap();
        }
        let mut entries = snapshot(source.path(), &paths, &promotion).unwrap();
        let image = promotion.join("result");
        fs::create_dir(image.join("new")).unwrap();
        for name in [&paths[0], &paths[1], &paths[3]] {
            fs::write(image.join(name), b"new\0bytes").unwrap();
        }
        fs::remove_file(image.join(&paths[2])).unwrap();
        for entry in &mut entries {
            entry.after = identity(&image, Path::new(&entry.path)).unwrap();
        }
        fs::write(
            promotion.join("files.json"),
            serde_json::to_vec(&entries).unwrap(),
        )
        .unwrap();
        // A previous process replaced the first file; someone then edited the second.
        fs::write(source.path().join(&paths[0]), b"new\0bytes").unwrap();
        fs::write(source.path().join(&paths[1]), b"user edit").unwrap();
        assert!(publish(candidate.path(), source.path()).is_err());
        assert_eq!(
            fs::read(source.path().join(&paths[1])).unwrap(),
            b"user edit"
        );
        assert!(source.path().join(&paths[2]).exists());
        assert!(!source.path().join(&paths[3]).exists());
        fs::write(source.path().join(&paths[1]), b"old\0bytes").unwrap();
        fs::write(image.join(&paths[1]), b"partial").unwrap();
        assert!(publish(candidate.path(), source.path()).is_err());
        assert_eq!(
            fs::read(source.path().join(&paths[1])).unwrap(),
            b"old\0bytes"
        );
        fs::write(image.join(&paths[1]), b"new\0bytes").unwrap();
        publish(candidate.path(), source.path()).unwrap();
        publish(candidate.path(), source.path()).unwrap();
        assert!(!source.path().join(&paths[2]).exists());
        assert_eq!(
            fs::read(source.path().join(&paths[3])).unwrap(),
            b"new\0bytes"
        );
        let mut zip =
            zip::ZipArchive::new(fs::File::open(promotion.join("originals.zip")).unwrap()).unwrap();
        assert!(zip.by_name("files/obsolete.txt").is_ok());
        assert!(zip.by_name("files/new/summary.txt").is_err());
    }
}
