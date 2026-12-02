use super::AppState;
use std::{
    fs::File,
    io,
    path::{Path, PathBuf},
};
use tauri_plugin_dialog::DialogExt;

#[tauri::command]
pub async fn export_worker_candidate_backup_cmd(
    app: tauri::AppHandle,
    state: tauri::State<'_, AppState>,
    conversation_id: String,
    id: String,
) -> Result<Option<String>, String> {
    let id = uuid::Uuid::parse_str(&id).map_err(|error| error.to_string())?;
    let db = state.db.clone();
    tokio::task::spawn_blocking(move || {
        export_backup(
            || {
                nexa_core::workspace::worker::open_backup(&db, &conversation_id, id)
                    .map_err(|e| e.to_string())
            },
            || choose_zip(&app, id),
        )
    })
    .await
    .map_err(|error| error.to_string())?
}

fn choose_zip<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    id: uuid::Uuid,
) -> Result<Option<PathBuf>, String> {
    app.dialog()
        .file()
        .add_filter("ZIP", &["zip"])
        .set_file_name(format!("nexa-originals-{id}.zip"))
        .blocking_save_file()
        .map(|file| file.into_path().map_err(|e| e.to_string()))
        .transpose()
}

fn export_backup(
    open: impl Fn() -> Result<File, String>,
    choose: impl FnOnce() -> Result<Option<PathBuf>, String>,
) -> Result<Option<String>, String> {
    // Workspace ownership can change while the native dialog is open.
    drop(open()?);
    let Some(path) = choose()? else {
        return Ok(None);
    };
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
    {
        return Err("Choose a ZIP file.".into());
    }
    let backup = open()?;
    persist_zip(&path, backup).map_err(|e| e.to_string())?;
    Ok(Some(path.to_string_lossy().into_owned()))
}

fn persist_zip(path: &Path, mut input: impl io::Read) -> io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Invalid backup destination"))?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    io::copy(&mut input, temp.as_file_mut())?;
    temp.as_file().sync_all()?;
    temp.persist(path).map_err(|e| e.error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, fs};

    #[cfg(windows)]
    #[test]
    #[ignore = "requires an interactive Windows save dialog and a test ZIP"]
    fn native_backup_picker_can_cancel_and_save_an_archive() {
        let source = std::env::var_os("NEXA_TEST_BACKUP_ZIP")
            .expect("Set NEXA_TEST_BACKUP_ZIP to a fixture archive");
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("export.zip");
        let app = tauri::test::mock_builder()
            .plugin(tauri_plugin_dialog::init())
            .build(tauri::test::mock_context(tauri::test::noop_assets()))
            .unwrap();
        let id = uuid::Uuid::new_v4();
        let open = || File::open(&source).map_err(|e| e.to_string());
        let choose = || {
            let selected = choose_zip(app.handle(), id)?;
            if selected.as_deref().is_some_and(|p| p != target) {
                return Err("Select the displayed fixture path".into());
            }
            Ok(selected)
        };
        eprintln!(
            "Cancel the first dialog and save the second to {}",
            target.display()
        );
        assert_eq!(export_backup(open, choose).unwrap(), None);
        assert!(!target.exists());
        assert_eq!(
            export_backup(open, choose).unwrap().as_deref(),
            target.to_str()
        );
        assert_eq!(fs::read(target).unwrap(), fs::read(source).unwrap());
    }

    #[test]
    fn candidate_backup_rechecks_the_owner_and_preserves_cancelled_or_failed_destinations() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("originals.zip");
        let target = dir.path().join("saved.ZIP");
        let bytes = (0u8..=255)
            .cycle()
            .take(1024 * 1024 + 37)
            .collect::<Vec<_>>();
        fs::write(&source, &bytes).unwrap();
        fs::write(&target, b"previous").unwrap();
        let allowed = Cell::new(true);
        let open = || {
            if !allowed.get() {
                return Err("Conversation no longer owns the backup".into());
            }
            File::open(&source).map_err(|e| e.to_string())
        };
        assert_eq!(export_backup(open, || Ok(None)).unwrap(), None);
        assert!(export_backup(open, || Ok(Some(dir.path().join("note.txt")))).is_err());
        assert!(!dir.path().join("note.txt").exists());
        let denied = export_backup(open, || {
            allowed.set(false);
            Ok(Some(target.clone()))
        });
        assert!(denied.unwrap_err().contains("no longer owns"));
        assert_eq!(fs::read(&target).unwrap(), b"previous");
        assert!(export_backup(open, || panic!("no dialog before authorization")).is_err());

        allowed.set(true);
        let saved = export_backup(open, || Ok(Some(target.clone()))).unwrap();
        assert_eq!(saved.as_deref(), target.to_str());
        assert_eq!(fs::read(&target).unwrap(), bytes);
        assert_eq!(fs::read(&source).unwrap(), bytes);
    }

    #[test]
    fn partial_backup_copy_leaves_the_previous_file_intact() {
        use std::io::Read;
        struct Failed;
        impl Read for Failed {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                Err(io::Error::other("read interrupted"))
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("old.zip");
        fs::write(&path, b"previous").unwrap();
        assert!(persist_zip(&path, b"partial".as_slice().chain(Failed)).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"previous");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
