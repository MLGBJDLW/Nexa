//! Database-page protection for the live application, including chat indexes.
//! Fixtures, imports and the in-memory schema template can still open plain
//! SQLite explicitly. No SQL statement or diagnostic contains the key.
use crate::{db::Database, error::CoreError};
use rusqlite::Connection;
use std::path::Path;

pub(crate) fn unlock(conn: &Connection, path: &Path) -> rusqlite::Result<()> {
    #[cfg(any(windows, target_os = "android"))]
    {
        let key = codec::sidecar(path, ".key");
        if key
            .try_exists()
            .map_err(|_| rusqlite::Error::InvalidQuery)?
        {
            let material =
                codec::read_key(path, &key).map_err(|_| rusqlite::Error::InvalidQuery)?;
            codec::apply(conn, &material)?;
        }
    }
    #[cfg(not(any(windows, target_os = "android")))]
    let _ = (conn, path);
    Ok(())
}

pub(crate) fn state(path: Option<&Path>) -> Option<&'static str> {
    #[cfg(any(windows, target_os = "android"))]
    if let Some(path) = path {
        return Some(if codec::sidecar(path, ".key").exists() {
            "encrypted"
        } else if codec::sidecar(path, ".key.pending").exists() {
            "pending"
        } else if codec::sidecar(path, ".key.deferred").exists() {
            "deferred"
        } else {
            "legacy"
        });
    }
    let _ = path;
    None
}

impl Database {
    /// Production entry point. Existing plaintext stores remain usable until
    /// their owner requests the offline conversion from storage settings.
    pub fn open_private(path: impl AsRef<Path>) -> Result<Self, CoreError> {
        #[cfg(any(windows, target_os = "android"))]
        {
            let path = path.as_ref();
            let _lock = codec::startup_lock(path)?;
            if let Err(error) = codec::prepare(path) {
                // A busy writer, a failed check or insufficient space leaves
                // the original plaintext store untouched. Let its owner
                // cancel or retry in Settings. An encrypted file can never
                // enter this path, even with a lost or corrupt key.
                if codec::sidecar(path, ".key").try_exists()?
                    || !codec::sidecar(path, ".key.pending").try_exists()?
                    || !codec::plaintext(path).unwrap_or(false)
                {
                    return Err(error);
                }
                tracing::warn!("Offline database protection deferred. The original plaintext file remains active.");
                std::fs::rename(
                    codec::sidecar(path, ".key.pending"),
                    codec::sidecar(path, ".key.deferred"),
                )?;
            }
            Self::new(path)
        }
        #[cfg(not(any(windows, target_os = "android")))]
        Self::new(path)
    }

    /// A pending key can be created or revoked while readers are live.
    /// No active handle is ever switched underneath an application session.
    pub fn schedule_database_protection(&self, enabled: bool) -> Result<(), CoreError> {
        #[cfg(any(windows, target_os = "android"))]
        if let Some(path) = self.db_path() {
            let _guard = codec::startup_lock(path)?;
            if codec::sidecar(path, ".key").try_exists()? {
                return Err(CoreError::Conflict(
                    "This database is already protected.".into(),
                ));
            }
            let pending = codec::sidecar(path, ".key.pending");
            let deferred = codec::sidecar(path, ".key.deferred");
            if deferred.try_exists()? && codec::plaintext(path)? {
                std::fs::remove_file(deferred)?;
            }
            if enabled {
                if !pending.try_exists()? {
                    codec::create_key(path, &pending)?;
                }
                codec::read_key(path, &pending)?;
            } else if pending.try_exists()? && codec::plaintext(path)? {
                std::fs::remove_file(pending)?;
            }
            return Ok(());
        }
        let _ = enabled;
        Err(CoreError::InvalidInput(
            "Device-bound database encryption unavailable.".into(),
        ))
    }
}

#[cfg(any(windows, target_os = "android"))]
mod codec {
    use super::*;
    use crate::control_history::{open, seal};
    use aes_gcm::aead::{rand_core::RngCore, OsRng};
    use std::{
        fs::{self, File, OpenOptions},
        io::{Read, Write},
        path::PathBuf,
    };
    use tempfile::NamedTempFile;

    pub(super) fn sidecar(path: &Path, suffix: &str) -> PathBuf {
        let mut name = path.as_os_str().to_owned();
        name.push(suffix);
        PathBuf::from(name)
    }
    fn filename(path: &Path) -> Result<&str, CoreError> {
        path.file_name()
            .and_then(|s| s.to_str())
            .ok_or_else(unavailable)
    }
    fn parent(path: &Path) -> &Path {
        path.parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."))
    }
    fn unavailable() -> CoreError {
        CoreError::Internal(
            "Cannot open protected database. Keep the original key file and device account.".into(),
        )
    }
    pub(super) fn startup_lock(path: &Path) -> Result<File, CoreError> {
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .read(true)
            .open(sidecar(path, ".protection.lock"))?;
        lock.try_lock()
            .map_err(|_| CoreError::Conflict("Database preparation already in progress.".into()))?;
        Ok(lock)
    }
    pub(super) fn create_key(path: &Path, dest: &Path) -> Result<(), CoreError> {
        let mut random = [0u8; 32];
        OsRng
            .try_fill_bytes(&mut random)
            .map_err(|_| unavailable())?;
        use std::fmt::Write as _;
        let mut raw = String::with_capacity(67);
        raw.push_str("x'");
        for byte in random {
            write!(&mut raw, "{byte:02x}").map_err(|_| unavailable())?;
        }
        raw.push('\'');
        let sealed = seal("database", filename(path)?, "sqlcipher.1", &raw)?;
        let mut temp = NamedTempFile::new_in(parent(path))?;
        temp.write_all(sealed.as_bytes())?;
        temp.as_file().sync_all()?;
        temp.persist_noclobber(dest).map_err(|e| e.error)?;
        sync_directory(path)?;
        Ok(())
    }

    pub(super) fn read_key(path: &Path, key: &Path) -> Result<String, CoreError> {
        if fs::metadata(key)?.len() > 8192 {
            return Err(unavailable());
        }
        let raw = open(
            "database",
            filename(path)?,
            "sqlcipher.1",
            &fs::read_to_string(key)?,
        )?;
        if raw.len() != 67
            || !raw.starts_with("x'")
            || !raw.ends_with('\'')
            || !raw.as_bytes()[2..66].iter().all(u8::is_ascii_hexdigit)
        {
            return Err(unavailable());
        }
        Ok(raw)
    }

    pub(super) fn apply(conn: &Connection, key: &str) -> rusqlite::Result<()> {
        // SAFETY: the connection is exclusively used during setup. SQLCipher
        // consumes the length-delimited key synchronously and retains no
        // pointer into the caller's string.
        let status = unsafe {
            rusqlite::ffi::sqlite3_key(conn.handle(), key.as_ptr().cast(), key.len() as i32)
        };
        if status != rusqlite::ffi::SQLITE_OK {
            return Err(rusqlite::Error::InvalidQuery);
        }
        conn.query_row("SELECT count(*) FROM sqlite_schema", [], |_| Ok(()))?;
        conn.execute_batch("PRAGMA temp_store=MEMORY;")?;
        Ok(())
    }

    pub(super) fn plaintext(path: &Path) -> std::io::Result<bool> {
        let mut header = [0u8; 16];
        File::open(path)?.read_exact(&mut header)?;
        Ok(header == *b"SQLite format 3\0")
    }
    fn sync_directory(path: &Path) -> std::io::Result<()> {
        #[cfg(unix)]
        File::open(parent(path))?.sync_all()?;
        let _ = path;
        Ok(())
    }
    fn register(conn: &Connection) -> Result<(), CoreError> {
        crate::lexical::register(conn)?;
        crate::privacy::chat::register(conn)?;
        crate::snapshot_store::register(conn)?;
        crate::control_history::register(conn)?;
        crate::search::quantized::register(conn)?;
        Ok(())
    }
    fn check(conn: &Connection) -> Result<(), CoreError> {
        let version: String = conn.query_row("PRAGMA cipher_version", [], |r| r.get(0))?;
        if version.is_empty()
            || conn.query_row("PRAGMA quick_check", [], |r| r.get::<_, String>(0))? != "ok"
        {
            return Err(unavailable());
        }
        Ok(())
    }

    pub(super) fn prepare(path: &Path) -> Result<(), CoreError> {
        let key = sidecar(path, ".key");
        let pending = sidecar(path, ".key.pending");
        if key.try_exists()? {
            // Never create a blank replacement when backups have lost the DB.
            if !path.try_exists()? || fs::metadata(path)?.len() < 16 {
                return Err(unavailable());
            }
            return Ok(());
        }
        let empty = !path.try_exists()? || fs::metadata(path)?.len() == 0;
        if empty && !pending.try_exists()? {
            create_key(path, &pending)?;
        }
        if !pending.try_exists()? {
            if !plaintext(path)? {
                return Err(unavailable());
            }
            return Ok(());
        }
        let material = read_key(path, &pending)?;
        if empty {
            let conn = Connection::open(path)?;
            apply(&conn, &material)?;
            #[cfg(target_os = "android")]
            conn.execute_batch("PRAGMA auto_vacuum=INCREMENTAL;")?;
            conn.execute_batch("PRAGMA user_version=0;")?;
            check(&conn)?;
        } else if plaintext(path)? {
            // Any error leaves the original database in place. Do not launch
            // with a plaintext fallback after a failed or interrupted swap.
            convert(path, &material)?;
        } else {
            // Power loss after the atomic DB replacement but before key rename.
            let conn =
                Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
            apply(&conn, &material)?;
            register(&conn)?;
            check(&conn)?;
        }
        fs::rename(pending, key)?;
        sync_directory(path)?;
        Ok(())
    }

    fn convert(path: &Path, key: &str) -> Result<(), CoreError> {
        let directory = parent(path);
        let source =
            Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        register(&source)?;
        source.busy_timeout(std::time::Duration::from_millis(400))?;
        let pages: u64 = source.query_row(
            "SELECT page_count*page_size FROM pragma_page_count(),pragma_page_size()",
            [],
            |r| r.get(0),
        )?;
        if crate::storage_optimization::available_bytes(directory)?
            < pages.saturating_mul(2).saturating_add(32 << 20)
        {
            return Err(CoreError::Conflict(
                "Not enough free space for database protection.".into(),
            ));
        }
        // Convert before opening any WAL lanes. The application lock excludes
        // a second startup, and SQLite must acquire an exclusive file lock.
        source.execute_batch("PRAGMA temp_store=MEMORY;PRAGMA locking_mode=EXCLUSIVE;")?;
        let mode: String = source.query_row("PRAGMA journal_mode=DELETE", [], |r| r.get(0))?;
        if mode != "delete" {
            return Err(CoreError::Conflict("Database is busy.".into()));
        }
        source.execute_batch("BEGIN EXCLUSIVE; COMMIT;")?;
        let stage = NamedTempFile::new_in(directory)?.into_temp_path();
        let name = stage.to_str().ok_or_else(unavailable)?;
        source.execute(
            "ATTACH DATABASE ?1 AS protected_store KEY ?2",
            rusqlite::params![name, key],
        )?;
        let vacuum: i64 = source.query_row("PRAGMA auto_vacuum", [], |r| r.get(0))?;
        source.execute_batch(&format!("PRAGMA protected_store.auto_vacuum={vacuum};"))?;
        source.query_row("SELECT sqlcipher_export('protected_store')", [], |_| Ok(()))?;
        for pragma in ["application_id", "user_version"] {
            let value: i64 =
                source.query_row(&format!("PRAGMA main.{pragma}"), [], |r| r.get(0))?;
            source.execute_batch(&format!("PRAGMA protected_store.{pragma}={value};"))?;
        }
        let mismatch:bool=source.query_row("SELECT EXISTS(
            SELECT 1 FROM main.messages m LEFT JOIN protected_store.messages d ON m.id=d.id
            WHERE d.id IS NULL OR m.content IS NOT d.content OR m.thinking IS NOT d.thinking OR m.artifacts_json IS NOT d.artifacts_json
        ) OR (SELECT COUNT(*) FROM messages)!=(SELECT COUNT(*) FROM protected_store.messages)",[],|r|r.get(0))?;
        if mismatch {
            return Err(unavailable());
        }
        source.execute_batch("DETACH DATABASE protected_store")?;
        if plaintext(&stage)? {
            return Err(unavailable());
        }
        {
            let dest =
                Connection::open_with_flags(&*stage, rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE)?;
            apply(&dest, key)?;
            register(&dest)?;
            // Rebuild the external-content FTS projection. SQLCipher's table
            // copy can renumber implicit chunk rowids when there were holes.
            dest.execute_batch(
                "INSERT INTO fts_chunks(fts_chunks) VALUES('rebuild');
                                INSERT INTO fts_messages(fts_messages) VALUES('integrity-check');",
            )?;
            check(&dest)?;
            dest.close().map_err(|(_, e)| e)?;
        }
        File::options()
            .read(true)
            .write(true)
            .open(&stage)?
            .sync_all()?;
        source.close().map_err(|(_, e)| e)?;
        if ["-wal", "-journal", "-shm"]
            .iter()
            .any(|name| sidecar(path, name).exists())
        {
            return Err(CoreError::Conflict(
                "Database still has open journals.".into(),
            ));
        }
        stage.persist(path).map_err(|e| e.error)?;
        sync_directory(path)?;
        Ok(())
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::fs;

    fn populate(db: &Database) {
        db.conn().execute_batch("INSERT INTO conversations(id,provider,model) VALUES('room','p','m');
            INSERT INTO messages(id,conversation_id,role,content,thinking) VALUES
            ('msg','room','assistant','quartzsecrettest goldenleaf','only the owner sees this text');").unwrap();
    }
    fn inspect(db: &Database, path: &Path) {
        for disk in [path.to_path_buf(), codec::sidecar(path, "-wal")] {
            if disk.exists() {
                let bytes = fs::read(disk).unwrap();
                for secret in [
                    "quartzsecrettest",
                    "goldenleaf",
                    "only the owner sees this text",
                ] {
                    assert!(!bytes.windows(secret.len()).any(|w| w == secret.as_bytes()));
                }
            }
        }
        assert_eq!(
            db.read_only_lane().unwrap().get_messages("room").unwrap()[0].content,
            "quartzsecrettest goldenleaf"
        );
        assert_eq!(db.search_conversations("goldenleaf", 10).unwrap().len(), 1);
        assert_eq!(db.storage_stats().unwrap().protection, Some("encrypted"));
        assert!(Connection::open(path)
            .unwrap()
            .query_row("SELECT count(*) FROM messages", [], |r| r.get::<_, i64>(0))
            .is_err());
    }
    #[test]
    fn encrypted_chat_and_index_require_the_original_sealed_key() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("private.db");
        let db = Database::open_private(&path).unwrap();
        populate(&db);
        inspect(&db, &path);
        drop(db);
        let key = codec::sidecar(&path, ".key");
        let backup = fs::read(&key).unwrap();
        fs::write(&key, b"invalid").unwrap();
        assert!(Database::open_private(&path).is_err());
        fs::remove_file(&key).unwrap();
        assert!(Database::open_private(&path).is_err());
        fs::write(codec::sidecar(&path, ".key.pending"), backup).unwrap();
        let db = Database::open_private(&path).unwrap();
        inspect(&db, &path);
        db.optimize_local_storage(|| true).unwrap();
        inspect(&db, &path);
    }
    #[test]
    fn truncated_protected_database_cannot_turn_into_an_empty_chat_store() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("sealed.db");
        drop(Database::open_private(&path).unwrap());
        fs::write(&path, []).unwrap();
        assert!(Database::open_private(&path).is_err());
        assert_eq!(fs::metadata(&path).unwrap().len(), 0);
    }

    #[test]
    fn failed_offline_conversion_preserves_the_plaintext_source_and_allows_retry() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("upgrade.db");
        let db = Database::new(&path).unwrap();
        populate(&db);
        db.schedule_database_protection(true).unwrap();
        drop(db);
        fs::write(codec::sidecar(&path, ".key.pending"), b"incomplete").unwrap();
        let db = Database::open_private(&path).unwrap();
        assert_eq!(db.storage_stats().unwrap().protection, Some("deferred"));
        assert_eq!(db.get_messages("room").unwrap().len(), 1);
        db.schedule_database_protection(false).unwrap();
        assert_eq!(db.storage_stats().unwrap().protection, Some("legacy"));
    }
    #[test]
    fn offline_encryption_preserves_search_content_and_handles_cancel() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("upgrade.db");
        let db = Database::new(&path).unwrap();
        populate(&db);
        assert_eq!(db.storage_stats().unwrap().protection, Some("legacy"));
        db.schedule_database_protection(true).unwrap();
        assert_eq!(db.storage_stats().unwrap().protection, Some("pending"));
        db.schedule_database_protection(false).unwrap();
        drop(db);
        let db = Database::open_private(&path).unwrap();
        assert!(codec::plaintext(&path).unwrap());
        db.schedule_database_protection(true).unwrap();
        assert!(db.read_only_lane().unwrap().get_messages("room").is_ok());
        drop(db);
        let db = Database::open_private(&path).unwrap();
        inspect(&db, &path);
        drop(db);
        inspect(&Database::open_private(&path).unwrap(), &path);
    }
}
