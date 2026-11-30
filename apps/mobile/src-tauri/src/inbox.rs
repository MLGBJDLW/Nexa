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
