//! Only completed sessions enter this bounded idle cache. An active turn owns
//! its connection exclusively; dropping a failed/cancelled turn kills its tree.
use super::{catalog::Session, transport::Wire};
use std::{
    collections::HashMap,
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};

const IDLE_TTL: Duration = Duration::from_secs(300);
const MAX_IDLE: usize = 4;

pub(super) struct Connected {
    pub wire: Wire,
    pub session: Session,
    pub history: String,
    pub context: String,
}
struct Idle {
    connection: Connected,
    since: Instant,
    // Dropping an idle entry also retires its expiry task immediately.
    _expiry: tokio::sync::oneshot::Sender<()>,
}
fn cache() -> &'static Mutex<HashMap<String, Idle>> {
    static CACHE: OnceLock<Mutex<HashMap<String, Idle>>> = OnceLock::new();
    CACHE.get_or_init(Mutex::default)
}
pub(super) fn take(
    key: &str,
    history: impl FnOnce() -> super::Result<String>,
) -> super::Result<Option<Connected>> {
    let entry = cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(key);
    let Some(mut idle) = entry else {
        return Ok(None);
    };
    // Only a live candidate needs the database read. Do it outside the pool
    // lock so an unrelated workspace can connect or expire concurrently.
    if idle.since.elapsed() >= IDLE_TTL || !idle.connection.wire.is_alive() {
        return Ok(None);
    }
    Ok((idle.connection.history == history()?).then_some(idle.connection))
}
pub(super) fn put(key: String, connection: Connected) {
    let since = Instant::now();
    let (expiry, taken) = tokio::sync::oneshot::channel();
    {
        let mut entries = cache().lock().unwrap_or_else(|e| e.into_inner());
        entries.retain(|_, idle| idle.since.elapsed() < IDLE_TTL);
        if entries.len() >= MAX_IDLE && !entries.contains_key(&key) {
            let oldest = entries
                .iter()
                .min_by_key(|(_, idle)| idle.since)
                .map(|(key, _)| key.clone());
            if let Some(oldest) = oldest {
                entries.remove(&oldest);
            }
        }
        entries.insert(
            key.clone(),
            Idle {
                connection,
                since,
                _expiry: expiry,
            },
        );
    }
    tokio::spawn(async move {
        tokio::select! {
            _ = taken => return,
            _ = tokio::time::sleep(IDLE_TTL) => {}
        }
        let mut entries = cache().lock().unwrap_or_else(|e| e.into_inner());
        if entries.get(&key).is_some_and(|idle| idle.since == since) {
            entries.remove(&key);
        }
    });
}
pub(crate) fn shutdown() {
    cache().lock().unwrap_or_else(|e| e.into_inner()).clear();
}

#[cfg(test)]
pub(super) fn discard_test_connections(cwd: &str) {
    let resolved = std::fs::canonicalize(cwd).expect("fixture directory must exist during cleanup");
    cache()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .retain(|_, idle| {
            std::fs::canonicalize(&idle.connection.session.cwd)
                .ok()
                .as_ref()
                != Some(&resolved)
        });
}
