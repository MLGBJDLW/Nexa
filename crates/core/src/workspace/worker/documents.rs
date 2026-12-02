use super::WorkerIsolationLease;
use crate::preview::{
    build_structured_preview_from_reader, model::PreviewBlock, PreviewBuildOptions,
    StructuredPreview,
};
use serde_json::{json, Value};
use std::{io::Cursor, path::Path};

const MAX_BLOB: usize = 8 * 1024 * 1024;
const MAX_SIDE: usize = 384 * 1024;
const MAX_DOCUMENTS: usize = 4;
pub(super) const MAX_SIDECAR: usize = 4 * 1024 * 1024;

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
    paths: &[String],
    directory: &Path,
) -> Result<(), crate::error::CoreError> {
    let mut docs = Vec::new();
    let mut partial = false;
    for path in paths {
        let path_ref = Path::new(path);
        if !path_ref
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| {
                ["docx", "xlsx", "pptx"].contains(&ext.to_ascii_lowercase().as_str())
            })
        {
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
        let incomplete = before.as_ref().is_none_or(|v| v.partial)
            || after.as_ref().is_none_or(|v| v.partial)
            || [removed.as_slice(), added.as_slice()].iter().any(|lines| {
                lines.len() > 20
                    || lines
                        .iter()
                        .take(20)
                        .any(|line| line.chars().nth(280).is_some())
            });
        docs.push(json!({ "path":path, "before":before.map(|version| version.preview), "after":after.map(|version| version.preview),
            "removed":excerpt(&removed), "added":excerpt(&added), "partial":incomplete }));
    }
    if !docs.is_empty() {
        let bytes = serde_json::to_vec(&json!({"items":docs,"partial":partial}))?;
        if bytes.len() <= MAX_SIDECAR {
            tokio::fs::write(directory.join("documents.json"), bytes).await?;
        }
    }
    Ok(())
}

pub(super) fn read(directory: &Path) -> Result<Option<Value>, crate::error::CoreError> {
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
    Ok(Some(serde_json::from_slice(&data)?))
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
    fn docx(path: &Path, text: &str) {
        let mut zip = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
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
        assert!(!result.text.contains("literal "));
    }
}
