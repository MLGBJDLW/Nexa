//! A private checkout for a delegated writer. Only its reviewed patch crosses
//! back into the conversation workspace. Git metadata stays outside the folder
//! exposed to tools, including for a document staged from a non-Git folder.
use super::Workspace;
use crate::chat_worktrees::{git, git_text, snapshot_tree};
use crate::{db::Database, error::CoreError};
use serde::{Deserialize, Serialize};
use std::path::{Component, Path, PathBuf};
use tempfile::TempDir;
mod dependencies;
mod documents;
mod history;
mod node_modules;
pub use history::open_backup;
pub mod paired;
pub mod review;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkerIsolationMode {
    #[default]
    Inherit,
    GitWorktree,
    ArtifactStaging,
}

pub fn supports_tool(name: &str) -> bool {
    matches!(
        name,
        "read_file"
            | "read_files"
            | "list_dir"
            | "search_files"
            | "glob_files"
            | "create_file"
            | "edit_file"
            | "workspace_rules"
            | "office_artifact"
            | "run_shell"
    )
}

pub fn is_reference_query(name: &str) -> bool {
    matches!(
        name,
        "search_knowledge_base" | "retrieve_evidence" | "get_document_info"
    )
}

pub(crate) fn allowed_invocation(name: &str, arguments: &serde_json::Value) -> bool {
    supports_tool(name)
        && (name != "office_artifact"
            || matches!(
                arguments["action"].as_str(),
                Some("capabilities" | "inspect" | "assess" | "execute" | "decide")
            ))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkerCandidate {
    pub id: String,
    pub conversation_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conversation_title: Option<String>,
    pub label: String,
    pub mode: WorkerIsolationMode,
    pub summary: String,
    pub status: String,
    #[serde(default)]
    pub has_backup: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review: Option<review::CandidateReview>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub prerequisite_ids: Vec<uuid::Uuid>,
    #[serde(default)]
    affected_paths: Option<Vec<String>>,
    source: PathBuf,
}

fn invalid(text: impl Into<String>) -> CoreError {
    CoreError::InvalidInput(text.into())
}

fn storage(db: &Database, conversation: &str) -> Result<PathBuf, CoreError> {
    let base = db
        .db_path()
        .and_then(Path::parent)
        .ok_or_else(|| invalid("Worker candidates require a saved database"))?;
    Ok(base
        .join("worker-candidates")
        .join(blake3::hash(conversation.as_bytes()).to_hex().as_str()))
}

/// Candidate storage, dependency resolution and publication are pinned to
/// the same primary root. Additional read grants must never retarget a patch.
fn primary_root(workspace: &Workspace) -> Result<PathBuf, CoreError> {
    let root = workspace
        .cwd()
        .ok_or_else(|| invalid("Select a workspace folder for the delegated writer"))?;
    Ok(std::fs::canonicalize(root)?)
}

fn path_arg(path: &Path) -> Result<&str, CoreError> {
    path.to_str()
        .ok_or_else(|| invalid("Git requires a UTF-8 workspace path"))
}

fn relative(path: &str) -> Result<&Path, CoreError> {
    let path = Path::new(path);
    if path.as_os_str().is_empty()
        || !path.components().all(
            |part| matches!(part, Component::Normal(name) if !name.eq_ignore_ascii_case(".git")),
        )
    {
        return Err(invalid("Stage files using relative workspace paths"));
    }
    Ok(path)
}

fn staging_root(db: &Database) -> Result<PathBuf, CoreError> {
    Ok(db
        .db_path()
        .and_then(Path::parent)
        .ok_or_else(|| invalid("Worker staging needs a saved database"))?
        .join("workspaces")
        .join("staging"))
}

/// A live writer holds an OS lock outside its tool-visible checkout. An
/// interrupted process releases that lock even when its destructor never runs.
pub fn recover_staging(db: &Database) -> Result<usize, CoreError> {
    let root = staging_root(db)?;
    if !root.is_dir() {
        return Ok(0);
    }
    let base = std::fs::canonicalize(&root)?;
    if std::fs::symlink_metadata(&root)?.file_type().is_symlink() {
        return Err(invalid("Worker staging cannot be a link"));
    }
    let mut count = 0;
    for entry in std::fs::read_dir(&base)? {
        let entry = entry?;
        let path = entry.path();
        if !entry.file_type()?.is_dir()
            || !entry.file_name().to_string_lossy().starts_with("lease-")
            || std::fs::canonicalize(&path)? != path
            || !path.join("checkout").is_dir()
        {
            continue;
        }
        let Ok(owner) = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(path.join("owner.lock"))
        else {
            continue;
        };
        if owner.try_lock().is_err() {
            continue;
        }
        drop(owner);
        match std::fs::remove_dir_all(&path) {
            Ok(()) => count += 1,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            Err(e) => return Err(e.into()),
        }
    }
    Ok(count)
}

pub struct WorkerIsolationLease {
    mode: WorkerIsolationMode,
    source: PathBuf,
    _owner: std::fs::File,
    admin: std::sync::Arc<TempDir>,
    installed_modules: Vec<String>,
    work: PathBuf,
    baseline: String,
    prerequisite_ids: Vec<uuid::Uuid>,
    document_sources: Vec<String>,
    started_at: std::time::Instant,
    document_chunks: Option<Vec<String>>,
}

impl WorkerIsolationLease {
    pub async fn prepare(
        db: &Database,
        mode: WorkerIsolationMode,
        workspace: &Workspace,
        files: &[String],
    ) -> Result<Self, CoreError> {
        let _decision = DECISIONS.read().await;
        Self::snapshot(db, mode, workspace, files).await
    }

    async fn snapshot(
        db: &Database,
        mode: WorkerIsolationMode,
        workspace: &Workspace,
        files: &[String],
    ) -> Result<Self, CoreError> {
        let source = primary_root(workspace)?;
        let staging = staging_root(db)?;
        std::fs::create_dir_all(&staging)?;
        if std::fs::canonicalize(&staging)?.starts_with(&source) {
            return Err(invalid("Choose a workspace outside Nexa's staging storage"));
        }
        if std::fs::symlink_metadata(&staging)?
            .file_type()
            .is_symlink()
        {
            return Err(invalid("Worker staging cannot be a link"));
        }
        let admin = tempfile::Builder::new()
            .prefix("lease-")
            .tempdir_in(&staging)?;
        let owner = std::fs::File::create_new(admin.path().join("owner.lock"))?;
        owner.try_lock().map_err(|e| invalid(e.to_string()))?;
        let work = admin.path().join("checkout");
        std::fs::create_dir(&work)?;
        let mut lease = Self {
            _owner: owner,
            mode,
            source,
            admin: std::sync::Arc::new(admin),
            installed_modules: Vec::new(),
            work,
            baseline: String::new(),
            prerequisite_ids: Vec::new(),
            document_sources: Vec::new(),
            started_at: std::time::Instant::now(),
            document_chunks: None,
        };
        let repo = lease.admin.path().join("repo");
        match mode {
            WorkerIsolationMode::Inherit => {
                return Err(invalid("Inherited workers do not allocate a checkout"))
            }
            WorkerIsolationMode::GitWorktree => {
                let root = git_text(&lease.source, &["rev-parse", "--show-toplevel"]).await?;
                if std::fs::canonicalize(root)? != lease.source {
                    return Err(invalid(
                        "Select the Git repository root as the worker workspace",
                    ));
                }
                // Take the working tree (including uncommitted edits) without
                // modifying the user's real index or any branch.
                lease.baseline =
                    snapshot_tree(&lease.source, &lease.admin.path().join("snapshot-index"))
                        .await?;
                git(
                    &lease.source,
                    &[
                        "clone",
                        "--bare",
                        "--shared",
                        "--no-tags",
                        "--",
                        ".",
                        path_arg(&repo)?,
                    ],
                    None,
                )
                .await?;
                lease
                    .command(&["read-tree", "--reset", "-u", &lease.baseline])
                    .await?;
                lease.installed_modules = node_modules::provision(&lease).await?;
            }
            WorkerIsolationMode::ArtifactStaging => {
                git(
                    lease.admin.path(),
                    &["init", "--bare", path_arg(&repo)?],
                    None,
                )
                .await?;
                for file in files {
                    let file = relative(file)?;
                    let input = tokio::fs::canonicalize(lease.source.join(file)).await?;
                    if !input.starts_with(&lease.source)
                        || !tokio::fs::metadata(&input).await?.is_file()
                    {
                        return Err(invalid(
                            "Staged input must be a file in the selected workspace",
                        ));
                    }
                    let target = lease.work.as_path().join(file);
                    tokio::fs::create_dir_all(target.parent().unwrap()).await?;
                    tokio::fs::copy(input, target).await?;
                }
                lease
                    .command(&["add", "--force", "--all", "--", "."])
                    .await?;
                lease.baseline = lease.command(&["write-tree"]).await?;
            }
        }
        Ok(lease)
    }

    async fn command(&self, args: &[&str]) -> Result<String, CoreError> {
        let bytes = self.command_bytes(args).await?;
        String::from_utf8(bytes)
            .map(|s| s.trim().to_owned())
            .map_err(|_| invalid("Git returned non-UTF-8 text"))
    }

    async fn command_bytes(&self, args: &[&str]) -> Result<Vec<u8>, CoreError> {
        let repo = self.admin.path().join("repo");
        let mut command = vec![
            "--git-dir",
            path_arg(&repo)?,
            "--work-tree",
            path_arg(self.work.as_path())?,
        ];
        command.extend_from_slice(args);
        git(self.work.as_path(), &command, None).await
    }

    pub fn workspace(&self) -> Result<Workspace, CoreError> {
        Workspace::validate(&[path_arg(self.work.as_path())?.into()])
    }

    /// Maximum evidence scope at launch. Readers recheck active links before
    /// reporting that a citation resolves to a current indexed chunk.
    pub fn set_document_evidence(&mut self, sources: Vec<String>, chunks: Option<Vec<String>>) {
        self.document_sources = sources;
        self.document_chunks = chunks;
    }

    /// Paths in the worker index relative to the launch snapshot. A non-UTF-8
    /// name cannot be represented in a JSON grant or file list.
    pub(crate) async fn staged_paths(&self) -> Result<Option<Vec<String>>, CoreError> {
        // Disabling rename detection retains both names. NUL framing keeps
        // whitespace, tabs and newlines in real paths intact.
        let paths = self
            .command_bytes(&[
                "diff",
                "--cached",
                "--no-renames",
                "--name-only",
                "-z",
                &self.baseline,
                "--",
            ])
            .await?;
        Ok(std::str::from_utf8(&paths)
            .ok()
            .map(|text| text.split_terminator('\0').map(str::to_owned).collect()))
    }

    pub async fn finish(
        &self,
        db: &Database,
        conversation: &str,
        label: &str,
        owned_paths: &[String],
        mut review: Option<review::CandidateReview>,
    ) -> Result<Option<WorkerCandidate>, CoreError> {
        let base = storage(db, conversation)?;
        tokio::fs::create_dir_all(&base).await?;
        let preparing = tempfile::Builder::new()
            .prefix(".preparing-")
            .tempdir_in(&base)?;
        let patch = preparing.path().join("candidate.patch");
        let exclude = self
            .installed_modules
            .iter()
            .map(|path| format!(":(exclude,literal){path}"))
            .collect::<Vec<_>>();
        let mut add = vec!["add", "--all", "--", "."];
        add.extend(exclude.iter().map(String::as_str));
        self.command(&add).await?;
        let summary = self
            .command(&["diff", "--cached", "--stat", &self.baseline, "--"])
            .await?;
        if summary.is_empty() {
            return Ok(None);
        }
        self.command(&[
            "diff",
            "--cached",
            "--no-ext-diff",
            "--no-textconv",
            "--full-index",
            "--binary",
            &format!("--output={}", path_arg(&patch)?),
            &self.baseline,
            "--",
        ])
        .await?;
        let affected_paths = self.staged_paths().await?;
        if !owned_paths.is_empty() {
            let owners = owned_paths
                .iter()
                .map(|p| relative(p))
                .collect::<Result<Vec<_>, _>>()?;
            let paths = affected_paths
                .as_ref()
                .ok_or_else(|| invalid("Cannot verify ownership of a non-UTF-8 path"))?;
            if let Some(path) = paths
                .iter()
                .find(|p| !owners.iter().any(|owner| Path::new(p).starts_with(owner)))
            {
                return Err(invalid(format!(
                    "Shard modified a path outside its assignment: {path}"
                )));
            }
        }
        if affected_paths
            .as_ref()
            .is_none_or(|paths| paths.iter().any(|p| documents::is_office(p)))
        {
            documents::validate(self, db, &mut review).await?;
        }
        documents::capture(
            self,
            db,
            conversation,
            affected_paths.as_deref().unwrap_or_default(),
            preparing.path(),
        )
        .await?;
        let record = WorkerCandidate {
            id: uuid::Uuid::new_v4().to_string(),
            conversation_id: conversation.into(),
            conversation_title: None,
            label: label.into(),
            mode: self.mode,
            summary,
            status: "ready".into(),
            has_backup: false,
            review,
            prerequisite_ids: self.prerequisite_ids.clone(),
            affected_paths,
            source: self.source.clone(),
        };
        tokio::fs::write(
            preparing.path().join("record.json"),
            serde_json::to_vec(&record)?,
        )
        .await?;
        tokio::fs::rename(preparing.path(), base.join(&record.id)).await?;
        Ok(Some(record))
    }
}

pub fn list(db: &Database, conversation: Option<&str>) -> Result<Vec<WorkerCandidate>, CoreError> {
    if let Some(id) = conversation {
        db.get_conversation(id)?;
        return list_dir(&storage(db, id)?, Some(id));
    }
    list_pending(db, None)
}

pub fn list_pending(
    db: &Database,
    project: Option<&str>,
) -> Result<Vec<WorkerCandidate>, CoreError> {
    let dir = storage(db, "")?;
    let mut records = Vec::new();
    let entries = match std::fs::read_dir(dir.parent().unwrap()) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(records),
        result => result?,
    };
    // Fleet polls the current project's lanes. Skip other projects' records
    // before touching their manifests, including historical and binary candidates.
    let project_folders = if let Some(project) = project {
        let connection = db.conn();
        let mut chats = connection.prepare("SELECT id FROM conversations WHERE project_id = ?1")?;
        let rows = chats.query_map([project], |row| row.get::<_, String>(0))?;
        let mut folders = std::collections::HashSet::new();
        for row in rows {
            folders.insert(storage(db, &row?)?);
        }
        Some(folders)
    } else {
        None
    };
    for entry in entries {
        let entry = entry?;
        if project_folders
            .as_ref()
            .is_some_and(|folders| !folders.contains(&entry.path()))
        {
            continue;
        }
        if entry.file_type()?.is_dir() {
            let candidates = list_dir(&entry.path(), None)?;
            let Some(first) = candidates.first() else {
                continue;
            };
            if storage(db, &first.conversation_id)? != entry.path() {
                continue;
            }
            let Ok(chat) = db.get_conversation(&first.conversation_id) else {
                continue;
            };
            if project.is_some_and(|project| chat.project_id.as_deref() != Some(project)) {
                continue;
            }
            for mut candidate in candidates.into_iter().filter(|c| {
                c.conversation_id == chat.id && matches!(c.status.as_str(), "ready" | "applying")
            }) {
                candidate.conversation_title = Some(chat.title.clone());
                records.push(candidate);
            }
        }
    }
    Ok(records)
}

fn list_dir(base: &Path, conversation: Option<&str>) -> Result<Vec<WorkerCandidate>, CoreError> {
    let entries = match std::fs::read_dir(base) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        result => result?,
    };
    let mut records = Vec::new();
    for entry in entries {
        let entry = entry?;
        if !entry.file_type()?.is_dir()
            || uuid::Uuid::parse_str(&entry.file_name().to_string_lossy()).is_err()
        {
            continue;
        }
        let record: WorkerCandidate =
            serde_json::from_slice(&std::fs::read(entry.path().join("record.json"))?)?;
        if entry.file_name() == record.id.as_str()
            && conversation.is_none_or(|id| id == record.conversation_id)
        {
            records.push(record);
        }
    }
    records.sort_by(|a, b| a.label.cmp(&b.label).then_with(|| a.id.cmp(&b.id)));
    Ok(records)
}

static DECISIONS: tokio::sync::RwLock<()> = tokio::sync::RwLock::const_new(());

async fn apply_patch_at(
    meta: &Path,
    root: &Path,
    patch: &Path,
    extra: &[&str],
) -> Result<(), CoreError> {
    let mut args = vec![
        "--git-dir",
        path_arg(meta)?,
        "--work-tree",
        path_arg(root)?,
        "apply",
        "--binary",
        "--whitespace=nowarn",
    ];
    args.extend_from_slice(extra);
    args.extend(["--", path_arg(patch)?]);
    git(root, &args, None).await.map(|_| ())
}

pub async fn decide(
    db: &Database,
    conversation: &str,
    id: uuid::Uuid,
    accept: bool,
) -> Result<(), CoreError> {
    // A confirmed promotion owns its lock until the filesystem and the durable
    // receipt agree, even when its originating window closes during the save.
    let db = db.clone();
    let conversation = conversation.to_owned();
    tokio::spawn(async move { decide_inner(&db, &conversation, id, accept).await })
        .await
        .map_err(|error| invalid(error.to_string()))?
}

async fn decide_inner(
    db: &Database,
    conversation: &str,
    id: uuid::Uuid,
    accept: bool,
) -> Result<(), CoreError> {
    let _decision = DECISIONS.write().await;
    let _guard = crate::chat_worktrees::activity(db, conversation)?;
    let dir = storage(db, conversation)?.join(id.to_string());
    let record_path = dir.join("record.json");
    let mut record: WorkerCandidate =
        serde_json::from_slice(&tokio::fs::read(&record_path).await?)?;
    if record.id != id.to_string() || record.conversation_id != conversation {
        return Err(invalid("Candidate ownership changed"));
    }
    if record.status == "accepted" && accept {
        if record.has_backup {
            history::release_postimages(&dir).await;
        }
        return Ok(());
    }
    if accept {
        if !matches!(record.status.as_str(), "ready" | "applying") {
            return Err(invalid("Candidate has already been decided"));
        }
        if let Some(review) = &record.review {
            review.verify_required_checks()?;
        }
        let workspace = db
            .conversation_workspace(conversation)?
            .ok_or_else(|| invalid("The conversation workspace is unavailable"))?;
        if primary_root(&workspace)? != record.source {
            return Err(invalid("The workspace changed since the worker started"));
        }
        let base = storage(db, conversation)?;
        for (prerequisite, dependency) in dependencies::ordered(
            &base,
            conversation,
            &record.source,
            &record.prerequisite_ids,
        )? {
            if dependency.status != "accepted" {
                return Err(invalid(format!(
                    "Accept prerequisite {} ({prerequisite}) first; its status is {}",
                    dependency.label, dependency.status
                )));
            }
        }
        let meta = tempfile::tempdir()?;
        git(meta.path(), &["init", "--bare", "."], None).await?;
        let patch = dir.join("candidate.patch");
        if record.mode == WorkerIsolationMode::ArtifactStaging
            && (record.has_backup || (record.status == "ready" && record.affected_paths.is_some()))
        {
            if record.status == "ready" {
                apply_patch_at(meta.path(), &record.source, &patch, &["--check"]).await?;
                history::prepare(&dir, meta.path(), &record).await?;
                record.has_backup = true;
                record.status = "applying".into();
                save_decision(&record_path, &record)?;
            }
            let directory = dir.clone();
            let source = record.source.clone();
            tokio::task::spawn_blocking(move || history::publish(&directory, &source))
                .await
                .map_err(|error| invalid(error.to_string()))??;
            record.status = "accepted".into();
            save_decision(&record_path, &record)?;
            history::release_postimages(&dir).await;
            return Ok(());
        }
        let apply = |extra: &'static [&'static str]| {
            apply_patch_at(meta.path(), &record.source, &patch, extra)
        };
        let already_applied =
            record.status == "applying" && apply(&["--check", "--reverse"]).await.is_ok();
        if !already_applied {
            apply(&["--check"]).await?;
            record.status = "applying".into();
            save_decision(&record_path, &record)?;
            apply(&[]).await?;
        }
        record.status = "accepted".into();
        return save_decision(&record_path, &record);
    }
    if record.status != "ready" {
        return Err(invalid("Candidate has already been decided"));
    }
    record.status = "discarded".into();
    save_decision(&record_path, &record)?;
    tokio::fs::remove_file(dir.join("candidate.patch")).await?;
    match tokio::fs::remove_file(dir.join("documents.json")).await {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        result => result?,
    }
    Ok(())
}

fn save_decision(path: &Path, record: &WorkerCandidate) -> Result<(), CoreError> {
    let file = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
    serde_json::to_writer(file.as_file(), record)?;
    file.as_file().sync_all()?;
    file.persist(path).map_err(|e| e.error)?;
    Ok(())
}

#[derive(Serialize)]
pub struct CandidateDiff {
    pub text: String,
    pub truncated: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub documents: Option<serde_json::Value>,
}

pub fn preview(
    db: &Database,
    conversation: &str,
    id: uuid::Uuid,
) -> Result<CandidateDiff, CoreError> {
    db.get_conversation(conversation)?;
    let dir = storage(db, conversation)?.join(id.to_string());
    let mut diff = preview_patch(&dir)?;
    diff.documents = documents::read(db, conversation, &dir)?;
    Ok(diff)
}

fn preview_patch(dir: &Path) -> Result<CandidateDiff, CoreError> {
    use std::io::Read;
    let file = std::fs::File::open(dir.join("candidate.patch"))?;
    // Bound only the displayed text. The complete binary patch is retained
    // for application and recovery regardless of preview length.
    const PREVIEW: usize = 64 * 1024;
    let mut bytes = Vec::new();
    file.take(PREVIEW as u64 + 1).read_to_end(&mut bytes)?;
    let truncated = bytes.len() > PREVIEW;
    bytes.truncate(PREVIEW);
    let display = String::from_utf8_lossy(&bytes);
    let mut binary = false;
    let text = display
        .lines()
        .filter(|line| {
            if line.starts_with("diff --git ") {
                binary = false;
            }
            if *line == "GIT binary patch" {
                binary = true;
                return true;
            }
            !binary
        })
        .collect::<Vec<_>>()
        .join("\n");
    Ok(CandidateDiff {
        text,
        truncated,
        documents: None,
    })
}
