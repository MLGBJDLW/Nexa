//! Deliberate, user-selected transfers. A receiving host keeps its own provider,
//! tool policy and execution state. Only visible conversation content travels.
use crate::{db::Database, error::CoreError};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use uuid::Uuid;

pub fn invalid(message: &str) -> CoreError {
    CoreError::InvalidInput(message.into())
}

pub fn pins(
    db: &Database,
    migrate: &[String],
    change: Option<(&str, bool)>,
) -> Result<Vec<String>, CoreError> {
    let mut conn = db.conn();
    let tx = conn.transaction()?;
    for id in migrate {
        tx.execute("INSERT OR IGNORE INTO conversation_pins SELECT id FROM conversations WHERE id=?1 AND parent_conversation_id IS NULL", [id])?;
    }
    if let Some((id, pinned)) = change {
        if pinned {
            tx.execute("INSERT OR IGNORE INTO conversation_pins SELECT id FROM conversations WHERE id=?1 AND parent_conversation_id IS NULL", [id])?;
        } else {
            tx.execute(
                "DELETE FROM conversation_pins WHERE conversation_id=?1",
                [id],
            )?;
        }
    }
    let result = tx
        .prepare("SELECT conversation_id FROM conversation_pins ORDER BY conversation_id")?
        .query_map([], |row| row.get(0))?
        .collect::<Result<Vec<_>, _>>()?;
    tx.commit()?;
    Ok(result)
}

/// Resolve a paired reader under a registered workspace. Open through directory
/// handles so a renamed directory cannot redirect reads outside the grant.
pub fn open_paired_file(
    db: &Database,
    raw: &str,
) -> Result<(std::fs::File, std::path::PathBuf), CoreError> {
    use cap_primitives::{ambient_authority, fs};
    use std::path::{Component, Path, PathBuf};
    let request = Path::new(raw);
    if raw.is_empty()
        || raw.contains('\0')
        || request
            .components()
            .any(|p| matches!(p, Component::ParentDir))
    {
        return Err(invalid("Choose a workspace file."));
    }
    let mut roots: Vec<PathBuf> = db
        .list_sources()?
        .into_iter()
        .map(|s| s.root_path.into())
        .collect();
    roots.extend(
        db.list_projects()?
            .into_iter()
            .flat_map(|p| p.workspace_roots.unwrap_or_default())
            .map(PathBuf::from),
    );
    {
        let conn = db.conn();
        let mut stmt =
            conn.prepare("SELECT json_extract(record_json,'$.path') FROM chat_worktrees")?;
        roots.extend(
            stmt.query_map([], |r| r.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?
                .into_iter()
                .map(PathBuf::from),
        );
    }
    roots.push(std::env::temp_dir().join("nexa/generated-image-previews"));
    let mut found = None;
    for root in roots {
        let Ok(canonical) = std::fs::canonicalize(&root) else {
            continue;
        };
        let relative = if request.is_absolute() {
            match request
                .strip_prefix(&root)
                .or_else(|_| request.strip_prefix(&canonical))
            {
                Ok(p) => p,
                Err(_) => continue,
            }
        } else {
            request
        };
        if relative
            .components()
            .any(|p| !matches!(p, Component::Normal(_)))
        {
            continue;
        }
        let Ok(dir) = fs::open_ambient_dir(&canonical, ambient_authority()) else {
            continue;
        };
        let Ok(file) = fs::open(
            &dir,
            relative,
            fs::OpenOptions::new()
                .read(true)
                ._cap_fs_ext_follow(fs::FollowSymlinks::No),
        ) else {
            continue;
        };
        if !file.metadata()?.is_file() {
            continue;
        }
        let path = canonical.join(relative);
        if let Some((_, previous)) = &found {
            if *previous == path {
                continue;
            }
            return Err(invalid("Choose the full path from the indexed source."));
        }
        found = Some((file, path));
    }
    found.ok_or_else(|| {
        invalid("Choose a regular file in a registered source or project workspace.")
    })
}

pub fn open_evidence_original(
    db: &Database,
    path: &str,
    expected: &str,
) -> Result<std::fs::File, CoreError> {
    use cap_primitives::{ambient_authority, fs};
    use std::path::{Component, Path};
    let source:String=db.conn().query_row("SELECT s.root_path FROM documents d JOIN sources s ON s.id=d.source_id WHERE d.path=?1 AND d.content_hash=?2 LIMIT 1",params![path,expected],|r|r.get(0)).optional()?.ok_or_else(||invalid("The cited original is no longer indexed at this revision."))?;
    let root = Path::new(&source);
    let relative = Path::new(path)
        .strip_prefix(root)
        .map_err(|_| invalid("The indexed document is outside its source."))?;
    if relative
        .components()
        .any(|part| !matches!(part, Component::Normal(_)))
    {
        return Err(invalid("Invalid indexed document path."));
    }
    let parent = fs::open_ambient_dir(root, ambient_authority())?;
    let file = fs::open(
        &parent,
        relative,
        fs::OpenOptions::new()
            .read(true)
            ._cap_fs_ext_follow(fs::FollowSymlinks::No),
    )?;
    if !file.metadata()?.is_file() {
        return Err(invalid("Choose a regular document."));
    }
    Ok(file)
}
pub fn is_pinned(db: &Database, id: &str) -> Result<bool, CoreError> {
    Ok(db.conn().query_row(
        "SELECT EXISTS(SELECT 1 FROM conversation_pins WHERE conversation_id=?1)",
        [id],
        |r| r.get(0),
    )?)
}

pub fn acknowledge_offer(db: &Database, owner: &str, id: &str) -> Result<(), CoreError> {
    db.conn().execute(
        "DELETE FROM workspace_offers WHERE id=?1 AND device_id=?2",
        [id, owner],
    )?;
    Ok(())
}

pub fn forget_device(db: &Database, device: &str) -> Result<(), CoreError> {
    let mut conn = db.conn();
    let tx = conn.transaction()?;
    tx.execute("DELETE FROM workspace_offers WHERE device_id=?1", [device])?;
    tx.execute(
        "DELETE FROM workspace_asset_inbox WHERE sender=?1",
        [device],
    )?;
    tx.commit()?;
    Ok(())
}

pub fn offers(db: &Database, device: &str) -> Result<Value, CoreError> {
    let conn = db.conn();
    let mut stmt = conn
        .prepare("SELECT id,title FROM workspace_offers WHERE device_id=?1 ORDER BY rowid DESC")?;
    let rows = stmt
        .query_map([device], |r| {
            Ok(json!({"id":r.get::<_,String>(0)?,"title":r.get::<_,String>(1)?}))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(json!(rows))
}

pub fn offer_pack(db: &Database, device: &str, kind: &str, id: &str) -> Result<String, CoreError> {
    let (title, sources) = match kind {
        "project" => {
            let p = db.get_project(id)?;
            let mut scope = p.source_scope.unwrap_or_default();
            if scope.is_empty() {
                let roots = p.workspace_roots.unwrap_or_default();
                scope = db
                    .list_sources()?
                    .into_iter()
                    .filter(|s| {
                        roots
                            .iter()
                            .any(|root| std::path::Path::new(&s.root_path).starts_with(root))
                    })
                    .map(|s| s.id)
                    .collect();
            }
            if scope.is_empty() {
                return Err(invalid(
                    "Select knowledge sources in this project's scope before sending a pack.",
                ));
            }
            (p.name, serde_json::to_string(&scope)?)
        }
        "collection" => (
            db.conn().query_row(
                "SELECT title FROM evidence_collections WHERE id=?1",
                [id],
                |r| r.get(0),
            )?,
            String::new(),
        ),
        _ => return Err(invalid("Choose a collection or project.")),
    };
    let mut conn = db.conn();
    let tx = conn.transaction()?;
    let offer = Uuid::new_v4().to_string();
    tx.execute(
        "DELETE FROM workspace_offers WHERE device_id=?1 AND kind=?2 AND source_id=?3",
        params![device, kind, id],
    )?;
    tx.execute(
        "INSERT INTO workspace_offers(id,device_id,kind,source_id,title) VALUES(?1,?2,?3,?4,?5)",
        params![offer, device, kind, id, title],
    )?;
    let rows = if kind == "project" {
        tx.execute("INSERT INTO workspace_offer_items(offer,block_id,revision,document_hash,block_hash)
        SELECT ?1,c.id,d.index_revision,d.content_hash,c.content_hash FROM documents d JOIN chunks c ON c.document_id=d.id
        WHERE d.source_id IN(SELECT value FROM json_each(?2)) AND c.chunk_index>=0 ORDER BY d.id,c.chunk_index",params![offer,sources])?
    } else {
        tx.execute("INSERT INTO workspace_offer_items(offer,block_id,revision,document_hash,block_hash)
        SELECT ?1,block_id,revision,json_extract(reference_json,'$.documentHash'),json_extract(reference_json,'$.contentHash') FROM evidence_collection_items WHERE collection_id=?2 ORDER BY rowid",params![offer,id])?
    };
    if rows == 0 {
        return Err(invalid("This pack has no indexed evidence."));
    }
    tx.commit()?;
    Ok(offer)
}

pub fn pack_page(db: &Database, device: &str, id: &str, after: i64) -> Result<Value, CoreError> {
    use crate::evidence_collections::{CollectedEvidence, EvidenceAssessment};
    let (source, title, mut rows) = {
        let conn = db.conn();
        let (source, title) = conn.query_row(
            "SELECT kind||'/'||source_id,title FROM workspace_offers WHERE id=?1 AND device_id=?2",
            [id, device],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
        )?;
        let mut stmt=conn.prepare("SELECT rowid,block_id,revision,document_hash,block_hash FROM workspace_offer_items WHERE offer=?1 AND rowid>?2 ORDER BY rowid LIMIT 25")?;
        let rows = stmt
            .query_map(params![id, after], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        (source, title, rows)
    };
    let more = rows.len() > 24;
    rows.truncate(24);
    let next = if more {
        rows.last().map(|row| row.0)
    } else {
        None
    };
    let mut items = Vec::new();
    for (_, block, revision, doc_hash, block_hash) in rows {
        let card = crate::search::get_evidence_card(db, &block)?;
        let reference = card
            .evidence_ref
            .filter(|r| {
                r.revision == revision
                    && r.document_hash == doc_hash
                    && r.content_hash == block_hash
            })
            .ok_or_else(|| {
                invalid("The source changed after the pack was offered. Send a fresh pack.")
            })?;
        items.push(CollectedEvidence {
            reference,
            title: card.document_title,
            path: card.document_path,
            content: card.content,
            assessment: EvidenceAssessment::Unreviewed,
        });
    }
    Ok(json!({"summary":{"id":source,"title":title},"items":items,"next":next}))
}

pub fn projects(db: &Database) -> Result<Value, CoreError> {
    let items = db
        .list_projects()?
        .into_iter()
        .filter(|p| !p.archived)
        .map(|p| json!({"id":p.id,"name":p.name,"icon":p.icon}))
        .collect::<Vec<_>>();
    let conn = db.conn();
    let mut stmt=conn.prepare("SELECT id,project_id FROM conversations WHERE project_id IS NOT NULL AND parent_conversation_id IS NULL AND archived_at IS NULL")?;
    let memberships = stmt
        .query_map([], |r| {
            Ok((r.get::<_, String>(0)?, Value::String(r.get(1)?)))
        })?
        .collect::<Result<serde_json::Map<_, _>, _>>()?;
    Ok(json!({"projects":items,"memberships":memberships}))
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Transcript {
    pub title: String,
    pub messages: Vec<Turn>,
}
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Turn {
    role: String,
    content: String,
    attachments: Vec<Attachment>,
}
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Attachment {
    media_type: String,
    original_name: String,
    base64_data: String,
}

pub fn export_chat(db: &Database, id: &str) -> Result<Transcript, CoreError> {
    db.require_remote_conversation(id)?;
    let title = db.get_conversation(id)?.title;
    let conn = db.conn();
    let mut stmt=conn.prepare("SELECT role,content,COALESCE(image_attachments_json,'[]') FROM messages WHERE conversation_id=?1 AND role IN ('user','assistant') AND COALESCE(display_artifact_kind,'') NOT IN ('checkpointContinuation','replayableRuntimeContext') AND (content<>'' OR image_attachments_json IS NOT NULL) ORDER BY sort_order")?;
    let mut rows = stmt.query([id])?;
    let mut messages = Vec::new();
    let mut bytes = 0usize;
    while let Some(row) = rows.next()? {
        let content: String = row.get(1)?;
        let raw: String = row.get(2)?;
        bytes = bytes
            .saturating_add(content.len())
            .saturating_add(raw.len());
        if bytes > 8 * 1024 * 1024 {
            return Err(invalid(
                "This conversation exceeds the paired transfer envelope.",
            ));
        }
        messages.push(Turn {
            role: row.get(0)?,
            content,
            attachments: serde_json::from_str::<Option<Vec<Attachment>>>(&raw)?.unwrap_or_default(),
        });
    }
    Ok(Transcript { title, messages })
}

pub fn import_chat(
    db: &Database,
    transfer: Uuid,
    chat: Transcript,
    provider: &str,
    model: &str,
    route: &str,
) -> Result<String, CoreError> {
    use base64::{engine::general_purpose::STANDARD, Engine};
    let digest = blake3::hash(&serde_json::to_vec(&chat)?)
        .to_hex()
        .to_string();
    let mut conn = db.conn();
    let tx = conn.transaction()?;
    if let Some((previous, id)) = tx
        .query_row(
            "SELECT digest,conversation_id FROM workspace_handoffs WHERE transfer_id=?1",
            [transfer.to_string()],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
        )
        .optional()?
    {
        return if previous == digest {
            Ok(id)
        } else {
            Err(invalid(
                "Transfer identity already used for different content.",
            ))
        };
    }
    let id = Uuid::new_v4().to_string();
    tx.execute("INSERT INTO conversations(id,title,provider,model,agent_config_id,title_is_auto) VALUES(?1,?2,?3,?4,?5,0)",params![id,chat.title,provider,model,route])?;
    for (order, turn) in chat.messages.into_iter().enumerate() {
        if !matches!(turn.role.as_str(), "assistant" | "user")
            || (!turn.attachments.is_empty() && turn.role != "user")
        {
            return Err(invalid("Unsupported transferred message role."));
        }
        for file in &turn.attachments {
            if STANDARD.decode(&file.base64_data).is_err() {
                return Err(invalid("Invalid transferred attachment."));
            }
        }
        let files = (!turn.attachments.is_empty())
            .then(|| serde_json::to_string(&turn.attachments))
            .transpose()?;
        tx.execute("INSERT INTO messages(id,conversation_id,role,content,sort_order,image_attachments_json) VALUES(?1,?2,?3,?4,?5,?6)",params![Uuid::new_v4().to_string(),id,turn.role,turn.content,order as i64,files])?;
    }
    tx.execute(
        "INSERT INTO workspace_handoffs VALUES(?1,?2,?3)",
        params![transfer.to_string(), digest, id],
    )?;
    tx.commit()?;
    Ok(id)
}

/// Publish one complete document into a host-selected root. The untrusted sender
/// supplies a display filename, never a directory. Directory handles keep the
/// checked destination stable while a local task renames files concurrently.
pub fn receive_file(root: &std::path::Path, name: &str, bytes: &[u8]) -> Result<String, CoreError> {
    publish_original(root, name, bytes, bytes.len() as u64, blake3::hash(bytes))
}

pub const FILE_PART_BYTES: usize = 512 * 1024;
pub fn file_part(mut file: std::fs::File, offset: u64) -> Result<Value, CoreError> {
    use base64::{engine::general_purpose::STANDARD, Engine};
    use std::io::{Read, Seek, SeekFrom};
    let size = file.metadata()?.len();
    if offset > size {
        return Err(invalid("File changed during transfer."));
    }
    file.seek(SeekFrom::Start(offset))?;
    let mut bytes = Vec::new();
    file.take(FILE_PART_BYTES as u64).read_to_end(&mut bytes)?;
    Ok(json!({"size":size,"data":STANDARD.encode(bytes)}))
}

/// Private staging outside the editable workspace. Offset checks reject
/// reordered chunks, and the final digest ties all pieces to the cited original.
pub struct OriginalStage {
    file: std::fs::File,
    hasher: blake3::Hasher,
    pub bytes: u64,
}
impl OriginalStage {
    pub fn new(private: &std::path::Path) -> Result<Self, CoreError> {
        Ok(Self {
            file: tempfile::tempfile_in(private)?,
            hasher: blake3::Hasher::new(),
            bytes: 0,
        })
    }
    pub fn append(&mut self, offset: u64, bytes: &[u8]) -> Result<(), CoreError> {
        use std::io::Write;
        if offset != self.bytes || bytes.len() > FILE_PART_BYTES {
            return Err(invalid("Invalid file transfer offset."));
        }
        self.file.write_all(bytes)?;
        self.hasher.update(bytes);
        self.bytes += bytes.len() as u64;
        Ok(())
    }
    pub fn publish(
        mut self,
        root: &std::path::Path,
        name: &str,
        expected: &str,
    ) -> Result<String, CoreError> {
        use std::io::Seek;
        let hash = self.hasher.finalize();
        if hash.to_hex().as_str() != expected {
            return Err(invalid("Original document hash mismatch."));
        }
        self.file.rewind()?;
        publish_original(root, name, self.file, self.bytes, hash)
    }
}

fn publish_original(
    root: &std::path::Path,
    name: &str,
    mut data: impl std::io::Read,
    size: u64,
    hash: blake3::Hash,
) -> Result<String, CoreError> {
    use cap_primitives::{ambient_authority, fs};
    use std::{
        io::{ErrorKind, Read},
        path::Path,
    };
    let leaf = root
        .file_name()
        .ok_or_else(|| invalid("Choose a workspace folder."))?;
    let parent = fs::open_ambient_dir(
        root.parent()
            .ok_or_else(|| invalid("Workspace parent unavailable."))?,
        ambient_authority(),
    )?;
    let root = fs::open_dir_nofollow(&parent, Path::new(leaf))?;
    let name: String = name
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .chars()
        .filter(|c| c.is_alphanumeric() || "._- ".contains(*c))
        .collect();
    if name.trim_matches(['.', ' ']).is_empty() {
        return Err(invalid("Choose a document filename."));
    }
    let (stem, extension) = name.rsplit_once('.').unwrap_or((&name, ""));
    let mut stem = String::new() + &stem.chars().take(80).collect::<String>();
    while stem.len() > 110 {
        stem.pop();
    }
    let extension: String = extension.chars().take(12).collect();
    let name = if extension.is_empty() {
        stem
    } else {
        format!("{stem}.{extension}")
    };
    match fs::create_dir(&root, Path::new("Inbox"), &fs::DirOptions::new()) {
        Err(e) if e.kind() != ErrorKind::AlreadyExists => return Err(e.into()),
        _ => (),
    }
    let inbox = fs::open_dir_nofollow(&root, Path::new("Inbox"))?;
    let output = format!("{}-{}", hash.to_hex(), name);
    let target = Path::new(&output);
    let pending_name = format!(".nexa-transfer-{}", Uuid::new_v4());
    let pending = Path::new(&pending_name);
    let mut file = fs::open(
        &parent,
        pending,
        fs::OpenOptions::new().write(true).create_new(true),
    )?;
    let publish = (|| -> std::io::Result<()> {
        std::io::copy(&mut data, &mut file)?;
        file.sync_all()?;
        drop(file);
        match fs::hard_link(&parent, pending, &inbox, target) {
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {
                let file = fs::open(
                    &inbox,
                    target,
                    fs::OpenOptions::new()
                        .read(true)
                        ._cap_fs_ext_follow(fs::FollowSymlinks::No),
                )?;
                if !file.metadata()?.is_file() {
                    return Err(std::io::Error::new(
                        ErrorKind::InvalidData,
                        "Expected a regular inbox file.",
                    ));
                }
                let mut hasher = blake3::Hasher::new();
                std::io::copy(&mut file.take(size.saturating_add(1)), &mut hasher)?;
                if hasher.finalize() != hash {
                    return Err(std::io::Error::new(
                        ErrorKind::AlreadyExists,
                        "Existing inbox file has changed.",
                    ));
                }
                Ok(())
            }
            result => result,
        }
    })();
    let cleanup = fs::remove_file(&parent, pending);
    publish?;
    cleanup?;
    Ok(format!("Inbox/{output}"))
}

pub fn receive_project_file(
    db: &Database,
    id: &str,
    name: &str,
    bytes: &[u8],
) -> Result<String, CoreError> {
    receive_project_document(db, id, name, |root| receive_file(root, name, bytes))
}
pub fn receive_project_stage(
    db: &Database,
    id: &str,
    name: &str,
    stage: OriginalStage,
    hash: &str,
) -> Result<String, CoreError> {
    receive_project_document(db, id, name, |root| stage.publish(root, name, hash))
}
fn receive_project_document(
    db: &Database,
    id: &str,
    name: &str,
    publish: impl FnOnce(&std::path::Path) -> Result<String, CoreError>,
) -> Result<String, CoreError> {
    use std::path::Path;
    let ext = Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if !matches!(
        ext.as_str(),
        "pdf"
            | "docx"
            | "xlsx"
            | "pptx"
            | "md"
            | "txt"
            | "csv"
            | "json"
            | "png"
            | "jpg"
            | "jpeg"
            | "webp"
            | "gif"
            | "wav"
            | "mp3"
            | "m4a"
            | "mp4"
            | "webm"
            | "ogg"
    ) {
        return Err(invalid("Choose a document, image, audio or video file."));
    }
    let project = db.get_project(id)?;
    let root = project
        .workspace_roots
        .as_ref()
        .and_then(|r| r.first())
        .ok_or_else(|| invalid("Choose a project with a workspace folder."))?;
    let root = Path::new(root);
    let relative = publish(root)?;
    let folder = root.join("Inbox");
    let registered = db
        .list_sources()?
        .into_iter()
        .filter(|s| folder.starts_with(&s.root_path))
        .max_by_key(|s| s.root_path.len());
    let source = match registered {
        Some(s) => s,
        None => db.add_source(crate::sources::CreateSourceInput {
            root_path: folder.to_string_lossy().into_owned(),
            watch_enabled: true,
            include_globs: vec![],
            exclude_globs: vec![],
        })?,
    };
    crate::ingest::ingest_single_file(db, &source.id, &root.join(&relative))?;
    db.conn().execute("UPDATE projects SET source_scope_json=json_insert(source_scope_json,'$[#]',?2),updated_at=datetime('now') WHERE id=?1 AND json_array_length(source_scope_json)>0 AND ?2 NOT IN(SELECT value FROM json_each(source_scope_json))",params![id,source.id])?;
    Ok(relative)
}
#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", content = "item", rename_all = "camelCase")]
pub enum PortableAsset {
    Skill(crate::skills::SaveSkillInput),
    Theme {
        #[serde(flatten)]
        plugin: Box<crate::theme_resource_plugin::ThemeResourcePlugin>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        background_data: Option<String>,
    },
    Redaction(crate::privacy::RedactRule),
}
pub fn assets(db: &Database) -> Result<Vec<Value>, CoreError> {
    let mut assets = Vec::new();
    for skill in db.list_skills()?.into_iter().filter(|s| !s.builtin) {
        assets.push(json!({"kind":"skill","id":skill.id,"name":skill.name}));
    }
    for theme in db.load_appearance_registry()?.plugins {
        assets.push(json!({"kind":"theme","id":theme.id,"name":theme.name}));
    }
    for rule in db.load_privacy_config()?.redact_patterns {
        assets.push(json!({"kind":"redaction","id":rule.name,"name":rule.name}));
    }
    Ok(assets)
}
pub fn export_asset(
    db: &Database,
    kind: &str,
    id: &str,
    store: &crate::managed_assets::ManagedLocalAssetStore,
) -> Result<PortableAsset, CoreError> {
    use base64::{engine::general_purpose::STANDARD, Engine};
    if kind == "theme" {
        let plugin = db
            .load_appearance_registry()?
            .plugins
            .into_iter()
            .find(|p| p.id == id)
            .ok_or_else(|| invalid("Theme unavailable."))?;
        let background_data = plugin
            .theme
            .background
            .asset_id
            .as_deref()
            .map(|id| -> Result<_, CoreError> {
                let file = store.resolve_theme_background(id)?;
                if file.bytes > 8 * 1024 * 1024 {
                    return Err(invalid(
                        "This theme background exceeds the paired transfer envelope.",
                    ));
                }
                Ok(STANDARD.encode(std::fs::read(file.path)?))
            })
            .transpose()?;
        return Ok(PortableAsset::Theme {
            plugin: Box::new(plugin),
            background_data,
        });
    }
    match kind {
        "skill" => db
            .list_skills()?
            .into_iter()
            .find(|s| s.id == id && !s.builtin)
            .map(|s| {
                PortableAsset::Skill(crate::skills::SaveSkillInput {
                    id: None,
                    name: s.name,
                    description: s.description,
                    content: s.content,
                    enabled: false,
                    resource_bundle: s.resource_bundle,
                })
            }),
        "redaction" => db
            .load_privacy_config()?
            .redact_patterns
            .into_iter()
            .find(|r| r.name == id)
            .map(PortableAsset::Redaction),
        _ => None,
    }
    .ok_or_else(|| invalid("This personal asset is no longer available."))
}
fn import_asset(
    db: &Database,
    asset: PortableAsset,
    layout: Option<&crate::user_extensions::UserExtensionLayout>,
    store: &crate::managed_assets::ManagedLocalAssetStore,
) -> Result<(), CoreError> {
    use base64::{engine::general_purpose::STANDARD, Engine};
    match asset {
        PortableAsset::Skill(mut skill) => {
            skill.id = None;
            skill.enabled = false;
            let saved = if let Some(existing) =
                db.list_skills()?.into_iter().find(|s| s.name == skill.name)
            {
                if existing.content == skill.content
                    && existing.description == skill.description
                    && existing.resource_bundle == skill.resource_bundle
                    && !existing.builtin
                {
                    existing
                } else {
                    return Err(invalid(
                        "A different skill has this name. Rename it before importing.",
                    ));
                }
            } else {
                db.save_skill(&skill)?
            };
            if let Some(layout) = layout {
                crate::skills::materialize_user_skill_to_directory(&layout.skills_dir(), &saved)?;
            }
        }
        PortableAsset::Theme {
            plugin: theme,
            background_data,
        } => {
            let theme = *theme;
            if let Some(id) = theme.theme.background.asset_id.as_deref() {
                if let Some(data) = background_data {
                    let bytes = STANDARD
                        .decode(data)
                        .map_err(|_| invalid("Invalid theme background encoding."))?;
                    use sha2::{Digest, Sha256};
                    if format!("{:x}", Sha256::digest(&bytes)) != id {
                        return Err(invalid("Theme background hash mismatch."));
                    }
                    store.import_theme_background_bytes(bytes)?;
                } else {
                    store.resolve_theme_background(id)?;
                }
            }
            if let Some(existing) = db
                .load_appearance_registry()?
                .plugins
                .into_iter()
                .find(|t| t.id == theme.id)
            {
                if existing == theme {
                    return Ok(());
                }
                return Err(invalid("A different theme already uses this ID."));
            }
            if let Some(layout) = layout {
                layout.write_theme_plugin(theme.clone())?;
                db.apply_appearance_file_plugin(theme)?;
            } else {
                db.apply_appearance_plugin(theme)?;
            }
        }
        PortableAsset::Redaction(rule) => {
            let mut config = db.load_privacy_config()?;
            if let Some(existing) = config.redact_patterns.iter().find(|r| r.name == rule.name) {
                if existing.pattern == rule.pattern && existing.replacement == rule.replacement {
                    return Ok(());
                }
                return Err(invalid("A different redaction rule has this name."));
            }
            config.redact_patterns.push(rule);
            db.save_privacy_config(&config)?;
        }
    }
    Ok(())
}

pub fn offer_asset(db: &Database, sender: &str, asset: PortableAsset) -> Result<String, CoreError> {
    let payload = serde_json::to_string(&asset)?;
    let id = blake3::hash(format!("{sender}\\0{payload}").as_bytes())
        .to_hex()
        .to_string();
    db.conn().execute(
        "INSERT OR IGNORE INTO workspace_asset_inbox VALUES(?1,?2,?3)",
        params![id, sender, payload],
    )?;
    Ok(id)
}
pub fn review_asset(asset: &PortableAsset) -> Result<Value, CoreError> {
    let mut warnings = Vec::new();
    let preview = match asset {
        PortableAsset::Skill(skill) => {
            let body = format!(
                "---\nname: {}\ndescription: {}\n---\n{}",
                skill.name, skill.description, skill.content
            );
            warnings.extend(
                crate::skills::scan_skill_content(&body)
                    .into_iter()
                    .map(|w| w.message),
            );
            for file in &skill.resource_bundle {
                if file.encoding == crate::skills::SkillResourceEncoding::Utf8 {
                    warnings.extend(
                        crate::skills::scan_skill_content(&file.content)
                            .into_iter()
                            .filter(|w| !w.code.starts_with("frontmatter."))
                            .map(|w| format!("{}: {}", file.path, w.message)),
                    );
                }
            }
            format!(
                "{}\n{}",
                body,
                skill
                    .resource_bundle
                    .iter()
                    .map(|r| r.path.as_str())
                    .collect::<Vec<_>>()
                    .join("\n")
            )
        }
        PortableAsset::Theme { plugin, .. } => serde_json::to_string_pretty(plugin)?,
        PortableAsset::Redaction(rule) => serde_json::to_string_pretty(rule)?,
    };
    Ok(json!({"warnings":warnings,"preview":preview}))
}

pub fn pending_assets(db: &Database) -> Result<Vec<Value>, CoreError> {
    let conn = db.conn();
    let mut stmt =
        conn.prepare("SELECT id,sender,payload FROM workspace_asset_inbox ORDER BY rowid")?;
    let raw = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut result = Vec::new();
    for (id, sender, payload) in raw {
        let asset: PortableAsset = serde_json::from_str(&payload)?;
        let value: Value = serde_json::from_str(&payload)?;
        let mut summary = review_asset(&asset)?;
        summary["id"] = json!(id);
        summary["sender"] = json!(sender);
        summary["kind"] = value["kind"].clone();
        summary["name"] = value["item"]["name"].clone();
        result.push(summary);
    }
    Ok(result)
}
pub fn decide_asset(
    db: &Database,
    id: &str,
    accept: bool,
    layout: Option<&crate::user_extensions::UserExtensionLayout>,
    store: &crate::managed_assets::ManagedLocalAssetStore,
) -> Result<(), CoreError> {
    if accept {
        let payload: String = db.conn().query_row(
            "SELECT payload FROM workspace_asset_inbox WHERE id=?1",
            [id],
            |r| r.get(0),
        )?;
        import_asset(db, serde_json::from_str(&payload)?, layout, store)?;
    }
    db.conn()
        .execute("DELETE FROM workspace_asset_inbox WHERE id=?1", [id])?;
    Ok(())
}

/// A private temporary file bounds memory across large project exports. The active
/// pack changes in one transaction after every page and original is verified.
pub struct PackStage(std::fs::File);
impl PackStage {
    pub fn new(private_dir: &std::path::Path) -> Result<Self, CoreError> {
        Ok(Self(tempfile::tempfile_in(private_dir)?))
    }
    pub fn push(
        &mut self,
        item: &crate::evidence_collections::CollectedEvidence,
        original: &str,
    ) -> Result<(), CoreError> {
        use std::io::Write;
        if blake3::hash(item.content.as_bytes()).to_hex().as_str() != item.reference.content_hash {
            return Err(invalid("The evidence text changed after collection."));
        }
        serde_json::to_writer(&mut self.0, &(item, original))?;
        self.0.write_all(b"\n")?;
        Ok(())
    }
    pub fn install(
        mut self,
        db: &Database,
        host: &str,
        pack: &crate::evidence_collections::CollectionSummary,
    ) -> Result<(), CoreError> {
        use std::io::{BufRead, Seek};
        self.0.rewind()?;
        let mut conn = db.conn();
        let tx = conn.transaction()?;
        tx.execute(
            "DELETE FROM pocket_pack_members WHERE host=?1 AND collection_id=?2",
            params![host, pack.id],
        )?;
        for line in std::io::BufReader::new(self.0).lines() {
            let (item, original): (crate::evidence_collections::CollectedEvidence, String) =
                serde_json::from_str(&line?)?;
            let r = item.reference;
            tx.execute("INSERT OR IGNORE INTO pocket_evidence(host,block_id,revision,reference,title,content,original) VALUES(?1,?2,?3,?4,?5,?6,?7)",params![host,r.block_id.to_string(),r.revision,serde_json::to_string(&r)?,item.title,item.content,original])?;
            tx.execute("INSERT OR IGNORE INTO pocket_pack_members SELECT ?1,?2,?3,id FROM pocket_evidence WHERE host=?1 AND block_id=?4 AND revision=?5",params![host,pack.id,pack.title,r.block_id.to_string(),r.revision])?;
        }
        tx.execute("DELETE FROM pocket_evidence WHERE NOT EXISTS(SELECT 1 FROM pocket_pack_members m WHERE m.evidence_id=pocket_evidence.id)",[])?;
        tx.commit()?;
        Ok(())
    }
}
pub fn pocket_packs(db: &Database) -> Result<Value, CoreError> {
    let conn = db.conn();
    let mut stmt=conn.prepare("SELECT host,collection_id,title,count(*) FROM pocket_pack_members GROUP BY host,collection_id,title ORDER BY title")?;
    let rows=stmt.query_map([],|r|Ok(json!({"host":r.get::<_,String>(0)?,"id":r.get::<_,String>(1)?,"title":r.get::<_,String>(2)?,"count":r.get::<_,i64>(3)?})))?.collect::<Result<Vec<_>,_>>()?;
    Ok(json!(rows))
}
pub fn remove_pack(db: &Database, host: &str, pack: &str) -> Result<(), CoreError> {
    let mut conn = db.conn();
    let tx = conn.transaction()?;
    tx.execute(
        "DELETE FROM pocket_pack_members WHERE host=?1 AND collection_id=?2",
        [host, pack],
    )?;
    tx.execute("DELETE FROM pocket_evidence WHERE NOT EXISTS(SELECT 1 FROM pocket_pack_members m WHERE m.evidence_id=pocket_evidence.id)",[])?;
    tx.commit()?;
    Ok(())
}
pub fn pocket_search(db: &Database, query: &str, offset: u32) -> Result<Vec<Value>, CoreError> {
    let conn = db.conn();
    let mut stmt=conn.prepare(if query.trim().is_empty(){
        "SELECT e.id,e.reference,e.title,substr(e.content,1,3000),e.original,e.host FROM pocket_evidence e ORDER BY e.id DESC LIMIT 20 OFFSET ?2"
    }else{
        "SELECT e.id,e.reference,e.title,substr(e.content,1,3000),e.original,e.host FROM pocket_evidence_fts f JOIN pocket_evidence e ON e.id=f.rowid WHERE pocket_evidence_fts MATCH ?1 ORDER BY rank,e.id LIMIT 20 OFFSET ?2"
    })?;
    let term = crate::lexical::query(query);
    if !query.trim().is_empty() && term.is_empty() {
        return Ok(Vec::new());
    }
    let rows = stmt.query_map(params![term, offset], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
            r.get::<_, String>(5)?,
        ))
    })?;
    let mut result = Vec::new();
    for row in rows {
        let (id, reference, title, content, path, host) = row?;
        result.push(json!({"id":id,"reference":serde_json::from_str::<Value>(&reference)?,"title":title,"content":content,"path":path,"host":host}));
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::evidence_collections::EvidenceCollection;

    #[test]
    fn two_device_pack_is_owner_scoped_atomic_and_searchable_offline() {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("desktop");
        let mobile = directory.path().join("phone");
        std::fs::create_dir(&source).unwrap();
        std::fs::create_dir(&mobile).unwrap();
        let desktop = Database::open_memory().unwrap();
        let phone = Database::open_memory().unwrap();
        let project = desktop
            .create_project(
                &serde_json::from_value(
                    json!({"name":"Field notes","workspaceRoots":[source.to_str().unwrap()]}),
                )
                .unwrap(),
            )
            .unwrap();
        let bytes = b"The archive contains amber sandstone.";
        let relative = receive_project_file(&desktop, &project.id, "field.txt", bytes).unwrap();
        let written = source.join(&relative);
        let (document_id, path): (String, String) = desktop
            .conn()
            .query_row("SELECT id,path FROM documents", [], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .expect("transferred inbox document is indexed");
        assert_eq!(
            std::fs::canonicalize(written).unwrap(),
            std::fs::canonicalize(path).unwrap()
        );
        let reference = desktop
            .resolve_collection_passage(Some(&document_id), None, "amber", &Default::default())
            .unwrap()
            .expect("short field note has a citable passage");
        let collection = desktop.create_evidence_collection("Notebook").unwrap();
        desktop
            .save_collection_evidence(&collection.id, &reference)
            .unwrap();
        let setting =
            serde_json::from_value(json!({"sourceScope":[reference.source_id.to_string()]}))
                .unwrap();
        desktop.update_project(&project.id, &setting).unwrap();
        for (kind, id) in [("project", project.id), ("collection", collection.id)] {
            let offer = offer_pack(&desktop, "phone-a", kind, &id).unwrap();
            assert!(pack_page(&desktop, "phone-b", &offer, 0).is_err());
            acknowledge_offer(&desktop, "phone-b", &offer).unwrap();
            let page: EvidenceCollection =
                serde_json::from_value(pack_page(&desktop, "phone-a", &offer, 0).unwrap()).unwrap();
            let mut stage = PackStage::new(directory.path()).unwrap();
            for item in &page.items {
                use base64::{engine::general_purpose::STANDARD, Engine};
                let hash = &item.reference.document_hash;
                let handle = open_evidence_original(&desktop, &item.path, hash).unwrap();
                let part = file_part(handle, 0).unwrap();
                let mut original = OriginalStage::new(directory.path()).unwrap();
                let bytes = STANDARD.decode(part["data"].as_str().unwrap()).unwrap();
                original.append(0, &bytes).unwrap();
                let saved = original.publish(&mobile, "field.txt", hash).unwrap();
                stage.push(item, &saved).unwrap();
            }
            stage.install(&phone, "desktop", &page.summary).unwrap();
            acknowledge_offer(&desktop, "phone-a", &offer).unwrap();
        }
        drop(desktop);
        let rows = pocket_search(&phone, "amber", 0).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(
            rows[0]["reference"]["blockId"],
            reference.block_id.to_string()
        );
        let path = rows[0]["path"].as_str().unwrap();
        assert_eq!(std::fs::read(mobile.join(path)).unwrap(), bytes);
    }

    #[test]
    fn file_parts_verify_content_before_publication_and_assets_require_acceptance() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("device");
        std::fs::create_dir(&root).unwrap();
        let mut stage = OriginalStage::new(directory.path()).unwrap();
        let bytes = vec![b'x'; FILE_PART_BYTES];
        stage.append(0, &bytes).unwrap();
        assert!(stage.append(0, &[1]).is_err());
        stage.append(FILE_PART_BYTES as u64, &[1]).unwrap();
        assert!(stage
            .publish(&root, "report.txt", &blake3::hash(&bytes).to_hex())
            .is_err());
        assert!(!root.join("Inbox").exists());
        let db = Database::open_memory().unwrap();
        let store =
            crate::managed_assets::ManagedLocalAssetStore::new(directory.path(), directory.path());
        let skill:PortableAsset=serde_json::from_value(json!({"kind":"skill","item":{"name":"Field notes","description":"Organize field notes","content":"Record verified observations.","enabled":true}})).unwrap();
        let id = offer_asset(&db, "phone-a", skill).unwrap();
        assert!(!db
            .list_skills()
            .unwrap()
            .iter()
            .any(|s| s.name == "Field notes"));
        assert_eq!(pending_assets(&db).unwrap()[0]["sender"], "phone-a");
        decide_asset(&db, &id, true, None, &store).unwrap();
        assert!(
            !db.list_skills()
                .unwrap()
                .into_iter()
                .find(|s| s.name == "Field notes")
                .unwrap()
                .enabled
        );
    }
    #[test]
    fn handoff_is_idempotent_and_uses_the_receiving_route() {
        let db = Database::open_memory().unwrap();
        let transcript = || {
            serde_json::from_value(json!({"title":"Trip","messages":[{"role":"user","content":"hello","attachments":[]}]})).unwrap()
        };
        let transfer = Uuid::new_v4();
        let id = import_chat(
            &db,
            transfer,
            transcript(),
            "openai",
            "local-model",
            "local-account",
        )
        .unwrap();
        assert_eq!(
            import_chat(
                &db,
                transfer,
                transcript(),
                "openai",
                "local-model",
                "local-account"
            )
            .unwrap(),
            id
        );
        let row = db.get_conversation(&id).unwrap();
        assert_eq!(row.model, "local-model");
        let exported = export_chat(&db, &id).unwrap();
        assert_eq!(exported.messages[0].content, "hello");
        assert_eq!(pins(&db, &[id.clone()], None).unwrap(), [id.clone()]);
        assert!(is_pinned(&db, &id).unwrap());
        pins(&db, &[], Some((&id, false))).unwrap();
        assert!(!is_pinned(&db, &id).unwrap());
    }
}
pub struct PocketSearch;
#[async_trait::async_trait]
impl crate::tools::Tool for PocketSearch {
    fn name(&self) -> &str {
        "search_pocket_evidence"
    }
    fn description(&self) -> &str {
        "Search offline evidence packs explicitly copied to this phone. Returns original document and block hashes, format locators, and text for citations."
    }
    fn parameters_schema(&self) -> Value {
        json!({"type":"object","properties":{"query":{"type":"string"},"offset":{"type":"integer","minimum":0}},"required":["query"],"additionalProperties":false})
    }
    fn categories(&self) -> &'static [crate::tools::ToolCategory] {
        &[crate::tools::ToolCategory::Core]
    }
    fn is_read_only(&self, _: &Value) -> bool {
        true
    }
    fn is_concurrency_safe(&self, _: &Value) -> bool {
        true
    }
    async fn execute(
        &self,
        ctx: crate::tools::ToolExecutionContext<'_>,
    ) -> Result<crate::tools::ToolResult, CoreError> {
        #[derive(Deserialize)]
        struct Query {
            query: String,
            #[serde(default)]
            offset: u32,
        }
        let query: Query = serde_json::from_str(ctx.arguments)?;
        let db = ctx.db.clone();
        let hits =
            tokio::task::spawn_blocking(move || pocket_search(&db, &query.query, query.offset))
                .await
                .map_err(|e| CoreError::Internal(e.to_string()))??;
        Ok(crate::tools::ToolResult {
            call_id: ctx.call_id.into(),
            content: serde_json::to_string(&hits)?,
            is_error: false,
            artifacts: None,
        })
    }
}
