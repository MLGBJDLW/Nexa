//! A WebView2 close returns before its profile is unlocked. Pin the exact
//! process and keep only the per-tab temporary directory for cleanup retries.
use std::{
    os::windows::io::{AsRawHandle, OwnedHandle},
    path::PathBuf,
    sync::Arc,
};
use tokio::sync::watch;
use windows::Win32::{
    Foundation::{HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT},
    System::Threading::WaitForSingleObject,
};

#[derive(Clone)]
struct Profile {
    process: Option<Arc<OwnedHandle>>,
    preview: Option<PathBuf>,
}

impl Profile {
    fn release(&mut self) -> Result<(), String> {
        if let Some(process) = &self.process {
            wait_for_exit(process, 5000)?;
            self.process = None;
        }
        // A named profile can contain cookies and other persistent data. Only
        // a TempDir allocated for this tab can reach this removal.
        if let Some(path) = &self.preview {
            match std::fs::remove_dir_all(path) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => {
                    return Err(format!("Could not remove temporary HTML preview: {error}"))
                }
            }
        }
        Ok(())
    }
}

pub(super) fn wait_for_exit(process: &OwnedHandle, wait_ms: u32) -> Result<(), String> {
    // SAFETY: the wait-only handle remains owned throughout the wait.
    match unsafe { WaitForSingleObject(HANDLE(process.as_raw_handle()), wait_ms) } {
        WAIT_OBJECT_0 => Ok(()),
        WAIT_TIMEOUT => Err("WebView2 is still releasing the tab profile; retry cleanup".into()),
        _ => Err(format!(
            "Could not confirm WebView2 exit: {}",
            std::io::Error::last_os_error()
        )),
    }
}

enum Status {
    Waiting,
    Released,
    Failed(Profile, String),
}

#[derive(Clone)]
pub(super) struct ProfileRelease(watch::Receiver<Status>);

impl ProfileRelease {
    pub(super) fn start(process: Option<OwnedHandle>, preview: Option<tempfile::TempDir>) -> Self {
        Self::launch(Profile {
            process: process.map(Arc::new),
            preview: preview.map(tempfile::TempDir::keep),
        })
    }

    fn launch(mut profile: Profile) -> Self {
        let (done, release) = watch::channel(Status::Waiting);
        tauri::async_runtime::spawn_blocking(move || {
            let status = match profile.release() {
                Ok(()) => Status::Released,
                Err(error) => Status::Failed(profile, error),
            };
            done.send_replace(status);
        });
        Self(release)
    }

    pub(super) fn is_released(&self) -> bool {
        matches!(*self.0.borrow(), Status::Released)
    }

    pub(super) fn retry_failed(&mut self) {
        let profile = match &*self.0.borrow() {
            Status::Failed(profile, _) => profile.clone(),
            _ => return,
        };
        *self = Self::launch(profile);
    }

    pub(super) async fn wait(mut self) -> Result<(), String> {
        let status = self
            .0
            .wait_for(|status| !matches!(status, Status::Waiting))
            .await
            .map_err(|_| "Profile cleanup was interrupted")?;
        match &*status {
            Status::Released => Ok(()),
            Status::Failed(_, error) => Err(error.clone()),
            Status::Waiting => unreachable!(),
        }
    }
}
