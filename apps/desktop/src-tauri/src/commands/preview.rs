use super::*;
use nexa_core::execution_environment::{
    ExecutionEnvironment, ExecutionRequest, LocalDetachedProcessExecutionEnvironment,
};
use serde::Serialize;

/// An image attachment prepared for LLM submission.
///
/// Re-uses [`nexa_core::conversation::ImageAttachment`] so that the same
/// serialized shape (camelCase JSON) can be persisted alongside a user
/// message and round-tripped back to the frontend.
#[tauri::command]
pub fn prepare_image_attachment(path: String) -> Result<ImageAttachment, String> {
    let file_path = std::path::Path::new(&path);
    if !file_path.exists() {
        return Err(format!("File not found: {path}"));
    }

    let bytes = std::fs::read(file_path).map_err(|e| format!("Failed to read file: {e}"))?;
    let mime = nexa_core::parse::detect_mime_type(file_path);

    if !nexa_core::media::is_supported_image(&mime) {
        return Err(format!("Unsupported image type: {mime}"));
    }

    let (base64_data, media_type) =
        nexa_core::media::prepare_image_for_llm(&bytes, &mime).map_err(|e| e.to_string())?;
    let prepared_bytes = base64::engine::general_purpose::STANDARD
        .decode(&base64_data)
        .map_err(|error| format!("Failed to hash prepared image: {error}"))?;

    let original_name = file_path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "image".to_string());

    Ok(ImageAttachment {
        base64_data,
        media_type,
        original_name,
        attachment_id: Some(uuid::Uuid::new_v4().to_string()),
        attachment_hash: Some(nexa_core::vision_router::attachment_hash(&prepared_bytes)),
        vision_analysis: None,
    })
}

// ── File Commands ───────────────────────────────────────────────────────

#[tauri::command]
pub async fn prepare_html_preview_cmd(
    browser: tauri::State<'_, crate::browser::BrowserState>,
    path: String,
    conversation_id: String,
    resource_paths: Option<Vec<String>>,
) -> Result<crate::browser::local_html::HtmlPreview, String> {
    browser
        .prepare_html_preview(path, conversation_id, resource_paths.unwrap_or_default())
        .await
}

#[tauri::command]
pub fn release_html_preview_cmd(
    browser: tauri::State<'_, crate::browser::BrowserState>,
    preview_id: String,
) {
    browser.release_html_preview(&preview_id);
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct PreviewLaunchCommand {
    pub(super) program: String,
    pub(super) args: Vec<String>,
}

impl PreviewLaunchCommand {
    fn new(program: impl Into<String>, args: Vec<String>) -> Self {
        Self {
            program: program.into(),
            args,
        }
    }

    pub(super) fn into_execution_request(self) -> ExecutionRequest {
        ExecutionRequest::for_detached_local_tool(
            self.program,
            self.args,
            "desktop_preview",
            Vec::new(),
            false,
        )
    }

    async fn launch(self) -> Result<(), String> {
        let environment = LocalDetachedProcessExecutionEnvironment;
        let request = self.into_execution_request();
        environment
            .execute(request)
            .await
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
}

pub(super) fn default_app_launch_command(path: &Path) -> PreviewLaunchCommand {
    let target = path.to_string_lossy().to_string();
    #[cfg(target_os = "windows")]
    {
        PreviewLaunchCommand::new(
            "rundll32.exe",
            vec!["url.dll,FileProtocolHandler".to_string(), target],
        )
    }
    #[cfg(target_os = "macos")]
    {
        PreviewLaunchCommand::new("open", vec![target])
    }
    #[cfg(target_os = "linux")]
    {
        PreviewLaunchCommand::new("xdg-open", vec![target])
    }
}

pub(super) fn file_explorer_launch_command(path: &Path) -> PreviewLaunchCommand {
    #[cfg(target_os = "windows")]
    {
        PreviewLaunchCommand::new("explorer.exe", vec![format!("/select,{}", path.display())])
    }
    #[cfg(target_os = "macos")]
    {
        PreviewLaunchCommand::new(
            "open",
            vec!["-R".to_string(), path.to_string_lossy().to_string()],
        )
    }
    #[cfg(target_os = "linux")]
    {
        let parent = path.parent().unwrap_or(path);
        PreviewLaunchCommand::new("xdg-open", vec![parent.to_string_lossy().to_string()])
    }
}

#[tauri::command]
pub async fn open_file_in_default_app(path: String) -> Result<(), String> {
    let p = std::path::Path::new(&path);
    if !p.exists() {
        return Err(format!("File not found: {path}"));
    }

    default_app_launch_command(p).launch().await
}

#[tauri::command]
pub async fn show_in_file_explorer(path: String) -> Result<(), String> {
    let p = std::path::Path::new(&path);
    if !p.exists() {
        return Err(format!("File not found: {path}"));
    }

    file_explorer_launch_command(p).launch().await
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveGeneratedImageInput {
    output_path: String,
    source_path: Option<String>,
    data_url: Option<String>,
    media_type: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveGeneratedImageResult {
    path: String,
    bytes_written: u64,
}

const GENERATED_IMAGE_MAX_BYTES: u64 =
    nexa_core::tools::image_generation_tool::GENERATED_IMAGE_MAX_BYTES as u64;

// Markdown is untrusted and renders without a user-open action. It must not
// inherit the unrestricted reader used by explicitly opened/generated media.
#[tauri::command]
pub async fn read_inline_image_data_url_cmd(
    state: tauri::State<'_, AppState>,
    path: String,
    conversation_id: Option<String>,
) -> Result<String, String> {
    let db = state.db.clone();
    tokio::task::spawn_blocking(move || {
        let workspace = conversation_id
            .as_deref()
            .map(|id| db.conversation_workspace(id))
            .transpose()
            .map_err(|error| error.to_string())?
            .flatten();
        let mut roots: Vec<PathBuf> = if let Some(workspace) = workspace {
            workspace.roots.into_iter().map(PathBuf::from).collect()
        } else {
            let scope = conversation_id
                .as_deref()
                .map(|id| db.get_effective_conversation_source_scope(id))
                .transpose()
                .map_err(|error| error.to_string())?
                .unwrap_or_default();
            db.list_sources()
                .map_err(|error| error.to_string())?
                .into_iter()
                .filter(|source| scope.is_empty() || scope.contains(&source.id))
                .map(|source| PathBuf::from(source.root_path))
                .collect()
        };
        roots.push(std::env::temp_dir().join("nexa/generated-image-previews"));
        let canonical = resolve_inline_image_path(&path, &roots)?;
        let (bytes, mime) = read_supported_image_bytes(&canonical.to_string_lossy(), None)?;
        Ok(format!(
            "data:{mime};base64,{}",
            base64::engine::general_purpose::STANDARD.encode(bytes)
        ))
    })
    .await
    .map_err(|error| error.to_string())?
}

fn is_inline_local_path(path: &str) -> bool {
    !path.trim().is_empty()
        && !path.contains('\0')
        && !path.replace('\\', "/").starts_with("//")
        && !Path::new(path)
            .components()
            .any(|part| matches!(part, std::path::Component::ParentDir))
}

fn resolve_inline_image_path(raw: &str, roots: &[PathBuf]) -> Result<PathBuf, String> {
    let denied = "Inline images must be regular files in the current workspace or sources.";
    // Reject UNC, protocol-relative and device paths before any filesystem call.
    if !is_inline_local_path(raw) {
        return Err(denied.into());
    }
    let requested = Path::new(raw);
    for root in roots {
        let text = root.to_string_lossy();
        // Trusted workspace roots may already be canonical Windows disk paths.
        let root_text = text
            .strip_prefix(r"\\?\")
            .filter(|value| value.as_bytes().get(1) == Some(&b':'))
            .unwrap_or(&text);
        if !is_inline_local_path(root_text) {
            continue;
        }
        let root = Path::new(root_text);
        // The user-authorized root may itself be reached through a system
        // alias (macOS /var -> /private/var). Normalize this trusted boundary
        // before checking model-provided descendants.
        let Ok(canonical_root) = std::fs::canonicalize(root) else {
            continue;
        };
        let candidate = if requested.is_absolute() {
            let Ok(relative) = requested
                .strip_prefix(root)
                .or_else(|_| requested.strip_prefix(&canonical_root))
            else {
                continue;
            };
            canonical_root.join(relative)
        } else {
            canonical_root.join(requested)
        };
        // Never follow a symlink/junction from generated content, including one
        // whose target is a network share. Check parents before the leaf.
        let ancestors: Vec<_> = candidate
            .ancestors()
            .take_while(|path| *path != canonical_root)
            .collect();
        let regular_path = ancestors.iter().rev().all(|part| {
            if part.as_os_str().is_empty() {
                return true;
            }
            let Ok(metadata) = std::fs::symlink_metadata(part) else {
                return false;
            };
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                if metadata.file_attributes() & 0x400 != 0 {
                    return false;
                }
            }
            !metadata.file_type().is_symlink()
        });
        if !regular_path {
            continue;
        }
        let Ok(canonical) = std::fs::canonicalize(&candidate) else {
            continue;
        };
        if canonical.starts_with(&canonical_root) && canonical.is_file() {
            return Ok(canonical);
        }
    }
    Err(denied.into())
}

#[tauri::command]
pub async fn read_generated_image_data_url_cmd(
    path: String,
    media_type: Option<String>,
) -> Result<String, String> {
    tokio::task::spawn_blocking(move || {
        let (bytes, detected_media_type) =
            read_supported_image_bytes(&path, media_type.as_deref())?;
        let mut data_url = format!("data:{detected_media_type};base64,");
        data_url.reserve_exact(bytes.len().div_ceil(3) * 4);
        base64::engine::general_purpose::STANDARD.encode_string(bytes, &mut data_url);
        Ok(data_url)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn save_generated_image_cmd(
    input: SaveGeneratedImageInput,
) -> Result<SaveGeneratedImageResult, String> {
    tokio::task::spawn_blocking(move || {
        let (bytes, media_type) = if let Some(source_path) = input
            .source_path
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            read_supported_image_bytes(source_path, input.media_type.as_deref())?
        } else if let Some(data_url) = input
            .data_url
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            decode_image_data_url(data_url)?
        } else {
            return Err("No generated image payload was available to save.".to_string());
        };

        let output_path = PathBuf::from(input.output_path.trim());
        if output_path.as_os_str().is_empty() {
            return Err("Choose a file path before saving the image.".to_string());
        }
        let extension = output_path
            .extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if media_type == "image/svg+xml" {
            if extension != "svg" {
                return Err("Use the SVG extension for a generated vector image.".into());
            }
        } else if !matches!(extension.as_str(), "png" | "jpg" | "jpeg" | "webp" | "gif") {
            return Err("Choose a PNG, JPEG, WEBP, or GIF extension for the raster image.".into());
        }

        if let Some(parent) = output_path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        std::fs::write(&output_path, &bytes).map_err(|e| e.to_string())?;

        Ok(SaveGeneratedImageResult {
            path: output_path.to_string_lossy().to_string(),
            bytes_written: bytes.len() as u64,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

fn read_supported_image_bytes(
    path: &str,
    media_type_hint: Option<&str>,
) -> Result<(Vec<u8>, String), String> {
    let file_path = Path::new(path);
    if !file_path.exists() {
        return Err(format!("Generated image preview not found: {path}"));
    }
    let metadata = std::fs::metadata(file_path).map_err(|e| e.to_string())?;
    if !metadata.is_file() {
        return Err("Choose a regular image file.".to_string());
    }
    if metadata.len() > GENERATED_IMAGE_MAX_BYTES {
        return Err("Generated image is too large to preview or save.".to_string());
    }

    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    std::fs::File::open(file_path)
        .map_err(|e| e.to_string())?
        .take(GENERATED_IMAGE_MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > GENERATED_IMAGE_MAX_BYTES {
        return Err("Generated image grew beyond the preview size.".to_string());
    }
    let is_svg = file_path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("svg"))
        || media_type_hint.is_some_and(|hint| {
            hint.split(';')
                .next()
                .is_some_and(|mime| mime.trim().eq_ignore_ascii_case("image/svg+xml"))
        });
    let media_type = if is_svg {
        "image/svg+xml".into()
    } else {
        media_type_hint
            .map(str::trim)
            .filter(|value| nexa_core::media::is_supported_image(value))
            .map(str::to_string)
            .unwrap_or_else(|| nexa_core::parse::detect_mime_type(file_path))
    };
    validate_generated_image_type(&bytes, &media_type)?;
    Ok((bytes, media_type))
}

fn decode_image_data_url(data_url: &str) -> Result<(Vec<u8>, String), String> {
    let (header, payload) = data_url
        .split_once(',')
        .ok_or_else(|| "Generated image data URL is malformed.".to_string())?;
    if !header.to_ascii_lowercase().starts_with("data:image/") {
        return Err("Generated image data URL must contain an image media type.".to_string());
    }
    if !header.to_ascii_lowercase().contains(";base64") {
        return Err("Generated image data URL must be base64 encoded.".to_string());
    }
    let media_type = header
        .trim_start_matches("data:")
        .split(';')
        .next()
        .unwrap_or("image/png")
        .to_string();
    if payload.len() > nexa_core::tools::image_generation_tool::GENERATED_IMAGE_MAX_BASE64_BYTES {
        return Err("Generated image is too large to preview or save.".to_string());
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(payload)
        .map_err(|e| format!("Generated image data URL is not valid base64: {e}"))?;
    if bytes.len() as u64 > GENERATED_IMAGE_MAX_BYTES {
        return Err("Generated image is too large to preview or save.".to_string());
    }
    validate_generated_image_type(&bytes, &media_type)?;
    Ok((bytes, media_type))
}

fn validate_generated_image_type(bytes: &[u8], media_type: &str) -> Result<(), String> {
    if media_type == "image/svg+xml" {
        return nexa_core::tools::image_generation_tool::validate_generated_svg(bytes)
            .map_err(|error| error.to_string());
    }
    if nexa_core::media::is_supported_image(media_type) {
        return Ok(());
    }
    Err(format!("Unsupported generated image type: {media_type}"))
}

const PREVIEW_TEXT_BYTES_LIMIT: u64 = 2 * 1024 * 1024;
use nexa_core::preview::DOCUMENT_PREVIEW_BYTES_LIMIT as PREVIEW_PARSE_BYTES_LIMIT;
const PREVIEW_RELATIVE_SEARCH_LIMIT: usize = 5_000;
const PREVIEW_RELATIVE_SEARCH_MAX_DEPTH: usize = 8;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderedPreviewPage {
    pub page: usize,
    pub path: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderedPreview {
    pub kind: String,
    pub dpi: u32,
    pub page_count: usize,
    pub truncated: bool,
    pub pages: Vec<RenderedPreviewPage>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FilePreview {
    pub path: String,
    pub display_name: String,
    pub source_id: Option<String>,
    pub source_name: String,
    pub extension: String,
    pub mime_type: String,
    pub kind: String,
    pub language: Option<String>,
    pub content: Option<String>,
    pub encoding: Option<String>,
    pub editable: bool,
    pub agent_edit_allowed: bool,
    pub size_bytes: u64,
    pub modified_at: Option<String>,
    pub hash: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub office_source_sha256: Option<String>,
    pub can_render_pdf_page: bool,
    pub line_count: usize,
    pub first_line: u32,
    pub truncated: bool,
    pub warning: Option<String>,
    pub structured_preview: Option<nexa_core::preview::StructuredPreview>,
    pub rendered_preview: Option<RenderedPreview>,
    pub capabilities: nexa_core::preview::PreviewCapabilities,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileSaveResult {
    pub preview: FilePreview,
    pub checkpoint_id: String,
    pub bytes_written: u64,
    pub reindex_status: String,
    pub reindex_detail: Option<String>,
}

pub(crate) struct ResolvedLocalFile {
    pub(crate) canonical: PathBuf,
    pub(crate) source: Option<Source>,
}

fn source_display_name(source: &Source) -> String {
    Path::new(&source.root_path)
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.trim().is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| source.root_path.clone())
}

fn should_skip_preview_search_dir(path: &Path) -> bool {
    matches!(
        path.file_name().and_then(|name| name.to_str()),
        Some(".git")
            | Some(".hg")
            | Some(".svn")
            | Some("node_modules")
            | Some("target")
            | Some("dist")
            | Some("build")
            | Some(".venv")
            | Some("venv")
            | Some("__pycache__")
    )
}

fn relative_preview_candidate_matches(root: &Path, candidate: &Path, requested: &Path) -> bool {
    let Ok(relative) = candidate.strip_prefix(root) else {
        return false;
    };
    if requested.components().count() <= 1 {
        return relative.file_name() == requested.file_name();
    }
    relative.ends_with(requested)
}

fn collect_relative_preview_matches(
    root: &Path,
    dir: &Path,
    requested: &Path,
    depth: usize,
    seen: &mut usize,
    matches: &mut Vec<PathBuf>,
) {
    if *seen >= PREVIEW_RELATIVE_SEARCH_LIMIT || depth > PREVIEW_RELATIVE_SEARCH_MAX_DEPTH {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };

    for entry in entries.flatten() {
        if *seen >= PREVIEW_RELATIVE_SEARCH_LIMIT {
            return;
        }
        *seen += 1;
        let path = entry.path();
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_dir() {
            if !should_skip_preview_search_dir(&path) {
                collect_relative_preview_matches(root, &path, requested, depth + 1, seen, matches);
            }
            continue;
        }
        if file_type.is_file() && relative_preview_candidate_matches(root, &path, requested) {
            if let Ok(canonical) = std::fs::canonicalize(&path) {
                matches.push(canonical);
            }
        }
    }
}

fn find_relative_preview_matches(root: &Path, requested: &Path) -> Vec<PathBuf> {
    let mut seen = 0usize;
    let mut matches = Vec::new();
    collect_relative_preview_matches(root, root, requested, 0, &mut seen, &mut matches);
    matches.sort();
    matches.dedup();
    matches
}

/// Resolve a file explicitly opened by the trusted desktop UI. Resource
/// registration supplies indexing metadata and relative-path discovery; it is
/// not an access grant for an absolute file chosen by the user. Agent tools
/// continue to enforce their own execution policy.
pub(crate) fn resolve_local_file(
    db: &Database,
    raw_path: &str,
) -> Result<ResolvedLocalFile, String> {
    let trimmed = raw_path.trim();
    if trimmed.is_empty() {
        return Err("Path must not be empty.".to_string());
    }
    if trimmed.contains('\0') {
        return Err("Path must not contain null bytes.".to_string());
    }

    let requested = PathBuf::from(trimmed);
    if !requested.is_absolute()
        && requested
            .components()
            .any(|component| matches!(component, std::path::Component::ParentDir))
    {
        return Err("Path must not contain '..' traversal sequences.".to_string());
    }

    let sources = db.list_sources().map_err(|e| e.to_string())?;
    if requested.is_absolute() {
        let canonical = std::fs::canonicalize(&requested)
            .map_err(|e| format!("Cannot resolve path '{}': {e}", requested.display()))?;
        if !canonical.is_file() {
            return Err(format!("'{}' is not a file.", requested.display()));
        }
        for source in sources {
            let Ok(root) = std::fs::canonicalize(Path::new(&source.root_path)) else {
                continue;
            };
            if canonical.starts_with(&root) {
                return Ok(ResolvedLocalFile {
                    canonical,
                    source: Some(source),
                });
            }
        }
        return Ok(ResolvedLocalFile {
            canonical,
            source: None,
        });
    }

    let mut matches: Vec<ResolvedLocalFile> = Vec::new();
    let mut source_roots: Vec<(Source, PathBuf)> = Vec::new();
    for source in &sources {
        let Ok(root) = std::fs::canonicalize(Path::new(&source.root_path)) else {
            continue;
        };
        source_roots.push((source.clone(), root.clone()));
        let candidate = root.join(&requested);
        let Ok(canonical) = std::fs::canonicalize(&candidate) else {
            continue;
        };
        if canonical.is_file()
            && canonical.starts_with(&root)
            && !matches.iter().any(|entry| entry.canonical == canonical)
        {
            matches.push(ResolvedLocalFile {
                canonical,
                source: Some(source.clone()),
            });
        }
    }

    if matches.is_empty() {
        for (source, root) in &source_roots {
            for canonical in find_relative_preview_matches(root, &requested) {
                if canonical.is_file()
                    && canonical.starts_with(root)
                    && !matches.iter().any(|entry| entry.canonical == canonical)
                {
                    matches.push(ResolvedLocalFile {
                        canonical,
                        source: Some(source.clone()),
                    });
                }
            }
        }
    }

    match matches.len() {
        1 => Ok(matches.remove(0)),
        n if n > 1 => {
            let mut message = format!(
                "Path '{}' is ambiguous across multiple source directories. Use an absolute path.",
                requested.display()
            );
            for entry in matches {
                message.push_str(&format!("\n- {}", entry.canonical.display()));
            }
            Err(message)
        }
        _ => Err(format!(
            "Cannot resolve path '{}' within any registered source directory.",
            requested.display()
        )),
    }
}

fn extension_lower(path: &Path) -> String {
    path.extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| format!(".{}", ext.to_ascii_lowercase()))
        .unwrap_or_default()
}

fn language_for_extension(ext: &str) -> Option<&'static str> {
    match ext {
        ".md" | ".markdown" => Some("markdown"),
        ".json" => Some("json"),
        ".jsonl" => Some("json"),
        ".toml" => Some("toml"),
        ".yaml" | ".yml" => Some("yaml"),
        ".ts" | ".tsx" => Some("typescript"),
        ".js" | ".jsx" | ".mjs" | ".cjs" => Some("javascript"),
        ".rs" => Some("rust"),
        ".py" => Some("python"),
        ".go" => Some("go"),
        ".java" => Some("java"),
        ".c" | ".h" => Some("c"),
        ".cpp" | ".cc" | ".cxx" | ".hpp" => Some("cpp"),
        ".cs" => Some("csharp"),
        ".css" | ".scss" | ".sass" | ".less" => Some("css"),
        ".html" | ".htm" => Some("html"),
        ".xml" => Some("xml"),
        ".sql" => Some("sql"),
        ".sh" | ".bash" | ".zsh" => Some("bash"),
        ".ps1" => Some("powershell"),
        ".bat" | ".cmd" => Some("batch"),
        ".csv" | ".tsv" => Some("csv"),
        _ => None,
    }
}

fn is_editable_extension(ext: &str) -> bool {
    matches!(
        ext,
        ".md"
            | ".markdown"
            | ".txt"
            | ".log"
            | ".json"
            | ".jsonl"
            | ".toml"
            | ".yaml"
            | ".yml"
            | ".ts"
            | ".tsx"
            | ".js"
            | ".jsx"
            | ".mjs"
            | ".cjs"
            | ".rs"
            | ".py"
            | ".go"
            | ".java"
            | ".c"
            | ".h"
            | ".cpp"
            | ".cc"
            | ".cxx"
            | ".hpp"
            | ".cs"
            | ".css"
            | ".scss"
            | ".sass"
            | ".less"
            | ".html"
            | ".htm"
            | ".xml"
            | ".sql"
            | ".sh"
            | ".bash"
            | ".zsh"
            | ".ps1"
            | ".bat"
            | ".cmd"
            | ".csv"
            | ".tsv"
    )
}

fn preview_kind(ext: &str, mime_type: &str, binary: bool) -> String {
    if let Some(kind) = nexa_core::preview::direct_media_kind(mime_type) {
        kind.into()
    } else if ext == ".html" || ext == ".htm" {
        "html".into()
    } else if ext == ".md" || ext == ".markdown" {
        "markdown".to_string()
    } else if mime_type == "application/pdf"
        || mime_type.contains("officedocument")
        || mime_type == "application/msword"
        || mime_type == "application/vnd.ms-powerpoint"
        || mime_type.starts_with("application/vnd.oasis.opendocument.")
    {
        "document".to_string()
    } else if binary {
        "binary".to_string()
    } else if language_for_extension(ext).is_some() {
        "code".to_string()
    } else {
        "text".to_string()
    }
}

fn is_document_preview_type(mime_type: &str) -> bool {
    mime_type == "application/pdf"
        || mime_type.contains("officedocument")
        || mime_type == "application/msword"
        || mime_type == "application/vnd.ms-powerpoint"
        || mime_type == "application/epub+zip"
        || mime_type.starts_with("application/vnd.oasis.opendocument.")
}

fn hash_file(path: &Path) -> Result<String, String> {
    let mut file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut hasher = blake3::Hasher::new();
    let mut buffer = [0_u8; 16 * 1024];
    loop {
        let read = file.read(&mut buffer).map_err(|e| e.to_string())?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hasher.finalize().to_hex().to_string())
}

fn flatten_parsed_document(parsed: &nexa_core::parse::ParsedDocument) -> String {
    let mut out = String::new();
    for chunk in &parsed.chunks {
        let visible = chunk
            .content
            .get(chunk.overlap_start..)
            .unwrap_or(chunk.content.as_str());
        if !visible.trim().is_empty() {
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(visible);
        }
    }
    if out.trim().is_empty() {
        format!("[No extractable text found in {}]", parsed.file_name)
    } else {
        out
    }
}

fn modified_at_iso(path: &Path) -> Option<String> {
    let modified = std::fs::metadata(path).ok()?.modified().ok()?;
    let duration = modified.duration_since(UNIX_EPOCH).ok()?;
    Some(
        chrono::DateTime::<Utc>::from(UNIX_EPOCH + duration)
            .to_rfc3339_opts(SecondsFormat::Secs, true),
    )
}

pub(crate) fn append_preview_warning(warning: &mut Option<String>, message: impl Into<String>) {
    let message = message.into();
    if message.trim().is_empty() {
        return;
    }
    match warning {
        Some(existing) if !existing.trim().is_empty() => {
            existing.push('\n');
            existing.push_str(&message);
        }
        _ => *warning = Some(message),
    }
}

pub(crate) fn build_file_preview(
    db: &Database,
    raw_path: &str,
    app_data_dir: Option<&Path>,
    start_line: Option<u32>,
    focus_slide: Option<u32>,
    sheet_window: Option<[u32; 3]>,
) -> Result<FilePreview, String> {
    let resolved = resolve_local_file(db, raw_path)?;
    let file = std::fs::File::open(&resolved.canonical).map_err(|e| e.to_string())?;
    build_resolved_preview(
        db,
        resolved,
        file,
        app_data_dir,
        start_line,
        focus_slide,
        sheet_window,
        false,
    )
}

/// The remote caller supplies an already authorized file handle. Only parsers
/// requiring a pathname receive a private, size-bounded temporary snapshot.
#[allow(clippy::too_many_arguments)]
pub(crate) fn build_resolved_preview(
    db: &Database,
    resolved: ResolvedLocalFile,
    mut original: std::fs::File,
    app_data_dir: Option<&Path>,
    start_line: Option<u32>,
    focus_slide: Option<u32>,
    sheet_window: Option<[u32; 3]>,
    paired: bool,
) -> Result<FilePreview, String> {
    use std::io::Seek;
    let metadata = original.metadata().map_err(|e| e.to_string())?;
    let size_bytes = metadata.len();
    let ext = extension_lower(&resolved.canonical);
    let mime_type = nexa_core::parse::detect_mime_type(&resolved.canonical);
    let display_name = resolved
        .canonical
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("file")
        .to_string();
    let presentation =
        mime_type == "application/vnd.openxmlformats-officedocument.presentationml.presentation";
    let workbook = ext == ".xlsx";
    let direct_media = nexa_core::preview::direct_media_kind(&mime_type).is_some();
    let mut window = None;
    let mut document_bytes = None;
    let structured_document = matches!(ext.as_str(), ".pdf" | ".docx" | ".xlsx" | ".pptx");
    let first_line = if size_bytes > PREVIEW_TEXT_BYTES_LIMIT {
        start_line.unwrap_or(1).max(1)
    } else {
        1
    };
    // Read-only media is streamed by the webview. Hashing a multi-gigabyte video
    // before opening its player adds no edit-conflict protection.
    let hash = if direct_media {
        format!(
            "metadata:{}",
            blake3::hash(
                format!(
                    "{}:{}:{:?}",
                    resolved.canonical.display(),
                    size_bytes,
                    metadata.modified().ok()
                )
                .as_bytes()
            )
            .to_hex()
        )
    } else if structured_document && size_bytes <= PREVIEW_PARSE_BYTES_LIMIT {
        let file = original.try_clone().map_err(|e| e.to_string())?;
        let mut bytes = Vec::with_capacity(size_bytes as usize);
        file.take(PREVIEW_PARSE_BYTES_LIMIT + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        if bytes.len() as u64 > PREVIEW_PARSE_BYTES_LIMIT {
            return Err(
                "The document grew while opening its preview. Open the current version again."
                    .into(),
            );
        }
        let hash = blake3::hash(&bytes).to_hex().to_string();
        document_bytes = Some(bytes);
        hash
    } else if !is_document_preview_type(&mime_type)
        && (size_bytes <= PREVIEW_PARSE_BYTES_LIMIT || start_line.is_some())
    {
        let file = original.try_clone().map_err(|e| e.to_string())?;
        let result =
            nexa_core::text_window::read(file, first_line, PREVIEW_TEXT_BYTES_LIMIT as usize)
                .map_err(|e| e.to_string())?;
        let hash = result.hash.clone();
        window = Some(result);
        hash
    } else {
        {
            let mut h = blake3::Hasher::new();
            h.update_reader(&mut original).map_err(|e| e.to_string())?;
            h.finalize().to_hex().to_string()
        }
    };

    let mut content: Option<String> = None;
    let mut encoding: Option<String> = None;
    let mut encoding_editable = false;
    let mut binary = false;
    let mut truncated = false;
    let mut warning: Option<String> = None;
    let mut structured_preview: Option<nexa_core::preview::StructuredPreview> = None;
    let rendered_preview: Option<RenderedPreview> = None;
    let mut capabilities = nexa_core::preview::PreviewCapabilities::default();

    if direct_media || ((presentation || workbook) && size_bytes <= PREVIEW_PARSE_BYTES_LIMIT) {
        // Do not expand a sparse workbook into a dense extraction matrix.
        // Presentation and workbook text come from the same bounded snapshot below.
    } else if is_document_preview_type(&mime_type) && size_bytes <= PREVIEW_PARSE_BYTES_LIMIT {
        let mut snapshot = None;
        if paired {
            let temp = tempfile::Builder::new()
                .suffix(&ext)
                .tempfile()
                .map_err(|e| e.to_string())?;
            original.rewind().map_err(|e| e.to_string())?;
            let written = std::io::copy(
                &mut original.take(PREVIEW_PARSE_BYTES_LIMIT + 1),
                &mut temp.as_file(),
            )
            .map_err(|e| e.to_string())?;
            if written > PREVIEW_PARSE_BYTES_LIMIT {
                return Err("The document grew during preview.".into());
            }
            snapshot = Some(temp);
        }
        let parse_path = snapshot
            .as_ref()
            .map(|f| f.path())
            .unwrap_or(&resolved.canonical);
        match nexa_core::parse::parse_file(
            parse_path,
            None,
            #[cfg(feature = "video")]
            None,
            None,
            None,
            Some(2000),
        ) {
            Ok(parsed) if parsed.content_hash != hash => {
                warning = Some(
                    "The document changed while extracting text. Reopen the current version."
                        .into(),
                );
            }
            Ok(parsed) => {
                content = Some(flatten_parsed_document(&parsed));
                encoding = Some("extracted-text".to_string());
                capabilities.can_extract_text = true;
            }
            Err(err) => {
                warning = Some(format!("Could not extract document text: {err}"));
            }
        }
    } else if let Some(window) = window {
        binary = window.binary;
        truncated = window.truncated;
        if binary {
            warning = Some(
                "This looks like a binary file, so inline text preview is disabled.".to_string(),
            );
        } else {
            let (text, enc) =
                nexa_core::parse::decode_text_with_encoding(&window.bytes, &resolved.canonical)
                    .map_err(|e| e.to_string())?;
            content = Some(text);
            encoding = Some(enc.to_string());
            encoding_editable = matches!(enc, "utf-8" | "utf-8-bom");
            capabilities.can_extract_text = true;
            if truncated {
                warning = Some(format!(
                    "Preview is truncated to {} MB. Large files are read-only here.",
                    PREVIEW_TEXT_BYTES_LIMIT / 1024 / 1024
                ));
            } else if !encoding_editable {
                warning = Some(
                    "Preview decoded a non-UTF-8 encoding; edit externally to preserve encoding."
                        .to_string(),
                );
            }
        }
    } else {
        warning = Some(format!(
            "File is larger than {} MB, so inline preview is disabled.",
            PREVIEW_PARSE_BYTES_LIMIT / 1024 / 1024
        ));
    }

    let office_source_sha256 = document_bytes
        .as_deref()
        .filter(|_| !paired && matches!(ext.as_str(), ".docx" | ".xlsx" | ".pptx"))
        .map(nexa_core::preview::office_source_sha256);
    if let Some(bytes) = document_bytes {
        let options = nexa_core::preview::PreviewBuildOptions {
            focus_slide,
            sheet_window,
            inline_embedded_images: paired,
            asset_cache_dir: app_data_dir
                .filter(|_| !paired)
                .map(|data_dir| data_dir.join("preview-cache").join("assets")),
        };
        match nexa_core::preview::build_structured_preview_from_reader(
            std::io::Cursor::new(bytes),
            &mime_type,
            &hash,
            &options,
        ) {
            Ok(Some(structured)) => {
                if let nexa_core::preview::StructuredPreview::Workbook {
                    sheets,
                    truncated: partial,
                    ..
                } = &structured
                {
                    if sheet_window.is_none() {
                        let mut text = String::new();
                        for sheet in sheets.iter().filter(|sheet| sheet.loaded) {
                            text.push_str(&format!("Sheet: {}\n", sheet.name));
                            for cell in &sheet.cells {
                                if cell.value.is_empty() && cell.formula.is_none() {
                                    continue;
                                }
                                text.push_str(&format!(
                                    "R{}C{}\t{}",
                                    sheet.start_row + cell.row + 1,
                                    sheet.start_column + cell.column + 1,
                                    cell.value
                                ));
                                if let Some(formula) = cell.formula.as_ref() {
                                    text.push_str("\t=");
                                    text.push_str(formula);
                                }
                                text.push('\n');
                            }
                        }
                        content = Some(text);
                        encoding = Some("extracted-text".into());
                        capabilities.can_extract_text = true;
                    }
                    truncated = *partial;
                }
                if presentation {
                    if let nexa_core::preview::StructuredPreview::Document { blocks, .. } =
                        &structured
                    {
                        let mut parts = Vec::new();
                        for block in blocks {
                            if let nexa_core::preview::model::PreviewBlock::Slide {
                                text,
                                notes,
                                ..
                            } = block
                            {
                                parts.extend(
                                    [text.as_str(), notes.as_str()]
                                        .into_iter()
                                        .filter(|v| !v.is_empty()),
                                );
                            }
                        }
                        content = Some(parts.join("\n"));
                        encoding = Some("extracted-text".into());
                        capabilities.can_extract_text = true;
                    }
                }
                structured_preview = Some(structured);
                capabilities.can_render_structured = true;
            }
            Ok(None) => {}
            Err(err) => {
                capabilities.structured_unavailable_reason = Some(err.clone());
                append_preview_warning(
                    &mut warning,
                    format!("Structured preview unavailable: {err}"),
                );
            }
        }
    }

    let kind = preview_kind(&ext, &mime_type, binary);
    let line_count = content
        .as_deref()
        .map(|text| {
            text.lines()
                .count()
                .max(if text.is_empty() { 0 } else { 1 })
        })
        .unwrap_or(0);
    let editable = content.is_some()
        && !truncated
        && encoding_editable
        && is_editable_extension(&ext)
        && kind != "document"
        && kind != "binary";

    Ok(FilePreview {
        path: resolved.canonical.to_string_lossy().to_string(),
        display_name,
        source_id: resolved.source.as_ref().map(|source| source.id.clone()),
        source_name: resolved
            .source
            .as_ref()
            .map(source_display_name)
            .unwrap_or_else(|| {
                resolved
                    .canonical
                    .parent()
                    .unwrap_or(&resolved.canonical)
                    .display()
                    .to_string()
            }),
        extension: ext.clone(),
        mime_type,
        kind,
        language: language_for_extension(&ext).map(str::to_string),
        content,
        encoding,
        editable,
        agent_edit_allowed: !paired
            && first_line == 1
            && nexa_core::tools::agent_can_access_local_file(db, &resolved.canonical),
        size_bytes,
        modified_at: modified_at_iso(&resolved.canonical),
        hash,
        office_source_sha256,
        can_render_pdf_page: !paired
            && ext == ".pdf"
            && size_bytes <= PREVIEW_PARSE_BYTES_LIMIT
            && nexa_core::preview::PDF_PAGE_RENDERING,
        line_count,
        first_line,
        truncated,
        warning,
        structured_preview,
        rendered_preview,
        capabilities,
    })
}

/// Do not render the whole document or keep an unbounded image cache.
#[tauri::command]
pub async fn preview_pdf_page_cmd(
    state: tauri::State<'_, AppState>,
    path: String,
    conversation_id: Option<String>,
    expected_hash: String,
    page: u32,
) -> Result<RenderedPreview, String> {
    static RASTERS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
    let db = state.db.clone();
    let slot = RASTERS.acquire().await.map_err(|e| e.to_string())?;
    tokio::task::spawn_blocking(move || {
        use base64::Engine;
        let _slot = slot;
        let _lease = conversation_id
            .as_deref()
            .map(|id| nexa_core::chat_worktrees::activity(&db, id))
            .transpose()
            .map_err(|e| e.to_string())?;
        let resolved = resolve_local_file(&db, &path)?;
        if extension_lower(&resolved.canonical) != ".pdf" || page == 0 {
            return Err("Expected a PDF and a positive page number".into());
        }
        let mut bytes = Vec::new();
        std::fs::File::open(&resolved.canonical)
            .map_err(|e| e.to_string())?
            .take(PREVIEW_PARSE_BYTES_LIMIT + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| e.to_string())?;
        if bytes.len() as u64 > PREVIEW_PARSE_BYTES_LIMIT
            || blake3::hash(&bytes).to_hex().as_str() != expected_hash
        {
            return Err("The PDF changed since it was opened. Reopen its preview.".into());
        }
        let (page_count, png, warnings) = nexa_core::preview::render_pdf_page(bytes, page)?;
        let path = format!(
            "data:image/png;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(png)
        );
        Ok(RenderedPreview {
            kind: "pdf-page".into(),
            dpi: 144,
            page_count,
            truncated: !warnings.is_empty(),
            pages: vec![RenderedPreviewPage {
                page: page as usize,
                path,
            }],
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn preview_file_cmd(
    state: tauri::State<'_, AppState>,
    app_handle: AppHandle,
    path: String,
    conversation_id: Option<String>,
    verify_content_hash: Option<bool>,
    start_line: Option<u32>,
    focus_slide: Option<u32>,
    sheet_window: Option<[u32; 3]>,
) -> Result<FilePreview, String> {
    let db = state.db.clone();
    let data_dir = app_handle
        .path()
        .app_data_dir()
        .map_err(|e| format!("Failed to resolve app data directory: {e}"))?;
    let preview = tokio::task::spawn_blocking(move || {
        let _workspace_lease = conversation_id
            .as_deref()
            .map(|id| nexa_core::chat_worktrees::activity(&db, id))
            .transpose()
            .map_err(|e| e.to_string())?;
        let mut preview = build_file_preview(
            &db,
            &path,
            Some(&data_dir),
            start_line,
            focus_slide,
            sheet_window,
        )?;
        if verify_content_hash.unwrap_or(false) && preview.hash.starts_with("metadata:") {
            preview.hash = hash_file(Path::new(&preview.path))?;
        }
        if let Some(conversation) = conversation_id.as_deref() {
            let workspace = db
                .conversation_workspace(conversation)
                .map_err(|error| error.to_string())?;
            let scope = db
                .get_effective_conversation_source_scope(conversation)
                .map_err(|error| error.to_string())?;
            let mut context =
                nexa_core::tools::ToolExecutionContext::new("preview", "", &db, &scope);
            context.workspace = workspace.as_ref();
            preview.agent_edit_allowed = preview.first_line == 1
                && nexa_core::tools::resolve_agent_file_path(&context, Path::new(&preview.path))
                    .is_ok();
        }
        Ok::<_, String>(preview)
    })
    .await
    .map_err(|e| e.to_string())??;
    if matches!(preview.kind.as_str(), "image" | "audio" | "video") {
        app_handle
            .asset_protocol_scope()
            .allow_file(&preview.path)
            .map_err(|error| format!("Unable to authorize this media preview: {error}"))?;
    }
    Ok(preview)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveTextFileInput {
    path: String,
    content: String,
    expected_hash: Option<String>,
}

#[tauri::command]
pub async fn save_text_file_cmd(
    state: tauri::State<'_, AppState>,
    input: SaveTextFileInput,
) -> Result<FileSaveResult, String> {
    let db = state.db.clone();
    tokio::task::spawn_blocking(move || save_text_file(&db, input))
        .await
        .map_err(|e| e.to_string())?
}

pub(super) fn save_text_file(
    db: &Database,
    input: SaveTextFileInput,
) -> Result<FileSaveResult, String> {
    let resolved = resolve_local_file(db, &input.path)?;
    let _mutation = nexa_core::file_mutation::lock_file_mutation(&resolved.canonical, None)
        .map_err(|error| error.to_string())?;
    let ext = extension_lower(&resolved.canonical);
    if !is_editable_extension(&ext) {
        return Err(format!(
            "Inline editing is not enabled for '{}' files.",
            ext.trim_start_matches('.')
        ));
    }

    let current_bytes = std::fs::read(&resolved.canonical).map_err(|e| e.to_string())?;
    if current_bytes[..current_bytes.len().min(8192)].contains(&0) {
        return Err("This file appears to be binary and cannot be edited inline.".to_string());
    }
    let current_hash = blake3::hash(&current_bytes).to_hex().to_string();
    if let Some(expected) = input.expected_hash.as_deref() {
        if expected != current_hash {
            return Err(
                "File changed on disk after preview opened. Reload it before saving.".to_string(),
            );
        }
    }

    let has_utf8_bom = current_bytes.starts_with(&[0xEF, 0xBB, 0xBF]);
    let current_text_bytes = if has_utf8_bom {
        &current_bytes[3..]
    } else {
        &current_bytes[..]
    };
    if std::str::from_utf8(current_text_bytes).is_err() {
        return Err(
            "Inline editing only supports UTF-8 text files to avoid corrupting file encoding."
                .to_string(),
        );
    }

    let checkpoint = db
        .create_file_checkpoint(nexa_core::file_checkpoint::CreateFileCheckpointInput {
            conversation_id: None,
            tool_call_id: &format!("ui-file-preview-{}", Uuid::new_v4()),
            tool_name: "ui_file_editor",
            operation: "manual_save",
            path: &input.path,
            absolute_path: &resolved.canonical,
        })
        .map_err(|e| e.to_string())?;

    let mut next_bytes = Vec::new();
    if has_utf8_bom {
        next_bytes.extend_from_slice(&[0xEF, 0xBB, 0xBF]);
    }
    next_bytes.extend_from_slice(input.content.as_bytes());
    std::fs::write(&resolved.canonical, &next_bytes).map_err(|e| e.to_string())?;
    db.record_active_file_change(&resolved.canonical, Some(&current_bytes), Some(&next_bytes));

    let (reindex_status, reindex_detail) = match resolved.source.as_ref() {
        Some(source) => match ingest::ingest_single_file(db, &source.id, &resolved.canonical) {
            Ok(result) => ("ok".to_string(), Some(format!("{result:?}"))),
            Err(err) => ("error".to_string(), Some(err.to_string())),
        },
        None => ("not_indexed".to_string(), None),
    };

    let preview = build_file_preview(
        db,
        &resolved.canonical.to_string_lossy(),
        None,
        None,
        None,
        None,
    )?;
    Ok(FileSaveResult {
        preview,
        checkpoint_id: checkpoint.id,
        bytes_written: next_bytes.len() as u64,
        reindex_status,
        reindex_detail,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inline_images_reject_network_paths_and_escape_from_authorized_roots() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("workspace");
        std::fs::create_dir(&root).unwrap();
        std::fs::write(root.join("image.png"), [1, 2, 3]).unwrap();
        std::fs::write(directory.path().join("private.png"), [4, 5, 6]).unwrap();
        let roots = [root.clone()];
        for path in [
            "//example.invalid/share/image.png",
            r"\\example.invalid\share\image.png",
            r"\\?\C:\private.png",
            "../private.png",
        ] {
            assert!(!is_inline_local_path(path));
            assert!(resolve_inline_image_path(path, &roots).is_err());
        }
        assert!(resolve_inline_image_path(
            directory.path().join("private.png").to_str().unwrap(),
            &roots
        )
        .is_err());
        assert_eq!(
            resolve_inline_image_path("image.png", &roots).unwrap(),
            root.join("image.png").canonicalize().unwrap()
        );
        assert!(resolve_inline_image_path(root.to_str().unwrap(), &roots).is_err());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(
                directory.path().join("private.png"),
                root.join("linked.png"),
            )
            .unwrap();
            assert!(resolve_inline_image_path("linked.png", &roots).is_err());
            let alias = directory.path().join("trusted-alias");
            std::os::unix::fs::symlink(&root, &alias).unwrap();
            let alias_roots = [alias.clone()];
            assert_eq!(
                resolve_inline_image_path("image.png", &alias_roots).unwrap(),
                root.join("image.png").canonicalize().unwrap()
            );
            assert_eq!(
                resolve_inline_image_path(alias.join("image.png").to_str().unwrap(), &alias_roots)
                    .unwrap(),
                root.join("image.png").canonicalize().unwrap()
            );
            assert!(resolve_inline_image_path("linked.png", &alias_roots).is_err());
        }
    }

    #[test]
    fn generated_svg_is_validated_even_with_a_raster_hint() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("generated.SVG");
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg"><path d="M0 0L10 10"/></svg>"#;
        std::fs::write(&path, svg).unwrap();
        let path = path.to_str().unwrap();

        let (bytes, mime) = read_supported_image_bytes(path, Some("image/png")).unwrap();
        assert_eq!(bytes, svg);
        assert_eq!(mime, "image/svg+xml");

        std::fs::write(path, b"<svg><script>alert(1)</script></svg>").unwrap();
        assert!(read_supported_image_bytes(path, Some("image/png")).is_err());
        assert!(read_supported_image_bytes(path, None).is_err());
    }
}
