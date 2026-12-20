//! Source file-tree browsing for UI previews.

use std::cmp::Ordering;
use std::path::Path;
use std::time::UNIX_EPOCH;

use chrono::{SecondsFormat, Utc};
use globset::{Glob, GlobSet, GlobSetBuilder};
use rusqlite::params;
use serde::Serialize;

use crate::db::Database;
use crate::error::CoreError;
use crate::models::Source;

const MAX_TREE_DEPTH: usize = 4;
const MAX_TREE_LIMIT: usize = 1_000;
const DEFAULT_TREE_LIMIT: usize = 300;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceTree {
    pub source_id: String,
    pub root_path: String,
    pub relative_path: String,
    pub nodes: Vec<SourceTreeNode>,
    pub total_entries: usize,
    pub truncated: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceTreeNode {
    pub name: String,
    pub path: String,
    pub relative_path: String,
    pub kind: SourceTreeNodeKind,
    pub extension: Option<String>,
    pub size_bytes: Option<u64>,
    pub modified_at: Option<String>,
    pub indexed: bool,
    pub document_id: Option<String>,
    pub chunk_count: Option<usize>,
    pub children: Option<Vec<SourceTreeNode>>,
    pub children_truncated: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum SourceTreeNodeKind {
    Directory,
    File,
}

pub fn list_source_tree(
    db: &Database,
    source_id: &str,
    relative_path: Option<&str>,
    depth: Option<usize>,
    limit: Option<usize>,
) -> Result<SourceTree, CoreError> {
    list_source_tree_page(db, source_id, relative_path, depth, limit, 0)
}

/// Offset counts visible direct children of this directory. The limit still
/// bounds all returned nodes, including children of a recursive request.
pub fn list_source_tree_page(
    db: &Database,
    source_id: &str,
    relative_path: Option<&str>,
    depth: Option<usize>,
    limit: Option<usize>,
    offset: usize,
) -> Result<SourceTree, CoreError> {
    let source = db.get_source(source_id)?;
    let root = std::fs::canonicalize(Path::new(&source.root_path)).map_err(|e| {
        CoreError::InvalidInput(format!(
            "Cannot resolve source root '{}': {e}",
            source.root_path
        ))
    })?;
    if !root.is_dir() {
        return Err(CoreError::InvalidInput(format!(
            "Source root is not a directory: {}",
            source.root_path
        )));
    }

    let rel = normalize_relative_path(relative_path.unwrap_or(""))?;
    let target = if rel.is_empty() {
        root.clone()
    } else {
        std::fs::canonicalize(root.join(Path::new(&rel))).map_err(|e| {
            CoreError::InvalidInput(format!("Cannot resolve source subfolder '{rel}': {e}"))
        })?
    };
    if !target.starts_with(&root) || !target.is_dir() {
        return Err(CoreError::InvalidInput(format!(
            "Path '{rel}' is not a directory inside the source"
        )));
    }

    let include_set = build_globset(&source.include_globs)?;
    let mut exclusions = source.exclude_globs.clone();
    exclusions.extend(db.load_privacy_config()?.exclude_patterns);
    let exclude_set = build_globset(&exclusions)?;
    if !rel.is_empty() && is_excluded(&rel, &exclude_set) {
        return Err(CoreError::InvalidInput(
            "Folder is excluded by the current source or privacy settings".into(),
        ));
    }
    let depth = depth.unwrap_or(1).min(MAX_TREE_DEPTH);
    let limit = limit.unwrap_or(DEFAULT_TREE_LIMIT).clamp(1, MAX_TREE_LIMIT);
    let mut seen = 0usize;
    let mut truncated = false;
    let mut nodes = list_nodes(
        &root,
        &target,
        depth,
        limit,
        &mut seen,
        &mut truncated,
        !source.include_globs.is_empty(),
        &include_set,
        &exclude_set,
        offset,
    )?;
    annotate_files(db, &source, &mut nodes)?;

    Ok(SourceTree {
        source_id: source.id,
        root_path: source.root_path,
        relative_path: rel,
        nodes,
        total_entries: seen,
        truncated,
    })
}

fn normalize_relative_path(raw: &str) -> Result<String, CoreError> {
    let trimmed = raw.trim().trim_matches(&['/', '\\'][..]);
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    if trimmed.contains('\0') {
        return Err(CoreError::InvalidInput(
            "Tree path must not contain null bytes".to_string(),
        ));
    }
    let path = Path::new(trimmed);
    if path.is_absolute()
        || path
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err(CoreError::InvalidInput(
            "Tree path must be source-relative and must not contain '..'".to_string(),
        ));
    }
    Ok(trimmed.replace('\\', "/"))
}

fn build_globset(patterns: &[String]) -> Result<GlobSet, CoreError> {
    let mut builder = GlobSetBuilder::new();
    for pattern in patterns {
        builder.add(Glob::new(pattern).map_err(|e| {
            CoreError::InvalidInput(format!("Invalid glob pattern '{pattern}': {e}"))
        })?);
    }
    builder.build().map_err(|e| {
        CoreError::InvalidInput(format!("Invalid glob configuration for source tree: {e}"))
    })
}

fn annotate_files(
    db: &Database,
    source: &Source,
    nodes: &mut [SourceTreeNode],
) -> Result<(), CoreError> {
    fn collect<'a>(nodes: &'a mut [SourceTreeNode], files: &mut Vec<&'a mut SourceTreeNode>) {
        for node in nodes {
            if node.kind == SourceTreeNodeKind::File {
                files.push(node);
            } else if let Some(children) = &mut node.children {
                collect(children, files);
            }
        }
    }
    let mut files = Vec::new();
    collect(nodes, &mut files);
    if files.is_empty() {
        return Ok(());
    }

    // Ingestion preserves the configured root, which may be a symlink or a
    // non-verbatim Windows path. Older rows can use canonical or relative paths.
    let mut paths = Vec::new();
    for (index, node) in files.iter().enumerate() {
        let relative = node.relative_path.as_str();
        let configured = Path::new(&source.root_path).join(relative);
        let mut candidates = vec![
            configured.to_string_lossy().into_owned(),
            node.path.clone(),
            relative.to_owned(),
        ];
        #[cfg(windows)]
        {
            // read_dir preserves separators in a manually entered root but
            // appends native separators between the nested path components.
            candidates.push(
                Path::new(&source.root_path)
                    .join(relative.replace('/', "\\"))
                    .to_string_lossy()
                    .into_owned(),
            );
            for i in 0..candidates.len() {
                candidates.push(candidates[i].replace('/', "\\"));
                candidates.push(candidates[i].replace('\\', "/"));
            }
        }
        candidates.sort_unstable();
        candidates.dedup();
        paths.extend(candidates.into_iter().map(|path| (index, path)));
    }
    // Drive the indexed (source_id, path) lookup from the bounded page. Avoid
    // counting chunks for the entire source on every folder expansion.
    let paths = serde_json::to_string(&paths)?;
    let conn = db.conn();
    let mut stmt = conn.prepare_cached(
        "SELECT json_extract(p.value, '$[0]'), d.id,
                (SELECT COUNT(*) FROM chunks c WHERE c.document_id = d.id)
         FROM json_each(?1) p CROSS JOIN documents d
         WHERE d.source_id = ?2 AND d.path = json_extract(p.value, '$[1]')",
    )?;
    let mut rows = stmt.query(params![paths, source.id])?;
    while let Some(row) = rows.next()? {
        let node = &mut files[row.get::<_, usize>(0)?];
        node.indexed = true;
        node.document_id = Some(row.get(1)?);
        node.chunk_count = Some(row.get(2)?);
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn list_nodes(
    root: &Path,
    dir: &Path,
    depth: usize,
    limit: usize,
    seen: &mut usize,
    truncated: &mut bool,
    has_includes: bool,
    include_set: &GlobSet,
    exclude_set: &GlobSet,
    mut offset: usize,
) -> Result<Vec<SourceTreeNode>, CoreError> {
    let mut entries = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        if !file_type.is_dir() && !file_type.is_file() {
            continue;
        }
        entries.push((
            file_type,
            entry.file_name().to_string_lossy().into_owned(),
            entry,
        ));
    }
    entries.sort_unstable_by(|(a, a_name, _), (b, b_name, _)| {
        b.is_dir()
            .cmp(&a.is_dir())
            .then_with(|| natural_name_cmp(a_name, b_name))
            .then_with(|| a_name.cmp(b_name))
    });

    let mut nodes = Vec::new();
    for (file_type, name, entry) in entries {
        let path = entry.path();
        let rel = normalize_path_for_tree(path.strip_prefix(root).map_err(|_| {
            CoreError::InvalidInput(format!(
                "Path escaped source root while listing tree: {}",
                path.display()
            ))
        })?);
        if rel.is_empty() || is_excluded(&rel, exclude_set) {
            continue;
        }

        if file_type.is_file() && has_includes && !include_set.is_match(&rel) {
            continue;
        }
        if offset > 0 {
            offset -= 1;
            continue;
        }
        if *seen >= limit {
            *truncated = true;
            break;
        }

        let metadata = entry.metadata().ok();
        *seen += 1;

        if file_type.is_dir() {
            let mut child_truncated = false;
            let children = if depth > 1 {
                Some(list_nodes(
                    root,
                    &path,
                    depth - 1,
                    limit,
                    seen,
                    &mut child_truncated,
                    has_includes,
                    include_set,
                    exclude_set,
                    0,
                )?)
            } else {
                None
            };
            *truncated |= child_truncated;
            nodes.push(SourceTreeNode {
                name,
                path: path.to_string_lossy().to_string(),
                relative_path: rel,
                kind: SourceTreeNodeKind::Directory,
                extension: None,
                size_bytes: None,
                modified_at: metadata.as_ref().and_then(modified_at_iso),
                indexed: false,
                document_id: None,
                chunk_count: None,
                children,
                children_truncated: child_truncated,
            });
            continue;
        }

        nodes.push(SourceTreeNode {
            name,
            path: path.to_string_lossy().to_string(),
            relative_path: rel,
            kind: SourceTreeNodeKind::File,
            extension: path
                .extension()
                .and_then(|ext| ext.to_str())
                .map(|ext| ext.to_ascii_lowercase()),
            size_bytes: metadata.as_ref().map(|m| m.len()),
            modified_at: metadata.as_ref().and_then(modified_at_iso),
            indexed: false,
            document_id: None,
            chunk_count: None,
            children: None,
            children_truncated: false,
        });
    }

    Ok(nodes)
}

fn is_excluded(relative_path: &str, exclude_set: &GlobSet) -> bool {
    exclude_set.is_match(relative_path) || exclude_set.is_match(format!("{relative_path}/"))
}

fn normalize_path_for_tree(path: &Path) -> String {
    normalize_path_string(&path.to_string_lossy())
}

fn normalize_path_string(path: &str) -> String {
    path.replace('\\', "/").trim_matches('/').to_string()
}

fn natural_name_cmp(a: &str, b: &str) -> Ordering {
    let mut a_chars = a.char_indices().peekable();
    let mut b_chars = b.char_indices().peekable();

    loop {
        match (a_chars.peek().copied(), b_chars.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some((_, ac)), Some((_, bc))) => {
                if ac.is_ascii_digit() && bc.is_ascii_digit() {
                    let a_num = take_ascii_digit_run(a, &mut a_chars);
                    let b_num = take_ascii_digit_run(b, &mut b_chars);
                    let ord = compare_digit_runs(a_num, b_num);
                    if ord != Ordering::Equal {
                        return ord;
                    }
                    continue;
                }

                let ord = ac.to_lowercase().cmp(bc.to_lowercase());
                a_chars.next();
                b_chars.next();
                if ord != Ordering::Equal {
                    return ord;
                }
            }
        }
    }
}

fn take_ascii_digit_run<'a>(
    input: &'a str,
    chars: &mut std::iter::Peekable<std::str::CharIndices<'a>>,
) -> &'a str {
    let start = chars.peek().map(|(idx, _)| *idx).unwrap_or(input.len());
    let mut end = start;
    while let Some((idx, ch)) = chars.peek().copied() {
        if !ch.is_ascii_digit() {
            break;
        }
        end = idx + ch.len_utf8();
        chars.next();
    }
    &input[start..end]
}

fn compare_digit_runs(a: &str, b: &str) -> Ordering {
    let a_trimmed = a.trim_start_matches('0');
    let b_trimmed = b.trim_start_matches('0');
    let a_norm = if a_trimmed.is_empty() { "0" } else { a_trimmed };
    let b_norm = if b_trimmed.is_empty() { "0" } else { b_trimmed };

    a_norm
        .len()
        .cmp(&b_norm.len())
        .then_with(|| a_norm.cmp(b_norm))
        .then_with(|| a.len().cmp(&b.len()))
}

fn modified_at_iso(metadata: &std::fs::Metadata) -> Option<String> {
    let modified = metadata.modified().ok()?;
    let duration = modified.duration_since(UNIX_EPOCH).ok()?;
    Some(
        chrono::DateTime::<Utc>::from(UNIX_EPOCH + duration)
            .to_rfc3339_opts(SecondsFormat::Secs, true),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sources::CreateSourceInput;

    #[test]
    fn source_tree_lists_matching_files_and_dirs() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("notes/private")).unwrap();
        std::fs::write(dir.path().join("notes/a.md"), "# A").unwrap();
        std::fs::write(dir.path().join("notes/private/secret.md"), "# Secret").unwrap();
        std::fs::write(dir.path().join("notes/skip.log"), "skip").unwrap();

        let db = Database::open_memory().unwrap();
        let source = db
            .add_source(CreateSourceInput {
                root_path: dir.path().to_string_lossy().replace('\\', "/"),
                include_globs: vec!["**/*.md".to_string()],
                exclude_globs: vec!["**/private/**".to_string()],
                watch_enabled: false,
            })
            .unwrap();

        let nested = Path::new(&source.root_path).join("notes").join("a.md");
        db.conn()
            .execute(
                "INSERT INTO documents(id,source_id,path,modified_at,content_hash)
             VALUES ('nested',?1,?2,'now','nested')",
                params![source.id, nested.to_string_lossy()],
            )
            .unwrap();
        let tree = list_source_tree(&db, &source.id, None, Some(3), Some(100)).unwrap();
        let notes = tree
            .nodes
            .iter()
            .find(|node| node.relative_path == "notes")
            .expect("notes dir");
        let children = notes.children.as_ref().expect("children loaded");
        assert!(children
            .iter()
            .any(|node| node.relative_path == "notes/a.md"
                && node.document_id.as_deref() == Some("nested")));
        assert!(!children
            .iter()
            .any(|node| node.relative_path == "notes/skip.log"));
        assert!(!children
            .iter()
            .any(|node| node.relative_path == "notes/private"));
    }

    #[test]
    fn source_tree_rejects_parent_traversal() {
        let err = normalize_relative_path("../outside").unwrap_err();
        assert!(matches!(err, CoreError::InvalidInput(_)));
    }

    #[test]
    fn source_tree_uses_natural_name_sorting() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("0.log"), "skip").unwrap();
        std::fs::write(dir.path().join("z.log"), "skip").unwrap();
        std::fs::write(dir.path().join("第11章.md"), "# 11").unwrap();
        std::fs::write(dir.path().join("第1章.md"), "# 1").unwrap();
        std::fs::write(dir.path().join("第2章.md"), "# 2").unwrap();

        let db = Database::open_memory().unwrap();
        let source = db
            .add_source(CreateSourceInput {
                root_path: dir.path().to_string_lossy().to_string(),
                include_globs: vec!["**/*.md".to_string()],
                exclude_globs: Vec::new(),
                watch_enabled: false,
            })
            .unwrap();

        let tree = list_source_tree(&db, &source.id, None, Some(1), Some(100)).unwrap();
        let names: Vec<&str> = tree.nodes.iter().map(|node| node.name.as_str()).collect();
        assert_eq!(names, vec!["第1章.md", "第2章.md", "第11章.md"]);

        db.conn()
            .execute(
                "INSERT INTO documents(id,source_id,path,modified_at,content_hash)
             VALUES ('first',?1,'第1章.md','now','one'),('last',?1,?2,'now','last')",
                params![source.id, dir.path().join("第11章.md").to_string_lossy()],
            )
            .unwrap();
        let page = |offset| {
            list_source_tree_page(&db, &source.id, None, Some(1), Some(2), offset).unwrap()
        };
        let first = page(0);
        assert!(first.truncated);
        assert_eq!(first.nodes[0].document_id.as_deref(), Some("first"));
        assert!(!first.nodes[1].indexed);
        let last = page(2);
        assert!(!last.truncated);
        assert_eq!(last.nodes.len(), 1);
        assert_eq!(last.nodes[0].document_id.as_deref(), Some("last"));
        assert_eq!(last.nodes[0].chunk_count, Some(0));
        assert!(!page(1).truncated, "excluded files do not count");
        assert!(page(3).nodes.is_empty());
    }
}
