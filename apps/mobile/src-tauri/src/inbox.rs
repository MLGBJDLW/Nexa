use crate::local::LocalRuntime;
use nexa_core::sources::CreateSourceInput;
use std::path::Path;
use std::sync::Arc;

const INBOX: &str = "Inbox";
static SOURCE: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn source(runtime: &LocalRuntime) -> Result<String, String> {
    let _guard = SOURCE.lock().map_err(|e| e.to_string())?;
    let folder = runtime.workspace_dir().join(INBOX);
    let path = folder.to_string_lossy().into_owned();
    if let Some(source) = runtime
        .db
        .list_sources()
        .map_err(|e| e.to_string())?
        .into_iter()
        .find(|s| s.root_path == path)
    {
        return Ok(source.id);
    }
    runtime
        .db
        .add_source(CreateSourceInput {
            root_path: path,
            include_globs: vec![],
            exclude_globs: vec![],
            watch_enabled: false,
        })
        .map(|source| source.id)
        .map_err(|e| e.to_string())
}

pub async fn index(runtime: Arc<LocalRuntime>, files: Vec<String>) -> Result<(), String> {
    if files.is_empty() {
        return Ok(());
    }
    tokio::task::spawn_blocking(move || {
        let id = source(&runtime)?;
        for relative in files {
            let root = runtime.workspace_dir();
            let relative = Path::new(&relative);
            if relative.parent() != Some(Path::new(INBOX)) {
                return Err("Choose an Inbox document.".into());
            }
            nexa_core::ingest::ingest_single_file(&runtime.db, &id, &root.join(relative))
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

pub fn save(root: &Path, name: &str, bytes: &[u8]) -> Result<String, String> {
    nexa_core::portable_workspace::receive_file(root, name, bytes)
        .map_err(|error| error.to_string())
}

#[derive(serde::Deserialize)]
pub struct StagedDocument {
    name: String,
    file: String,
}

pub async fn import_documents(
    runtime: Arc<LocalRuntime>,
    staging: tempfile::TempDir,
    documents: Vec<StagedDocument>,
) -> Result<Vec<String>, String> {
    if documents.is_empty() {
        return Ok(Vec::new());
    }
    tokio::task::spawn_blocking(move || {
        let mut source_id = None;
        let root = runtime.workspace_dir();
        let mut paths = Vec::with_capacity(documents.len());
        for document in documents {
            let name = Path::new(&document.file);
            if name.file_name() != Some(name.as_os_str()) || !document.file.starts_with("document-")
            {
                return Err("Invalid staged document.".into());
            }
            let file = std::fs::File::open(staging.path().join(name)).map_err(|e| e.to_string())?;
            let path =
                nexa_core::portable_workspace::receive_local_document(&root, &document.name, file)
                    .map_err(|e| e.to_string())?;
            let source = match &source_id {
                Some(id) => id,
                None => source_id.insert(source(&runtime)?),
            };
            nexa_core::ingest::ingest_single_file(&runtime.db, source, &root.join(&path))
                .map_err(|e| e.to_string())?;
            paths.push(path);
        }
        Ok(paths)
    })
    .await
    .map_err(|e| e.to_string())?
}
