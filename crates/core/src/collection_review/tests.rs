use super::*;
use crate::evidence_collections::PassageAnchor;
use crate::sources::CreateSourceInput;
use std::{
    fs,
    io::{Cursor, Write},
    path::Path,
};

fn word(xml: &str) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    zip.start_file(
        "word/document.xml",
        zip::write::SimpleFileOptions::default(),
    )
    .unwrap();
    zip.write_all(xml.as_bytes()).unwrap();
    zip.finish().unwrap().into_inner()
}

fn document(report: &str, claim: &str, tail: &str) -> Vec<u8> {
    word(&format!(
        r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:bookmarkStart w:id="1" w:name="NexaR{report}"/><w:r><w:t>Summary</w:t></w:r><w:bookmarkEnd w:id="1"/></w:p><w:p><w:bookmarkStart w:id="2" w:name="NexaC{claim}"/><w:r><w:t>Delivery &amp; </w:t></w:r><w:r><w:t>setup in 7 days.</w:t></w:r><w:bookmarkEnd w:id="2"/>{tail}</w:p></w:body></w:document>"#
    ))
}

fn register_source(db: &Database, folder: &Path) -> String {
    db.add_source(CreateSourceInput {
        root_path: folder.to_string_lossy().into(),
        include_globs: vec![],
        exclude_globs: vec![],
        watch_enabled: false,
    })
    .unwrap()
    .id
}

fn collect(db: &Database, id: &str, file: &Path, quote: &str) -> PassageInput {
    let reference = db
        .resolve_collection_passage(
            None,
            Some(file.to_str().unwrap()),
            quote,
            &PassageAnchor::default(),
        )
        .unwrap()
        .unwrap();
    db.save_collection_evidence(id, &reference).unwrap();
    PassageInput {
        block_id: reference.block_id.to_string(),
        revision: reference.revision,
        quote: quote.into(),
    }
}

#[test]
fn actual_report_reopens_after_reindex_word_edits_and_withdrawal() {
    let folder = tempfile::tempdir().unwrap();
    let db = Database::open_memory().unwrap();
    let source = register_source(&db, folder.path());
    let file = folder.path().join("quote.txt");
    fs::write(&file, "Delivery guaranteed in 7 days.").unwrap();
    crate::ingest::ingest_single_file(&db, &source, &file).unwrap();
    let c = db.create_evidence_collection("Quotes").unwrap().id;
    let id = db
        .add_collection_claim(
            &c,
            ClaimInput {
                sentence: "Delivery & setup in 7 days.".into(),
                passages: vec![collect(&db, &c, &file, "7 days")],
            },
        )
        .unwrap();
    let path = folder.path().join("report.docx");
    let report = uuid::Uuid::new_v4().simple().to_string();
    let bytes = document(&report, &id, "");
    let anchors = inspect_report(Cursor::new(&bytes)).unwrap();
    db.register_collection_report(&c, &report, &path, &anchors, || {
        Ok(fs::write(&path, bytes)?)
    })
    .unwrap();
    let checked = db.check_collection_report(&c, &report).unwrap();
    assert!(checked.identity_matches);
    assert_eq!(checked.claims[0].paragraph, Some(2));
    assert_eq!(checked.claims[0].anchor_status, "intact");
    assert_eq!(checked.claims[0].sources[0].status, "unchanged");
    fs::write(&file, "Delivery not guaranteed in 7 days.").unwrap();
    crate::ingest::ingest_single_file(&db, &source, &file).unwrap();
    assert_eq!(
        db.check_collection_report(&c, &report).unwrap().claims[0].sources[0].status,
        "context"
    );
    fs::write(&file, "Delivery guaranteed in 14 days.").unwrap();
    crate::ingest::ingest_single_file(&db, &source, &file).unwrap();
    fs::write(
        &path,
        document(&report, &id, "<w:r><w:t> Subject to review.</w:t></w:r>"),
    )
    .unwrap();
    let checked = db.check_collection_report(&c, &report).unwrap();
    assert_eq!(checked.claims[0].anchor_status, "edited");
    assert!(checked.claims[0]
        .actual
        .as_ref()
        .unwrap()
        .contains("Subject to review"));
    let change = &checked.claims[0].sources[0];
    assert_eq!(change.status, "compare");
    assert!(change.candidate_text.as_ref().unwrap().contains("14 days"));
    assert_eq!(change.old_quote, "7 days");
    let successor = folder.path().join("replacement.txt");
    fs::write(&successor, "A new quotation offers 21 days.").unwrap();
    crate::ingest::ingest_single_file(&db, &source, &successor).unwrap();
    let target = collect(&db, &c, &successor, "21 days");
    db.set_claim_comparison(
        &c,
        ComparisonInput {
            claim_id: id.clone(),
            revision: 1,
            position: 0,
            passage: Some(PassageIdentity {
                block_id: target.block_id,
                revision: target.revision,
            }),
        },
    )
    .unwrap();
    let updated = db.check_collection_report(&c, &report).unwrap();
    assert!(updated.claims[0].sources[0]
        .candidate_text
        .as_ref()
        .unwrap()
        .contains("21 days"));
    fs::write(
        &path,
        document(&report, &uuid::Uuid::new_v4().simple().to_string(), ""),
    )
    .unwrap();
    assert_eq!(
        db.check_collection_report(&c, &report).unwrap().claims[0].anchor_status,
        "unlocated"
    );
    db.delete_source(&source).unwrap();
    let checked = db.check_collection_report(&c, &report).unwrap();
    assert!(checked.claims.is_empty());
    assert_eq!(checked.unavailable, 1);
    let stale_export = folder.path().join("revoked.docx");
    let denied = db.register_collection_report(&c, &report, &stale_export, &anchors, || {
        Ok(fs::write(&stale_export, b"private")?)
    });
    assert!(denied.is_err());
    assert!(!stale_export.exists());
}

#[test]
fn report_quotes_resolve_to_owned_source_text_and_can_cross_chunk_boundaries() {
    let folder = tempfile::tempdir().unwrap();
    let db = Database::open_memory().unwrap();
    let source = register_source(&db, folder.path());
    let file = folder.path().join("offer.txt");
    let offer = "原始编号：AB-19\n\n按净额计算";
    fs::write(&file, offer).unwrap();
    crate::ingest::ingest_single_file(&db, &source, &file).unwrap();
    let card = |index: usize| {
        let id: String = db
            .conn()
            .query_row(
                "SELECT c.id FROM chunks c JOIN documents d ON d.id=c.document_id
             WHERE d.source_id=?1 AND c.chunk_index=?2",
                params![source, index],
                |r| r.get(0),
            )
            .unwrap();
        crate::search::get_evidence_card(&db, &id).unwrap()
    };
    let first = card(0).evidence_ref.unwrap();
    let second = card(1);
    assert_eq!(second.content, offer);
    let second = second.evidence_ref.unwrap();
    let check = |reference: &EvidenceRef, quote: &str| {
        db.review_passage_change(&ClaimPassage {
            reference: reference.clone(),
            title: "Offer".into(),
            quote: quote.into(),
            origin: None,
            reason: None,
            comparison: None,
            comparison_missing: false,
        })
        .unwrap()
    };
    // Both displayed cards contain the words. They refer to one source occurrence.
    for selected in [&first, &second] {
        let change = check(selected, "AB-19");
        assert_eq!(change.status, "unchanged");
        assert_eq!(change.current.as_ref(), Some(&first));
        assert_eq!(&change.old, selected);
    }
    // The ending belongs to the second chunk; the first alone cannot quote it.
    let crossing = check(&second, "AB-19\n\n按净额");
    assert_eq!(crossing.status, "unchanged");
    assert_eq!(crossing.current.as_ref(), Some(&second));

    fs::write(&file, format!("{offer}\n\n其他编号：AB-19")).unwrap();
    crate::ingest::ingest_single_file(&db, &source, &file).unwrap();
    assert_eq!(check(&first, "AB-19").status, "ambiguous");
}

#[test]
fn revised_period_on_another_line_requires_review_even_if_percentage_is_identical() {
    let folder = tempfile::tempdir().unwrap();
    let db = Database::open_memory().unwrap();
    let source = register_source(&db, folder.path());
    let file = folder.path().join("returns.txt");
    let c = db.create_evidence_collection("Returns").unwrap().id;
    fs::write(&file, "Period: 2025\nReturn rate: 23%").unwrap();
    crate::ingest::ingest_single_file(&db, &source, &file).unwrap();
    let passage = collect(&db, &c, &file, "23%");
    db.add_collection_claim(
        &c,
        ClaimInput {
            sentence: "Returns were 23% in 2025.".into(),
            passages: vec![passage],
        },
    )
    .unwrap();
    fs::write(&file, "Period: 2026\nReturn rate: 23%").unwrap();
    crate::ingest::ingest_single_file(&db, &source, &file).unwrap();
    let change = db
        .review_passage_change(&db.collection_review(&c).unwrap().claims[0].passages[0])
        .unwrap();
    assert_eq!(change.status, "context");
    assert!(change.candidate_text.unwrap().contains("2026"));
}

#[test]
fn confirmed_origins_require_source_words_and_independent_root() {
    let folder = tempfile::tempdir().unwrap();
    let db = Database::open_memory().unwrap();
    let source = register_source(&db, folder.path());
    let c = db.create_evidence_collection("Origins").unwrap().id;
    let mut passages = vec![];
    for (i, s) in [
        "We directly surveyed 60 customers, NCT12345678.",
        "This note cites the survey NCT12345678.",
        "Untested summary without a source.",
    ]
    .iter()
    .enumerate()
    {
        let path = folder.path().join(format!("review{i}.txt"));
        fs::write(&path, s).unwrap();
        crate::ingest::ingest_single_file(&db, &source, &path).unwrap();
        passages.push(collect(&db, &c, &path, s));
    }
    let id = db
        .add_collection_claim(
            &c,
            ClaimInput {
                sentence: "The survey had 60 respondents.".into(),
                passages,
            },
        )
        .unwrap();
    let assign = |rev, position, origin, reason: &str| {
        db.set_observation_origin(
            &c,
            OriginInput {
                claim_id: id.clone(),
                revision: rev,
                position,
                origin,
                reason: reason.into(),
            },
        )
    };
    assert!(assign(1, 1, Some(0), "cites the survey").is_err());
    assert!(assign(1, 0, Some(0), "invented quote").is_err());
    assign(1, 0, Some(0), "directly surveyed").unwrap();
    assert!(assign(1, 1, Some(0), "cites the survey").is_err());
    assign(2, 1, Some(0), "cites the survey").unwrap();
    let claims = db.collection_review(&c).unwrap().claims;
    assert_eq!(
        claims[0]
            .passages
            .iter()
            .map(|p| p.origin)
            .collect::<Vec<_>>(),
        vec![Some(0), Some(0), None]
    );
    assert_eq!(
        claims[0].passages[1].reason.as_deref(),
        Some("cites the survey")
    );
    assign(3, 0, None, "").unwrap();
    assert!(db.collection_review(&c).unwrap().claims[0]
        .passages
        .iter()
        .all(|p| p.origin.is_none()));
    let mut privacy = db.load_privacy_config().unwrap();
    privacy.enabled = true;
    privacy.redact_patterns.push(crate::privacy::RedactRule {
        name: "study".into(),
        pattern: "NCT12345678".into(),
        replacement: "[MASKED]".into(),
    });
    db.save_privacy_config(&privacy).unwrap();
    assert!(db.collection_review(&c).unwrap().claims.is_empty());
    assert_eq!(
        db.conn()
            .query_row(
                "SELECT count(*) FROM collection_claims WHERE id=?1",
                [&id],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
        0
    );
}
