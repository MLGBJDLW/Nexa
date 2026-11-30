use super::{invalid, open_registered_file, FILE_PART_BYTES};
use crate::{
    db::Database,
    error::CoreError,
    evidence::EvidenceRef,
    evidence_collections::{CollectedEvidence, CollectionSummary},
    privacy::ChatPrivacyPolicy,
};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    fs::File,
    io::{BufRead, BufReader, Read, Seek, Write},
    path::Path,
};
use uuid::Uuid;

#[derive(Clone, Copy)]
struct ByteRange {
    offset: u64,
    length: u64,
}

struct RecipientPolicy {
    text: ChatPrivacyPolicy,
    excluded: globset::GlobSet,
}

impl RecipientPolicy {
    fn load(conn: &Connection) -> Result<Self, CoreError> {
        let text = ChatPrivacyPolicy::load(conn)?;
        let excluded = crate::ingest::build_glob_set(&text.config().exclude_patterns)?;
        Ok(Self { text, excluded })
    }

    fn allows_path(&self, path: &str) -> bool {
        let normalized = path.replace('\\', "/");
        !self.text.matches_protected_text(&normalized)
            && !self.excluded.is_match(&normalized)
            && !normalized
                .match_indices('/')
                .any(|(i, _)| self.excluded.is_match(&normalized[i + 1..]))
    }

    fn allows_evidence(
        &self,
        title: &str,
        content: &str,
        reference: &EvidenceRef,
    ) -> Result<bool, CoreError> {
        fn contains_protected_text(policy: &ChatPrivacyPolicy, value: &Value) -> bool {
            match value {
                Value::String(text) => policy.matches_protected_text(text),
                Value::Array(children) => {
                    children.iter().any(|v| contains_protected_text(policy, v))
                }
                Value::Object(object) => {
                    object.values().any(|v| contains_protected_text(policy, v))
                }
                _ => false,
            }
        }
        let locator = serde_json::to_value(&reference.locator)?;
        Ok(!self.text.matches_protected_text(title)
            && !self.text.matches_protected_text(content)
            && !self
                .text
                .matches_protected_text(&reference.extraction_method)
            && !self.text.matches_protected_text(&reference.status)
            && !self.text.matches_protected_text(&reference.revision)
            && !contains_protected_text(&self.text, &locator)
            && blake3::hash(content.as_bytes()).to_hex().as_str() == reference.content_hash)
    }

    fn allows_original(
        &self,
        file: &File,
        range: ByteRange,
        leaf: &str,
    ) -> Result<bool, CoreError> {
        if !self.text.config().enabled {
            return Ok(true);
        }
        // An extracted passage cannot authorize hidden XML, embedded files,
        // image pixels or unselected pages in an opaque original.
        let extension = Path::new(leaf)
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if !matches!(
            extension.as_str(),
            "txt" | "text" | "md" | "markdown" | "csv" | "tsv" | "json" | "log" | "rst"
        ) {
            return Ok(false);
        }
        if range.length == 0 {
            return Ok(true);
        }
        // The completed snapshot is anonymous and immutable while mapped. Map
        // one range so an arbitrarily long regular expression can cross lines.
        let Ok(length) = usize::try_from(range.length) else {
            return Ok(false);
        };
        let mut mapping = memmap2::MmapOptions::new();
        mapping.offset(range.offset).len(length);
        let Ok(bytes) = (unsafe { mapping.map(file) }) else {
            return Ok(false);
        };
        let Ok(text) = std::str::from_utf8(&bytes) else {
            return Ok(false);
        };
        Ok(!text
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
            && !text.starts_with("%PDF-")
            && !self.text.matches_protected_text(text))
    }
}

fn filename(path: &str) -> Option<&str> {
    path.rsplit(['/', '\\']).next().filter(|name| {
        !name.is_empty() && *name != "." && *name != ".." && !name.chars().any(char::is_control)
    })
}

fn checked_hash(hash: &str) -> Result<blake3::Hash, CoreError> {
    blake3::Hash::from_hex(hash).map_err(|_| invalid("Invalid original document digest."))
}

/// Network reads complete into private storage. Only the selected files that
/// pass the receiving device's current policy enter its SQLite transaction.
pub struct PackStage {
    items: File,
    originals: File,
    ranges: HashMap<String, ByteRange>,
}
impl PackStage {
    pub fn new(private: &Path) -> Result<Self, CoreError> {
        Ok(Self {
            items: tempfile::tempfile_in(private)?,
            originals: tempfile::tempfile_in(private)?,
            ranges: HashMap::new(),
        })
    }

    pub fn add_original(&mut self, hash: &str, mut file: File) -> Result<(), CoreError> {
        let expected = checked_hash(hash)?;
        file.rewind()?;
        let offset = self.originals.seek(std::io::SeekFrom::End(0))?;
        let mut hasher = blake3::Hasher::new();
        let mut buf = vec![0; FILE_PART_BYTES];
        loop {
            let n = file.read(&mut buf)?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
            self.originals.write_all(&buf[..n])?;
        }
        if hasher.finalize() != expected {
            return Err(invalid("Original document hash mismatch."));
        }
        let length = self.originals.stream_position()? - offset;
        self.ranges
            .insert(hash.to_owned(), ByteRange { offset, length });
        Ok(())
    }

    pub fn push(&mut self, item: &CollectedEvidence) -> Result<(), CoreError> {
        checked_hash(&item.reference.document_hash)?;
        if blake3::hash(item.content.as_bytes()).to_hex().as_str() != item.reference.content_hash {
            return Err(invalid("The evidence text changed after collection."));
        }
        serde_json::to_writer(&mut self.items, item)?;
        self.items.write_all(b"\n")?;
        Ok(())
    }

    pub fn install(
        mut self,
        db: &Database,
        host: &str,
        pack: &CollectionSummary,
    ) -> Result<(), CoreError> {
        self.items.rewind()?;
        let _guard = db.privacy_policy_guard();
        let mut conn = db.conn();
        let tx = conn.transaction()?;
        let policy = RecipientPolicy::load(&tx)?;
        tx.execute(
            "DELETE FROM pocket_pack_members WHERE host=?1 AND collection_id=?2",
            params![host, pack.id],
        )?;
        let mut checked = HashMap::new();
        let mut accepted = 0;
        if !policy.text.matches_protected_text(&pack.title)
            && !policy.text.matches_protected_text(&pack.id)
        {
            for line in BufReader::new(self.items).lines() {
                let item: CollectedEvidence = serde_json::from_str(&line?)?;
                let r = &item.reference;
                let Some(leaf) = filename(&item.path) else {
                    continue;
                };
                if !policy.allows_path(&item.path)
                    || !policy.allows_evidence(&item.title, &item.content, r)?
                {
                    continue;
                }
                // One original may have many passages, or be referenced under
                // different extensions that the phone treats differently.
                let key = (
                    r.document_hash.clone(),
                    Path::new(leaf).extension().map(|v| v.to_os_string()),
                );
                let status = match checked.entry(key) {
                    std::collections::hash_map::Entry::Occupied(entry) => *entry.get(),
                    std::collections::hash_map::Entry::Vacant(entry) => {
                        let range = self
                            .ranges
                            .get(&r.document_hash)
                            .ok_or_else(|| invalid("Missing original in evidence pack."))?;
                        *entry.insert(store_original(
                            &tx,
                            &policy,
                            &self.originals,
                            *range,
                            leaf,
                            &r.document_hash,
                        )?)
                    }
                };
                let reference = serde_json::to_string(r)?;
                tx.execute("INSERT OR IGNORE INTO pocket_evidence(host,block_id,revision,reference,title,content,original) VALUES(?1,?2,?3,?4,?5,?6,'')",
                    params![host,r.block_id.to_string(),r.revision,reference,item.title,item.content])?;
                let id: i64 = tx.query_row("SELECT id FROM pocket_evidence WHERE host=?1 AND block_id=?2 AND revision=?3 AND reference=?4",
                    params![host,r.block_id.to_string(),r.revision,reference],|row|row.get(0))?;
                bind_original(&tx, id, leaf, status, &r.document_hash, None)?;
                tx.execute(
                    "INSERT OR IGNORE INTO pocket_pack_members VALUES(?1,?2,?3,?4)",
                    params![host, pack.id, pack.title, id],
                )?;
                accepted += 1;
            }
        }
        if accepted == 0 {
            return Err(invalid(
                "No evidence in this pack is available under the phone's privacy settings.",
            ));
        }
        remove_unreferenced(&tx)?;
        tx.commit()?;
        Ok(())
    }
}

fn store_original(
    conn: &Connection,
    policy: &RecipientPolicy,
    mut file: &File,
    range: ByteRange,
    leaf: &str,
    hash: &str,
) -> Result<&'static str, CoreError> {
    if !policy.allows_original(file, range, leaf)? {
        return Ok("protected");
    }
    if conn.execute(
        "INSERT OR IGNORE INTO pocket_originals(hash) VALUES(?1)",
        [hash],
    )? == 0
    {
        return Ok("available");
    }
    file.seek(std::io::SeekFrom::Start(range.offset))?;
    let mut file = file.take(range.length);
    let mut hasher = blake3::Hasher::new();
    let mut bytes = vec![0; FILE_PART_BYTES];
    let mut insert =
        conn.prepare("INSERT INTO pocket_original_parts(hash,part,data) VALUES(?1,?2,?3)")?;
    for part in 0_i64.. {
        let n = file.read(&mut bytes)?;
        if n == 0 {
            break;
        }
        hasher.update(&bytes[..n]);
        insert.execute(params![hash, part, &bytes[..n]])?;
    }
    if hasher.finalize() != checked_hash(hash)? {
        return Err(invalid("Original document hash mismatch."));
    }
    Ok("available")
}

fn bind_original(
    conn: &Connection,
    id: i64,
    leaf: &str,
    status: &str,
    hash: &str,
    legacy: Option<&str>,
) -> Result<(), CoreError> {
    conn.execute("INSERT INTO pocket_files(evidence_id,token,leaf,status,hash,legacy_path) VALUES(?1,?2,?3,?4,?5,?6)
        ON CONFLICT(evidence_id) DO UPDATE SET token=CASE WHEN pocket_files.hash IS excluded.hash AND pocket_files.status=excluded.status AND pocket_files.leaf=excluded.leaf THEN pocket_files.token ELSE excluded.token END,leaf=excluded.leaf,status=excluded.status,hash=excluded.hash,legacy_path=excluded.legacy_path",
        params![id,Uuid::new_v4().to_string(),leaf,status,(status=="available").then_some(hash),legacy])?;
    Ok(())
}

fn remove_unreferenced(conn: &Connection) -> Result<(), CoreError> {
    conn.execute("DELETE FROM pocket_evidence WHERE NOT EXISTS(SELECT 1 FROM pocket_pack_members m WHERE m.evidence_id=pocket_evidence.id)", [])?;
    conn.execute("DELETE FROM pocket_originals WHERE NOT EXISTS(SELECT 1 FROM pocket_files f WHERE f.hash=pocket_originals.hash)", [])?;
    Ok(())
}

fn legacy_name<'a>(path: &'a str, hash: &str) -> Option<&'a str> {
    checked_hash(hash).ok()?;
    let full = path.strip_prefix("Inbox/")?;
    let leaf = full.strip_prefix(hash)?.strip_prefix('-')?;
    (filename(leaf) == Some(leaf)).then_some(leaf)
}

/// Runs inside v167's migration transaction. Stale text and FTS postings are
/// removed before any reader sees the upgraded database.
pub(crate) fn review_legacy_pocket_rows(conn: &Connection) -> Result<(), CoreError> {
    if !conn.query_row("SELECT EXISTS(SELECT 1 FROM pocket_evidence)", [], |row| {
        row.get::<_, bool>(0)
    })? {
        return Ok(());
    }
    let policy = RecipientPolicy::load(conn)?;
    // v166 kept the phone's Inbox leaf but lost the host source path. No
    // path exclusion (including defaults) can be proven against that path.
    if !policy.text.config().exclude_patterns.is_empty() {
        conn.execute("DELETE FROM pocket_evidence", [])?;
        return Ok(());
    }
    let mut members =
        conn.prepare("SELECT DISTINCT collection_id,title FROM pocket_pack_members")?;
    let names = members
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
        .collect::<Result<Vec<_>, _>>()?;
    for (id, title) in names {
        if policy.text.matches_protected_text(&id) || policy.text.matches_protected_text(&title) {
            conn.execute(
                "DELETE FROM pocket_pack_members WHERE collection_id=?1 AND title=?2",
                params![id, title],
            )?;
        }
    }
    let mut after = 0i64;
    loop {
        let row=conn.query_row("SELECT id,reference,title,content,original FROM pocket_evidence WHERE id>?1 ORDER BY id LIMIT 1",[after],|r| Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,String>(3)?,r.get::<_,String>(4)?))).optional()?;
        let Some((id, raw, title, content, path)) = row else {
            break;
        };
        after = id;
        let r: Option<EvidenceRef> = serde_json::from_str(&raw).ok();
        if let Some(r) = r {
            if let Some(leaf) = legacy_name(&path, &r.document_hash) {
                if policy.allows_path(leaf) && policy.allows_evidence(&title, &content, &r)? {
                    bind_original(conn, id, leaf, "unavailable", &r.document_hash, Some(&path))?;
                    conn.execute("UPDATE pocket_evidence SET original='' WHERE id=?1", [id])?;
                    continue;
                }
            }
        }
        conn.execute("DELETE FROM pocket_evidence WHERE id=?1", [id])?;
    }
    remove_unreferenced(conn)
}

/// v166 also used this Inbox for explicit user imports. Preserve that file
/// ownership. Only a hash-verified copy may become an original in the pack.
pub fn migrate_pocket_originals(db: &Database, workspace: &Path) -> Result<(), CoreError> {
    let _guard = db.privacy_policy_guard();
    let mut conn = db.conn();
    let tx = conn.transaction()?;
    if !tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM pocket_files WHERE legacy_path IS NOT NULL)",
        [],
        |r| r.get::<_, bool>(0),
    )? {
        return Ok(());
    }
    let policy = RecipientPolicy::load(&tx)?;
    loop {
        let row=tx.query_row("SELECT f.evidence_id,f.leaf,f.legacy_path,json_extract(e.reference,'$.documentHash') FROM pocket_files f JOIN pocket_evidence e ON e.id=f.evidence_id WHERE f.legacy_path IS NOT NULL LIMIT 1",[],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,String>(3)?))).optional()?;
        let Some((_, leaf, path, hash)) = row else {
            break;
        };
        let mut status = "unavailable";
        if legacy_name(&path, &hash) == Some(&leaf) {
            if let Ok(mut file) = open_registered_file(workspace, Path::new(&path)) {
                if file.metadata()?.is_file() {
                    // Copy the editable user file before mapping or evaluating
                    // it. A user may have modified it since the old import.
                    let mut private = tempfile::tempfile_in(
                        workspace
                            .parent()
                            .ok_or_else(|| invalid("Missing private phone directory."))?,
                    )?;
                    std::io::copy(&mut file, &mut private)?;
                    private.rewind()?;
                    let mut hasher = blake3::Hasher::new();
                    hasher.update_reader(&mut private)?;
                    if hasher.finalize() == checked_hash(&hash)? {
                        let range = ByteRange {
                            offset: 0,
                            length: private.metadata()?.len(),
                        };
                        status = store_original(&tx, &policy, &private, range, &leaf, &hash)?;
                    }
                }
            }
        }
        tx.execute("UPDATE pocket_files SET status=?1, hash=?2, legacy_path=NULL WHERE legacy_path=?3 AND evidence_id IN (SELECT id FROM pocket_evidence WHERE json_extract(reference,'$.documentHash')=?4)",params![status,(status=="available").then_some(&hash),path,hash])?;
    }
    tx.commit()?;
    Ok(())
}

pub fn pocket_packs(db: &Database) -> Result<Value, CoreError> {
    let _guard = db.privacy_policy_guard();
    let conn = db.conn();
    let mut stmt=conn.prepare("SELECT host,collection_id,title,count(*) FROM pocket_pack_members GROUP BY host,collection_id,title ORDER BY title")?;
    let rows=stmt.query_map([],|r|Ok(json!({"host":r.get::<_,String>(0)?,"id":r.get::<_,String>(1)?,"title":r.get::<_,String>(2)?,"count":r.get::<_,i64>(3)?})))?.collect::<Result<Vec<_>,_>>()?;
    Ok(json!(rows))
}

pub fn remove_pack(db: &Database, host: &str, pack: &str) -> Result<(), CoreError> {
    let _guard = db.privacy_policy_guard();
    let mut conn = db.conn();
    let tx = conn.transaction()?;
    tx.execute(
        "DELETE FROM pocket_pack_members WHERE host=?1 AND collection_id=?2",
        params![host, pack],
    )?;
    remove_unreferenced(&tx)?;
    tx.commit()?;
    Ok(())
}

pub fn pocket_search(db: &Database, query: &str, offset: u32) -> Result<Vec<Value>, CoreError> {
    let term = crate::lexical::query(query);
    if !query.trim().is_empty() && term.is_empty() {
        return Ok(Vec::new());
    }
    let _guard = db.privacy_policy_guard();
    let conn = db.conn();
    let columns =
        "SELECT e.id,e.reference,e.title,substr(e.content,1,3000),p.leaf,p.token,p.status,e.host";
    let from = if query.trim().is_empty() {
        "FROM pocket_evidence e JOIN pocket_files p ON p.evidence_id=e.id ORDER BY e.id DESC LIMIT 20 OFFSET ?2"
    } else {
        "FROM pocket_evidence_fts f JOIN pocket_evidence e ON e.id=f.rowid JOIN pocket_files p ON p.evidence_id=e.id WHERE pocket_evidence_fts MATCH ?1 ORDER BY rank,e.id LIMIT 20 OFFSET ?2"
    };
    let mut stmt = conn.prepare(&format!("{columns} {from}"))?;
    let mut rows = stmt.query(params![term, offset])?;
    let mut result = Vec::new();
    while let Some(row) = rows.next()? {
        let leaf: String = row.get(4)?;
        let token: String = row.get(5)?;
        let status: String = row.get(6)?;
        result.push(json!({"id":row.get::<_,i64>(0)?,"reference":serde_json::from_str::<Value>(&row.get::<_,String>(1)?)?,"title":row.get::<_,String>(2)?,"content":row.get::<_,String>(3)?,"path":(status=="available").then(||format!("pocket://{token}/{leaf}")),"originalStatus":status,"host":row.get::<_,String>(7)?}));
    }
    Ok(result)
}

fn resolve_original(conn: &Connection, path: &str) -> Result<Option<String>, CoreError> {
    let Some((token, leaf)) = path
        .strip_prefix("pocket://")
        .and_then(|p| p.split_once('/'))
    else {
        return Ok(None);
    };
    if Uuid::parse_str(token).is_err() || filename(leaf) != Some(leaf) {
        return Ok(None);
    }
    Ok(conn
        .query_row(
            "SELECT hash FROM pocket_files WHERE token=?1 AND leaf=?2 AND status='available'",
            params![token, leaf],
            |r| r.get(0),
        )
        .optional()?)
}

pub fn pocket_original_available(db: &Database, path: &str) -> Result<bool, CoreError> {
    let _guard = db.privacy_policy_guard();
    Ok(resolve_original(&db.conn(), path)?.is_some())
}

pub fn open_pocket_original(db: &Database, path: &str, private: &Path) -> Result<File, CoreError> {
    let mut result = tempfile::tempfile_in(private)?;
    {
        // A WAL reader can assemble the original while a policy change commits.
        // Never hand that snapshot to the renderer without rechecking its token.
        let conn = db.conn();
        let tx = conn.unchecked_transaction()?;
        let hash = resolve_original(&tx, path)?
            .ok_or_else(|| invalid("This offline original is no longer available."))?;
        let mut hasher = blake3::Hasher::new();
        {
            let mut stmt =
                tx.prepare("SELECT data FROM pocket_original_parts WHERE hash=?1 ORDER BY part")?;
            let mut rows = stmt.query([&hash])?;
            while let Some(row) = rows.next()? {
                let bytes = row
                    .get_ref(0)?
                    .as_blob()
                    .map_err(|_| invalid("Invalid offline original."))?;
                hasher.update(bytes);
                result.write_all(bytes)?;
            }
        }
        if hasher.finalize() != checked_hash(&hash)? {
            return Err(invalid("Offline original verification failed."));
        }
        tx.commit()?;
    }
    if !pocket_original_available(db, path)? {
        return Err(invalid("This offline original is no longer available."));
    }
    result.rewind()?;
    Ok(result)
}
