use super::WorkerIsolationLease;
use crate::preview::{
    build_structured_preview_from_reader, model::PreviewBlock, PreviewBuildOptions,
    StructuredPreview,
};
use serde_json::{json, Value};
use std::{io::Cursor, path::Path};
mod citations;
mod validation;
pub(super) use validation::validate;

const MAX_BLOB: usize = 8 * 1024 * 1024;
const MAX_SIDE: usize = 384 * 1024;
const MAX_DOCUMENTS: usize = 4;
pub(super) const MAX_SIDECAR: usize = 4 * 1024 * 1024;
pub(super) fn is_office(path: &str) -> bool {
    Path::new(path)
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            ["docx", "xlsx", "pptx"]
                .iter()
                .any(|name| ext.eq_ignore_ascii_case(name))
        })
}

fn block_text(block: &PreviewBlock, lines: &mut Vec<String>) {
    let text = |runs: &[crate::preview::model::PreviewRun]| {
        runs.iter().map(|r| r.text.as_str()).collect::<String>()
    };
    match block {
        PreviewBlock::Heading { runs, .. } | PreviewBlock::Paragraph { runs, .. } => {
            lines.push(text(runs))
        }
        PreviewBlock::List { items, .. } => lines.extend(items.iter().map(|item| text(&item.runs))),
        PreviewBlock::Table { rows, .. } => {
            for cell in rows.iter().flat_map(|row| &row.cells) {
                for part in &cell.blocks {
                    block_text(part, lines);
                }
            }
        }
        PreviewBlock::Slide {
            number,
            text,
            notes,
            ..
        } => lines.push(format!("{number}. {text}\n{notes}")),
        _ => {}
    }
}

fn comparison_text(preview: &StructuredPreview) -> String {
    let mut lines = Vec::new();
    match preview {
        StructuredPreview::Document { blocks, .. } => {
            for block in blocks {
                block_text(block, &mut lines);
            }
        }
        StructuredPreview::Workbook { sheets, .. } => {
            for sheet in sheets {
                for cell in &sheet.cells {
                    lines.push(format!(
                        "{}!R{}C{} {} {}",
                        sheet.name,
                        cell.row,
                        cell.column,
                        cell.value,
                        cell.formula.as_deref().unwrap_or("")
                    ));
                }
            }
        }
    }
    lines.join("\n")
}

struct Version {
    preview: StructuredPreview,
    text: String,
    partial: bool,
    thumbnail: Option<String>,
}

fn embedded_thumbnail(bytes: &[u8]) -> Option<String> {
    use base64::{engine::general_purpose::STANDARD, Engine};
    use std::io::Read;
    const LIMIT: u64 = 64 * 1024;
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).ok()?;
    for name in [
        "docProps/thumbnail.jpeg",
        "docProps/thumbnail.jpg",
        "docProps/thumbnail.png",
    ] {
        let Ok(entry) = archive.by_name(name) else {
            continue;
        };
        if entry.size() > LIMIT {
            continue;
        }
        let mut image_bytes = Vec::new();
        entry.take(LIMIT + 1).read_to_end(&mut image_bytes).ok()?;
        if image_bytes.len() as u64 > LIMIT {
            continue;
        }
        let format = image::guess_format(&image_bytes).ok()?;
        if !matches!(format, image::ImageFormat::Jpeg | image::ImageFormat::Png) {
            continue;
        }
        let (width, height) = image::ImageReader::with_format(Cursor::new(&image_bytes), format)
            .into_dimensions()
            .ok()?;
        if width > 2048 || height > 2048 {
            continue;
        }
        return Some(format!(
            "data:{};base64,{}",
            format.to_mime_type(),
            STANDARD.encode(image_bytes)
        ));
    }
    None
}

async fn version(lease: &WorkerIsolationLease, object: String, mime: &str) -> Option<Version> {
    let size = lease
        .command(&["cat-file", "-s", &object])
        .await
        .ok()?
        .parse::<usize>()
        .ok()?;
    if size > MAX_BLOB {
        return None;
    }
    let bytes = lease
        .command_bytes(&["cat-file", "blob", &object])
        .await
        .ok()?;
    let mime = mime.to_owned();
    tokio::task::spawn_blocking(move || {
        let hash = blake3::hash(&bytes).to_hex().to_string();
        let thumbnail = embedded_thumbnail(&bytes);
        let options = PreviewBuildOptions {
            inline_embedded_images: true,
            ..Default::default()
        };
        let mut preview =
            build_structured_preview_from_reader(Cursor::new(bytes), &mime, &hash, &options)
                .ok()??;
        let mut partial = matches!(
            &preview,
            StructuredPreview::Workbook {
                truncated: true,
                ..
            }
        );
        if serde_json::to_vec(&preview).ok()?.len() > MAX_SIDE {
            // Preserve document text and table structure if embedded media
            // would dominate the card's transfer and storage budget.
            if let StructuredPreview::Document { assets, .. } = &mut preview {
                partial |= !assets.is_empty();
                assets.clear();
            }
            if serde_json::to_vec(&preview).ok()?.len() > MAX_SIDE {
                return None;
            }
        }
        let text = comparison_text(&preview);
        Some(Version {
            thumbnail,
            preview,
            text,
            partial,
        })
    })
    .await
    .ok()?
}

pub(super) async fn capture(
    lease: &WorkerIsolationLease,
    db: &crate::db::Database,
    conversation: &str,
    paths: &[String],
    directory: &Path,
) -> Result<(), crate::error::CoreError> {
    let mut docs = Vec::new();
    let mut partial = false;
    for path in paths {
        let path_ref = Path::new(path);
        if !is_office(path) {
            continue;
        }
        if docs.len() == MAX_DOCUMENTS {
            partial = true;
            break;
        }
        let mime = crate::parse::detect_mime_type(path_ref);
        let before = version(lease, format!("{}:{path}", lease.baseline), &mime).await;
        let after = version(lease, format!(":{path}"), &mime).await;
        let (_, removed, added) = crate::tools::compare_tool::compare_lines(
            before
                .as_ref()
                .map(|version| version.text.as_str())
                .unwrap_or_default(),
            after
                .as_ref()
                .map(|version| version.text.as_str())
                .unwrap_or_default(),
        );
        let excerpt = |lines: &[String]| {
            lines
                .iter()
                .take(20)
                .map(|line| line.chars().take(280).collect::<String>())
                .collect::<Vec<_>>()
        };
        let (citations, truncated_citations) = match &after {
            Some(version) => citations::capture(db, conversation, lease, &version.text)?,
            None => (Value::Null, false),
        };
        let incomplete = truncated_citations
            || before.as_ref().is_none_or(|v| v.partial)
            || after.as_ref().is_none_or(|v| v.partial)
            || [removed.as_slice(), added.as_slice()].iter().any(|lines| {
                lines.len() > 20
                    || lines
                        .iter()
                        .take(20)
                        .any(|line| line.chars().nth(280).is_some())
            });
        docs.push(json!({ "path":path, "thumbnails":{"before":before.as_ref().and_then(|v| v.thumbnail.as_ref()),"after":after.as_ref().and_then(|v| v.thumbnail.as_ref())},
            "before":before.map(|version| version.preview), "after":after.map(|version| version.preview),
            "removed":excerpt(&removed), "added":excerpt(&added), "partial":incomplete, "citationSnapshot":citations }));
    }
    if !docs.is_empty() {
        let bytes = serde_json::to_vec(&json!({"items":docs,"partial":partial}))?;
        if bytes.len() <= MAX_SIDECAR {
            tokio::fs::write(directory.join("documents.json"), bytes).await?;
        }
    }
    Ok(())
}

pub(super) fn read(
    db: &crate::db::Database,
    conversation: &str,
    directory: &Path,
) -> Result<Option<Value>, crate::error::CoreError> {
    use std::io::Read;
    let file = match std::fs::File::open(directory.join("documents.json")) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        result => result?,
    };
    let mut data = Vec::new();
    file.take(MAX_SIDECAR as u64 + 1).read_to_end(&mut data)?;
    if data.len() > MAX_SIDECAR {
        return Ok(None);
    }
    let mut result = serde_json::from_slice(&data)?;
    citations::review(db, conversation, &mut result)?;
    Ok(Some(result))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        db::Database,
        workspace::{
            worker::{preview, WorkerIsolationMode},
            Workspace,
        },
    };
    use std::io::Write;
    use uuid::Uuid;
    fn docx(path: &Path, text: &str) {
        let mut zip = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
        let options = zip::write::FileOptions::<()>::default();
        zip.start_file("[Content_Types].xml", options).unwrap();
        zip.write_all(br#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/><Default Extension="png" ContentType="image/png"/></Types>"#).unwrap();
        zip.start_file("_rels/.rels", options).unwrap();
        zip.write_all(br#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="r1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#).unwrap();
        let mut thumbnail = Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(4, 3)
            .write_to(&mut thumbnail, image::ImageFormat::Png)
            .unwrap();
        zip.start_file("docProps/thumbnail.png", options).unwrap();
        zip.write_all(&thumbnail.into_inner()).unwrap();
        zip.start_file(
            "word/document.xml",
            zip::write::FileOptions::<()>::default(),
        )
        .unwrap();
        write!(zip, "<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:body><w:p><w:r><w:t>{text}</w:t></w:r></w:p></w:body></w:document>").unwrap();
        zip.finish().unwrap();
    }

    #[tokio::test]
    async fn office_review_compares_snapshots_after_the_worker_is_released() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("reports");
        std::fs::create_dir(&root).unwrap();
        let name = "Brief.docx";
        docx(&root.join(name), "Earlier draft");
        let db = Database::new(temp.path().join("db.sqlite")).unwrap();
        let project = db
            .create_project(
                &serde_json::from_value(json!({"name":"Office","workspaceRoots":[root]})).unwrap(),
            )
            .unwrap();
        let chat = db
            .create_conversation(
                &serde_json::from_value(
                    json!({"provider":"open_ai","model":"test","projectId":project.id}),
                )
                .unwrap(),
            )
            .unwrap();
        let workspace = Workspace::validate(&[root.to_string_lossy().to_string()]).unwrap();
        let names = [name.to_string()];
        let lease = WorkerIsolationLease::prepare(
            &db,
            WorkerIsolationMode::ArtifactStaging,
            &workspace,
            &names,
        )
        .await
        .unwrap();
        docx(
            &Path::new(lease.workspace().unwrap().cwd().unwrap()).join(name),
            "Revised draft",
        );
        let candidate = lease
            .finish(&db, &chat.id, "Office worker", &names, None)
            .await
            .unwrap()
            .unwrap();
        let validation = candidate.review.as_ref().unwrap();
        assert!(
            validation.verify_required_checks().is_ok(),
            "{validation:?}"
        );
        assert_eq!(validation.checks[0].gates, vec!["OOXML · Brief.docx"]);
        drop(lease);
        docx(&root.join(name), "An unrelated subsequent edit");
        let result = preview(&db, &chat.id, candidate.id.parse().unwrap()).unwrap();
        assert_eq!(
            super::super::list_pending(&db, Some(&project.id))
                .unwrap()
                .len(),
            1
        );
        assert!(super::super::list_pending(&db, Some("unrelated"))
            .unwrap()
            .is_empty());
        let docs = result.documents.unwrap();
        assert_eq!(docs["items"][0]["removed"][0], "Earlier draft");
        assert_eq!(docs["items"][0]["added"][0], "Revised draft");
        assert_eq!(docs["items"][0]["after"]["type"], "document");
        assert!(docs["items"][0]["thumbnails"]["after"]
            .as_str()
            .unwrap()
            .starts_with("data:image/png;base64,"));
        assert!(!result.text.contains("literal "));
    }

    #[tokio::test]
    async fn automatic_office_checks_include_each_package_beyond_the_preview_and_block_bad_files() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("reports");
        std::fs::create_dir(&root).unwrap();
        let db = Database::new(temp.path().join("nexa.db")).unwrap();
        let project = db
            .create_project(
                &serde_json::from_value(json!({"name":"QA","workspaceRoots":[root]})).unwrap(),
            )
            .unwrap();
        let chat = db
            .create_conversation(
                &serde_json::from_value(
                    json!({"provider":"test","model":"test","projectId":project.id}),
                )
                .unwrap(),
            )
            .unwrap();
        let workspace = db.conversation_workspace(&chat.id).unwrap().unwrap();
        docx(&root.join("removed.docx"), "Removed");
        let lease = WorkerIsolationLease::prepare(
            &db,
            WorkerIsolationMode::ArtifactStaging,
            &workspace,
            &["removed.docx".into()],
        )
        .await
        .unwrap();
        std::fs::remove_file(lease.work.join("removed.docx")).unwrap();
        for index in 0..4 {
            docx(&lease.work.join(format!("{index}.docx")), "Valid");
        }
        for (name, main, xml) in [
            ("book.xlsx", "xl/workbook.xml", "<workbook xmlns='http://schemas.openxmlformats.org/spreadsheetml/2006/main'><sheets/></workbook>"),
            ("deck.pptx", "ppt/presentation.xml", "<p:presentation xmlns:p='http://schemas.openxmlformats.org/presentationml/2006/main'><p:sldIdLst/></p:presentation>"),
        ] {
            let mut zip = zip::ZipWriter::new(std::fs::File::create(lease.work.join(name)).unwrap());
            let options = zip::write::FileOptions::<()>::default();
            zip.start_file("[Content_Types].xml", options).unwrap();
            zip.write_all(br#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/></Types>"#).unwrap();
            zip.start_file("_rels/.rels", options).unwrap();
            write!(zip, r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="r1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="{main}"/></Relationships>"#).unwrap();
            zip.start_file(main, options).unwrap();
            zip.write_all(xml.as_bytes()).unwrap();
            zip.finish().unwrap();
        }
        std::fs::write(lease.work.join("z.xlsx"), b"corrupt workbook").unwrap();
        std::fs::write(lease.work.join("slides.pptx"), b"corrupt slides").unwrap();
        let candidate = lease
            .finish(&db, &chat.id, "Automatic checks", &[], None)
            .await
            .unwrap()
            .unwrap();
        let review = candidate.review.unwrap();
        assert_eq!(review.required_checks.len(), 8);
        assert_eq!(
            review
                .checks
                .iter()
                .filter(|c| c.status == "completed")
                .count(),
            6
        );
        for check in review.checks.iter().filter(|c| c.status == "failed") {
            assert!(check.detail.as_deref().unwrap().contains("zip.invalid"));
        }
        assert!(
            super::super::decide(&db, &chat.id, candidate.id.parse().unwrap(), true)
                .await
                .is_err()
        );
        assert!(root.join("removed.docx").is_file());
        assert!(!root.join("0.docx").exists());
    }

    #[tokio::test]
    async fn office_citations_match_only_current_authorized_chunks_and_recheck_revocation() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("reports");
        std::fs::create_dir(&root).unwrap();
        let db = Database::new(temp.path().join("db.sqlite")).unwrap();
        let chat = db
            .create_conversation(
                &serde_json::from_value(json!({"provider":"test","model":"test"})).unwrap(),
            )
            .unwrap();
        let evidence = |name: &str| {
            let dir = temp.path().join(name);
            std::fs::create_dir(&dir).unwrap();
            let source = db
                .add_source(crate::sources::CreateSourceInput {
                    root_path: dir.to_str().unwrap().into(),
                    include_globs: vec![],
                    exclude_globs: vec![],
                    watch_enabled: false,
                })
                .unwrap()
                .id;
            let document = Uuid::new_v4().to_string();
            let chunk = Uuid::new_v4().to_string();
            let connection = db.conn();
            connection.execute("INSERT INTO documents(id,source_id,path,title,mime_type,file_size,modified_at,content_hash)
                VALUES (?1,?2,?3,?4,'text/plain',1,'2026-01-01','hash')", rusqlite::params![document, source, dir.join("e.txt").to_str(), name]).unwrap();
            connection.execute("INSERT INTO chunks(id,document_id,chunk_index,content,start_offset,end_offset,line_start,line_end,content_hash)
                VALUES (?1,?2,0,'private-source-excerpt',0,4,1,1,'hash')", rusqlite::params![chunk,document]).unwrap();
            (source, chunk)
        };
        let (authorized, chunk) = evidence("Authorized");
        let (linked, narrowed_out) = evidence("Narrowed");
        let (other, outside) = evidence("Unlinked");
        let unknown = Uuid::new_v4().to_string();
        db.set_conversation_sources(&chat.id, &[authorized.clone(), linked.clone()])
            .unwrap();
        let workspace = Workspace::validate(&[root.to_str().unwrap().into()]).unwrap();
        let mut lease = WorkerIsolationLease::prepare(
            &db,
            WorkerIsolationMode::ArtifactStaging,
            &workspace,
            &[],
        )
        .await
        .unwrap();
        lease.set_document_evidence(vec![authorized.clone()], None);
        let name = "Research.docx";
        docx(&lease.work.join(name), &format!("[cite:{chunk}|see evidence] [cite:{outside}] [cite:{unknown}] [cite:{narrowed_out}] [cite:{chunk}]"));
        let candidate = lease
            .finish(&db, &chat.id, "Research", &[], None)
            .await
            .unwrap()
            .unwrap();
        let read = || {
            let docs = preview(&db, &chat.id, candidate.id.parse().unwrap())
                .unwrap()
                .documents
                .unwrap();
            assert!(!docs.to_string().contains("private-source-excerpt"));
            assert!(docs["items"][0].get("citationSnapshot").is_none());
            docs["items"][0]["citations"].clone()
        };
        let rows = read();
        assert_eq!(rows.as_array().unwrap().len(), 4);
        assert_eq!(rows[0], json!({"id":chunk,"available":true}));
        for index in 1..4 {
            assert_eq!(rows[index]["available"], false);
        }
        db.set_conversation_sources(&chat.id, &[other, linked])
            .unwrap();
        assert!(read()
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row["available"] == false));
        db.set_conversation_sources(&chat.id, std::slice::from_ref(&authorized))
            .unwrap();
        db.conn()
            .execute("DELETE FROM chunks WHERE id=?1", [&chunk])
            .unwrap();
        assert_eq!(read()[0]["available"], false);
    }
}
