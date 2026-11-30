use super::*;
use crate::evidence_collections::EvidenceCollection;

fn pocket_fixture(
    name: &str,
    passage: &str,
    original: &[u8],
) -> crate::evidence_collections::CollectedEvidence {
    crate::evidence_collections::CollectedEvidence {
        reference: crate::evidence::EvidenceRef {
            source_id: Uuid::new_v4(),
            document_id: Uuid::new_v4(),
            block_id: Uuid::new_v4(),
            revision: "edition-one".to_owned(),
            document_hash: blake3::hash(original).to_hex().to_string(),
            content_hash: blake3::hash(passage.as_bytes()).to_hex().to_string(),
            locator: Default::default(),
            extraction_method: "text".into(),
            status: "current".into(),
        },
        title: "Field report".into(),
        path: format!("/notes/{name}"),
        content: passage.to_owned(),
        assessment: Default::default(),
    }
}

fn prepare_pocket(
    private: &std::path::Path,
    item: &crate::evidence_collections::CollectedEvidence,
    bytes: &[u8],
) -> PackStage {
    use std::io::Write;
    let mut file = tempfile::tempfile_in(private).unwrap();
    file.write_all(bytes).unwrap();
    let mut stage = PackStage::new(private).unwrap();
    stage
        .add_original(&item.reference.document_hash, file)
        .unwrap();
    stage.push(item).unwrap();
    stage
}

fn policy_for_test(db: &Database) -> crate::privacy::PrivacyConfig {
    let mut policy = db.load_privacy_config().unwrap();
    policy.enabled = true;
    policy.redact_patterns.push(crate::privacy::RedactRule {
        name: "Restricted research".into(),
        pattern: "classifiedtoken".into(),
        replacement: "[private]".into(),
    });
    policy
}

#[test]
fn local_policy_revokes_fts_originals_and_pending_transfers() {
    let private = tempfile::tempdir().unwrap();
    let db = Database::open_memory().unwrap();
    let pack = crate::evidence_collections::CollectionSummary {
        id: "collection/a".into(),
        title: "Notes".into(),
    };
    let bytes = b"Visible sentence. Other page: classifiedtoken.";
    let item = pocket_fixture("report.txt", "Other page: classifiedtoken.", bytes);
    let pending = prepare_pocket(private.path(), &item, bytes);
    prepare_pocket(private.path(), &item, bytes)
        .install(&db, "computer", &pack)
        .unwrap();
    let link = pocket_search(&db, "classifiedtoken", 0).unwrap()[0]["path"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(pocket_original_available(&db, &link).unwrap());
    let config = policy_for_test(&db);
    db.save_privacy_config(&config).unwrap();
    assert!(pending.install(&db, "computer", &pack).is_err());
    assert!(pocket_search(&db, "classifiedtoken", 0).unwrap().is_empty());
    assert!(pocket_search(&db, "", 0).unwrap().is_empty());
    assert_eq!(pocket_packs(&db).unwrap(), json!([]));
    assert!(!pocket_original_available(&db, &link).unwrap());
    assert!(open_pocket_original(&db, &link, private.path()).is_err());
    let count = |sql: &str| {
        db.conn()
            .query_row(sql, [], |r| r.get::<_, i64>(0))
            .unwrap()
    };
    assert_eq!(count("SELECT count(*) FROM pocket_evidence_fts WHERE pocket_evidence_fts MATCH 'classifiedtoken'"),0);
    assert_eq!(count("SELECT count(*) FROM pocket_original_parts"), 0);

    let clean = pocket_fixture("report.txt", "Visible sentence.", bytes);
    prepare_pocket(private.path(), &clean, bytes)
        .install(&db, "computer", &pack)
        .unwrap();
    let card = &pocket_search(&db, "Visible", 0).unwrap()[0];
    assert!(card["path"].is_null());
    assert_eq!(card["originalStatus"], "protected");
    assert_eq!(count("SELECT count(*) FROM pocket_original_parts"), 0);
    assert!(prepare_pocket(private.path(), &item, bytes)
        .install(&db, "computer", &pack)
        .is_err());
    assert_eq!(pocket_search(&db, "Visible", 0).unwrap().len(), 1);
    let opaque = pocket_fixture("report.pdf", "Visible sentence.", b"%PDF-1.7 opaque");
    prepare_pocket(private.path(), &opaque, b"%PDF-1.7 opaque")
        .install(&db, "computer", &pack)
        .unwrap();
    assert_eq!(
        pocket_search(&db, "", 0).unwrap()[0]["originalStatus"],
        "protected"
    );

    let mut exclusions = config;
    exclusions.redact_patterns.push(crate::privacy::RedactRule {
        name: "Protected label".into(),
        pattern: "hiddenheading".into(),
        replacement: "$0".into(),
    });
    db.save_privacy_config(&exclusions).unwrap();
    let mut locator = pocket_fixture("clean.txt", "Ordinary words", b"Ordinary words");
    locator.reference.locator = crate::evidence::EvidenceLocator::Extracted {
        section: "hiddenheading".into(),
    };
    assert!(prepare_pocket(private.path(), &locator, b"Ordinary words")
        .install(&db, "computer", &pack)
        .is_err());
    exclusions.exclude_patterns.push("notes/**".into());
    db.save_privacy_config(&exclusions).unwrap();
    assert!(prepare_pocket(private.path(), &opaque, b"%PDF-1.7 opaque")
        .install(&db, "computer", &pack)
        .is_err());
    assert!(pocket_search(&db, "", 0).unwrap().is_empty());
}

#[test]
fn concurrent_privacy_save_never_resurrects_an_older_pack() {
    let private = tempfile::tempdir().unwrap();
    let db = Database::new(private.path().join("phone.db")).unwrap();
    let item = pocket_fixture("field.txt", "classifiedtoken", b"classifiedtoken");
    let stage = prepare_pocket(private.path(), &item, b"classifiedtoken");
    let gate = std::sync::Barrier::new(2);
    let config = policy_for_test(&db);
    let pack = crate::evidence_collections::CollectionSummary {
        id: "p".into(),
        title: "Notes".into(),
    };
    std::thread::scope(|s| {
        s.spawn(|| {
            gate.wait();
            let _ = stage.install(&db, "computer", &pack);
        });
        gate.wait();
        db.save_privacy_config(&config).unwrap();
    });
    assert!(pocket_search(&db, "classifiedtoken", 0).unwrap().is_empty());
    assert_eq!(pocket_packs(&db).unwrap(), json!([]));
    assert_eq!(
        db.conn()
            .query_row("SELECT count(*) FROM pocket_original_parts", [], |r| r
                .get::<_, i64>(0))
            .unwrap(),
        0
    );
}

#[test]
fn upgrade_v166_revalidates_saved_passages_and_preserves_user_files() {
    for excluded_paths in [true, false] {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("phone.db");
        let workspace = directory.path().join("workspace");
        std::fs::create_dir(&workspace).unwrap();
        let db = Database::new(&path).unwrap();
        let mut policy = policy_for_test(&db);
        if !excluded_paths {
            policy.exclude_patterns.clear();
        }
        db.save_privacy_config(&policy).unwrap();
        db.conn().execute_batch("DROP INDEX pocket_members_by_evidence; DROP TABLE pocket_files; DROP TABLE pocket_original_parts; DROP TABLE pocket_originals; DELETE FROM _migrations WHERE name='v167_private_pocket_originals'").unwrap();
        let mut saved = Vec::new();
        for (content, leaf) in [
            ("public text", "field.txt"),
            ("classifiedtoken", "draft.txt"),
        ] {
            let item = pocket_fixture(leaf, content, content.as_bytes());
            let file = receive_file(&workspace, leaf, content.as_bytes()).unwrap();
            let conn = db.conn();
            conn.execute("INSERT INTO pocket_evidence(host,block_id,revision,reference,title,content,original) VALUES('computer',?1,?2,?3,?4,?5,?6)",params![item.reference.block_id.to_string(),item.reference.revision,serde_json::to_string(&item.reference).unwrap(),item.title,item.content,file]).unwrap();
            conn.execute(
                "INSERT INTO pocket_pack_members VALUES('computer','old','Notes',?1)",
                [conn.last_insert_rowid()],
            )
            .unwrap();
            saved.push(file);
        }
        drop(db);
        let db = Database::new(&path).unwrap();
        assert_eq!(db.conn().query_row("SELECT count(*) FROM pocket_evidence_fts WHERE pocket_evidence_fts MATCH 'classifiedtoken'",[],|r|r.get::<_,i64>(0)).unwrap(),0);
        if excluded_paths {
            assert!(pocket_search(&db, "", 0).unwrap().is_empty());
            assert_eq!(pocket_packs(&db).unwrap(), json!([]));
            assert!(saved.iter().all(|name| workspace.join(name).is_file()));
            continue;
        }
        assert_eq!(
            pocket_search(&db, "", 0).unwrap()[0]["originalStatus"],
            "unavailable"
        );
        migrate_pocket_originals(&db, &workspace).unwrap();
        migrate_pocket_originals(&db, &workspace).unwrap();
        let cards = pocket_search(&db, "", 0).unwrap();
        assert_eq!(cards.len(), 1);
        let link = cards[0]["path"].as_str().unwrap();
        assert!(pocket_original_available(&db, link).unwrap());
        assert!(saved.iter().all(|name| workspace.join(name).is_file()));
        remove_pack(&db, "computer", "old").unwrap();
        assert!(!pocket_original_available(&db, link).unwrap());
        assert_eq!(
            std::fs::read_to_string(workspace.join(&saved[0])).unwrap(),
            "public text"
        );
    }
}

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
        std::fs::canonicalize(&written).unwrap(),
        std::fs::canonicalize(&path).unwrap()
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
        serde_json::from_value(json!({"sourceScope":[reference.source_id.to_string()]})).unwrap();
    desktop.update_project(&project.id, &setting).unwrap();
    let private = source.join("private-notes.txt");
    std::fs::write(&private, b"Draft").unwrap();
    let mut policy = desktop.load_privacy_config().unwrap();
    policy.exclude_patterns.push("**/private-notes.txt".into());
    desktop.save_privacy_config(&policy).unwrap();
    assert!(open_paired_file(&desktop, private.to_str().unwrap()).is_err());
    assert!(open_paired_file(&desktop, source.join(&relative).to_str().unwrap()).is_ok());
    assert!(open_paired_file(&desktop, &format!("./{relative}")).is_ok());
    for (kind, id) in [
        ("project", project.id),
        ("collection", collection.id.clone()),
    ] {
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
            stage
                .add_original(hash, original.seal(hash).unwrap())
                .unwrap();
            stage.push(item).unwrap();
        }
        stage.install(&phone, "desktop", &page.summary).unwrap();
        acknowledge_offer(&desktop, "phone-a", &offer).unwrap();
    }
    let offer = offer_pack(&desktop, "phone-a", "collection", &collection.id).unwrap();
    std::fs::write(&written, b"New revision waiting for indexing").unwrap();
    let store =
        crate::managed_assets::ManagedLocalAssetStore::new(directory.path(), directory.path());
    let changed = export_payload(
        &desktop,
        Selection::Original {
            path,
            expected_hash: reference.document_hash.clone(),
        },
        &store,
        directory.path(),
    );
    assert!(
        matches!(changed, Err(CoreError::InvalidInput(message)) if message.contains("changed before transfer"))
    );
    policy.exclude_patterns.push("**/*field.txt".into());
    desktop.save_privacy_config(&policy).unwrap();
    assert!(pack_page(&desktop, "phone-a", &offer, 0).is_err());
    let query = crate::models::SearchQuery {
        text: "amber".into(),
        filters: Default::default(),
        limit: 20,
        offset: 0,
    };
    assert!(search_workspace(&desktop, query).unwrap()["evidenceCards"]
        .as_array()
        .unwrap()
        .is_empty());
    drop(desktop);
    let rows = pocket_search(&phone, "amber", 0).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[0]["reference"]["blockId"],
        reference.block_id.to_string()
    );
    let path = rows[0]["path"].as_str().unwrap();
    use std::io::Read;
    let mut restored = Vec::new();
    open_pocket_original(&phone, path, directory.path())
        .unwrap()
        .read_to_end(&mut restored)
        .unwrap();
    assert_eq!(restored, bytes);
    assert!(!mobile.join("Inbox").exists());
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
    let staged = directory.path().join("picker-stream");
    std::fs::write(&staged, &bytes).unwrap();
    let import =
        || receive_local_document(&root, "report.txt", std::fs::File::open(&staged).unwrap());
    let path = import().unwrap();
    assert_eq!(import().unwrap(), path);
    std::fs::write(root.join(&path), b"local edits").unwrap();
    assert!(import().is_err());
    assert_eq!(std::fs::read(root.join(path)).unwrap(), b"local edits");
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
fn publication_uses_only_the_inbox_and_verifies_concurrent_retries() {
    use std::{
        io::{Cursor, Read},
        path::Path,
    };
    struct Incoming<'a> {
        root: &'a Path,
        data: Cursor<&'a [u8]>,
    }
    impl Read for Incoming<'_> {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let has_stage = |dir: &Path| -> std::io::Result<bool> {
                Ok(std::fs::read_dir(dir)?.any(|e| {
                    e.unwrap()
                        .file_name()
                        .to_string_lossy()
                        .starts_with(".nexa-transfer-")
                }))
            };
            assert!(has_stage(&self.root.join("Inbox"))?);
            assert!(!has_stage(self.root.parent().unwrap())?);
            self.data.read(buf)
        }
    }
    let parent = tempfile::tempdir().unwrap();
    let root = parent.path().join("project");
    std::fs::create_dir(&root).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(parent.path(), std::fs::Permissions::from_mode(0o555)).unwrap();
    }
    let bytes = b"selected";
    let hash = blake3::hash(bytes);
    let incoming = Incoming {
        root: &root,
        data: Cursor::new(b"modified"),
    };
    assert!(publish_original(&root, "data.txt", incoming, bytes.len() as u64, hash).is_err());
    assert_eq!(std::fs::read_dir(root.join("Inbox")).unwrap().count(), 0);
    std::thread::scope(|s| {
        let writers: Vec<_> = (0..4)
            .map(|_| s.spawn(|| receive_file(&root, "data.txt", bytes).unwrap()))
            .collect();
        let paths: Vec<_> = writers.into_iter().map(|t| t.join().unwrap()).collect();
        assert!(paths.iter().all(|p| p == &paths[0]));
        assert_eq!(std::fs::read(root.join(&paths[0])).unwrap(), bytes);
    });
    assert_eq!(std::fs::read_dir(root.join("Inbox")).unwrap().count(), 1);
    #[cfg(unix)]
    {
        use std::{
            ffi::CString,
            os::unix::{ffi::OsStrExt, fs::PermissionsExt},
        };
        let fifo = root
            .join("Inbox")
            .join(format!("{}-other.txt", hash.to_hex()));
        let path = CString::new(fifo.as_os_str().as_bytes()).unwrap();
        // The FIFO models a non-regular entry installed by another process.
        assert_eq!(unsafe { libc::mkfifo(path.as_ptr(), 0o600) }, 0);
        assert!(receive_file(&root, "other.txt", bytes).is_err());
        std::fs::set_permissions(parent.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    }
}
#[test]
fn large_theme_and_image_transcript_round_trip_in_file_parts() {
    use base64::{engine::general_purpose::STANDARD, Engine};
    use std::io::BufReader;
    fn transfer(payload: &ExportedPayload, private: &std::path::Path) -> std::fs::File {
        let mut stage = OriginalStage::new(private).unwrap();
        loop {
            let part = file_part(payload.file.try_clone().unwrap(), stage.bytes).unwrap();
            let data = STANDARD.decode(part["data"].as_str().unwrap()).unwrap();
            stage.append(stage.bytes, &data).unwrap();
            if stage.bytes == part["size"].as_u64().unwrap() {
                break;
            }
        }
        assert!(stage.bytes > 8 * 1024 * 1024);
        stage.seal(&payload.hash).unwrap()
    }
    let desktop_dir = tempfile::tempdir().unwrap();
    let phone_dir = tempfile::tempdir().unwrap();
    let desktop = Database::open_memory().unwrap();
    let phone = Database::open_memory().unwrap();
    let desktop_store =
        crate::managed_assets::ManagedLocalAssetStore::new(desktop_dir.path(), desktop_dir.path());
    let phone_store =
        crate::managed_assets::ManagedLocalAssetStore::new(phone_dir.path(), phone_dir.path());
    let photo = desktop_dir.path().join("field.png");
    let mut bits = 1u32;
    let pixels = image::RgbImage::from_fn(2048, 1536, |_, _| {
        bits ^= bits << 13;
        bits ^= bits >> 17;
        bits ^= bits << 5;
        let bytes = bits.to_le_bytes();
        image::Rgb([bytes[0], bytes[1], bytes[2]])
    });
    pixels.save(&photo).unwrap();
    drop(pixels);
    let asset = desktop_store.import_theme_background(&photo).unwrap();
    assert!(asset.bytes > 8 * 1024 * 1024);
    let plugin=crate::theme_resource_plugin::ThemeResourcePlugin::from_generated_value(json!({"name":"Field theme","theme":{"baseTheme":"dark","mode":"dark","colors":{"surface0":"#111111","accent":"#334455"},"background":{"kind":"image","assetId":asset.asset_id}}}),"Field theme").unwrap();
    let id = plugin.id.clone();
    desktop.apply_appearance_plugin(plugin).unwrap();
    let payload = export_payload(
        &desktop,
        Selection::Asset {
            asset_kind: "theme".into(),
            id,
        },
        &desktop_store,
        desktop_dir.path(),
    )
    .unwrap();
    let received: PortableAsset =
        serde_json::from_reader(BufReader::new(transfer(&payload, phone_dir.path()))).unwrap();
    let approval = offer_asset(&phone, "desktop", received).unwrap();
    assert!(phone_store
        .resolve_theme_background(&asset.asset_id)
        .is_err());
    decide_asset(&phone, &approval, true, None, &phone_store).unwrap();
    assert_eq!(
        std::fs::read(
            phone_store
                .resolve_theme_background(&asset.asset_id)
                .unwrap()
                .path
        )
        .unwrap(),
        std::fs::read(&photo).unwrap()
    );

    let encoded = STANDARD.encode(std::fs::read(photo).unwrap());
    let chat:Transcript=serde_json::from_value(json!({"title":"Field observations","messages":[{"role":"user","content":"First observation","attachments":[{"originalName":"field.png","mediaType":"image/png","base64Data":encoded}]},{"role":"assistant","content":"Received.","attachments":[]},{"role":"user","content":"Second observation","attachments":[{"originalName":"detail.png","mediaType":"image/png","base64Data":encoded}]}]})).unwrap();
    let id = import_chat(
        &desktop,
        Uuid::new_v4(),
        chat,
        "p",
        "desktop",
        "desktop-route",
    )
    .unwrap();
    let payload = export_payload(
        &desktop,
        Selection::Chat { id },
        &desktop_store,
        desktop_dir.path(),
    )
    .unwrap();
    let id = import_chat_file(
        &phone,
        Uuid::new_v4(),
        transfer(&payload, phone_dir.path()),
        &payload.hash,
        "p",
        "phone",
        "phone-route",
    )
    .unwrap();
    let exported = export_payload(
        &phone,
        Selection::Chat { id },
        &phone_store,
        phone_dir.path(),
    )
    .unwrap();
    assert_eq!(exported.hash, payload.hash);
}
#[test]
fn handoff_is_idempotent_and_uses_the_receiving_route() {
    let db = Database::open_memory().unwrap();
    let directory = tempfile::tempdir().unwrap();
    let store =
        crate::managed_assets::ManagedLocalAssetStore::new(directory.path(), directory.path());
    let input=b"{\"version\":1,\"title\":\"Trip\"}\n{\"role\":\"user\",\"content\":\"hello\",\"attachments\":[]}\n";
    let digest = blake3::hash(input).to_hex().to_string();
    let stage = || {
        let mut stage = OriginalStage::new(directory.path()).unwrap();
        stage.append(0, input).unwrap();
        stage.seal(&digest).unwrap()
    };
    let transfer = Uuid::new_v4();
    let id = import_chat_file(
        &db,
        transfer,
        stage(),
        &digest,
        "openai",
        "local-model",
        "local-account",
    )
    .unwrap();
    assert_eq!(
        import_chat_file(
            &db,
            transfer,
            stage(),
            &digest,
            "openai",
            "local-model",
            "local-account"
        )
        .unwrap(),
        id
    );
    assert_eq!(db.get_conversation(&id).unwrap().model, "local-model");
    let outgoing = export_payload(
        &db,
        Selection::Chat { id: id.clone() },
        &store,
        directory.path(),
    )
    .unwrap();
    assert_eq!(outgoing.hash, digest);
    assert_eq!(
        pins(&db, std::slice::from_ref(&id), None).unwrap(),
        std::slice::from_ref(&id)
    );
    assert!(is_pinned(&db, &id).unwrap());
    pins(&db, &[], Some((&id, false))).unwrap();
    assert!(!is_pinned(&db, &id).unwrap());
}
