//! User-initiated maintenance. Never invoked on open, from the storage report,
//! or while appending an event. The source of truth remains the SQLite row.
use crate::{
    db::{Database, DatabaseStorageStats},
    error::CoreError,
    snapshot_store,
};
use rusqlite::{Connection, OpenFlags};
use std::path::Path;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use std::time::Duration;

#[derive(Default)]
pub(crate) struct Maintenance {
    single: std::sync::Mutex<()>,
    #[cfg(windows)]
    mappings: std::sync::Mutex<windows_mappings::Registry>,
}

// On Windows even an idle mapping held by a different read lane prevents
// SQLite from shortening a file. Never retain a lane or block a foreground
// reader to start a rebuild. New lanes join the current mapping policy.
#[cfg(windows)]
mod windows_mappings {
    use super::*;
    use std::sync::{Mutex, Weak};

    #[derive(Default)]
    pub(super) struct Registry {
        paused: bool,
        lanes: Vec<Weak<Mutex<Connection>>>,
    }

    impl Maintenance {
        pub(crate) fn track(&self, lane: &Arc<Mutex<Connection>>) -> rusqlite::Result<()> {
            let mut state = self.mappings.lock().unwrap_or_else(|e| e.into_inner());
            if state.paused {
                let conn = lane.lock().unwrap_or_else(|e| e.into_inner());
                set_mapping(&conn, false)?;
            }
            state.lanes.retain(|handle| handle.strong_count() > 0);
            state.lanes.push(Arc::downgrade(lane));
            Ok(())
        }

        pub(super) fn unmap(&self) -> rusqlite::Result<Option<Restore<'_>>> {
            let mut state = self.mappings.lock().unwrap_or_else(|e| e.into_inner());
            let lanes = state
                .lanes
                .iter()
                .filter_map(Weak::upgrade)
                .collect::<Vec<_>>();
            let Ok(conns) = lanes
                .iter()
                .map(|lane| lane.try_lock())
                .collect::<Result<Vec<_>, _>>()
            else {
                return Ok(None);
            };
            state.paused = true;
            drop(state);
            let paused = conns.iter().try_fold(true, |ok, conn| {
                set_mapping(conn, false).map(|set| ok && set)
            });
            drop(conns);
            let restore = Restore(self);
            if !paused? {
                return Ok(None);
            }
            Ok(Some(restore))
        }
    }

    fn set_mapping(conn: &Connection, enable: bool) -> rusqlite::Result<bool> {
        let sql = if enable {
            "PRAGMA mmap_size=268435456"
        } else {
            "PRAGMA mmap_size=0"
        };
        conn.query_row(sql, [], |r| Ok((r.get::<_, u64>(0)? > 0) == enable))
    }

    pub(super) struct Restore<'a>(&'a Maintenance);

    impl Drop for Restore<'_> {
        fn drop(&mut self) {
            let lanes = {
                let mut state = self.0.mappings.lock().unwrap_or_else(|e| e.into_inner());
                state.paused = false;
                state.lanes.clone()
            };
            for lane in lanes.iter().filter_map(Weak::upgrade) {
                let conn = lane.lock().unwrap_or_else(|e| e.into_inner());
                if let Err(error) = set_mapping(&conn, true) {
                    tracing::warn!(%error, "Could not restore database mapping");
                }
            }
        }
    }
}

#[derive(Debug, Default, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum OptimizationStatus {
    #[default]
    Complete,
    InUse,
    LowSpace,
    PendingCheckpoint,
}

#[derive(Debug, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageOptimization {
    pub packed_entries: u64,
    /// Fields sealed and verified by this maintenance job. No user data.
    pub protected_fields: u64,
    pub packed_bytes: u64,
    /// Change in actual file lengths (including WAL), not logical payload savings.
    pub reclaimed_bytes: u64,
    pub status: OptimizationStatus,
}

fn on_disk(stats: &DatabaseStorageStats) -> u64 {
    stats
        .main_file_bytes
        .unwrap_or(0)
        .saturating_add(stats.wal_bytes.unwrap_or(0))
}

#[cfg(windows)]
pub(crate) fn available_bytes(directory: &Path) -> std::io::Result<u64> {
    use windows::{core::HSTRING, Win32::Storage::FileSystem::GetDiskFreeSpaceExW};
    let mut available = 0;
    // SAFETY: The path is a NUL-terminated Windows string. The sole writable
    // pointer belongs to this frame and remains valid throughout the call.
    unsafe {
        GetDiskFreeSpaceExW(
            &HSTRING::from(directory.as_os_str()),
            Some(&mut available),
            None,
            None,
        )
        .map_err(std::io::Error::other)?;
    }
    Ok(available)
}

#[cfg(unix)]
pub(crate) fn available_bytes(directory: &Path) -> std::io::Result<u64> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(directory.as_os_str().as_bytes())?;
    let mut stat = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: statvfs initializes the entire struct on success only.
    let stat = unsafe {
        if libc::statvfs(path.as_ptr(), stat.as_mut_ptr()) != 0 {
            return Err(std::io::Error::last_os_error());
        }
        stat.assume_init()
    };
    Ok(u64::try_from(u128::from(stat.f_bavail) * u128::from(stat.f_frsize)).unwrap_or(u64::MAX))
}

#[derive(PartialEq, Eq)]
enum Reclaim {
    Rebuild,
    Incremental,
    Reuse,
}

fn reclaim_mode(conn: &Connection) -> rusqlite::Result<Reclaim> {
    if conn.query_row("PRAGMA auto_vacuum", [], |r| r.get::<_, u8>(0))? == 2 {
        return Ok(Reclaim::Incremental);
    }
    // TEMP_STORE=3 forces the entire VACUUM copy into RAM, regardless of
    // temp_store=FILE or cache_size. Legacy Android files lack pointer maps.
    if cfg!(target_os = "android")
        || conn.query_row(
            "SELECT sqlite_compileoption_used('TEMP_STORE=3')",
            [],
            |r| r.get::<_, bool>(0),
        )?
    {
        return Ok(Reclaim::Reuse);
    }
    Ok(Reclaim::Rebuild)
}

pub(crate) fn temporary_space(conn: &Connection, allocated: u64) -> rusqlite::Result<u64> {
    let estimate = allocated.saturating_mul(2);
    let reserve = match reclaim_mode(conn)? {
        Reclaim::Rebuild => estimate,
        Reclaim::Incremental | Reclaim::Reuse => estimate.min(192 * 1024 * 1024),
    };
    Ok(reserve.saturating_add(16 * 1024 * 1024))
}

impl Database {
    /// Run on a blocking worker with a cheap, nonblocking foreground-work check.
    pub fn optimize_local_storage(
        &self,
        idle: impl Fn() -> bool + Send + 'static,
    ) -> Result<StorageOptimization, CoreError> {
        let mut result = StorageOptimization::default();
        let Ok(_single) = self.storage_maintenance.single.try_lock() else {
            result.status = OptimizationStatus::InUse;
            return Ok(result);
        };
        if !idle() {
            result.status = OptimizationStatus::InUse;
            return Ok(result);
        }
        if self.conn().is_readonly("main")? {
            return Err(CoreError::InvalidInput(
                "Storage maintenance requires the database writer".into(),
            ));
        }
        let path = self
            .db_path()
            .ok_or_else(|| CoreError::InvalidInput("File-backed storage required".into()))?;
        let directory = path.canonicalize()?;
        let directory = directory
            .parent()
            .ok_or_else(|| CoreError::InvalidInput("Missing database directory".into()))?;
        let mut conn = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        crate::private_database::unlock(&conn, path)?;
        crate::lexical::register(&conn)?;
        crate::privacy::chat::register(&conn)?;
        snapshot_store::register(&conn)?;
        crate::control_history::register(&conn)?;
        conn.busy_timeout(Duration::from_millis(150))?;
        conn.execute_batch(
            "PRAGMA foreign_keys=ON; PRAGMA temp_store=MEMORY; PRAGMA cache_size=-8192;",
        )?;
        let before = self.storage_stats_on(&conn)?;
        // VACUUM may need two extra copies. Do not begin even the packing
        // phase on a nearly full volume, where a growing WAL can starve chat.
        let required = before.optimization_temp_bytes;
        if available_bytes(directory)? < required {
            result.status = OptimizationStatus::LowSpace;
            return Ok(result);
        }
        if cfg!(any(windows, target_os = "android")) {
            result.status = protect_legacy_history(
                self,
                &conn,
                &idle,
                directory,
                &mut result.protected_fields,
            )?;
            if result.status != OptimizationStatus::Complete {
                return Ok(result);
            }
        }
        for &(table, column) in snapshot_store::JOURNAL_FIELDS {
            result.status = pack_table(self, &conn, table, column, &idle, directory, &mut result)?;
            if result.status != OptimizationStatus::Complete {
                return Ok(result);
            }
        }

        if !idle() {
            result.status = OptimizationStatus::InUse;
            return Ok(result);
        }
        // Windows can report a successful checkpoint even when a mapped
        // file could not be truncated. Include previously deferred tails.
        let current = self.storage_stats_on(&conn)?;
        #[cfg(windows)]
        let Some(_unmapped) = self.storage_maintenance.unmap()?
        else {
            result.status = OptimizationStatus::InUse;
            return Ok(result);
        };
        let mode = reclaim_mode(&conn)?;
        if mode != Reclaim::Reuse
            && (current.reusable_bytes > 0
                || result.packed_entries > 0
                || current
                    .main_file_bytes
                    .is_some_and(|n| n > current.allocated_bytes))
        {
            if available_bytes(directory)? < required {
                result.status = OptimizationStatus::LowSpace;
                return Ok(result);
            }
            if mode == Reclaim::Incremental {
                result.status = self.trim_free_pages(&idle, directory)?;
            } else if !self.vacuum_while_idle(&mut conn, idle)? {
                result.status = OptimizationStatus::InUse;
            }
            if result.status != OptimizationStatus::Complete {
                return Ok(result);
            }
        }
        // A pinned WAL reader can defer physical reclamation. Never claim
        // victory based on page_count or interrupt that reader.
        conn.query_row("PRAGMA wal_checkpoint(PASSIVE)", [], |_| Ok(()))?;
        let busy: bool = conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| r.get(0))?;
        let after = self.storage_stats_on(&conn)?;
        if busy
            || after
                .main_file_bytes
                .is_some_and(|n| n > after.allocated_bytes)
        {
            result.status = OptimizationStatus::PendingCheckpoint;
        }
        result.reclaimed_bytes = on_disk(&before).saturating_sub(on_disk(&after));
        Ok(result)
    }

    fn trim_free_pages(
        &self,
        idle: &impl Fn() -> bool,
        directory: &Path,
    ) -> Result<OptimizationStatus, CoreError> {
        let mut remaining: u64 = self
            .conn()
            .query_row("PRAGMA freelist_count", [], |r| r.get(0))?;
        while remaining > 0 {
            if !idle() {
                return Ok(OptimizationStatus::InUse);
            }
            if available_bytes(directory)? < 16 * 1024 * 1024 {
                return Ok(OptimizationStatus::LowSpace);
            }
            // Serialize only a small transaction with foreground writes. Drain
            // the PRAGMA because SQLite yields a row per reclaimed page.
            let writer = self.conn();
            let mut stmt = writer.prepare("PRAGMA incremental_vacuum(128)")?;
            let mut rows = stmt.query([])?;
            let mut trimmed = 0;
            while rows.next()?.is_some() {
                trimmed += 1;
            }
            if trimmed == 0 {
                break;
            }
            remaining = remaining.saturating_sub(trimmed);
        }
        Ok(OptimizationStatus::Complete)
    }

    fn vacuum_while_idle(
        &self,
        maintenance: &mut Connection,
        idle: impl Fn() -> bool + Send + 'static,
    ) -> Result<bool, CoreError> {
        // A concurrent interactive write preempts VACUUM. SQLite rolls back the
        // rebuild. Completed, independently verified journal batches stay valid.
        // Flush the rebuilt WAL after the writer reservation is released.
        maintenance.query_row("PRAGMA wal_autocheckpoint=0", [], |_| Ok(()))?;
        let running = Arc::new(AtomicBool::new(true));
        let rebuilding = Arc::clone(&running);
        let waiting = Arc::new(AtomicBool::new(false));
        let cancel = Arc::clone(&waiting);
        let handle = maintenance.get_interrupt_handle();
        let mut writer = self.conn();
        let timeout: u64 = writer.pragma_query_value(None, "busy_timeout", |row| row.get(0))?;
        let mut attempts = 0u64;
        writer.busy_handler(Some(move |count: i32| {
            cancel.store(true, Ordering::Release);
            handle.interrupt();
            // SQLite can finish copying pages before noticing an interrupt.
            // Do not spend the foreground write's normal busy timeout waiting
            // for that final copy. Once it ends, resume the original budget.
            if count == 0 {
                attempts = 0;
            }
            if !rebuilding.load(Ordering::Acquire) {
                if attempts * 10 >= timeout {
                    return false;
                }
                attempts += 1;
            }
            std::thread::sleep(Duration::from_millis(10));
            true
        }))?;
        // SQLite skips the busy callback when upgrading a deferred read
        // transaction to a write. Take the writer reservation before its first
        // SELECT so even read-modify-write operations can preempt this rebuild.
        writer.set_transaction_behavior(rusqlite::TransactionBehavior::Immediate);
        drop(writer);
        let _restore = RestoreWriter {
            db: self,
            timeout: Duration::from_millis(timeout),
            running,
        };
        maintenance.progress_handler(
            4096,
            Some(move || waiting.load(Ordering::Acquire) || !idle()),
        )?;
        let outcome = maintenance.execute_batch("VACUUM");
        maintenance.progress_handler(0, None::<fn() -> bool>)?;
        match outcome {
            Ok(()) => Ok(true),
            Err(err)
                if matches!(
                    err.sqlite_error_code(),
                    Some(
                        rusqlite::ErrorCode::OperationInterrupted
                            | rusqlite::ErrorCode::DatabaseBusy
                    )
                ) =>
            {
                Ok(false)
            }
            Err(err) => Err(err.into()),
        }
    }
}

struct RestoreWriter<'a> {
    db: &'a Database,
    timeout: Duration,
    running: Arc<AtomicBool>,
}
impl Drop for RestoreWriter<'_> {
    fn drop(&mut self) {
        // Signal the busy callback before waiting for the same writer lock.
        self.running.store(false, Ordering::Release);
        let mut writer = self.db.conn();
        writer.set_transaction_behavior(rusqlite::TransactionBehavior::Deferred);
        if let Err(err) = writer.busy_timeout(self.timeout) {
            tracing::error!(%err, "Failed to restore database busy timeout");
        }
    }
}

// Read and compress with no write lock. Keep at most one large entry plus a
// small batch in memory. The keyset cursor releases the read snapshot between
// batches, so streaming appends can keep checkpointing the WAL.
fn pack_table(
    database: &Database,
    conn: &Connection,
    table: &'static str,
    column: &'static str,
    idle: &impl Fn() -> bool,
    directory: &Path,
    result: &mut StorageOptimization,
) -> Result<OptimizationStatus, CoreError> {
    let select = format!(
        "SELECT rowid,{column} FROM {table}
         WHERE rowid>?1 AND rowid<=?2 AND typeof({column})='text'
           AND octet_length({column}) BETWEEN ?3 AND ?4 ORDER BY rowid"
    );
    // The frame contains the original length and BLAKE3. Verify both against
    // the current text before replacing it, even if a rowid has been reused.
    let replace = format!(
        "UPDATE {table} SET {column}=?1 WHERE rowid=?2 AND typeof({column})='text'
         AND nexa_snapshot_same_v1({column},?1)"
    );
    let end: i64 = conn.query_row(
        &format!("SELECT coalesce(max(rowid),0) FROM {table}"),
        [],
        |row| row.get(0),
    )?;
    let mut cursor: i64 = 0;
    while cursor < end {
        if !idle() {
            return Ok(OptimizationStatus::InUse);
        }
        let mut batch = Vec::new();
        let mut bytes = 0;
        {
            let mut stmt = conn.prepare_cached(&select)?;
            // Avoid high peak RAM for exceptionally large single events on
            // phones. Larger entries remain ordinary, lossless SQLite text.
            let mut rows = stmt.query(rusqlite::params![
                cursor,
                end,
                snapshot_store::MIN_JOURNAL_BYTES,
                snapshot_store::MAX_JOURNAL_BYTES
            ])?;
            while let Some(row) = rows.next()? {
                cursor = row.get(0)?;
                let raw = row
                    .get_ref(1)?
                    .as_str()
                    .map_err(|_| CoreError::InvalidInput("Invalid event journal text".into()))?
                    .as_bytes();
                bytes += raw.len();
                if let Some(frame) = snapshot_store::pack_journal(raw)? {
                    if snapshot_store::unpack_bytes(&frame)? != raw {
                        return Err(CoreError::Internal(
                            "Event frame verification failed".into(),
                        ));
                    }
                    batch.push((cursor, raw.len() - frame.len(), frame));
                }
                if bytes >= 2 * 1024 * 1024 {
                    break;
                }
            }
        }
        if bytes == 0 {
            break;
        }
        if batch.is_empty() {
            continue;
        }
        if !idle() {
            return Ok(OptimizationStatus::InUse);
        }
        // A pinned WAL snapshot can prevent checkpointing across many small
        // transactions. Recheck free space before each batch without a lock.
        if available_bytes(directory)? < (bytes as u64) * 2 + 16 * 1024 * 1024 {
            return Ok(OptimizationStatus::LowSpace);
        }
        // Serialize only this small CAS with regular writes. A second SQLite
        // writer must not invalidate an interactive read-modify-write snapshot.
        if !commit_if_idle(database, idle, |tx| {
            let mut update = tx.prepare_cached(&replace)?;
            for (rowid, saving, frame) in batch {
                if update.execute(rusqlite::params![frame, rowid])? == 1 {
                    result.packed_entries += 1;
                    result.packed_bytes += saving as u64;
                }
            }
            Ok(())
        })? {
            return Ok(OptimizationStatus::InUse);
        }
    }
    Ok(OptimizationStatus::Complete)
}

fn commit_if_idle(
    database: &Database,
    idle: &impl Fn() -> bool,
    write: impl FnOnce(&rusqlite::Transaction<'_>) -> Result<(), CoreError>,
) -> Result<bool, CoreError> {
    if !idle() {
        return Ok(false);
    }
    let mut writer = database.conn();
    if !idle() {
        return Ok(false);
    }
    let tx = match writer.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate) {
        Ok(tx) => tx,
        Err(err) if err.sqlite_error_code() == Some(rusqlite::ErrorCode::DatabaseBusy) => {
            return Ok(false)
        }
        Err(err) => return Err(err.into()),
    };
    // The bytes came from the privacy-projected row. A second application
    // of a non-idempotent redaction would alter history. The guard, CAS
    // and restoration are atomic, including on interruption.
    if tx.execute(
        "UPDATE privacy_chat_state SET guard=1 WHERE id=1 AND guard=0",
        [],
    )? != 1
    {
        return Err(CoreError::Conflict("Storage privacy guard is busy".into()));
    }
    write(&tx)?;
    tx.execute("UPDATE privacy_chat_state SET guard=0 WHERE id=1", [])?;
    tx.commit()?;
    Ok(true)
}

/// Explicit local maintenance is also the migration boundary for older
/// history. Never run a table rewrite at app startup. Protect small batches
/// outside the writer lock and compare its identity and original text on
/// write. An interruption leaves a readable mix of TEXT and BLOB rows.
fn protect_legacy_history(
    database: &Database,
    conn: &Connection,
    idle: &impl Fn() -> bool,
    directory: &Path,
    protected_fields: &mut u64,
) -> Result<OptimizationStatus, CoreError> {
    use crate::control_history::{open, seal, LEGACY_SEAL};
    for (table, owner, key, column, kind) in [
        (
            "messages",
            "conversation_id",
            "id",
            "content",
            "legacy.content",
        ),
        (
            "messages",
            "conversation_id",
            "id",
            "thinking",
            "legacy.thinking",
        ),
        (
            "messages",
            "conversation_id",
            "id",
            "artifacts_json",
            "legacy.content",
        ),
        (
            "messages",
            "conversation_id",
            "id",
            "artifacts_json",
            "legacy.instructions",
        ),
        (
            "agent_traces",
            "conversation_id",
            "id",
            "trace_json",
            "trace.trace_json",
        ),
        (
            "agent_traces",
            "conversation_id",
            "id",
            "error_message",
            "trace.error_message",
        ),
        (
            "agent_trajectories",
            "'trajectory'",
            "trajectory_id",
            "trajectory_json",
            "trajectory.json",
        ),
        (
            "agent_trajectories",
            "'trajectory'",
            "trajectory_id",
            "user_input_summary",
            "trajectory.summary",
        ),
        (
            "archived_messages",
            "conversation_id",
            "id",
            "content",
            "archive.content",
        ),
        (
            "context_history_items",
            "window_id",
            "CAST(ordinal AS TEXT)",
            "content",
            "history.content",
        ),
        (
            "context_history_windows",
            "conversation_id",
            "id",
            "notes",
            "history.notes",
        ),
    ] {
        let end: i64 = conn.query_row(
            &format!("SELECT coalesce(max(rowid),0) FROM {table}"),
            [],
            |r| r.get(0),
        )?;
        let live = table == "messages";
        // Migrate only the two private strings, preserving unrelated
        // metadata and any concurrent edits to other JSON members.
        let (value, replacement) = if column == "artifacts_json" {
            let field = if kind == "legacy.content" {
                "llmContextContent"
            } else {
                "computerUseInstructions"
            };
            (
                format!("CASE WHEN json_valid(artifacts_json) THEN CASE WHEN json_type(artifacts_json, '$.{field}')='text' THEN json_extract(artifacts_json, '$.{field}') END END"),
                format!("json_set(artifacts_json, '$.{field}', ?1)"),
            )
        } else {
            (column.to_owned(), "?1".to_owned())
        };
        let eligibility = if live {
            format!(" AND conversation_id GLOB 'fast-control-*' AND ({value}) NOT GLOB 'nexa-bar:v1:*'
                AND ({value}) NOT GLOB '{LEGACY_SEAL}*'
                AND NOT EXISTS(SELECT 1 FROM agent_task_runs t WHERE t.conversation_id=messages.conversation_id AND t.finished_at IS NULL)")
        } else {
            String::new()
        };
        let mut select = conn.prepare(&format!(
            "SELECT rowid,{owner},{key},{value} FROM {table}
            WHERE rowid>?1 AND rowid<=?2 AND typeof({column})='text' AND octet_length({column})<=?3
            AND ({value})!='' {eligibility}
            ORDER BY rowid LIMIT 32"
        ))?;
        let replace=format!("UPDATE {table} SET {column}={replacement} WHERE rowid=?2 AND {owner}=?3 AND {key}=?4 AND ({value})=?5 {eligibility}");
        let verify=format!("SELECT EXISTS(SELECT 1 FROM {table} WHERE rowid=?2 AND {owner}=?3 AND {key}=?4 AND ({value})=?1)");
        let mut cursor = i64::MIN;
        while cursor < end {
            if !idle() {
                return Ok(OptimizationStatus::InUse);
            }
            let mut batch = Vec::new();
            let mut bytes = 0u64;
            {
                // Larger legacy rows stay in their original representation
                // instead of allocating several very large copies on a phone.
                let max = if cfg!(target_os = "android") {
                    2 * 1024 * 1024
                } else {
                    snapshot_store::MAX_JOURNAL_BYTES
                };
                let mut rows = select.query(rusqlite::params![cursor, end, max])?;
                while let Some(row) = rows.next()? {
                    if !idle() {
                        return Ok(OptimizationStatus::InUse);
                    }
                    cursor = row.get(0)?;
                    let chat: String = row.get(1)?;
                    let id: String = row.get(2)?;
                    let raw: String = row.get(3)?;
                    let encoded = seal(&chat, &id, kind, &raw)?;
                    if open(&chat, &id, kind, &encoded)? != raw {
                        return Err(CoreError::Internal(
                            "Local history verification failed".into(),
                        ));
                    }
                    bytes += (raw.len() + encoded.len()) as u64;
                    let stored = if live {
                        rusqlite::types::Value::Text(format!("{LEGACY_SEAL}{encoded}"))
                    } else {
                        rusqlite::types::Value::Blob(encoded.into_bytes())
                    };
                    batch.push((cursor, chat, id, raw, stored));
                    if bytes >= 2 * 1024 * 1024 {
                        break;
                    }
                }
            }
            if batch.is_empty() {
                break;
            }
            if available_bytes(directory)?
                < bytes.saturating_mul(2).saturating_add(16 * 1024 * 1024)
            {
                return Ok(OptimizationStatus::LowSpace);
            }
            let mut stale = false;
            let mut verified = 0;
            if !commit_if_idle(database, idle, |tx| {
                let mut update = tx.prepare_cached(&replace)?;
                let mut readback = tx.prepare_cached(&verify)?;
                for (rowid, chat, id, raw, encoded) in batch {
                    if update.execute(rusqlite::params![encoded, rowid, chat, id, raw])? == 0 {
                        // Another writer may have edited or removed the row
                        // after the read snapshot. Retry during the next idle pass.
                        stale = true;
                        break;
                    }
                    if !readback.query_row(rusqlite::params![encoded, rowid, chat, id], |r| {
                        r.get::<_, bool>(0)
                    })? {
                        return Err(CoreError::Internal(
                            "History changed during protected storage verification.".into(),
                        ));
                    }
                    verified += 1;
                }
                Ok(())
            })? {
                return Ok(OptimizationStatus::InUse);
            }
            *protected_fields += verified;
            if stale {
                return Ok(OptimizationStatus::InUse);
            }
        }
    }
    Ok(OptimizationStatus::Complete)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(windows)]
    #[test]
    fn legacy_control_rows_are_sealed_without_retroactive_expiry_or_search_leaks() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("controls.db");
        let db = Database::new(&path).unwrap();
        db.conn().execute_batch("INSERT INTO conversations(id,provider,model) VALUES
          ('fast-control-legacy','p','m'),('ordinary','p','m');
          INSERT INTO messages(id,conversation_id,role,content,thinking,created_at) VALUES
          ('legacy','fast-control-legacy','assistant','legacy body','legacy thought',datetime('now','-40 days')),
          ('normal','ordinary','user','ordinary message',NULL,datetime('now'));
          UPDATE messages SET artifacts_json=json_object('llmContextContent','old context','computerUseInstructions','old instructions','untouched',1) WHERE id='legacy';").unwrap();
        let reader = Connection::open(&path).unwrap();
        let migrate = |idle: bool| {
            let mut count = 0;
            let status =
                protect_legacy_history(&db, &reader, &|| idle, directory.path(), &mut count)
                    .unwrap();
            (status, count)
        };
        assert_eq!(migrate(false), (OptimizationStatus::InUse, 0));
        assert_eq!(migrate(true), (OptimizationStatus::Complete, 4));
        assert_eq!(migrate(true), (OptimizationStatus::Complete, 0));
        crate::control_history::prune(&db.conn()).unwrap();
        let stored: String = reader
            .query_row("SELECT content FROM messages WHERE id='legacy'", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert!(!stored.contains("legacy body"));
        assert!(
            crate::control_history::load("fast-control-legacy", "other", "content", stored)
                .is_err()
        );
        let messages = db.get_messages("fast-control-legacy").unwrap();
        assert_eq!(messages[0].content, "legacy body");
        let metadata = messages[0].artifacts.as_ref().unwrap();
        assert_eq!(metadata["llmContextContent"], "old context");
        assert_eq!(metadata["computerUseInstructions"], "old instructions");
        assert_eq!(metadata["untouched"], 1);
        assert_eq!(messages[0].thinking.as_deref(), Some("legacy thought"));
        let indexed: String = reader
            .query_row(
                "SELECT group_concat(message_id) FROM fts_messages",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(indexed, "normal");

        // A user token filter also matches the serialized device envelope.
        // Both policy changes and live writes must apply it to cleartext.
        let mut policy = crate::privacy::PrivacyConfig::default();
        policy.redact_patterns.push(crate::privacy::RedactRule {
            name: "tokens".into(),
            pattern: "legacy|old|[A-Za-z0-9+/]{24,}".into(),
            replacement: "[private]".into(),
        });
        db.save_privacy_config(&policy).unwrap();
        crate::control_history::prune(&db.conn()).unwrap();
        let legacy = db.get_messages("fast-control-legacy").unwrap().remove(0);
        assert_eq!(legacy.content, "[private] body");
        assert_eq!(legacy.thinking.as_deref(), Some("[private] thought"));
        let metadata = legacy.artifacts.as_ref().unwrap();
        assert_eq!(metadata["llmContextContent"], "[private] context");
        assert_eq!(
            metadata["computerUseInstructions"],
            "[private] instructions"
        );
        assert_eq!(metadata["untouched"], 1);
        let mut current = legacy;
        current.id = "new".into();
        current.content = "old text".into();
        current.thinking = Some("old reasoning".into());
        current.artifacts = Some(serde_json::json!({"llmContextContent":"old value",
            "computerUseInstructions":"old rules","nested":{"llmContextContent":"old unsealed"}}));
        db.add_message(&current).unwrap();
        let current = db
            .get_messages("fast-control-legacy")
            .unwrap()
            .into_iter()
            .find(|m| m.id == "new")
            .unwrap();
        assert_eq!(current.content, "[private] text");
        assert_eq!(current.thinking.as_deref(), Some("[private] reasoning"));
        let metadata = current.artifacts.unwrap();
        assert_eq!(metadata["computerUseInstructions"], "[private] rules");
        assert_eq!(metadata["llmContextContent"], "[private] value");
        assert_eq!(
            metadata["nested"]["llmContextContent"],
            "[private] unsealed"
        );
        assert!(reader
            .query_row(
                "SELECT content GLOB 'nexa-bar:v1:*' AND thinking GLOB 'nexa-bar:v1:*'
            AND json_extract(artifacts_json,'$.llmContextContent') GLOB 'nexa-bar:v1:*'
            FROM messages WHERE id='new'",
                [],
                |r| r.get::<_, bool>(0)
            )
            .unwrap());
    }

    #[cfg(windows)]
    #[test]
    fn legacy_audit_sealing_is_idle_only_owner_bound_and_idempotent() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("audit.db");
        let db = Database::new(&path).unwrap();
        db.conn().execute_batch("BEGIN;
            UPDATE privacy_chat_state SET guard=1;
            INSERT INTO agent_traces(id,conversation_id,started_at,model_id,error_message,trace_json)
              VALUES('one','chat','2026','test','old diagnostic','{}');
            UPDATE privacy_chat_state SET guard=0;
            COMMIT;").unwrap();
        let reader = Connection::open(&path).unwrap();
        db.conn().execute_batch("CREATE TEMP TRIGGER corrupt_history AFTER UPDATE OF trace_json ON agent_traces BEGIN
            UPDATE agent_traces SET trace_json='damaged' WHERE id=NEW.id; END;").unwrap();
        assert!(protect_legacy_history(&db, &reader, &|| true, directory.path(), &mut 0).is_err());
        let intact: bool = db
            .conn()
            .query_row(
                "SELECT trace_json='{}' AND (SELECT guard=0 FROM privacy_chat_state WHERE id=1)
            FROM agent_traces WHERE id='one'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(intact);
        db.conn()
            .execute_batch("DROP TRIGGER corrupt_history;")
            .unwrap();
        assert_eq!(
            protect_legacy_history(&db, &reader, &|| false, directory.path(), &mut 0).unwrap(),
            OptimizationStatus::InUse
        );
        let seal = || {
            assert_eq!(
                protect_legacy_history(&db, &reader, &|| true, directory.path(), &mut 0).unwrap(),
                OptimizationStatus::Complete
            );
            db.conn()
                .query_row(
                    "SELECT error_message FROM agent_traces WHERE id='one'",
                    [],
                    |r| r.get::<_, Vec<u8>>(0),
                )
                .unwrap()
        };
        let bytes = seal();
        assert_eq!(seal(), bytes);
        assert_eq!(
            crate::control_history::open(
                "chat",
                "one",
                "trace.error_message",
                std::str::from_utf8(&bytes).unwrap()
            )
            .unwrap(),
            "old diagnostic"
        );
    }
    use crate::{
        activity::{ActivityRuntime, ActivitySpec, ActivitySurface},
        agent_run::{AgentRunEvent, AgentRunPhase},
        privacy::{PrivacyConfig, RedactRule},
    };

    #[tokio::test]
    async fn compaction_preserves_replay_privacy_search_and_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.db");
        let db = Database::new(&path).unwrap();
        db.save_privacy_config(&PrivacyConfig {
            redact_patterns: vec![RedactRule {
                name: "one pass".into(),
                pattern: "privateCODE".into(),
                replacement: "privateCODE-X".into(),
            }],
            ..Default::default()
        })
        .unwrap();
        let event = AgentRunEvent::status_update(
            "session",
            Some("turn"),
            1,
            AgentRunPhase::Responding,
            "ok",
            Some("running"),
            Some(&serde_json::json!({"detail": "私人会议 privateCODE ".repeat(5000)})),
        );
        db.save_agent_run_events(&[event]).unwrap();
        let before = db.list_agent_run_events("session").unwrap()[0]
            .payload
            .clone();
        assert!(before["detail"]
            .as_str()
            .unwrap()
            .starts_with("私人会议 privateCODE-X "));
        let runtime = ActivityRuntime::with_database(db.clone()).unwrap();
        db.conn()
            .execute(
                "INSERT INTO conversations(id,provider,model) VALUES('chat','local','local')",
                [],
            )
            .unwrap();
        let spec = ActivitySpec::new(ActivitySurface::Process, "spawn_subagent")
            .with_conversation_id("chat")
            .with_session_id("continuous transcript ".repeat(1000))
            .with_activity_id("activity");
        runtime.start(spec).unwrap();
        let observed = runtime
            .observe("activity", 0, Duration::ZERO)
            .await
            .unwrap();
        drop(runtime);
        db.conn().execute_batch("INSERT INTO messages(rowid,id,conversation_id,role,content) VALUES(99,'msg','chat','user','quartzlantern');
            INSERT INTO sources(id,kind,root_path) VALUES('src','local_folder','/tmp/fixture');
            INSERT INTO documents(id,source_id,path,title,mime_type,file_size,modified_at,content_hash)
                VALUES('doc','src','fixture.txt','Test','text/plain',12,datetime('now'),'hash');
            INSERT INTO chunks(rowid,id,document_id,chunk_index,kind,content,start_offset,end_offset,line_start,line_end,content_hash)
                VALUES(199,'chunk','doc',0,'text','topazlantern',0,12,1,1,'hash');
            CREATE TABLE disposable(id INTEGER PRIMARY KEY, data BLOB);
            INSERT INTO disposable VALUES(1,zeroblob(2097152));
            DELETE FROM disposable;").unwrap();
        db.conn()
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
            .unwrap();
        assert!(db
            .read_only_lane()
            .unwrap()
            .optimize_local_storage(|| true)
            .is_err());
        let reader = db.read_only_lane().unwrap();
        reader.list_agent_run_events("session").unwrap();
        let old_size = std::fs::metadata(&path).unwrap().len();
        let result = db.optimize_local_storage(|| true).unwrap();
        let new_size = std::fs::metadata(&path).unwrap().len();
        eprintln!("journal fixture {old_size} -> {new_size} bytes; {result:?}");
        assert_eq!(result.status, OptimizationStatus::Complete);
        assert_eq!(result.packed_entries, 2);
        assert!(result.packed_bytes > 90_000 && result.reclaimed_bytes > 1_000_000);
        assert_eq!(result.reclaimed_bytes, old_size - new_size);
        #[cfg(windows)]
        for lane in [&db, &reader] {
            assert_eq!(
                lane.conn()
                    .query_row("PRAGMA mmap_size", [], |r| r.get::<_, u64>(0))
                    .unwrap(),
                268435456
            );
        }
        drop(reader);
        // Same-value updates cannot re-run a non-idempotent privacy rule.
        db.conn()
            .execute(
                "UPDATE agent_run_events SET payload_json=nexa_snapshot_json_v1(payload_json)",
                [],
            )
            .unwrap();
        assert_eq!(
            db.optimize_local_storage(|| true).unwrap().packed_entries,
            0
        );
        drop(db);
        let db = Database::new(&path).unwrap();
        assert_eq!(
            db.read_only_lane()
                .unwrap()
                .list_agent_run_events("session")
                .unwrap()[0]
                .payload,
            before
        );
        let runtime = ActivityRuntime::with_database(db.clone()).unwrap();
        let replay = runtime
            .observe("activity", 0, Duration::ZERO)
            .await
            .unwrap();
        assert_eq!(replay.events[0].payload, observed.events[0].payload);
        let page = db.read_subagent_history("chat", "activity", 0).unwrap();
        assert_eq!(page.events[0].payload, observed.events[0].payload);
        let conn = db.conn();
        let indexed: String = conn
            .query_row(
                "SELECT message_id FROM fts_messages WHERE fts_messages MATCH 'quartzlantern'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(indexed, "msg");
        let chunk: String = conn
            .query_row(
                "SELECT chunks.id FROM fts_chunks JOIN chunks ON chunks.rowid=fts_chunks.rowid
            WHERE fts_chunks MATCH 'topazlantern'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(chunk, "chunk");
        drop(conn);
        db.save_privacy_config(&PrivacyConfig {
            redact_patterns: vec![RedactRule {
                name: "new policy".into(),
                pattern: "privateCODE-X".into(),
                replacement: "revised".into(),
            }],
            ..Default::default()
        })
        .unwrap();
        let revised = db.list_agent_run_events("session").unwrap();
        assert!(revised[0].payload["detail"]
            .as_str()
            .unwrap()
            .starts_with("私人会议 revised "));
        let conn = db.conn();
        assert!(conn
            .query_row(
                "SELECT typeof(payload_json)='blob' FROM agent_run_events WHERE run_id='session'",
                [],
                |r| r.get::<_, bool>(0)
            )
            .unwrap());
        assert_eq!(
            conn.query_row("PRAGMA integrity_check", [], |r| r.get::<_, String>(0))
                .unwrap(),
            "ok"
        );
    }

    #[test]
    fn incremental_files_shrink_in_small_resumable_batches() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("phone.db");
        Connection::open(&path)
            .unwrap()
            .execute_batch("PRAGMA auto_vacuum=INCREMENTAL; CREATE TABLE spare(value);")
            .unwrap();
        let db = Database::new(&path).unwrap();
        db.conn()
            .execute_batch("INSERT INTO spare VALUES(zeroblob(3145728)); DELETE FROM spare;")
            .unwrap();
        let free = db.storage_stats().unwrap().reusable_bytes;
        let calls = std::cell::Cell::new(0);
        assert_eq!(
            db.trim_free_pages(
                &|| {
                    calls.set(calls.get() + 1);
                    calls.get() == 1
                },
                dir.path()
            )
            .unwrap(),
            OptimizationStatus::InUse
        );
        let partial = db.storage_stats().unwrap().reusable_bytes;
        assert!(partial > 0 && partial < free);
        let result = db.optimize_local_storage(|| true).unwrap();
        assert_eq!(result.status, OptimizationStatus::Complete);
        assert_eq!(db.storage_stats().unwrap().reusable_bytes, 0);
        assert!(result.reclaimed_bytes > 0);
    }

    #[test]
    fn foreground_write_interrupts_vacuum_and_restores_timeout() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("test.db");
        let db = Database::new(&path).unwrap();
        db.conn()
            .execute_batch(
                "CREATE TABLE items(k INTEGER PRIMARY KEY);
            WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<20000)
            INSERT INTO items SELECT i FROM n;",
            )
            .unwrap();
        let mut maintenance = Connection::open(&path).unwrap();
        crate::lexical::register(&maintenance).unwrap();
        crate::privacy::chat::register(&maintenance).unwrap();
        snapshot_store::register(&maintenance).unwrap();
        let (start, pending) = std::sync::mpsc::sync_channel(1);
        let foreground = db.clone();
        let worker = std::thread::spawn(move || {
            pending.recv_timeout(Duration::from_secs(10)).unwrap();
            let mut writer = foreground.conn();
            let tx = writer.transaction().unwrap();
            tx.query_row("SELECT count(*) FROM items", [], |_| Ok(()))
                .unwrap();
            tx.execute("INSERT INTO items VALUES(20001)", []).unwrap();
            tx.commit().unwrap();
        });
        // SQLite can call progress while parsing the schema, before it
        // actually owns the write lock. Start the writer only after contention.
        let observer = Connection::open(&path).unwrap();
        observer.busy_timeout(Duration::ZERO).unwrap();
        let active = AtomicBool::new(false);
        let done = db
            .vacuum_while_idle(&mut maintenance, move || {
                if !active.load(Ordering::Relaxed)
                    && observer
                        .execute_batch("BEGIN IMMEDIATE; ROLLBACK;")
                        .is_err()
                {
                    active.store(true, Ordering::Relaxed);
                    start.send(()).unwrap();
                    std::thread::sleep(Duration::from_millis(100));
                }
                true
            })
            .unwrap();
        worker.join().unwrap();
        assert!(!done);
        let writer = db.conn();
        assert_eq!(
            writer
                .query_row("SELECT count(*) FROM items", [], |r| r.get::<_, i64>(0))
                .unwrap(),
            20001
        );
        assert_eq!(
            writer
                .pragma_query_value(None, "busy_timeout", |r| r.get::<_, i64>(0))
                .unwrap(),
            5000
        );
    }
}
