use super::fixture;
use crate::workspace::worker::{decide, preview, WorkerIsolationLease, WorkerIsolationMode};
use std::{fs, path::PathBuf};
use uuid::Uuid;

fn checkout(lease: &WorkerIsolationLease) -> PathBuf {
    PathBuf::from(lease.workspace().unwrap().cwd().unwrap())
}

fn checkout_text(path: PathBuf) -> String {
    fs::read_to_string(path).unwrap().replace("\r\n", "\n")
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
