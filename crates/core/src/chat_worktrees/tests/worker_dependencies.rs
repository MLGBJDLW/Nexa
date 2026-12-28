use super::fixture;
use crate::workspace::worker::{decide, preview, WorkerIsolationLease, WorkerIsolationMode};
use std::{
    fs,
    path::{Path, PathBuf},
};
use uuid::Uuid;

fn checkout(lease: &WorkerIsolationLease) -> PathBuf {
    PathBuf::from(lease.workspace().unwrap().cwd().unwrap())
}

fn checkout_text(path: PathBuf) -> String {
    fs::read_to_string(path).unwrap().replace("\r\n", "\n")
}

#[tokio::test]
async fn worker_candidate_stays_bound_to_primary_workspace_after_read_root_addition() {
    let (dir, db, chat, _, source) = fixture().await;
    let additional = dir.path().join("references");
    fs::create_dir(&additional).unwrap();
    fs::write(additional.join("same.txt"), "reference").unwrap();
    let project = db.get_conversation(&chat).unwrap().project_id.unwrap();
    let roots = |first: &Path, second: &Path| {
        db.update_project(
            &project,
            &serde_json::from_value(serde_json::json!({"workspaceRoots":[first,second]})).unwrap(),
        )
        .unwrap();
    };
    let initial = db.conversation_workspace(&chat).unwrap().unwrap();
    let mode = WorkerIsolationMode::ArtifactStaging;
    let lease = WorkerIsolationLease::prepare(&db, mode, &initial, &["same.txt".into()])
        .await
        .unwrap();
    fs::write(checkout(&lease).join("same.txt"), "candidate\n").unwrap();
    let record = lease
        .finish(&db, &chat, "Review", &[], None)
        .await
        .unwrap()
        .unwrap();
    let id = Uuid::parse_str(&record.id).unwrap();
    roots(&additional, &source);
    assert!(decide(&db, &chat, id, true).await.is_err());
    roots(&source, &additional);
    decide(&db, &chat, id, true).await.unwrap();
    assert_eq!(checkout_text(source.join("same.txt")), "candidate\n");
    assert_eq!(checkout_text(additional.join("same.txt")), "reference");
    let extended = db.conversation_workspace(&chat).unwrap().unwrap();
    let next = WorkerIsolationLease::prepare(&db, mode, &extended, &["same.txt".into()])
        .await
        .unwrap();
    assert_eq!(
        checkout_text(checkout(&next).join("same.txt")),
        "candidate\n"
    );
}

#[tokio::test]
async fn dependent_shards_read_transitive_changes_and_promote_only_their_own_deltas_in_order() {
    for mode in [
        WorkerIsolationMode::ArtifactStaging,
        WorkerIsolationMode::GitWorktree,
    ] {
        let (_dir, db, chat, other, source) = fixture().await;
        let workspace = db.conversation_workspace(&chat).unwrap().unwrap();
        let a = WorkerIsolationLease::prepare(&db, mode, &workspace, &["same.txt".into()])
            .await
            .unwrap();
        fs::write(checkout(&a).join("same.txt"), "interface\n").unwrap();
        fs::write(checkout(&a).join("contract.txt"), "API\n").unwrap();
        let a = a
            .finish(&db, &chat, "Interface", &[], None)
            .await
            .unwrap()
            .unwrap();
        let aid = Uuid::parse_str(&a.id).unwrap();
        assert!(WorkerIsolationLease::prepare_with_dependencies(
            &db,
            mode,
            &workspace,
            &[],
            &other,
            &[aid]
        )
        .await
        .is_err());
        let b = WorkerIsolationLease::prepare_with_dependencies(
            &db,
            mode,
            &workspace,
            &["contract.txt".into()],
            &chat,
            &[aid],
        )
        .await
        .unwrap();
        assert_eq!(checkout_text(checkout(&b).join("same.txt")), "interface\n");
        let contract = checkout_text(checkout(&b).join("contract.txt"));
        fs::write(checkout(&b).join("client.txt"), format!("Uses {contract}")).unwrap();
        let b = b
            .finish(&db, &chat, "Client", &["client.txt".into()], None)
            .await
            .unwrap()
            .unwrap();
        let bid = Uuid::parse_str(&b.id).unwrap();
        let patch = preview(&db, &chat, bid).unwrap().text;
        assert!(
            patch.contains("client.txt")
                && !patch.contains("contract.txt")
                && !patch.contains("same.txt")
        );
        assert_eq!(b.prerequisite_ids, vec![aid]);

        // Reverse order and duplicate the shared ancestor in the handoff.
        let c = WorkerIsolationLease::prepare_with_dependencies(
            &db,
            mode,
            &workspace,
            &[],
            &chat,
            &[bid, aid, bid],
        )
        .await
        .unwrap();
        assert_eq!(checkout_text(checkout(&c).join("client.txt")), "Uses API\n");
        assert_eq!(checkout_text(checkout(&c).join("same.txt")), "interface\n");
        fs::write(checkout(&c).join("index.txt"), "client\n").unwrap();
        let c = c
            .finish(&db, &chat, "Index", &["index.txt".into()], None)
            .await
            .unwrap()
            .unwrap();
        let cid = Uuid::parse_str(&c.id).unwrap();
        assert_eq!(c.prerequisite_ids, vec![aid, bid]);
        assert!(decide(&db, &chat, cid, true)
            .await
            .unwrap_err()
            .to_string()
            .contains(&a.id));
        assert!(decide(&db, &chat, bid, true).await.is_err());
        assert_eq!(
            fs::read_to_string(source.join("same.txt")).unwrap(),
            "original\n"
        );
        for path in ["index.txt", "client.txt", "contract.txt"] {
            assert!(!source.join(path).exists());
        }

        decide(&db, &chat, aid, true).await.unwrap();
        fs::write(source.join("same.txt"), "edited after acceptance\n").unwrap();
        let d = WorkerIsolationLease::prepare_with_dependencies(
            &db,
            mode,
            &workspace,
            &[],
            &chat,
            &[bid],
        )
        .await
        .unwrap();
        assert_eq!(
            checkout_text(checkout(&d).join("same.txt")),
            "edited after acceptance\n"
        );
        assert_eq!(checkout_text(checkout(&d).join("client.txt")), "Uses API\n");
        assert!(d
            .finish(&db, &chat, "Read only", &[], None)
            .await
            .unwrap()
            .is_none());
        assert!(decide(&db, &chat, cid, true)
            .await
            .unwrap_err()
            .to_string()
            .contains(&b.id));
        assert!(!source.join("client.txt").exists());
        decide(&db, &chat, bid, true).await.unwrap();
        decide(&db, &chat, bid, true).await.unwrap();
        decide(&db, &chat, cid, true).await.unwrap();
        assert_eq!(checkout_text(source.join("index.txt")), "client\n");
        assert_eq!(
            fs::read_to_string(source.join("same.txt")).unwrap(),
            "edited after acceptance\n"
        );
    }
}

#[tokio::test]
async fn dependent_shard_rejects_conflicting_and_discarded_prerequisites() {
    let (_dir, db, chat, _, source) = fixture().await;
    let workspace = db.conversation_workspace(&chat).unwrap().unwrap();
    let mode = WorkerIsolationMode::ArtifactStaging;
    let a = WorkerIsolationLease::prepare(&db, mode, &workspace, &["same.txt".into()])
        .await
        .unwrap();
    fs::write(checkout(&a).join("same.txt"), "worker\n").unwrap();
    let a = a
        .finish(&db, &chat, "First", &[], None)
        .await
        .unwrap()
        .unwrap();
    let id = Uuid::parse_str(&a.id).unwrap();
    fs::write(source.join("same.txt"), "concurrent edit\n").unwrap();
    let conflict =
        WorkerIsolationLease::prepare_with_dependencies(&db, mode, &workspace, &[], &chat, &[id])
            .await;
    assert!(conflict.err().unwrap().to_string().contains("conflicts"));
    assert_eq!(
        fs::read_to_string(source.join("same.txt")).unwrap(),
        "concurrent edit\n"
    );
    decide(&db, &chat, id, false).await.unwrap();
    let discarded =
        WorkerIsolationLease::prepare_with_dependencies(&db, mode, &workspace, &[], &chat, &[id])
            .await;
    assert!(discarded.err().unwrap().to_string().contains("discarded"));
}

#[tokio::test]
async fn installed_node_modules_are_private_and_never_enter_candidate_patches() {
    use crate::workspace::worker::{preview, WorkerIsolationLease, WorkerIsolationMode};
    let (dir, db, conversation, _, source) = fixture().await;
    let workspace = db.conversation_workspace(&conversation).unwrap().unwrap();
    let mode = WorkerIsolationMode::GitWorktree;
    let plain = WorkerIsolationLease::prepare(&db, mode, &workspace, &[])
        .await
        .unwrap();
    assert!(!Path::new(&plain.workspace().unwrap().roots[0])
        .join("node_modules")
        .exists());
    drop(plain);
    // An installation excluded only in the source's private Git configuration.
    std::fs::write(source.join(".git/info/exclude"), "node_modules/\n").unwrap();
    let app = source.join("packages/app");
    let modules = source.join("node_modules");
    let store = modules.join(".pnpm/calculator/node_modules/calculator");
    std::fs::create_dir_all(&store).unwrap();
    std::fs::create_dir_all(app.join("node_modules/local-helper")).unwrap();
    std::fs::write(source.join("package.json"), "{}").unwrap();
    std::fs::write(app.join("package.json"), "{}").unwrap();
    std::fs::write(store.join("index.js"), "module.exports=20").unwrap();
    std::fs::write(
        app.join("node_modules/local-helper/index.js"),
        "module.exports=3",
    )
    .unwrap();
    let external = dir.path().join("unrelated-package");
    std::fs::create_dir(&external).unwrap();
    fn directory_link(target: &Path, link: &Path) {
        #[cfg(unix)]
        std::os::unix::fs::symlink(target, link).unwrap();
        #[cfg(windows)]
        junction::create(target, link).unwrap();
    }
    directory_link(&store, &modules.join("calculator"));
    directory_link(&external, &modules.join("external"));
    let lease = WorkerIsolationLease::prepare(&db, mode, &workspace, &[])
        .await
        .unwrap();
    let checkout = PathBuf::from(&lease.workspace().unwrap().roots[0]);
    assert!(!checkout.join("node_modules/external").exists());
    assert!(
        std::fs::canonicalize(checkout.join("node_modules/calculator"))
            .unwrap()
            .starts_with(std::fs::canonicalize(&checkout).unwrap())
    );
    assert!(checkout
        .join("packages/app/node_modules/local-helper/index.js")
        .is_file());
    if let Ok(result) = std::process::Command::new("node")
        .current_dir(checkout.join("packages/app"))
        .args(["-p", "require('calculator') + require('local-helper')"])
        .output()
    {
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        assert_eq!(String::from_utf8(result.stdout).unwrap().trim(), "23");
    }
    std::fs::write(
        checkout.join("node_modules/calculator/index.js"),
        "module.exports=21",
    )
    .unwrap();
    assert_eq!(
        std::fs::read_to_string(store.join("index.js")).unwrap(),
        "module.exports=20"
    );
    std::fs::write(checkout.join("same.txt"), "updated source\n").unwrap();
    let candidate = lease
        .finish(&db, &conversation, "node check", &[], None)
        .await
        .unwrap()
        .unwrap();
    let diff = preview(
        &db,
        &conversation,
        uuid::Uuid::parse_str(&candidate.id).unwrap(),
    )
    .unwrap()
    .text;
    assert!(diff.contains("updated source"));
    assert!(!diff.contains("node_modules"));
}
