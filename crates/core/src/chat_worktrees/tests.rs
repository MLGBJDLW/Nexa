use super::*;
use serde_json::json;
mod worker_dependencies;

async fn fixture() -> (tempfile::TempDir, Database, String, String, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source-日本語");
    std::fs::create_dir(&source).unwrap();
    git_text(&source, &["init"]).await.unwrap();
    git_text(&source, &["config", "core.autocrlf", "false"])
        .await
        .unwrap();
    std::fs::write(source.join("same.txt"), "original\n").unwrap();
    git_text(&source, &["add", "."]).await.unwrap();
    git_text(&source, &["commit", "-m", "initial"])
        .await
        .unwrap();
    let db = Database::new(dir.path().join("nexa.db")).unwrap();
    let project = db
        .create_project(
            &serde_json::from_value(json!({"name":"parallel","workspaceRoots":[source]})).unwrap(),
        )
        .unwrap();
    let first = db
        .create_conversation(
            &serde_json::from_value(
                json!({"provider":"open_ai","model":"test","projectId":project.id}),
            )
            .unwrap(),
        )
        .unwrap();
    let second = db
        .create_conversation(
            &serde_json::from_value(
                json!({"provider":"open_ai","model":"test","projectId":project.id}),
            )
            .unwrap(),
        )
        .unwrap();
    (dir, db, first.id, second.id, source)
}

#[tokio::test]
async fn project_worktree_bindings_include_idle_owners_and_exclude_archived_worktrees() {
    let (_dir, db, first, second, _) = fixture().await;
    let project = db.get_conversation(&first).unwrap().project_id.unwrap();
    let owner = create(&db, &second, "HEAD").await.unwrap();
    let bindings = db.project_worktree_bindings(&project).unwrap();
    assert_eq!(bindings.len(), 1);
    assert_eq!(bindings[0].conversation_id, second);
    assert_eq!(bindings[0].branch, owner.branch);
    assert_eq!(
        crate::workspace::worker::paired::worktrees(&db, &first).unwrap(),
        json!([{"conversationId":second,"title":bindings[0].title}])
    );
    assert!(db
        .project_worktree_bindings("another-project")
        .unwrap()
        .is_empty());
    archive(&db, &second).await.unwrap();
    assert!(db.project_worktree_bindings(&project).unwrap().is_empty());
}

#[tokio::test]
async fn rewind_branch_uses_the_original_checkout_and_holds_its_activity_lease() {
    let (_dir, db, owner, _, _) = fixture().await;
    let worktree = create(&db, &owner, "HEAD").await.unwrap();
    crate::turn_file_changes::seed_file_change_turn(&db, &owner, "rewind-turn");
    db.conn().execute("INSERT INTO messages(id,conversation_id,role,sort_order,tool_calls_json) VALUES('round',?1,'assistant',1,?2)",
        rusqlite::params![owner,json!([{"id":"read","name":"read_file","arguments":"{}"}]).to_string()]).unwrap();
    let step = crate::conversation::rewind::ToolStep {
        conversation_id: owner.clone(),
        turn_id: "rewind-turn".into(),
        call_id: "read".into(),
    };
    let preview = db.preview_tool_step(&step).unwrap();
    let branch = db
        .rewind_tool_step(
            &step,
            &preview.revision,
            &uuid::Uuid::new_v4().to_string(),
            false,
        )
        .unwrap();
    assert_eq!(
        db.conversation_workspace(&branch.id).unwrap(),
        db.conversation_workspace(&owner).unwrap()
    );
    let guard = activity(&db, &branch.id).unwrap();
    assert!(exclusive(&db, &owner).is_err());
    drop(guard);
    archive(&db, &owner).await.unwrap();
    assert!(db.conversation_workspace(&branch.id).is_err());
    restore(&db, &owner).await.unwrap();
    assert_eq!(
        db.effective_chat_worktree(&branch.id).unwrap().unwrap().id,
        worktree.id
    );
}

#[tokio::test]
async fn worker_candidates_isolate_dirty_code_and_binary_documents_until_accepted() {
    use crate::workspace::worker::{decide, list, WorkerIsolationLease, WorkerIsolationMode};
    for mode in [
        WorkerIsolationMode::GitWorktree,
        WorkerIsolationMode::ArtifactStaging,
    ] {
        let (_dir, db, conversation, other_conversation, root) = fixture().await;
        if mode == WorkerIsolationMode::ArtifactStaging {
            // Exercise the ordinary-folder path without any Git ancestor.
            std::fs::rename(root.join(".git"), _dir.path().join("original-git")).unwrap();
        }
        let target = root.join("review.bin");
        std::fs::write(&target, b"uncommitted\0bytes").unwrap();
        let workspace = db.conversation_workspace(&conversation).unwrap().unwrap();
        let files = vec!["review.bin".into()];
        let (a, b) = tokio::join!(
            WorkerIsolationLease::prepare(&db, mode, &workspace, &files),
            WorkerIsolationLease::prepare(&db, mode, &workspace, &files)
        );
        let (a, b) = (a.unwrap(), b.unwrap());
        assert_eq!(crate::workspace::worker::recover_staging(&db).unwrap(), 0);
        for (lease, replacement) in [(&a, b"one\0"), (&b, b"two\0")] {
            let path = PathBuf::from(lease.workspace().unwrap().cwd().unwrap()).join("review.bin");
            assert_eq!(std::fs::read(&path).unwrap(), b"uncommitted\0bytes");
            std::fs::write(&path, replacement).unwrap();
        }
        assert!(a
            .finish(&db, &conversation, "wrong shard", &["other".into()], None)
            .await
            .is_err());
        let first = a
            .finish(&db, &conversation, "first", &["review.bin".into()], None)
            .await
            .unwrap()
            .unwrap();
        let second = b
            .finish(&db, &conversation, "second", &[], None)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"uncommitted\0bytes");
        assert_eq!(list(&db, Some(&conversation)).unwrap().len(), 2);
        let first_id = uuid::Uuid::parse_str(&first.id).unwrap();
        use crate::tools::{code_review_tool::CodeReviewTool, ToolExecutionContext, ToolRegistry};
        let mut parent = ToolRegistry::new().with_workspace(Some(workspace.clone()));
        parent.register(Box::new(CodeReviewTool));
        let args = json!({"action":"apply_candidate","candidate_id":first_id});
        assert!(parent.requires_confirmation("code_review", &args));
        let body = args.to_string();
        let request = || {
            ToolExecutionContext::new("promote", &body, &db, &[])
                .with_conversation_id(Some(&conversation))
        };
        let inherited = parent
            .read_only_worker()
            .execute("code_review", request())
            .await;
        assert!(inherited.map_or(true, |result| result.is_error));
        assert_eq!(std::fs::read(&target).unwrap(), b"uncommitted\0bytes");
        let accepted = parent.execute("code_review", request()).await.unwrap();
        assert!(!accepted.is_error, "{}", accepted.content);
        decide(&db, &conversation, first_id, true).await.unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"one\0");
        if mode == WorkerIsolationMode::ArtifactStaging {
            use crate::workspace::worker::open_backup;
            use std::io::Read;
            let backup = open_backup(&db, &conversation, first_id).unwrap();
            let mut archive = zip::ZipArchive::new(backup).unwrap();
            let mut original = Vec::new();
            archive
                .by_name("files/review.bin")
                .unwrap()
                .read_to_end(&mut original)
                .unwrap();
            assert_eq!(original, b"uncommitted\0bytes");
            assert!(open_backup(&db, &other_conversation, first_id).is_err());
        }
        assert!(decide(
            &db,
            &conversation,
            uuid::Uuid::parse_str(&second.id).unwrap(),
            true
        )
        .await
        .is_err());
        assert_eq!(std::fs::read(&target).unwrap(), b"one\0");
    }
}

#[tokio::test]
async fn two_chats_survive_restart_and_archive_preserves_working_and_staged_versions() {
    let (_dir, db, first, second, source) = fixture().await;
    // The source is deliberately dirty: creation starts at the selected commit.
    std::fs::write(source.join("same.txt"), "source-only").unwrap();
    let a = create(&db, &first, "HEAD").await.unwrap();
    let b = create(&db, &second, "HEAD").await.unwrap();
    assert_ne!(a.path, b.path);
    let a_root = Path::new(&a.path);
    let b_root = Path::new(&b.path);
    std::fs::write(a_root.join("same.txt"), "staged first").unwrap();
    git_text(a_root, &["add", "same.txt"]).await.unwrap();
    std::fs::write(a_root.join("same.txt"), "working first").unwrap();
    std::fs::write(a_root.join("新文件.txt"), "untracked first").unwrap();
    std::fs::write(b_root.join("same.txt"), "second").unwrap();
    let reopened = Database::new(db.db_path().unwrap()).unwrap();
    assert_eq!(
        reopened
            .conversation_workspace(&first)
            .unwrap()
            .unwrap()
            .cwd(),
        Some(a.path.as_str())
    );
    assert_eq!(
        crate::git_workspace::conversation_sources(&db, &second).unwrap()[0].1,
        b_root
    );
    let lease = activity(&db, &first).unwrap();
    assert!(archive(&db, &first)
        .await
        .unwrap_err()
        .to_string()
        .contains("close its terminals"));
    drop(lease);
    let archived = archive(&db, &first).await.unwrap();
    assert!(!a_root.exists());
    assert!(db.conversation_workspace(&first).is_err());
    assert_eq!(
        git_text(
            Path::new(&archived.common_dir),
            &[
                "show",
                &format!("{}:same.txt", archived.index_snapshot_sha.unwrap())
            ]
        )
        .await
        .unwrap(),
        "staged first"
    );
    let restored = restore(&reopened, &first).await.unwrap();
    assert_eq!(restored.status, "ready");
    assert_eq!(
        std::fs::read_to_string(a_root.join("same.txt")).unwrap(),
        "working first"
    );
    assert_eq!(
        std::fs::read_to_string(a_root.join("新文件.txt")).unwrap(),
        "untracked first"
    );
    assert_eq!(
        std::fs::read_to_string(b_root.join("same.txt")).unwrap(),
        "second"
    );
    assert_eq!(
        std::fs::read_to_string(source.join("same.txt")).unwrap(),
        "source-only"
    );
    assert!(db.remove_conversation_from_project(&first).is_err());
}

#[tokio::test]
async fn archive_refuses_ignored_embedded_and_tampered_paths_without_removing_files() {
    let (_dir, db, first, _, source) = fixture().await;
    let mut record = create(&db, &first, "HEAD").await.unwrap();
    let root = PathBuf::from(&record.path);
    std::fs::write(root.join(".gitignore"), "private.txt\n").unwrap();
    std::fs::write(root.join("private.txt"), "preserve").unwrap();
    assert!(archive(&db, &first)
        .await
        .unwrap_err()
        .to_string()
        .contains("ignored"));
    assert!(root.join("private.txt").exists());
    std::fs::remove_file(root.join("private.txt")).unwrap();
    std::fs::create_dir_all(root.join("nested/.git")).unwrap();
    assert!(archive(&db, &first)
        .await
        .unwrap_err()
        .to_string()
        .contains("embedded"));
    record.path = display(&source);
    db.save_chat_worktree(&record).unwrap();
    assert!(archive(&db, &first).await.is_err());
    assert!(source.join("same.txt").exists());
}

#[tokio::test]
async fn interrupted_operations_reconcile_without_implicit_deletion() {
    let (_dir, db, first, _, _) = fixture().await;
    let mut record = create(&db, &first, "HEAD").await.unwrap();
    record.status = "creating".into();
    db.save_chat_worktree(&record).unwrap();
    assert!(db.conversation_workspace(&first).is_err());
    assert_eq!(recover(&db, &first).await.unwrap().unwrap().status, "ready");
    let archived = archive(&db, &first).await.unwrap();
    let mut interrupted = archived.clone();
    interrupted.status = "archiving".into();
    db.save_chat_worktree(&interrupted).unwrap();
    assert_eq!(
        recover(&db, &first).await.unwrap().unwrap().status,
        "archived"
    );
    restore(&db, &first).await.unwrap();
    assert_eq!(
        std::fs::read_to_string(Path::new(&archived.path).join("same.txt")).unwrap(),
        "original\n"
    );
}

#[tokio::test]
async fn failed_identity_is_durable_and_workspace_resolution_checks_git_pointers() {
    let (_directory, db, first, second, _) = fixture().await;
    let a = create(&db, &first, "HEAD").await.unwrap();
    let b = create(&db, &second, "HEAD").await.unwrap();
    let git_file = Path::new(&a.path).join(".git");
    let original = std::fs::read(&git_file).unwrap();
    let foreign = std::fs::read(Path::new(&b.path).join(".git")).unwrap();
    std::fs::write(&git_file, &foreign).unwrap();
    assert_eq!(
        inspect(&db, &first).await.unwrap().unwrap().status,
        "needs_recovery"
    );
    let reopened = Database::new(db.db_path().unwrap()).unwrap();
    assert_eq!(
        reopened.chat_worktree(&first).unwrap().unwrap().status,
        "needs_recovery"
    );
    assert!(reopened.conversation_workspace(&first).is_err());
    std::fs::write(&git_file, &original).unwrap();
    assert!(
        reopened.conversation_workspace(&first).is_err(),
        "repairing a pointer still requires explicit recovery"
    );
    recover(&reopened, &first).await.unwrap();
    assert!(reopened.conversation_workspace(&first).is_ok());
    std::fs::write(&git_file, foreign).unwrap();
    assert!(
        reopened.conversation_workspace(&first).is_err(),
        "launch must validate ownership without opening the panel first"
    );
    assert!(Path::new(&a.path).join("same.txt").exists());
    assert!(Path::new(&b.path).join("same.txt").exists());
}
