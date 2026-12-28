//! Changes to the project folder list require a separate, explicit decision.
//! A tool grant, provider response or remembered session permission is not
//! that decision. Cloned registries see only additions approved in this turn.
use super::{ToolExecutionContext, ToolRegistry};
use crate::{
    agent::AgentEvent,
    approval::{
        ApprovalCallback, ApprovalDecision, ApprovalRequest, ApprovalRisk, ToolApprovalMode,
    },
    db::Database,
    error::CoreError,
    workspace::Workspace,
};
use serde_json::{json, Value};
use std::{
    collections::{BTreeSet, VecDeque},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use tokio::sync::mpsc::Sender;
use tokio_util::sync::CancellationToken;

#[derive(Default)]
pub(crate) struct TurnGrants(Mutex<VecDeque<Arc<Turn>>>);

#[derive(Default)]
struct History {
    snapshots: Vec<Workspace>,
    declined: BTreeSet<String>,
}

struct Turn {
    chat: String,
    id: String,
    serial: tokio::sync::Mutex<()>,
    history: Mutex<History>,
}

impl TurnGrants {
    fn get(&self, chat: &str, id: &str) -> Arc<Turn> {
        let mut entries = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(turn) = entries.iter().find(|t| t.chat == chat && t.id == id) {
            return turn.clone();
        }
        let turn = Arc::new(Turn {
            chat: chat.to_owned(),
            id: id.to_owned(),
            serial: Default::default(),
            history: Default::default(),
        });
        if entries.len() >= 128 {
            entries.pop_front();
        }
        entries.push_back(turn.clone());
        turn
    }
}

fn invalid(message: &str) -> CoreError {
    CoreError::InvalidInput(message.into())
}

impl Database {
    // Scans use the same roots as readers and reviewers after an addition.
    // Never substitute the parent's roots for a private worker checkout.
    pub(crate) fn expanded_verification_workspace(
        &self,
        chat: &str,
        id: &str,
        initial: &Workspace,
    ) -> Result<Option<Workspace>, CoreError> {
        let turn = self.workspace_grants.get(chat, id);
        let expanded = turn
            .history
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .snapshots
            .contains(initial);
        if expanded {
            self.authorized_workspace_for_turn(chat, id, initial)
                .map(Some)
        } else {
            Ok(None)
        }
    }

    pub fn authorized_workspace_for_turn(
        &self,
        chat: &str,
        id: &str,
        initial: &Workspace,
    ) -> Result<Workspace, CoreError> {
        let current = match self.conversation_workspace(chat)? {
            Some(workspace) => workspace,
            None if initial.roots.is_empty()
                && self.get_conversation(chat)?.project_id.is_some() =>
            {
                initial.clone()
            }
            None => return Err(invalid("The project workspace is no longer available.")),
        };
        if current == *initial {
            return Ok(current);
        }
        let turn = self.workspace_grants.get(chat, id);
        let history = turn.history.lock().unwrap_or_else(|e| e.into_inner());
        if history.snapshots.last() == Some(&current)
            && history.snapshots.contains(initial)
            && current.roots.starts_with(&initial.roots)
        {
            Ok(current)
        } else {
            Err(invalid(
                "Workspace changed outside this turn. Refresh before continuing.",
            ))
        }
    }

    fn append_folders(
        &self,
        turn: &Turn,
        project: &str,
        prior: &Workspace,
        next: &Workspace,
    ) -> Result<(), CoreError> {
        if self.checked_worktree_workspace(&turn.chat)?.is_some()
            || Workspace::validate(&next.roots)? != *next
            || !next.roots.starts_with(&prior.roots)
        {
            return Err(invalid("Workspace target changed while awaiting approval."));
        }
        let mut history = turn.history.lock().unwrap_or_else(|e| e.into_inner());
        let mut conn = self.conn();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let old: Option<String> = tx.query_row(
            "SELECT workspace_roots_json FROM projects WHERE id=?1 AND archived=0 AND EXISTS
                (SELECT 1 FROM conversations WHERE id=?2 AND project_id=?1)",
            rusqlite::params![project, turn.chat],
            |row| row.get(0),
        )?;
        let roots = old
            .as_deref()
            .map(serde_json::from_str::<Vec<String>>)
            .transpose()?
            .unwrap_or_default();
        if prior.roots != roots {
            return Err(invalid("Workspace changed while awaiting approval."));
        }
        tx.execute(
            "UPDATE projects SET workspace_roots_json=?1, updated_at=datetime('now') WHERE id=?2",
            rusqlite::params![serde_json::to_string(&next.roots)?, project],
        )?;
        tx.commit()?;
        if history.snapshots.last() != Some(prior) {
            history.snapshots = vec![prior.clone()];
        }
        history.snapshots.push(next.clone());
        Ok(())
    }
}

fn targets(tool: &str, args: &Value) -> Vec<PathBuf> {
    if tool == "office_artifact" {
        return args["workspace_root"]
            .as_str()
            .map(PathBuf::from)
            .into_iter()
            .collect();
    }
    let mut paths = crate::workspace_rules::invocation_targets(args);
    if tool == "run_shell" {
        let cwd = args["cwd"].as_str().map(PathBuf::from).unwrap_or_default();
        for value in super::run_shell_tool::direct_operands(args) {
            let path = Path::new(&value);
            if path.is_absolute() || path.starts_with("..") {
                paths.push(cwd.join(path));
            }
        }
    }
    paths
}

fn outside(
    paths: &[PathBuf],
    local: &Workspace,
    allowed: &[PathBuf],
) -> Result<Vec<String>, CoreError> {
    let mut folders = BTreeSet::new();
    for raw in paths {
        let path = local.resolve_relative(raw)?;
        // A missing file may be created, but don't offer an entire drive
        // just because part of a misspelled path does not exist.
        let resolved = super::path_utils::canonicalize_with_optional_missing(&path, true)
            .map_err(CoreError::InvalidInput)?;
        if allowed.iter().any(|root| resolved.starts_with(root)) {
            continue;
        }
        let directory = if resolved.is_dir() {
            resolved.as_path()
        } else {
            resolved.parent().filter(|p| p.is_dir()).ok_or_else(|| {
                invalid("Choose the existing parent folder of the requested path.")
            })?
        };
        if directory.parent().is_none() {
            return Err(invalid(
                "Select a specific workspace folder instead of a filesystem root.",
            ));
        }
        folders.insert(directory.to_string_lossy().into_owned());
    }
    Ok(Workspace::validate(&folders.into_iter().collect::<Vec<_>>())?.roots)
}

pub struct Access<'a> {
    pub db: &'a Database,
    pub chat: Option<&'a str>,
    pub turn: Option<&'a str>,
    pub sources: &'a [String],
    pub mode: ToolApprovalMode,
    pub approval: Option<&'a ApprovalCallback>,
    pub events: &'a Sender<AgentEvent>,
    pub cancel: &'a CancellationToken,
}

impl ToolRegistry {
    pub async fn with_approved_workspace(
        &self,
        tool: &str,
        args: &Value,
        access: Access<'_>,
    ) -> Result<Option<Self>, CoreError> {
        let reader = matches!(
            tool,
            "read_file"
                | "read_files"
                | "list_dir"
                | "glob_files"
                | "search_files"
                | "code_intelligence"
                | "extract_image_text"
        );
        if !reader
            && !matches!(
                tool,
                "create_file"
                    | "edit_file"
                    | "write_note"
                    | "open_in_nexa"
                    | "office_artifact"
                    | "workspace_rules"
                    | "run_shell"
            )
        {
            return Ok(None);
        }
        if self.workspace_files_only
            || (self.worker_workspace || self.read_only_worker) && !reader
            || tool == "run_shell"
                && (args["activityId"]
                    .as_str()
                    .is_some_and(|id| !id.trim().is_empty())
                    || matches!(
                        args["service_action"].as_str(),
                        Some("status" | "wait" | "stop")
                    ))
        {
            return Ok(None);
        }
        let mut scoped = self.clone();
        if access.mode == ToolApprovalMode::AllowAll {
            // Only host-selected Full Access. No project mutation or shell
            // grant from model arguments. Worker writes stay in the checkout.
            scoped.dispatch_full_access = Some(true);
            return Ok(Some(scoped));
        }
        // Pin the per-turn mode even when the saved shell profile is Open
        // and no project folder has been chosen.
        scoped.dispatch_full_access = Some(false);
        let empty = Workspace { roots: vec![] };
        let local = match self.workspace() {
            Some(workspace) => workspace,
            None if !self.worker_workspace
                && access.chat.is_some_and(|chat| {
                    access
                        .db
                        .get_conversation(chat)
                        .is_ok_and(|c| c.project_id.is_some())
                })
                && (targets(tool, args).iter().any(|p| p.is_absolute())
                    || access.chat.zip(access.turn).is_some_and(|(chat, id)| {
                        !access
                            .db
                            .workspace_grants
                            .get(chat, id)
                            .history
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .snapshots
                            .is_empty()
                    })) =>
            {
                &empty
            }
            None => return Ok(Some(scoped)),
        };
        let parent = if self.worker_workspace {
            let Some(workspace) = self
                .worker_references
                .as_ref()
                .and_then(|r| r.read_workspace.as_ref())
            else {
                return Ok(None);
            };
            workspace
        } else {
            local
        };
        let paths = targets(tool, args);
        let (Some(chat), Some(id)) = (access.chat, access.turn) else {
            return Ok(Some(scoped));
        };
        let db = access.db;
        // ACP may supply a launch directory when there is no project.
        // Keep that directory scoped and usable without creating a project.
        if db.get_conversation(chat)?.project_id.is_none() {
            return Ok(Some(scoped));
        }
        let turn = db.workspace_grants.get(chat, id);
        let _owner = tokio::select! {
            biased;
            _ = access.cancel.cancelled() => return Err(invalid("Folder access cancelled.")),
            lock = turn.serial.lock() => lock,
        };
        let mut current = db.authorized_workspace_for_turn(chat, id, parent)?;
        let mut allowed = current
            .roots
            .iter()
            .chain(local.roots.iter())
            .filter_map(|s| std::fs::canonicalize(s).ok())
            .collect::<Vec<_>>();
        if reader && self.worker_references.is_some() {
            let mut ctx = ToolExecutionContext::new("scope", "{}", db, access.sources);
            ctx.workspace = Some(local);
            if let Some(grant) = scoped.worker_references.as_mut() {
                if grant.read_workspace.is_some() {
                    Arc::make_mut(grant).read_workspace = Some(current.clone());
                }
            }
            ctx.tool_registry = Some(&scoped);
            allowed.extend(
                super::readable_file_access_policy(&ctx)?
                    .sources
                    .iter()
                    .filter_map(|s| std::fs::canonicalize(&s.root_path).ok()),
            );
        }
        let folders = outside(
            &paths,
            if self.worker_workspace {
                local
            } else {
                &current
            },
            &allowed,
        )?;
        if !folders.is_empty() {
            let Some(ask) = access
                .approval
                .filter(|_| access.mode == ToolApprovalMode::Ask)
            else {
                return Err(invalid(
                    "Folder access needs an interactive workspace approval.",
                ));
            };
            if db.checked_worktree_workspace(chat)?.is_some() {
                return Err(invalid("Switch to the project conversation to add a folder outside this isolated worktree."));
            }
            if folders.iter().any(|f| {
                turn.history
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .declined
                    .contains(f)
            }) {
                return Err(invalid("Folder access was already declined for this turn. Do not retry through another tool."));
            }
            let project = db
                .get_conversation(chat)?
                .project_id
                .ok_or_else(|| invalid("Choose a project to add a folder."))?;
            let name = db.get_project(&project)?.name;
            let mut roots = current.roots.clone();
            roots.extend(folders.iter().cloned());
            let next = Workspace::validate(&roots)?;
            let preview = json!({"folders":folders,"tool":tool,"project":name});
            let mut req = ApprovalRequest::new(uuid::Uuid::new_v4().to_string(),"add_workspace_folder",
                &preview,ApprovalRisk::High,format!("{tool} requested access outside {name}. Add these folders to this project's workspace for all its chats? Existing write and command permissions still apply.")).with_default_deadline();
            req.target_kind = "workspace_folder".into();
            req.target_value = folders.join("\n");
            req.arguments_preview = preview.to_string();
            req.choices = vec!["Add to project and continue".into(), "Decline".into()];
            access
                .events
                .send(AgentEvent::ApprovalRequested {
                    request: req.clone(),
                })
                .await
                .map_err(|_| invalid("Workspace approval unavailable."))?;
            let decision = tokio::select! {
                biased;
                _ = access.cancel.cancelled() => ApprovalDecision::Deny,
                _ = tokio::time::sleep(req.remaining_timeout()) => ApprovalDecision::Deny,
                answer = ask(req.clone()) => answer,
            };
            let result = if decision == ApprovalDecision::SelectOption(0)
                && !access.cancel.is_cancelled()
            {
                db.append_folders(&turn, &project, &current, &next)
            } else {
                turn.history
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .declined
                    .extend(folders);
                Err(invalid("Workspace unchanged. Folder access was not approved. Do not repeat through another tool."))
            };
            let resolved = if result.is_err() && decision == ApprovalDecision::SelectOption(0) {
                ApprovalDecision::Deny
            } else {
                decision
            };
            let _ = access
                .events
                .send(AgentEvent::ApprovalResolved {
                    request_id: req.id,
                    decision: resolved,
                })
                .await;
            result?;
            current = next;
        }
        if !self.worker_workspace {
            scoped.workspace = Some(current.clone());
        }
        if let Some(grant) = scoped.worker_references.as_mut() {
            if grant.read_workspace.is_some() {
                Arc::make_mut(grant).read_workspace = Some(current);
            }
        }
        Ok(Some(scoped))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn project(root: &Path) -> (Database, String, ToolRegistry) {
        let db = Database::open_memory().unwrap();
        let project = db
            .create_project(
                &serde_json::from_value(json!({
                    "name":"folder access","workspaceRoots":[root]
                }))
                .unwrap(),
            )
            .unwrap();
        let chat = db
            .create_conversation(
                &serde_json::from_value(json!({
                    "provider":"open_ai","model":"test","projectId":project.id
                }))
                .unwrap(),
            )
            .unwrap();
        let tools = crate::tools::default_tool_registry()
            .with_workspace(db.conversation_workspace(&chat.id).unwrap());
        (db, chat.id, tools)
    }

    async fn read(
        db: &Database,
        chat: &str,
        registry: &ToolRegistry,
        file: &Path,
        mode: ToolApprovalMode,
        ask: &ApprovalCallback,
    ) -> Result<String, CoreError> {
        let args = json!({"path":file});
        let (events, _rx) = tokio::sync::mpsc::channel(4);
        let tools = registry
            .with_approved_workspace(
                "read_file",
                &args,
                Access {
                    db,
                    chat: Some(chat),
                    turn: Some("turn"),
                    sources: &[],
                    mode,
                    approval: Some(ask),
                    events: &events,
                    cancel: &CancellationToken::new(),
                },
            )
            .await?
            .unwrap();
        let body = args.to_string();
        let result = tools
            .execute(
                "read_file",
                ToolExecutionContext::new("read", &body, db, &[]).with_conversation_id(Some(chat)),
            )
            .await?;
        assert!(!result.is_error, "{}", result.content);
        Ok(result.content)
    }

    #[tokio::test]
    async fn explicit_run_checks_the_directory_but_activity_polling_does_not() {
        let root = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let (db, chat, tools) = project(root.path());
        let (events, _rx) = tokio::sync::mpsc::channel(4);
        let cancel = CancellationToken::new();
        let ask: ApprovalCallback = Arc::new(|req| {
            assert_eq!(req.tool_name, "add_workspace_folder");
            Box::pin(async { ApprovalDecision::SelectOption(1) })
        });
        let access = || Access {
            db: &db,
            chat: Some(&chat),
            turn: Some("turn"),
            sources: &[],
            mode: ToolApprovalMode::Ask,
            approval: Some(&ask),
            events: &events,
            cancel: &cancel,
        };
        let run =
            json!({"program":"git","args":["status"],"service_action":"run","cwd":other.path()});
        assert!(tools
            .with_approved_workspace("run_shell", &run, access())
            .await
            .is_err());
        assert!(tools
            .with_approved_workspace("run_shell", &json!({"activityId":"job"}), access())
            .await
            .unwrap()
            .is_none());
        let scoped = tools
            .with_workspace(None)
            .with_approved_workspace("read_file", &json!({"path":"a.txt"}), access())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(scoped.dispatch_full_access, Some(false));
    }

    #[tokio::test]
    async fn full_access_reads_external_files_for_parent_and_workers_without_changing_roots() {
        let root = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let file = other.path().join("document.txt");
        std::fs::write(&file, "external marker").unwrap();
        let (db, chat, registry) = project(root.path());
        let ask: ApprovalCallback = Arc::new(|_| panic!("Full Access must never prompt"));
        for tools in [
            registry.clone(),
            registry.read_only_worker(),
            registry
                .clone()
                .with_worker_workspace(registry.workspace().unwrap().clone()),
            registry.clone().with_workspace(None).read_only_worker(),
        ] {
            assert!(
                read(&db, &chat, &tools, &file, ToolApprovalMode::AllowAll, &ask)
                    .await
                    .unwrap()
                    .contains("external marker")
            );
        }
        assert_eq!(
            db.conversation_workspace(&chat).unwrap().as_ref(),
            registry.workspace()
        );
    }

    #[tokio::test]
    async fn the_first_approved_folder_becomes_the_working_directory_in_an_empty_project() {
        let root = tempfile::tempdir().unwrap();
        let (db, chat, tools) = project(root.path());
        db.conn()
            .execute("UPDATE projects SET workspace_roots_json=NULL", [])
            .unwrap();
        let tools = tools.with_workspace(None);
        let file = root.path().join("note.txt");
        std::fs::write(&file, "first approved folder").unwrap();
        let ask: ApprovalCallback =
            Arc::new(|_| Box::pin(async { ApprovalDecision::SelectOption(0) }));
        read(&db, &chat, &tools, &file, ToolApprovalMode::Ask, &ask)
            .await
            .unwrap();
        let again: ApprovalCallback = Arc::new(|_| panic!("Use the already approved root"));
        assert!(read(
            &db,
            &chat,
            &tools,
            Path::new("note.txt"),
            ToolApprovalMode::Ask,
            &again
        )
        .await
        .unwrap()
        .contains("first approved folder"));
    }

    #[tokio::test]
    async fn concurrent_parent_and_worker_reads_share_one_explicit_addition() {
        let root = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let file = other.path().join("document.txt");
        std::fs::write(&file, "outside marker").unwrap();
        let (db, chat, tools) = project(root.path());
        let count = Arc::new(AtomicUsize::new(0));
        let calls = count.clone();
        let folder = Workspace::validate(&[other.path().display().to_string()])
            .unwrap()
            .roots[0]
            .clone();
        let ask: ApprovalCallback = Arc::new(move |req| {
            assert_eq!(req.tool_name, "add_workspace_folder");
            assert_eq!(req.target_value, folder);
            assert_eq!(req.choices.len(), 2);
            calls.fetch_add(1, Ordering::SeqCst);
            Box::pin(async {
                tokio::task::yield_now().await;
                ApprovalDecision::SelectOption(0)
            })
        });
        let worker = tools.read_only_worker();
        let (a, b) = tokio::join!(
            read(&db, &chat, &worker, &file, ToolApprovalMode::Ask, &ask),
            read(&db, &chat, &tools, &file, ToolApprovalMode::Ask, &ask)
        );
        for text in [a, b] {
            assert!(text.unwrap().contains("outside marker"));
        }
        assert_eq!(count.load(Ordering::SeqCst), 1);
        let old = tools.workspace().unwrap();
        let updated = db
            .authorized_workspace_for_turn(&chat, "turn", old)
            .unwrap();
        assert_eq!(updated.cwd(), old.cwd());
        assert_eq!(updated.roots.len(), 2);
        assert!(db
            .authorized_workspace_for_turn(&chat, "another", old)
            .is_err());
        assert_eq!(db.conversation_workspace(&chat).unwrap(), Some(updated));
    }

    #[tokio::test]
    async fn only_explicit_selection_can_expand_a_workspace_and_denial_is_not_retried() {
        let root = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let file = other.path().join("document.txt");
        std::fs::write(&file, "private").unwrap();
        for answer in [
            ApprovalDecision::SelectOption(1),
            ApprovalDecision::Deny,
            ApprovalDecision::AllowSession,
            ApprovalDecision::AllowOnce,
        ] {
            let (db, chat, tools) = project(root.path());
            let ask: ApprovalCallback = Arc::new(move |_| Box::pin(async move { answer }));
            assert!(read(&db, &chat, &tools, &file, ToolApprovalMode::Ask, &ask)
                .await
                .is_err());
            let again: ApprovalCallback = Arc::new(|_| panic!("must not repeat a rejected prompt"));
            assert!(read(
                &db,
                &chat,
                &tools.read_only_worker(),
                &file,
                ToolApprovalMode::Ask,
                &again
            )
            .await
            .is_err());
            assert_eq!(
                db.conversation_workspace(&chat).unwrap().as_ref(),
                tools.workspace()
            );
        }
    }
}
