//! Ingestion module — discovers and imports files from sources.
//!
//! Walks a source's directory tree, applies include/exclude glob filters,
//! parses matching files, and upserts documents + chunks into the database.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use globset::{Glob, GlobSet, GlobSetBuilder};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use tracing::{debug, info, warn};

use crate::db::Database;
pub use crate::embedding_job::{EmbedResult, ScanProgress};
use crate::error::CoreError;
use crate::models::Source;
use crate::parse::hash_file_content;
#[cfg(test)]
use crate::parse::parse_file;
use crate::parse::{
    detect_mime_type, file_appears_binary, parse_file_with_media_config, ParsedChunk,
    ParsedDocument,
};
use crate::privacy::{self, PrivacyConfig};
use crate::sources::ensure_source_scope;

pub const NATIVE_PARSER_PROFILE: &str = "native-v5";
pub(crate) const LOCATED_PARSER_PROFILE: &str = "native-v6";
pub(crate) const LOCATED_MIME_TYPES: [&str; 3] = [
    "text/markdown",
    "application/pdf",
    "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
];

fn native_parser_profile(mime: &str) -> &'static str {
    if LOCATED_MIME_TYPES.contains(&mime) {
        LOCATED_PARSER_PROFILE
    } else {
        NATIVE_PARSER_PROFILE
    }
}

#[derive(Debug, Clone)]
pub struct IndexedDocument {
    pub id: String,
    pub content_hash: String,
    pub parser_profile: String,
    pub parsed_hash: String,
    pub redaction_profile: String,
    pub ingestion_fingerprint: String,
    pub scan_file_identity: Option<String>,
}

impl IndexedDocument {
    fn reusable_extraction(&self, path: &Path, content_hash: &str, fingerprint: &str) -> bool {
        self.content_hash == content_hash
            && self.ingestion_fingerprint == fingerprint
            // A service can upgrade in place without changing its URL. Its
            // response is the only authoritative parser-version identity, so
            // externally parsed documents must revalidate before this shortcut.
            && self.parser_profile == native_parser_profile(&detect_mime_type(path))
    }
}

/// Everything that can change extracted content is part of the cache identity.
/// Only this digest is persisted; configuration can contain private credentials.
#[allow(clippy::too_many_arguments)]
fn ingestion_fingerprint(
    privacy: &PrivacyConfig,
    ocr: Option<&crate::ocr::OcrConfig>,
    #[cfg(feature = "video")] video: Option<&crate::video::VideoConfig>,
    #[cfg(feature = "video")] speech: Option<&crate::app_settings::SpeechToTextConfig>,
    max_chars: Option<usize>,
    services: &crate::knowledge_services::KnowledgeServicesConfig,
) -> Result<String, CoreError> {
    let mut identity = serde_json::json!({
        "parser": NATIVE_PARSER_PROFILE,
        "redaction": privacy::redaction_fingerprint(privacy)?,
        "ocr": ocr,
        "ocrModelsReady": ocr.is_some_and(crate::ocr::check_ocr_models_exist),
        "chunkChars": max_chars,
        "structuredParser": services.parser_url,
        "documentProcessing": cfg!(feature = "document-processing"),
    });
    #[cfg(feature = "video")]
    {
        identity["video"] = serde_json::to_value(video)?;
        identity["speech"] = serde_json::to_value(speech)?;
    }
    #[cfg(not(feature = "video"))]
    {
        identity["video"] = serde_json::Value::Null;
    }
    Ok(blake3::hash(&serde_json::to_vec(&identity)?)
        .to_hex()
        .to_string())
}

fn mark_ingestion_fingerprint(parsed: &mut ParsedDocument, fingerprint: &str) {
    // Retry incomplete extraction even when the bytes have not changed. A
    // missing OCR model or temporary parser failure must not become cached success.
    if !parsed.chunks.is_empty()
        && parsed
            .metadata
            .get("parse_warnings")
            .is_none_or(String::is_empty)
    {
        parsed
            .metadata
            .insert("ingestion_fingerprint".into(), fingerprint.into());
    }
}

fn unreadable_input_fingerprint(path: &Path, ingestion_profile: &str) -> String {
    // Metadata can be inspected without rereading content that repeatedly
    // failed. Never include access time, which reading the file can change.
    let state = std::fs::metadata(path)
        .map(|metadata| {
            let identity = format!(
                "{}:{:?}:{:?}:{:?}",
                metadata.len(),
                metadata.modified().ok(),
                metadata.created().ok(),
                metadata.permissions()
            );
            #[cfg(unix)]
            let identity = {
                use std::os::unix::fs::MetadataExt;
                format!("{identity}:{}:{}", metadata.ctime(), metadata.ctime_nsec())
            };
            identity
        })
        .unwrap_or_else(|error| format!("{:?}", error.kind()));
    format!(
        "{ingestion_profile}:unreadable:{}",
        blake3::hash(state.as_bytes()).to_hex()
    )
}

fn parsed_hash(parsed: &ParsedDocument) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(parsed.title.as_bytes());
    hasher.update(
        parsed
            .metadata
            .get("redaction_profile")
            .map(String::as_str)
            .unwrap_or_default()
            .as_bytes(),
    );
    for chunk in &parsed.chunks {
        hasher.update(chunk.content.as_bytes());
        hasher.update(&[0]);
        hasher.update(
            serde_json::to_string(&chunk.locator)
                .unwrap_or_default()
                .as_bytes(),
        );
        hasher.update(chunk.extraction_method.as_bytes());
        hasher.update(
            chunk
                .heading_context
                .as_deref()
                .unwrap_or_default()
                .as_bytes(),
        );
    }
    for artifact in &parsed.visual_artifacts {
        hasher.update(artifact.to_chunk_content().as_bytes());
    }
    hasher.finalize().to_hex().to_string()
}

fn parsed_metadata_json(parsed: &ParsedDocument) -> Result<String, CoreError> {
    let mut metadata = parsed.metadata.clone();
    metadata.insert("parsed_hash".into(), parsed_hash(parsed));
    metadata
        .entry("parser_profile".into())
        .or_insert_with(|| native_parser_profile(&parsed.mime_type).into());
    Ok(serde_json::to_string(&metadata)?)
}

fn parser_profile(parsed: &ParsedDocument) -> &str {
    parsed
        .metadata
        .get("parser_profile")
        .map(String::as_str)
        .unwrap_or_else(|| native_parser_profile(&parsed.mime_type))
}

fn apply_privacy(
    parsed: &mut ParsedDocument,
    config: &PrivacyConfig,
    stored_fingerprint: &str,
) -> Result<(), CoreError> {
    privacy::validate_config(config)?;
    parsed.metadata.insert(
        "privacy_config_fingerprint".into(),
        stored_fingerprint.into(),
    );
    parsed.metadata.insert(
        "redaction_profile".into(),
        privacy::redaction_fingerprint(config)?,
    );
    parsed
        .metadata
        .insert("redaction_enabled".into(), config.enabled.to_string());
    if config.enabled {
        let redactor = privacy::ContentRedactor::new(&config.redact_patterns);
        parsed.title = redactor.redact(&parsed.title);
        parsed.metadata.retain(|key, value| {
            // Preserve operational identities/counts; everything else is source
            // display metadata, including frontmatter and parser warning text.
            if !matches!(
                key.as_str(),
                "privacy_config_fingerprint"
                    | "redaction_profile"
                    | "redaction_enabled"
                    | "parser_profile"
                    | "page_count"
                    | "searchable_pages"
                    | "uncovered_pages"
                    | "duration_secs"
                    | "thumbnail_path"
                    | "video_width"
                    | "video_height"
                    | "video_bitrate"
                    | "video_framerate"
                    | "video_codec"
                    | "visual_artifact_count"
                    | "visual_artifact_kinds"
                    | "ocr_source"
                    | "media_analysis"
            ) {
                if redactor.redact(key) != *key {
                    return false;
                }
                *value = redactor.redact(value);
            }
            true
        });
        for chunk in &mut parsed.chunks {
            let content = redactor.redact(&chunk.content);
            if content != chunk.content {
                // Original byte counts cannot trim an altered redacted prefix.
                chunk.overlap_start = 0;
                chunk.content = content;
            }
            if let Some(heading) = &mut chunk.heading_context {
                *heading = redactor.redact(heading);
            }
            privacy::redact_locator(&mut chunk.locator, &redactor);
        }
        crate::visual_document::redact_visual_artifacts(&mut parsed.visual_artifacts, |value| {
            redactor.redact(value)
        });
    }
    if parsed.mime_type == "text/markdown" {
        // Extract only from the redacted body. Frontmatter keys are always
        // lowercased, so legacy frontmatter cannot supply the version marker.
        parsed
            .metadata
            .insert("nexaInternalLinksVersion".into(), "1".into());
        parsed.metadata.insert(
            "nexa_internal_links".into(),
            serde_json::to_string(&markdown_links(&parsed.chunks))?,
        );
    }
    Ok(())
}

/// Relative Markdown destinations and Wiki links are navigation hints, not
/// evidence. Read each chunk body once without re-reading the original file.
fn markdown_links(chunks: &[ParsedChunk]) -> Vec<String> {
    static LINKS: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(
            r#"(?x)
            (?P<ticks>\x60+)
            | \[\[(?P<wiki>[^\[\]\r\n]+)\]\]
            | \[[^\[\]\r\n]*\]\(\s*
              (?:<(?P<angle>[^>\r\n]+)>|(?P<inline>(?:[^\s()<>]|\([^()\r\n]*\))+))
              (?:\s+["'][^"'\r\n]*["'])?\s*\)"#,
        )
        .expect("Markdown navigation links")
    });
    let mut fence = None;
    let mut ticks = 0;
    let mut links = Vec::new();
    let mut seen = HashSet::new();
    for chunk in chunks {
        let body = chunk.content.get(chunk.overlap_start..).unwrap_or_default();
        for line in body.lines() {
            let text = line.trim_start_matches([' ', '\t', '>']);
            let marker = text.as_bytes().first().copied().unwrap_or_default();
            let width = text.bytes().take_while(|&b| b == marker).count();
            if let Some((open, len)) = fence {
                if open == marker && width >= len && text[width..].trim().is_empty() {
                    fence = None;
                }
                continue;
            }
            if matches!(marker, b'\x60' | b'~') && width >= 3 {
                fence = Some((marker, width));
                ticks = 0;
                continue;
            }
            if line.starts_with("    ") || line.starts_with('\t') {
                continue;
            }
            for captures in LINKS.captures_iter(line) {
                let start = captures.get(0).expect("whole match").start();
                if line[..start].ends_with('\\') {
                    continue;
                }
                if let Some(code) = captures.name("ticks") {
                    if ticks == 0 {
                        ticks = code.len();
                    } else if code.len() == ticks {
                        ticks = 0;
                    }
                    continue;
                }
                if ticks != 0 || line[..start].ends_with('!') {
                    continue;
                }
                let destination = captures
                    .name("wiki")
                    .or_else(|| captures.name("angle"))
                    .or_else(|| captures.name("inline"))
                    .expect("link destination");
                let value = destination
                    .as_str()
                    .split(['#', '?', '|'])
                    .next()
                    .unwrap_or_default()
                    .trim();
                if value.is_empty()
                    || value.starts_with(['/', '\\', '~'])
                    || value.contains([':', '[', ']'])
                    || value.chars().any(char::is_control)
                {
                    continue;
                }
                let target = value.replace('\\', "/");
                if detect_mime_type(Path::new(&target)).starts_with("image/") {
                    continue;
                }
                if seen.insert(target.clone()) {
                    links.push(target);
                }
            }
        }
    }
    links
}

fn validate_privacy_at_commit(
    conn: &rusqlite::Connection,
    parsed: &ParsedDocument,
) -> Result<(), CoreError> {
    if let Some(expected) = parsed.metadata.get("privacy_config_fingerprint") {
        if *expected != privacy::config_fingerprint(&privacy::load_config_on(conn)?)? {
            return Err(CoreError::Conflict(
                "Privacy settings changed while scanning; retry with the current rules".into(),
            ));
        }
    }
    Ok(())
}

fn revoke_changed_redaction_history(
    conn: &rusqlite::Connection,
    doc_id: &str,
    parsed: &ParsedDocument,
) -> Result<(), CoreError> {
    if parsed
        .metadata
        .get("redaction_enabled")
        .is_some_and(|value| value == "true")
    {
        if let Some(profile) = parsed.metadata.get("redaction_profile") {
            // Also cover explicit scan_source_with_privacy overrides, which need
            // not change the globally saved configuration.
            conn.execute("DELETE FROM evidence_snapshots WHERE document_id=?1 AND COALESCE(json_extract(document_metadata,'$.redaction_profile'),'')!=?2", params![doc_id, profile])?;
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// File size limits
// ---------------------------------------------------------------------------

const MAX_FILE_SIZE: u64 = 100 * 1024 * 1024; // 100 MB (text/docs)
const MAX_VIDEO_FILE_SIZE: u64 = 2 * 1024 * 1024 * 1024; // 2 GB
const MAX_AUDIO_FILE_SIZE: u64 = 500 * 1024 * 1024; // 500 MB
const CODE_SOURCE_EXTENSIONS: &[&str] = &[
    "astro", "bash", "bat", "c", "cc", "cjs", "clj", "cljs", "cmd", "cpp", "cs", "css", "cxx",
    "dart", "erl", "ex", "exs", "fish", "fs", "fsx", "go", "gql", "graphql", "h", "hpp", "hrl",
    "hxx", "java", "js", "jsx", "kt", "kts", "less", "lua", "mjs", "ml", "mli", "nim", "php",
    "proto", "ps1", "py", "r", "rb", "rs", "sass", "scala", "scss", "sh", "sol", "sql", "svelte",
    "swift", "ts", "tsx", "vue", "zig", "zsh",
];
const CODE_SOURCE_FILENAMES: &[&str] = &[
    "build.gradle",
    "cmakelists.txt",
    "dockerfile",
    "gemfile",
    "justfile",
    "makefile",
    "podfile",
    "rakefile",
    "settings.gradle",
];
const GENERATED_BINARY_EXTENSIONS: &[&str] = &[
    "class", "dll", "dylib", "exe", "o", "obj", "pdb", "pyc", "pyo", "so", "wasm",
];

/// Configurable file-size limits for ingestion.
#[derive(Debug, Clone, Copy)]
pub struct FileSizeLimits {
    pub max_text: u64,
    pub max_video: u64,
    pub max_audio: u64,
}

impl Default for FileSizeLimits {
    fn default() -> Self {
        Self {
            max_text: MAX_FILE_SIZE,
            max_video: MAX_VIDEO_FILE_SIZE,
            max_audio: MAX_AUDIO_FILE_SIZE,
        }
    }
}

/// Returns the appropriate file-size limit based on file extension.
fn max_file_size_for_path(path: &Path, limits: &FileSizeLimits) -> u64 {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .as_deref()
    {
        Some("mp4" | "mkv" | "webm" | "avi" | "mov" | "flv" | "mpeg" | "mpg" | "wmv" | "m4v") => {
            limits.max_video
        }
        Some("mp3" | "wav" | "flac" | "aac" | "ogg" | "wma" | "m4a" | "opus") => limits.max_audio,
        _ => limits.max_text,
    }
}

fn is_code_source_file(path: &Path) -> bool {
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .map(|name| name.to_ascii_lowercase());
    if let Some(file_name) = file_name.as_deref() {
        if CODE_SOURCE_FILENAMES.contains(&file_name) {
            return true;
        }
    }

    path.extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| CODE_SOURCE_EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}

fn is_unhandled_binary_file(path: &Path) -> bool {
    // Office owner/lock files keep the real document's extension but contain
    // lock metadata, never an OOXML package. Watcher and full scans share this
    // check, including cleanup of errors produced by older versions.
    if path
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| {
            name.starts_with("~$") || (name.starts_with(".~lock.") && name.ends_with('#'))
        })
    {
        return true;
    }
    let mime = detect_mime_type(path);
    if mime != "application/octet-stream" && !mime.starts_with("text/") {
        return false;
    }

    let generated_artifact = path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(|ext| GENERATED_BINARY_EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str()))
        .unwrap_or(false);
    generated_artifact || file_appears_binary(path).unwrap_or(false)
}

// ---------------------------------------------------------------------------
// Public types
// ---------------------------------------------------------------------------

/// Summary of an ingestion run for a single source.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IngestResult {
    pub source_id: String,
    pub files_scanned: usize,
    pub files_added: usize,
    pub files_updated: usize,
    pub files_skipped: usize,
    pub files_failed: usize,
    pub files_purged: usize,
    pub errors: Vec<String>,
}

/// Result of ingesting a single file (for incremental watcher events).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IngestFileResult {
    /// File was new and inserted.
    Added,
    /// File content changed and was updated.
    Updated,
    /// File content unchanged — skipped.
    Unchanged,
}

// ---------------------------------------------------------------------------
// Public API
// ---------------------------------------------------------------------------

/// Scan a source directory and ingest all matching files.
///
/// Walks the source's `root_path` recursively, applies include/exclude globs,
/// and for each matching file: parses it, checks for changes via content hash,
/// and inserts or updates the document and its chunks in the database.
pub fn scan_source(db: &Database, source_id: &str) -> Result<IngestResult, CoreError> {
    scan_source_inner(db, source_id, None, None)
}

/// Scan a source directory with an optional [`PrivacyConfig`].
///
/// When `privacy` is `Some`, its `exclude_patterns` are merged with the
/// source's own exclude globs and content redaction is applied to every
/// chunk before storage. When `None`, the stored config is loaded from the
/// database (falling back to defaults).
pub fn scan_source_with_privacy(
    db: &Database,
    source_id: &str,
    privacy: Option<&PrivacyConfig>,
) -> Result<IngestResult, CoreError> {
    scan_source_inner(db, source_id, privacy, None)
}

/// Scan a source directory with progress reporting.
///
/// Same as [`scan_source`] but calls `on_progress` at regular intervals
/// during the file-walk loop (approximately every 10 files).
pub fn scan_source_with_progress(
    db: &Database,
    source_id: &str,
    on_progress: impl Fn(ScanProgress),
) -> Result<IngestResult, CoreError> {
    scan_source_inner(db, source_id, None, Some(&on_progress))
}

/// Internal scan implementation shared by all public scan functions.
fn scan_source_inner(
    db: &Database,
    source_id: &str,
    privacy: Option<&PrivacyConfig>,
    on_progress: Option<&dyn Fn(ScanProgress)>,
) -> Result<IngestResult, CoreError> {
    let source = db.get_source(source_id)?;
    let services = db.knowledge_services_config()?;

    // Load file size limits from app config.
    let app_cfg = db.load_speech_app_config().unwrap_or_default();
    let file_limits = FileSizeLimits {
        max_text: app_cfg.max_text_file_size,
        max_video: app_cfg.max_video_file_size,
        max_audio: app_cfg.max_audio_file_size,
    };

    // Resolve privacy config: explicit > stored > default.
    let stored_config = db.load_privacy_config()?;
    let stored_fingerprint = privacy::config_fingerprint(&stored_config)?;
    let privacy_cfg = privacy.unwrap_or(&stored_config);
    privacy::validate_config(privacy_cfg)?;
    if privacy_cfg.enabled {
        let conn = db.conn();
        if stored_fingerprint != privacy::config_fingerprint(&privacy::load_config_on(&conn)?)? {
            return Err(CoreError::Conflict(
                "Privacy settings changed before scanning; retry with the current rules".into(),
            ));
        }
        conn.execute("DELETE FROM evidence_snapshots WHERE source_id=?1 AND COALESCE(json_extract(document_metadata,'$.redaction_profile'),'')!=?2", params![source_id, privacy::redaction_fingerprint(privacy_cfg)?])?;
    }

    // Load video config from DB so user settings are used during parsing.
    #[cfg(feature = "video")]
    let video_config = db.load_video_config().ok();
    let ocr_config = db.load_ocr_config().ok();
    #[cfg(feature = "video")]
    let speech_config = app_cfg.speech_to_text.clone();

    let root = Path::new(&source.root_path);
    if !root.exists() {
        return Err(CoreError::InvalidInput(format!(
            "Source root path does not exist: {}",
            source.root_path
        )));
    }

    // Merge source excludes with privacy excludes.
    let mut all_excludes = source.exclude_globs.clone();
    all_excludes.extend(privacy_cfg.exclude_patterns.iter().cloned());

    let include_set = build_glob_set(&source.include_globs)?;
    let exclude_set = build_glob_set(&all_excludes)?;
    let has_includes = !source.include_globs.is_empty();

    let mut result = IngestResult {
        source_id: source_id.to_string(),
        files_scanned: 0,
        files_added: 0,
        files_updated: 0,
        files_skipped: 0,
        files_failed: 0,
        files_purged: 0,
        errors: Vec::new(),
    };

    // Derive max chunk size from the configured embedding model.
    // Known API serving capacities split input before embedding, preserving
    // all content rather than letting a smaller model truncate each chunk.
    let max_chunk_chars = db
        .get_embedder_config()
        .ok()
        .and_then(|cfg| cfg.max_chunk_chars());

    let ingestion_profile = ingestion_fingerprint(
        privacy_cfg,
        ocr_config.as_ref(),
        #[cfg(feature = "video")]
        video_config.as_ref(),
        #[cfg(feature = "video")]
        Some(&speech_config),
        max_chunk_chars,
        &services,
    )?;

    // Collect all files recursively, sorted for deterministic order.
    let subtree_patterns = all_excludes
        .iter()
        .filter(|glob| glob.ends_with("/**"))
        .cloned()
        .collect::<Vec<_>>();
    let files = walk_directory(root, &build_glob_set(&subtree_patterns)?)?;
    let total_files = files.len();

    // Emit initial progress.
    if let Some(cb) = &on_progress {
        cb(ScanProgress {
            source_id: source_id.to_string(),
            phase: "scanning".to_string(),
            current: 0,
            total: total_files,
            current_file: None,
            embedding: None,
        });
    }

    // Pre-fetch all existing document paths and hashes for this source
    // to avoid N individual database lookups during scanning.
    let existing_docs = db.get_document_paths_for_source(source_id)?;

    // A source scan owns one diagnostics snapshot. Healthy files need no
    // database round trips for backoff or no-op DELETE statements.
    let scan_failures: HashMap<String, Option<String>> = {
        let conn = db.conn();
        let mut stmt = conn.prepare_cached(
            "SELECT path, CASE WHEN error_count>=3 AND
                coalesce(julianday(last_failed_at)>=julianday('now','-1 day'),1)
                THEN input_fingerprint END FROM scan_errors WHERE source_id=?1",
        )?;
        let rows = stmt.query_map([source_id], |row| Ok((row.get(0)?, row.get(1)?)))?;
        rows.collect::<Result<_, _>>()?
    };
    // Commit parsed content throughout the scan so a large tree does not stay resident.
    let mut new_docs: Vec<ParsedDocument> = Vec::new();
    let mut update_docs: Vec<(String, ParsedDocument)> = Vec::new(); // (doc_id, parsed)

    let mut file_identities = Vec::new();
    let mut checked_paths = HashSet::new();
    let mut pending_bytes = 0usize;

    // Progress throttle: emit every 10 files.
    let progress_interval: usize = 10;
    let mut files_processed: usize = 0;

    for file_path in &files {
        // Compute relative path for glob matching, normalised to forward slashes.
        let rel_str = file_path
            .strip_prefix(root)
            .unwrap_or(file_path)
            .to_string_lossy()
            .replace('\\', "/");

        // Include filter: if globs are specified, file must match at least one.
        if has_includes && !include_set.is_match(&rel_str) {
            files_processed += 1;
            continue;
        }

        // Exclude filter: skip files matching any exclude pattern.
        if exclude_set.is_match(&rel_str) {
            files_processed += 1;
            continue;
        }

        if is_code_source_file(file_path) {
            debug!(
                "Skipping source code file for knowledge embedding: {}",
                file_path.display()
            );
            result.files_skipped += 1;
            files_processed += 1;
            continue;
        }

        let file_path_str = file_path.to_string_lossy();
        let failure = scan_failures.get(file_path_str.as_ref());
        let blocked_input = failure.and_then(Option::as_deref);
        if blocked_input.is_some_and(|fingerprint| {
            fingerprint == unreadable_input_fingerprint(file_path, &ingestion_profile)
        }) {
            result.files_skipped += 1;
            files_processed += 1;
            continue;
        }
        let clear_failure = || {
            if failure.is_some() {
                let _ = db.clear_scan_error(source_id, &file_path_str);
            }
        };

        result.files_scanned += 1;
        files_processed += 1;

        // Emit progress at regular intervals.
        if let Some(cb) = &on_progress {
            if files_processed.is_multiple_of(progress_interval) || files_processed == total_files {
                cb(ScanProgress {
                    source_id: source_id.to_string(),
                    phase: "scanning".to_string(),
                    current: files_processed,
                    total: total_files,
                    current_file: Some(rel_str.clone()),
                    embedding: None,
                });
            }
        }

        // Skip files exceeding the size limit to avoid excessive memory usage.
        match std::fs::metadata(file_path) {
            Ok(meta) if meta.len() > max_file_size_for_path(file_path, &file_limits) => {
                warn!(
                    "Skipping large file ({}MB): {}",
                    meta.len() / 1024 / 1024,
                    file_path.display()
                );
                result.files_skipped += 1;
                continue;
            }
            _ => {} // proceed normally (missing metadata is handled by parse_file)
        }

        let identity = file_identity(file_path);
        if let Some(existing) = existing_docs.get(&document_lookup_key(&file_path_str)) {
            if failure.is_none()
                && identity.as_deref().is_some_and(|token| {
                    existing
                        .scan_file_identity
                        .as_deref()
                        .and_then(|saved| saved.strip_prefix(&existing.content_hash))
                        == Some(token)
                })
                && existing.reusable_extraction(
                    file_path,
                    &existing.content_hash,
                    &ingestion_profile,
                )
            {
                checked_paths.insert(file_path.as_path());
                result.files_skipped += 1;
                continue;
            }
        }

        if is_unhandled_binary_file(file_path) {
            debug!(
                "Skipping unsupported binary file for knowledge embedding: {}",
                file_path.display()
            );
            clear_failure();
            result.files_skipped += 1;
            result.files_scanned -= 1;
            continue;
        }

        // A repaired file, parser upgrade or changed OCR configuration must
        // bypass the old failure's backoff immediately.
        let input = ScanInput::read(file_path);
        let attempt_fingerprint = input
            .as_ref()
            .ok()
            .map(|input| format!("{ingestion_profile}:{}", input.hash))
            .unwrap_or_else(|| unreadable_input_fingerprint(file_path, &ingestion_profile));
        // Skip files that have repeatedly failed for these exact inputs.
        if blocked_input == Some(attempt_fingerprint.as_str()) {
            debug!(
                "Skipping file with repeated failures: {}",
                file_path.display()
            );
            result.files_skipped += 1;
            continue;
        }

        let media_progress = |progress: f32| {
            if let Some(cb) = &on_progress {
                cb(ScanProgress {
                    source_id: source_id.to_string(),
                    phase: "analyzing_media".to_string(),
                    current: progress.clamp(0.0, 100.0).round() as usize,
                    total: 100,
                    current_file: Some(rel_str.clone()),
                    embedding: None,
                });
            }
        };
        let input_hash = input.as_ref().ok().map(|input| input.hash.clone());
        let classified = classify_file(
            file_path,
            &existing_docs,
            privacy_cfg,
            &stored_fingerprint,
            ocr_config.as_ref(),
            #[cfg(feature = "video")]
            video_config.as_ref(),
            #[cfg(feature = "video")]
            Some(&speech_config),
            Some(&media_progress),
            max_chunk_chars,
            &services,
            &ingestion_profile,
            input,
        );
        if classified.is_ok() {
            checked_paths.insert(file_path.as_path());
            if let (Some(token), Some(hash)) = (identity, input_hash) {
                if file_identity(file_path).as_deref() == Some(&token) {
                    file_identities.push(ScanFileIdentity {
                        path: file_path_str.to_string(),
                        hash,
                        identity: token,
                    });
                }
            }
        }
        match classified {
            Ok(FileClassification::New(parsed)) => {
                // File succeeded — clear any previous error record.
                clear_failure();
                pending_bytes = pending_bytes.saturating_add(scan_document_bytes(&parsed));
                new_docs.push(parsed);
            }
            Ok(FileClassification::Changed(doc_id, parsed)) => {
                // File succeeded — clear any previous error record.
                clear_failure();
                pending_bytes = pending_bytes.saturating_add(scan_document_bytes(&parsed));
                update_docs.push((doc_id, parsed));
            }
            Ok(FileClassification::Unchanged) => {
                clear_failure();
                result.files_skipped += 1;
            }
            Err(e) => {
                let msg = format!("{}: {}", file_path.display(), e);
                warn!("Failed to ingest file: {}", msg);
                // Persist the scan error for tracking and backoff.
                let _ = db.upsert_scan_error(source_id, &file_path_str, &msg, &attempt_fingerprint);
                result.errors.push(msg);
                result.files_failed += 1;
            }
        }
        if new_docs.len() + update_docs.len() >= 64
            || file_identities.len() >= 128
            || pending_bytes >= 8 * 1024 * 1024
        {
            flush_scan_documents(
                db,
                &source,
                &mut new_docs,
                &mut update_docs,
                &mut file_identities,
                &mut result,
            )?;
            pending_bytes = 0;
        }
    }
    flush_scan_documents(
        db,
        &source,
        &mut new_docs,
        &mut update_docs,
        &mut file_identities,
        &mut result,
    )?;

    // Never interpret an unmounted or unreadable source as wholesale removal.
    ensure_source_scope(&db.conn(), &source)?;
    fs::read_dir(root)?;
    // Exclusion changes also apply to files already removed from the live index.
    let scope_paths = db.knowledge_scope_paths(source_id)?;
    for doc_path in &scope_paths {
        let existing_path = Path::new(doc_path);
        // Reuse the scope check for files successfully classified in this
        // scan. Check existence again in case one was removed during parsing.
        let exists = existing_path.try_exists()?;
        if exists && checked_paths.contains(existing_path) {
            continue;
        }
        let relative = relative_source_path(root, existing_path);
        if exists && relative.is_none() {
            // A transient access error is not evidence of a scope change.
            fs::canonicalize(root)?;
            fs::canonicalize(existing_path)?;
        }
        let excluded = relative.as_ref().is_none_or(|relative| {
            (has_includes && !include_set.is_match(relative)) || exclude_set.is_match(relative)
        });
        if excluded || is_code_source_file(existing_path) || is_unhandled_binary_file(existing_path)
        {
            info!(
                "Purging unsupported document from knowledge source: {}",
                doc_path
            );
            match db.forget_scanned_document(&source, doc_path) {
                Ok(true) => result.files_purged += 1,
                Ok(false) => {
                    debug!("Unsupported document already removed: {}", doc_path);
                }
                Err(e) => {
                    let msg = format!("Failed to purge unsupported document {}: {}", doc_path, e);
                    warn!("{}", msg);
                    result.errors.push(msg);
                }
            }
        } else if !exists {
            if !root.is_dir() {
                return Err(CoreError::InvalidInput(
                    "Source became unavailable during scan".into(),
                ));
            }
            info!(
                "Purging stale document (file removed from disk): {}",
                doc_path
            );
            match db.delete_document_with_scan_privacy(
                &source,
                doc_path,
                privacy_cfg,
                &stored_fingerprint,
            ) {
                Ok(true) => result.files_purged += 1,
                Ok(false) => {
                    debug!("Stale document already removed: {}", doc_path);
                }
                Err(e) => {
                    let msg = format!("Failed to purge stale document {}: {}", doc_path, e);
                    warn!("{}", msg);
                    result.errors.push(msg);
                }
            }
        }
    }

    // Retire stale diagnostics for temporary/deleted/excluded files even when
    // they were never successfully indexed (and hence have no document row).
    for error in db.get_scan_errors(source_id)? {
        let path = Path::new(&error.path);
        let excluded = relative_source_path(root, path).is_none_or(|relative| {
            (has_includes && !include_set.is_match(&relative)) || exclude_set.is_match(&relative)
        });
        if !path.exists() || excluded || is_code_source_file(path) || is_unhandled_binary_file(path)
        {
            db.clear_scan_error(source_id, &error.path)?;
        }
    }

    // Emit progress for purge phase.
    if result.files_purged > 0 {
        if let Some(cb) = &on_progress {
            cb(ScanProgress {
                source_id: source_id.to_string(),
                phase: "purging".to_string(),
                current: result.files_purged,
                total: result.files_purged,
                current_file: None,
                embedding: None,
            });
        }
    }

    // Emit final progress.
    if let Some(cb) = &on_progress {
        cb(ScanProgress {
            source_id: source_id.to_string(),
            phase: "scanning".to_string(),
            current: total_files,
            total: total_files,
            current_file: None,
            embedding: None,
        });
    }

    info!(
        "Scan complete for source {}: scanned={}, added={}, updated={}, skipped={}, failed={}, purged={}",
        source_id,
        result.files_scanned,
        result.files_added,
        result.files_updated,
        result.files_skipped,
        result.files_failed,
        result.files_purged
    );

    db.record_source_scan(&source, &result)?;
    Ok(result)
}

/// Estimate the working set without allocating or serializing the document.
fn scan_document_bytes(doc: &ParsedDocument) -> usize {
    let content_bytes = doc
        .chunks
        .iter()
        .map(|chunk| chunk.content.len())
        .sum::<usize>();
    content_bytes.max(usize::try_from(doc.file_size).unwrap_or(usize::MAX))
}

fn flush_scan_documents(
    db: &Database,
    source: &Source,
    new_docs: &mut Vec<ParsedDocument>,
    updates: &mut Vec<(String, ParsedDocument)>,
    file_identities: &mut Vec<ScanFileIdentity>,
    result: &mut IngestResult,
) -> Result<(), CoreError> {
    if new_docs.is_empty() && updates.is_empty() && file_identities.is_empty() {
        return Ok(());
    }
    let source_id = &source.id;
    let mut conn = db.conn();
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    ensure_source_scope(&tx, source)?;
    for parsed in new_docs.drain(..) {
        match commit_new_document(&tx, source_id, &parsed)?.1 {
            DocumentCommit::Inserted => result.files_added += 1,
            DocumentCommit::Updated => result.files_updated += 1,
            DocumentCommit::Unchanged => result.files_skipped += 1,
        }
    }
    for (doc_id, parsed) in updates.drain(..) {
        replace_document_revision(&tx, &doc_id, &parsed)?;
        result.files_updated += 1;
    }
    if !file_identities.is_empty() {
        let records = serde_json::to_string(file_identities)?;
        tx.execute(
            "WITH revisions AS MATERIALIZED (
                SELECT d.rowid AS id, d.content_hash || (j.value->>'identity') AS signature
                FROM json_each(?1) AS j CROSS JOIN documents AS d
                WHERE d.source_id=?2 AND d.path=j.value->>'path'
                  AND d.content_hash=j.value->>'hash'
             )
             UPDATE documents AS d SET scan_file_identity = rev.signature
             FROM revisions AS rev WHERE d.rowid=rev.id",
            params![records, source_id],
        )?;
        file_identities.clear();
    }
    tx.commit()?;
    Ok(())
}

/// Generate embeddings for all un-embedded chunks belonging to a source.
///
/// Reads the persisted [`EmbedderConfig`] to decide which embedder to use:
/// - `"tfidf"` — loads/builds TF-IDF from the corpus (original behaviour).
/// - `"local"` or `"api"` — delegates to [`create_embedder`].
pub fn embed_source(db: &Database, source_id: &str) -> Result<EmbedResult, CoreError> {
    crate::embedding_job::embed_source(db, source_id)
}

/// Generate embeddings with progress reporting.
///
/// Same as [`embed_source`] but calls `on_progress` after each batch of
/// chunks is embedded.
pub fn embed_source_with_progress(
    db: &Database,
    source_id: &str,
    on_progress: impl Fn(ScanProgress),
) -> Result<EmbedResult, CoreError> {
    crate::embedding_job::embed_source_with_progress(db, source_id, on_progress)
}

/// Delete all embeddings and rebuild them using the configured provider.
pub fn rebuild_embeddings(db: &Database) -> Result<EmbedResult, CoreError> {
    crate::embedding_job::rebuild_embeddings(db)
}

/// Rebuild all embeddings with progress reporting.
pub fn rebuild_embeddings_with_progress(
    db: &Database,
    on_progress: impl Fn(ScanProgress),
) -> Result<EmbedResult, CoreError> {
    crate::embedding_job::rebuild_embeddings_with_progress(db, on_progress)
}

/// Insert multiple parsed documents in a single transaction for bulk operations.
///
/// Much faster than calling `insert_document` per file, as SQLite transactions
/// are expensive per-call. Returns the number of documents inserted.
pub fn batch_insert_documents(
    db: &Database,
    source_id: &str,
    parsed_docs: &[ParsedDocument],
) -> Result<usize, CoreError> {
    let counts = commit_new_documents(db, source_id, parsed_docs)?;
    Ok(counts.inserted + counts.updated)
}

#[derive(Default)]
struct DocumentCommitCounts {
    inserted: usize,
    updated: usize,
    unchanged: usize,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DocumentCommit {
    Inserted,
    Updated,
    Unchanged,
}

fn commit_new_documents(
    db: &Database,
    source_id: &str,
    parsed_docs: &[ParsedDocument],
) -> Result<DocumentCommitCounts, CoreError> {
    let mut conn = db.conn();
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let mut counts = DocumentCommitCounts::default();
    for parsed in parsed_docs {
        let (_, outcome) = commit_new_document(&tx, source_id, parsed)?;
        match outcome {
            DocumentCommit::Inserted => counts.inserted += 1,
            DocumentCommit::Updated => counts.updated += 1,
            DocumentCommit::Unchanged => counts.unchanged += 1,
        }
    }
    tx.commit()?;
    Ok(counts)
}

/// Update multiple existing documents in a single transaction for bulk operations.
///
/// Each entry is `(doc_id, parsed_document)`. Old chunks are deleted first
/// and new chunks are inserted, all within a single transaction.
pub fn batch_update_documents(
    db: &Database,
    updates: &[(String, ParsedDocument)],
) -> Result<usize, CoreError> {
    let mut conn = db.conn();
    let tx = conn.transaction()?;
    let mut count = 0usize;
    for (doc_id, parsed) in updates {
        replace_document_revision(&tx, doc_id, parsed)?;
        count += 1;
    }
    tx.commit()?;
    Ok(count)
}

// ---------------------------------------------------------------------------
// Database methods for document CRUD
// ---------------------------------------------------------------------------

impl Database {
    /// Look up a document by its file path.
    ///
    /// Returns `(id, content_hash)` if a matching row exists, `None` otherwise.
    pub fn get_document_by_path(
        &self,
        file_path: &str,
    ) -> Result<Option<(String, String)>, CoreError> {
        let conn = self.conn();
        let mut stmt = conn.prepare("SELECT id, content_hash FROM documents WHERE path = ?1")?;
        let result = stmt.query_row(params![file_path], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        });
        match result {
            Ok(pair) => Ok(Some(pair)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(CoreError::Database(e)),
        }
    }

    /// Pre-fetch all document paths and content hashes for a given source.
    ///
    /// Returns a `HashMap` from file path to `(document_id, content_hash)`,
    /// enabling O(1) lookups instead of N individual database queries.
    pub fn get_document_paths_for_source(
        &self,
        source_id: &str,
    ) -> Result<HashMap<String, IndexedDocument>, CoreError> {
        let source = self.get_source(source_id)?;
        let conn = self.conn();
        let mut stmt =
            conn.prepare("SELECT id, path, content_hash, COALESCE(json_extract(metadata,'$.parser_profile'),''), COALESCE(json_extract(metadata,'$.parsed_hash'),''), COALESCE(json_extract(metadata,'$.redaction_profile'),''), COALESCE(json_extract(metadata,'$.ingestion_fingerprint'),''),scan_file_identity FROM documents WHERE source_id = ?1")?;
        let rows = stmt.query_map(params![source_id], |row| {
            Ok((
                row.get::<_, String>(1)?,
                row.get::<_, String>(0)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, String>(6)?,
                row.get::<_, Option<String>>(7)?,
            ))
        })?;
        let records = rows.collect::<Result<Vec<_>, _>>()?;
        drop(stmt);
        drop(conn);
        let mut map = HashMap::new();
        for (
            path,
            id,
            content_hash,
            parser_profile,
            parsed_hash,
            redaction_profile,
            ingestion_fingerprint,
            scan_file_identity,
        ) in records
        {
            let key = relative_source_path(Path::new(&source.root_path), Path::new(&path))
                .map(|relative| {
                    Path::new(&source.root_path)
                        .join(relative)
                        .to_string_lossy()
                        .to_string()
                })
                .unwrap_or(path);
            map.entry(document_lookup_key(&key))
                .or_insert(IndexedDocument {
                    id,
                    content_hash,
                    parser_profile,
                    parsed_hash,
                    redaction_profile,
                    ingestion_fingerprint,
                    scan_file_identity,
                });
        }
        Ok(map)
    }

    fn knowledge_scope_paths(&self, source_id: &str) -> Result<Vec<String>, CoreError> {
        let conn = self.conn();
        let mut statement=conn.prepare("SELECT path FROM documents WHERE source_id=?1 UNION SELECT document_path FROM evidence_snapshots WHERE source_id=?1 UNION SELECT path FROM research_documents WHERE source_id=?1")?;
        let rows = statement
            .query_map([source_id], |row| row.get(0))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn get_document_in_source(
        &self,
        source_id: &str,
        path: &str,
    ) -> Result<Option<IndexedDocument>, CoreError> {
        use rusqlite::OptionalExtension;
        let read = |row: &rusqlite::Row<'_>| {
            Ok(IndexedDocument {
                id: row.get(0)?,
                content_hash: row.get(1)?,
                parser_profile: row.get(2)?,
                parsed_hash: row.get(3)?,
                redaction_profile: row.get(4)?,
                ingestion_fingerprint: row.get(5)?,
                scan_file_identity: row.get(6)?,
            })
        };
        let exact = self.conn().query_row("SELECT id,content_hash,COALESCE(json_extract(metadata,'$.parser_profile'),''),COALESCE(json_extract(metadata,'$.parsed_hash'),''),COALESCE(json_extract(metadata,'$.redaction_profile'),''), COALESCE(json_extract(metadata,'$.ingestion_fingerprint'),''),scan_file_identity FROM documents WHERE source_id=?1 AND path=?2", params![source_id, path], read).optional()?;
        if exact.is_some() {
            return Ok(exact);
        }
        let aliases = serde_json::to_string(&source_document_path_aliases(
            &self.conn(),
            source_id,
            path,
        )?)?;
        Ok(self.conn().query_row("SELECT id,content_hash,COALESCE(json_extract(metadata,'$.parser_profile'),''),COALESCE(json_extract(metadata,'$.parsed_hash'),''),COALESCE(json_extract(metadata,'$.redaction_profile'),''), COALESCE(json_extract(metadata,'$.ingestion_fingerprint'),''),scan_file_identity FROM documents WHERE source_id=?1 AND path IN (SELECT value FROM json_each(?2)) ORDER BY indexed_at DESC LIMIT 1", params![source_id, aliases], read).optional()?)
    }

    pub fn delete_document_in_source(
        &self,
        source_id: &str,
        path: &str,
    ) -> Result<bool, CoreError> {
        let config = self.load_privacy_config()?;
        let fingerprint = privacy::config_fingerprint(&config)?;
        self.delete_document_with_scan_privacy(
            &self.get_source(source_id)?,
            path,
            &config,
            &fingerprint,
        )
    }

    fn delete_document_with_scan_privacy(
        &self,
        source: &Source,
        path: &str,
        config: &PrivacyConfig,
        stored_fingerprint: &str,
    ) -> Result<bool, CoreError> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        ensure_source_scope(&tx, source)?;
        let source_id = &source.id;
        if stored_fingerprint != privacy::config_fingerprint(&privacy::load_config_on(&tx)?)? {
            return Err(CoreError::Conflict(
                "Privacy settings changed before removal; retry the source scan".into(),
            ));
        }
        let aliases = source_document_path_aliases(&tx, source_id, path)?;
        let document_ids =
            serde_json::to_string(&document_ids_for_aliases(&tx, source_id, &aliases)?)?;
        let changed = tx.execute(
            "DELETE FROM documents WHERE source_id=?1 AND id IN (SELECT value FROM json_each(?2))",
            params![source_id, document_ids],
        )? > 0;
        if config.enabled {
            // Deletion archives old chunks; revoke mismatched copies within the
            // same transaction, before any reader can observe them.
            tx.execute("DELETE FROM evidence_snapshots WHERE source_id=?1 AND document_id IN (SELECT value FROM json_each(?2)) AND COALESCE(json_extract(document_metadata,'$.redaction_profile'),'')!=?3", params![source_id,document_ids,privacy::redaction_fingerprint(config)?])?;
        }
        tx.commit()?;
        Ok(changed)
    }

    pub fn forget_document_in_source(
        &self,
        source_id: &str,
        path: &str,
    ) -> Result<bool, CoreError> {
        self.forget_scanned_document(&self.get_source(source_id)?, path)
    }

    fn forget_scanned_document(&self, source: &Source, path: &str) -> Result<bool, CoreError> {
        let mut conn = self.conn();
        let transaction = conn.transaction()?;
        ensure_source_scope(&transaction, source)?;
        let source_id = &source.id;
        // Resolve identity before deleting: revisions may retain a different
        // path spelling, and deleted files may only have archive/research rows.
        let aliases = source_document_path_aliases(&transaction, source_id, path)?;
        let document_ids = serde_json::to_string(&document_ids_for_aliases(
            &transaction,
            source_id,
            &aliases,
        )?)?;
        let changed = transaction.execute(
            "DELETE FROM documents WHERE source_id=?1 AND id IN (SELECT value FROM json_each(?2))",
            params![source_id, document_ids],
        )? > 0;
        let archived = transaction.execute(
            "DELETE FROM evidence_snapshots WHERE source_id=?1 AND document_id IN (SELECT value FROM json_each(?2))",
            params![source_id, document_ids],
        )?;
        let research = transaction.execute(
            "DELETE FROM research_documents WHERE source_id=?1 AND document_id IN (SELECT value FROM json_each(?2))",
            params![source_id, document_ids],
        )?;
        transaction.commit()?;
        Ok(changed || archived > 0 || research > 0)
    }

    /// Insert a new document and all its chunks within a single transaction.
    ///
    /// Returns the generated document ID.
    pub fn insert_document(
        &self,
        source_id: &str,
        parsed: &ParsedDocument,
    ) -> Result<String, CoreError> {
        let mut conn = self.conn();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let (doc_id, _) = commit_new_document(&tx, source_id, parsed)?;

        tx.commit()?;
        Ok(doc_id)
    }

    /// Update an existing document record and replace all its chunks.
    ///
    /// Old chunks are deleted first (FTS triggers handle cleanup),
    /// then the document row is updated and new chunks are inserted.
    pub fn update_document(&self, doc_id: &str, parsed: &ParsedDocument) -> Result<(), CoreError> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;

        replace_document_revision(&tx, doc_id, parsed)?;

        tx.commit()?;
        Ok(())
    }

    /// Delete all documents (and their chunks via CASCADE) for a source.
    ///
    /// Returns the number of documents deleted.
    pub fn delete_documents_for_source(&self, source_id: &str) -> Result<usize, CoreError> {
        let conn = self.conn();
        let count = conn.execute(
            "DELETE FROM documents WHERE source_id = ?1",
            params![source_id],
        )?;
        Ok(count)
    }

    /// Delete a document (and its chunks via CASCADE) by file path.
    ///
    /// Returns `true` if a document was found and deleted, `false` if no
    /// document matched the given path.
    pub fn delete_document_by_path(&self, file_path: &str) -> Result<bool, CoreError> {
        let conn = self.conn();
        let deleted = conn.execute("DELETE FROM documents WHERE path = ?1", params![file_path])?;
        Ok(deleted > 0)
    }
}

// ---------------------------------------------------------------------------
// Internal helpers
// ---------------------------------------------------------------------------

/// Use one spelling for prefetch and parser lookups. Joining a relative path
/// with forward slashes onto a Windows root otherwise creates a mixed path
/// that never equals the backslash spelling returned by read_dir.
fn document_lookup_key(path: &str) -> String {
    #[cfg(windows)]
    {
        let path = path.replace('\\', "/");
        let path = if let Some(rest) = path.strip_prefix("//?/UNC/") {
            format!("//{rest}")
        } else {
            path.strip_prefix("//?/").unwrap_or(&path).to_string()
        };
        // NTFS can enable case sensitivity per directory. Keep leaf spelling
        // so distinct files never share a prefetch identity.
        path
    }
    #[cfg(not(windows))]
    path.to_string()
}

/// Resolve identity again in the write transaction: a prefetch is only a hint.
/// A concurrent scan/watcher may have already committed this document. Keep
/// identical chunks/vectors, or reclassify against the live file on conflict.
/// Updates retain document identity; no path uses INSERT OR REPLACE.
fn commit_new_document(
    tx: &rusqlite::Transaction<'_>,
    source_id: &str,
    parsed: &ParsedDocument,
) -> Result<(String, DocumentCommit), CoreError> {
    use rusqlite::OptionalExtension;
    validate_privacy_at_commit(tx, parsed)?;
    let aliases = source_document_path_aliases(tx, source_id, &parsed.file_path)?;
    let existing: Option<(String, String, String)> = tx.query_row(
        "SELECT id,content_hash,COALESCE(json_extract(metadata,'$.parsed_hash'),'') FROM documents WHERE source_id=?1 AND path IN (SELECT value FROM json_each(?2)) ORDER BY indexed_at DESC LIMIT 1",
        params![source_id, serde_json::to_string(&aliases)?], |row| Ok((row.get(0)?,row.get(1)?,row.get(2)?)),
    ).optional()?;
    if let Some((id, current_hash, current_parsed_hash)) = existing {
        if current_hash == parsed.content_hash && current_parsed_hash == parsed_hash(parsed) {
            return Ok((id, DocumentCommit::Unchanged));
        }
        // A stale prefetch cannot tell which racing parse is newer. Resolve
        // against the current file, rather than blindly choosing either writer.
        let live_hash = crate::parse::hash_file_content(Path::new(&parsed.file_path))?;
        if live_hash == parsed.content_hash {
            replace_document_revision(tx, &id, parsed)?;
            return Ok((id, DocumentCommit::Updated));
        }
        if live_hash == current_hash {
            return Ok((id, DocumentCommit::Unchanged));
        }
        return Err(CoreError::Conflict(format!(
            "File changed again while scanning {}; retry the scan to index its current contents",
            parsed.file_path
        )));
    }
    let id = uuid::Uuid::new_v4().to_string();
    tx.execute(
        "INSERT INTO documents (id, source_id, path, title, mime_type, file_size, modified_at, content_hash, metadata)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, datetime('now'), ?7, ?8)",
        params![id, source_id, parsed.file_path, parsed.title, parsed.mime_type,
            parsed.file_size, parsed.content_hash, parsed_metadata_json(parsed)?],
    )?;
    insert_chunks(tx, &id, &parsed.chunks)?;
    insert_visual_artifact_chunks(tx, &id, parsed.chunks.len(), &parsed.visual_artifacts)?;
    Ok((id, DocumentCommit::Inserted))
}

fn replace_document_revision(
    tx: &rusqlite::Transaction<'_>,
    doc_id: &str,
    parsed: &ParsedDocument,
) -> Result<(), CoreError> {
    validate_privacy_at_commit(tx, parsed)?;
    let metadata_json = parsed_metadata_json(parsed)?;
    // A v5 Markdown document whose indexed bytes and locators still agree
    // needs only its navigation metadata. Preserve citations and embeddings.
    if parsed.mime_type == "text/markdown" && parsed.metadata.contains_key("nexaInternalLinksVersion")
        && tx.execute(
            "UPDATE documents SET metadata=?1 WHERE id=?2 AND mime_type='text/markdown'
             AND content_hash=?3 AND json_extract(metadata,'$.parser_profile')=?4
             AND json_extract(metadata,'$.parsed_hash')=json_extract(?1,'$.parsed_hash')
             AND json_extract(metadata,'$.ingestion_fingerprint')=json_extract(?1,'$.ingestion_fingerprint')",
            params![&metadata_json, doc_id, &parsed.content_hash, NATIVE_PARSER_PROFILE],
        )? == 1
    {
        return Ok(());
    }

    // Delete old chunks — FTS triggers fire automatically.
    tx.execute("DELETE FROM chunks WHERE document_id = ?1", params![doc_id])?;
    revoke_changed_redaction_history(tx, doc_id, parsed)?;

    // Update the document record.
    tx.execute(
        "UPDATE documents
         SET mime_type = ?1, file_size = ?2, modified_at = datetime('now'),
         content_hash = ?3, indexed_at = datetime('now'),
         title = ?4, metadata = ?5
         WHERE id = ?6",
        params![
            &parsed.mime_type,
            parsed.file_size,
            &parsed.content_hash,
            &parsed.title,
            &metadata_json,
            doc_id,
        ],
    )?;

    insert_chunks(tx, doc_id, &parsed.chunks)?;
    insert_visual_artifact_chunks(tx, doc_id, parsed.chunks.len(), &parsed.visual_artifacts)?;

    Ok(())
}

/// Classification of a file during scanning.
enum FileClassification {
    /// New file — not yet in the database.
    New(ParsedDocument),
    /// Changed file — content hash differs from stored version.
    Changed(String, ParsedDocument), // (doc_id, parsed)
    /// Unchanged file — content hash matches, skip.
    Unchanged,
}

/// Include filesystem change time as well as modification time. A same-size
/// edit followed by restoring mtime must still invalidate the fast path.
pub(crate) fn file_identity(path: &Path) -> Option<String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let meta = fs::metadata(path).ok()?;
        if meta.ctime_nsec() == 0 && meta.mtime_nsec() == 0 {
            return None;
        }
        Some(format!(
            "unix:{}:{}:{}:{}:{}:{}:{}",
            meta.dev(),
            meta.ino(),
            meta.len(),
            meta.mtime(),
            meta.mtime_nsec(),
            meta.ctime(),
            meta.ctime_nsec()
        ))
    }
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        use windows::Win32::{
            Foundation::HANDLE,
            Storage::FileSystem::{FileBasicInfo, GetFileInformationByHandleEx, FILE_BASIC_INFO},
        };
        let file = fs::File::open(path).ok()?;
        let mut info = FILE_BASIC_INFO::default();
        // The borrowed handle remains live through this synchronous call.
        unsafe {
            GetFileInformationByHandleEx(
                HANDLE(file.as_raw_handle()),
                FileBasicInfo,
                (&mut info as *mut FILE_BASIC_INFO).cast(),
                std::mem::size_of_val(&info) as u32,
            )
        }
        .ok()?;
        if info.ChangeTime <= 0
            || (info.ChangeTime % 10_000_000 == 0 && info.LastWriteTime % 10_000_000 == 0)
        {
            return None;
        }
        Some(format!(
            "win:{}:{}:{}:{}",
            file.metadata().ok()?.len(),
            info.CreationTime,
            info.LastWriteTime,
            info.ChangeTime
        ))
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = path;
        None
    }
}

#[derive(Serialize)]
struct ScanFileIdentity {
    path: String,
    hash: String,
    identity: String,
}
/// Retain a single bounded text snapshot across fingerprinting and extraction.
/// Path-based media extractors and large unchanged files use a streaming hash.
struct ScanInput {
    hash: String,
    text: Option<(String, Vec<u8>)>,
}

impl ScanInput {
    fn read(path: &Path) -> Result<Self, CoreError> {
        const BUFFER_LIMIT: u64 = 8 * 1024 * 1024;
        let mime = detect_mime_type(path);
        if matches!(mime.as_str(), "text/plain" | "text/markdown" | "text/x-log")
            && fs::metadata(path)?.len() <= BUFFER_LIMIT
        {
            let mut file = fs::File::open(path)?;
            let mut bytes = Vec::new();
            (&mut file).take(BUFFER_LIMIT + 1).read_to_end(&mut bytes)?;
            let mut hasher = blake3::Hasher::new();
            hasher.update(&bytes);
            if bytes.len() as u64 <= BUFFER_LIMIT {
                return Ok(Self {
                    hash: hasher.finalize().to_hex().to_string(),
                    text: Some((mime, bytes)),
                });
            }
            // The file grew after the metadata check. Finish hashing without growing the buffer.
            hasher.update_reader(file)?;
            return Ok(Self {
                hash: hasher.finalize().to_hex().to_string(),
                text: None,
            });
        }
        Ok(Self {
            hash: hash_file_content(path)?,
            text: None,
        })
    }

    fn parse_text(
        &self,
        path: &Path,
        max_chars: Option<usize>,
    ) -> Option<Result<ParsedDocument, CoreError>> {
        self.text.as_ref().map(|(mime, bytes)| {
            crate::parse::parse_text_snapshot(
                path,
                mime.clone(),
                bytes,
                self.hash.clone(),
                max_chars.unwrap_or(crate::parse::DEFAULT_MAX_CHUNK_CHARS),
            )
        })
    }
}

/// Classify a file as new, changed, or unchanged (without performing DB writes).
#[allow(clippy::too_many_arguments)]
fn classify_file(
    path: &Path,
    existing_docs: &HashMap<String, IndexedDocument>,
    privacy: &PrivacyConfig,
    stored_fingerprint: &str,
    ocr_config: Option<&crate::ocr::OcrConfig>,
    #[cfg(feature = "video")] video_config: Option<&crate::video::VideoConfig>,
    #[cfg(feature = "video")] speech_config: Option<&crate::app_settings::SpeechToTextConfig>,
    progress_callback: Option<&dyn Fn(f32)>,
    max_chunk_chars: Option<usize>,
    services: &crate::knowledge_services::KnowledgeServicesConfig,
    ingestion_profile: &str,
    input: Result<ScanInput, CoreError>,
) -> Result<FileClassification, CoreError> {
    let file_path = path.to_string_lossy().to_string();
    let input = input?;
    if existing_docs
        .get(&document_lookup_key(&file_path))
        .is_some_and(|existing| existing.reusable_extraction(path, &input.hash, ingestion_profile))
    {
        return Ok(FileClassification::Unchanged);
    }

    let mut parsed = if let Some(result) = input.parse_text(path, max_chunk_chars) {
        result?
    } else if let Some(parsed) =
        crate::knowledge_services::parse_pdf(services, path, max_chunk_chars.unwrap_or(2000))?
    {
        parsed
    } else {
        parse_file_with_media_config(
            path,
            ocr_config,
            #[cfg(feature = "video")]
            video_config,
            #[cfg(feature = "video")]
            speech_config,
            None,
            progress_callback,
            max_chunk_chars,
            Some(&input.hash),
        )?
    };

    apply_privacy(&mut parsed, privacy, stored_fingerprint)?;
    mark_ingestion_fingerprint(&mut parsed, ingestion_profile);

    match existing_docs.get(&document_lookup_key(&parsed.file_path)) {
        Some(existing) => {
            if existing.content_hash == parsed.content_hash
                && existing.parser_profile == parser_profile(&parsed)
                && existing.parsed_hash == parsed_hash(&parsed)
                && existing.ingestion_fingerprint
                    == parsed
                        .metadata
                        .get("ingestion_fingerprint")
                        .map(String::as_str)
                        .unwrap_or_default()
            {
                debug!("Skipping unchanged file: {}", parsed.file_path);
                Ok(FileClassification::Unchanged)
            } else {
                debug!("File changed: {}", parsed.file_path);
                Ok(FileClassification::Changed(existing.id.clone(), parsed))
            }
        }
        None => {
            debug!("New file: {}", parsed.file_path);
            Ok(FileClassification::New(parsed))
        }
    }
}

/// Insert chunks for a document within an existing transaction.
fn insert_chunks(
    tx: &rusqlite::Transaction<'_>,
    doc_id: &str,
    chunks: &[ParsedChunk],
) -> Result<(), CoreError> {
    for chunk in chunks {
        let chunk_id = uuid::Uuid::new_v4().to_string();
        let chunk_hash = blake3::hash(chunk.content.as_bytes()).to_hex().to_string();
        let (line_start, line_end) = match &chunk.locator {
            crate::evidence::EvidenceLocator::Text {
                line_start,
                line_end,
                ..
            } => (*line_start as i64, *line_end as i64),
            _ => (0, 0),
        };
        let metadata = {
            let mut meta = serde_json::Map::new();
            meta.insert("locator".into(), serde_json::to_value(&chunk.locator)?);
            meta.insert(
                "extraction_method".into(),
                serde_json::json!(chunk.extraction_method),
            );
            if let Some(h) = &chunk.heading_context {
                meta.insert(
                    "heading_context".to_string(),
                    serde_json::Value::String(h.clone()),
                );
            }
            if chunk.overlap_start > 0 {
                meta.insert(
                    "overlap_start".to_string(),
                    serde_json::Value::Number(serde_json::Number::from(chunk.overlap_start)),
                );
            }
            serde_json::Value::Object(meta).to_string()
        };

        tx.execute(
            "INSERT INTO chunks (id, document_id, chunk_index, kind, content,
                                 start_offset, end_offset, line_start, line_end,
                                 content_hash, metadata_json)
             VALUES (?1, ?2, ?3, 'text', ?4, ?5, ?6, ?10, ?7, ?8, ?9)",
            params![
                &chunk_id,
                doc_id,
                chunk.chunk_index,
                &chunk.content,
                chunk.start_offset,
                chunk.end_offset,
                line_end,
                &chunk_hash,
                &metadata,
                line_start,
            ],
        )?;
    }
    Ok(())
}

fn insert_visual_artifact_chunks(
    tx: &rusqlite::Transaction<'_>,
    doc_id: &str,
    base_chunk_count: usize,
    artifacts: &[crate::visual_document::ParsedVisualArtifact],
) -> Result<(), CoreError> {
    for artifact in artifacts {
        let chunk_id = uuid::Uuid::new_v4().to_string();
        let content = artifact.to_chunk_content();
        let chunk_hash = blake3::hash(content.as_bytes()).to_hex().to_string();
        let line_end = content.lines().count().max(1) as i64;
        let metadata = serde_json::Value::Object(
            crate::visual_document::build_visual_artifact_metadata(artifact),
        )
        .to_string();
        let chunk_index = base_chunk_count as i32 + artifact.artifact_index;

        tx.execute(
            "INSERT INTO chunks (id, document_id, chunk_index, kind, content,
                                 start_offset, end_offset, line_start, line_end,
                                 content_hash, metadata_json)
             VALUES (?1, ?2, ?3, 'visual_artifact', ?4, 0, 0, 1, ?5, ?6, ?7)",
            params![
                &chunk_id,
                doc_id,
                chunk_index,
                &content,
                line_end,
                &chunk_hash,
                &metadata,
            ],
        )?;
    }
    Ok(())
}

/// Build a `GlobSet` from a list of glob pattern strings.
pub(crate) fn build_glob_set(patterns: &[String]) -> Result<GlobSet, CoreError> {
    let mut builder = GlobSetBuilder::new();
    for pattern in patterns {
        let glob = Glob::new(pattern).map_err(|e| {
            CoreError::InvalidInput(format!("Invalid glob pattern '{pattern}': {e}"))
        })?;
        builder.add(glob);
    }
    builder
        .build()
        .map_err(|e| CoreError::InvalidInput(format!("Failed to build glob set: {e}")))
}

/// Ingest a single file for incremental watcher events.
///
/// Parses the file, checks its content hash against the database, and
/// inserts or updates the document accordingly. Returns the outcome.
pub fn ingest_single_file(
    db: &Database,
    source_id: &str,
    path: &Path,
) -> Result<IngestFileResult, CoreError> {
    ingest_file(db, source_id, path, false)
}

pub fn reindex_single_file(
    db: &Database,
    source_id: &str,
    path: &Path,
) -> Result<IngestFileResult, CoreError> {
    ingest_file(db, source_id, path, true)
}

fn ingest_file(
    db: &Database,
    source_id: &str,
    path: &Path,
    force: bool,
) -> Result<IngestFileResult, CoreError> {
    if !path.is_file() {
        return Err(CoreError::InvalidInput(format!(
            "Path is not a file: {}",
            path.display()
        )));
    }

    let source = db.get_source(source_id)?;
    let canonical_root = std::fs::canonicalize(&source.root_path)?;
    let canonical_path = std::fs::canonicalize(path)?;
    let relative = canonical_path
        .strip_prefix(&canonical_root)
        .map_err(|_| CoreError::InvalidInput("File is outside the selected source".into()))?
        .to_string_lossy()
        .replace('\\', "/");
    // Match directory scanning at every single-file entry point, including
    // watcher and tool paths containing a Windows verbatim prefix or root alias.
    let stable_path = Path::new(&source.root_path).join(&relative);
    let path = stable_path.as_path();
    let privacy_cfg = db.load_privacy_config()?;
    privacy::validate_config(&privacy_cfg)?;
    let stored_fingerprint = privacy::config_fingerprint(&privacy_cfg)?;
    let includes = build_glob_set(&source.include_globs)?;
    let mut excludes = source.exclude_globs.clone();
    excludes.extend(privacy_cfg.exclude_patterns.iter().cloned());
    if (!source.include_globs.is_empty() && !includes.is_match(&relative))
        || build_glob_set(&excludes)?.is_match(&relative)
    {
        db.forget_scanned_document(&source, &path.to_string_lossy())?;
        return Err(CoreError::InvalidInput(
            "File is excluded by source or privacy rules".into(),
        ));
    }

    if is_code_source_file(path) {
        debug!(
            "Skipping source code file for knowledge embedding: {}",
            path.display()
        );
        let path_str = path.to_string_lossy();
        let _ = db.forget_scanned_document(&source, path_str.as_ref())?;
        return Ok(IngestFileResult::Unchanged);
    }

    // Load file size limits from app config.
    let app_cfg = db.load_speech_app_config().unwrap_or_default();
    let file_limits = FileSizeLimits {
        max_text: app_cfg.max_text_file_size,
        max_video: app_cfg.max_video_file_size,
        max_audio: app_cfg.max_audio_file_size,
    };

    // Skip files exceeding the size limit.
    if let Ok(meta) = std::fs::metadata(path) {
        if meta.len() > max_file_size_for_path(path, &file_limits) {
            warn!(
                "Skipping large file ({}MB): {}",
                meta.len() / 1024 / 1024,
                path.display()
            );
            return Ok(IngestFileResult::Unchanged);
        }
    }

    let path_str = path.to_string_lossy();

    // Load video config from DB so user settings are used during parsing.
    #[cfg(feature = "video")]
    let video_config = db.load_video_config().ok();
    let ocr_config = db.load_ocr_config().ok();
    #[cfg(feature = "video")]
    let speech_config = app_cfg.speech_to_text.clone();

    // Derive max chunk size from the configured embedding model.
    // Known API serving capacities split input before embedding, preserving
    // all content rather than letting a smaller model truncate each chunk.
    let max_chunk_chars = db
        .get_embedder_config()
        .ok()
        .and_then(|cfg| cfg.max_chunk_chars());

    let existing_document = db.get_document_in_source(source_id, &path_str)?;
    let services = db.knowledge_services_config()?;
    let ingestion_profile = ingestion_fingerprint(
        &privacy_cfg,
        ocr_config.as_ref(),
        #[cfg(feature = "video")]
        video_config.as_ref(),
        #[cfg(feature = "video")]
        Some(&speech_config),
        max_chunk_chars,
        &services,
    )?;
    let unreadable_fingerprint = unreadable_input_fingerprint(path, &ingestion_profile);
    if !force && !db.should_retry_scan(source_id, &path_str, &unreadable_fingerprint)? {
        return Ok(IngestFileResult::Unchanged);
    }
    if is_unhandled_binary_file(path) {
        debug!(
            "Skipping unsupported binary file for knowledge embedding: {}",
            path.display()
        );
        db.clear_scan_error(source_id, &path_str)?;
        db.forget_scanned_document(&source, &path_str)?;
        return Ok(IngestFileResult::Unchanged);
    }
    let input = match ScanInput::read(path) {
        Ok(hash) => hash,
        Err(error) => {
            let _ = db.upsert_scan_error(
                source_id,
                &path_str,
                &error.to_string(),
                &unreadable_fingerprint,
            );
            return Err(error);
        }
    };
    let attempt_fingerprint = format!("{ingestion_profile}:{}", input.hash);
    if !force && !db.should_retry_scan(source_id, &path_str, &attempt_fingerprint)? {
        return Ok(IngestFileResult::Unchanged);
    }
    if !force
        && existing_document.as_ref().is_some_and(|existing| {
            existing.reusable_extraction(path, &input.hash, &ingestion_profile)
        })
    {
        db.clear_scan_error(source_id, &path_str)?;
        return Ok(IngestFileResult::Unchanged);
    }

    let parsed_result = input.parse_text(path, max_chunk_chars).unwrap_or_else(|| {
        crate::knowledge_services::parse_pdf(&services, path, max_chunk_chars.unwrap_or(2000))
            .and_then(|enhanced| {
                if let Some(parsed) = enhanced {
                    return Ok(parsed);
                }
                parse_file_with_media_config(
                    path,
                    ocr_config.as_ref(),
                    #[cfg(feature = "video")]
                    video_config.as_ref(),
                    #[cfg(feature = "video")]
                    Some(&speech_config),
                    None,
                    None,
                    max_chunk_chars,
                    Some(&input.hash),
                )
            })
    });

    let mut parsed = match parsed_result {
        Ok(p) => p,
        Err(e) => {
            let msg = format!("{}: {}", path.display(), e);
            let _ = db.upsert_scan_error(source_id, &path_str, &msg, &attempt_fingerprint);
            return Err(e);
        }
    };

    apply_privacy(&mut parsed, &privacy_cfg, &stored_fingerprint)?;
    mark_ingestion_fingerprint(&mut parsed, &ingestion_profile);

    // Clear any previous scan error on success.
    let _ = db.clear_scan_error(source_id, &path_str);

    let mut conn = db.conn();
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    ensure_source_scope(&tx, &source)?;
    let outcome = match existing_document {
        Some(existing) => {
            if !force
                && existing.content_hash == parsed.content_hash
                && existing.parser_profile == parser_profile(&parsed)
                && existing.parsed_hash == parsed_hash(&parsed)
                && existing.ingestion_fingerprint
                    == parsed
                        .metadata
                        .get("ingestion_fingerprint")
                        .map(String::as_str)
                        .unwrap_or_default()
            {
                debug!("Single-file ingest: unchanged {}", parsed.file_path);
                IngestFileResult::Unchanged
            } else {
                debug!("Single-file ingest: updating {}", parsed.file_path);
                replace_document_revision(&tx, &existing.id, &parsed)?;
                IngestFileResult::Updated
            }
        }
        None => {
            debug!("Single-file ingest: adding {}", parsed.file_path);
            match commit_new_document(&tx, source_id, &parsed)?.1 {
                DocumentCommit::Inserted => IngestFileResult::Added,
                DocumentCommit::Updated => IngestFileResult::Updated,
                DocumentCommit::Unchanged => IngestFileResult::Unchanged,
            }
        }
    };
    tx.commit()?;
    Ok(outcome)
}

/// Bounded path spellings shared by identity lookup and explicit revocation.
fn document_path_aliases(path: &str) -> Vec<String> {
    let mut aliases = vec![path.to_string()];
    if let Ok(canonical) = std::fs::canonicalize(path) {
        aliases.push(canonical.to_string_lossy().into());
    }
    #[cfg(windows)]
    for alias in aliases.clone() {
        let windows = alias.replace('/', "\\");
        let simple = if let Some(rest) = windows.strip_prefix(r"\\?\UNC\") {
            format!(r"\\{rest}")
        } else {
            windows
                .strip_prefix(r"\\?\")
                .unwrap_or(&windows)
                .to_string()
        };
        let extended = if let Some(rest) = simple.strip_prefix(r"\\") {
            format!(r"\\?\UNC\{rest}")
        } else {
            format!(r"\\?\{simple}")
        };
        for spelling in [windows, simple, extended] {
            aliases.push(spelling.replace('\\', "/"));
            aliases.push(spelling);
        }
    }
    aliases.sort();
    aliases.dedup();
    aliases
}

fn source_document_path_aliases(
    conn: &rusqlite::Connection,
    source_id: &str,
    path: &str,
) -> Result<Vec<String>, CoreError> {
    use rusqlite::OptionalExtension;
    let root: Option<String> = conn
        .query_row(
            "SELECT root_path FROM sources WHERE id=?1",
            [source_id],
            |row| row.get(0),
        )
        .optional()?;
    let mut aliases = document_path_aliases(path);
    if let Some(root) = root {
        let root = Path::new(&root);
        if let Some(relative) = relative_source_path(root, Path::new(path)) {
            aliases.extend(document_path_aliases(
                &root.join(&relative).to_string_lossy(),
            ));
            if let Ok(canonical_root) = fs::canonicalize(root) {
                aliases.extend(document_path_aliases(
                    &canonical_root.join(relative).to_string_lossy(),
                ));
            }
        }
    }
    aliases.sort();
    aliases.dedup();
    Ok(aliases)
}

fn document_ids_for_aliases(
    conn: &rusqlite::Connection,
    source_id: &str,
    aliases: &[String],
) -> Result<Vec<String>, CoreError> {
    let mut statement = conn.prepare(
        "SELECT id FROM documents WHERE source_id=?1 AND path IN (SELECT value FROM json_each(?2))
         UNION SELECT document_id FROM evidence_snapshots WHERE source_id=?1 AND document_path IN (SELECT value FROM json_each(?2))
         UNION SELECT document_id FROM research_documents WHERE source_id=?1 AND path IN (SELECT value FROM json_each(?2))",
    )?;
    let rows = statement.query_map(params![source_id, serde_json::to_string(aliases)?], |row| {
        row.get(0)
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

/// Compare already-indexed paths without performing filesystem I/O under
/// the source update transaction. Canonicalize the root once before locking.
pub(crate) struct SourceRoots([String; 2]);

impl SourceRoots {
    fn normalized(path: &Path) -> String {
        let value = path.to_string_lossy().replace('\\', "/");
        if let Some(rest) = value.strip_prefix("//?/UNC/") {
            format!("//{rest}")
        } else {
            value.strip_prefix("//?/").unwrap_or(&value).to_string()
        }
    }
    pub(crate) fn new(root: &Path) -> Self {
        Self([
            Self::normalized(root),
            std::fs::canonicalize(root)
                .ok()
                .map(|value| Self::normalized(&value))
                .unwrap_or_default(),
        ])
    }
    fn relative(&self, path: &Path) -> Option<String> {
        let path = Self::normalized(path);
        for root in &self.0 {
            if root.is_empty() {
                continue;
            }
            let root = root.trim_end_matches('/');
            let Some(prefix) = path.get(..root.len()) else {
                continue;
            };
            if !(if cfg!(windows) {
                prefix.eq_ignore_ascii_case(root)
            } else {
                prefix == root
            }) {
                continue;
            }
            let Some(relative) = path
                .get(root.len()..)
                .and_then(|value| value.strip_prefix('/'))
            else {
                continue;
            };
            if relative.split('/').any(|segment| segment == "..") {
                continue;
            }
            return Some(relative.to_string());
        }
        None
    }
}

/// Revoke only identities outside the newly approved root and globs. The
/// document delete triggers archive chunks, so archive cleanup must run last.
pub(crate) fn revoke_out_of_scope(
    tx: &rusqlite::Transaction<'_>,
    source_id: &str,
    roots: &SourceRoots,
    include: &GlobSet,
    exclude: &GlobSet,
) -> Result<(), CoreError> {
    let mut statement = tx.prepare(
        "SELECT path,id,1 FROM documents WHERE source_id=?1
         UNION SELECT document_path,document_id,0 FROM evidence_snapshots WHERE source_id=?1
         UNION SELECT path,document_id,0 FROM research_documents WHERE source_id=?1
         UNION SELECT path,NULL,0 FROM scan_errors WHERE source_id=?1",
    )?;
    let mut rows = statement.query([source_id])?;
    let mut current = Vec::<String>::new();
    let mut history = HashSet::<String>::new();
    let mut errors = Vec::<String>::new();
    while let Some(row) = rows.next()? {
        let path: String = row.get(0)?;
        if roots.relative(Path::new(&path)).is_some_and(|relative| {
            (include.is_empty() || include.is_match(&relative)) && !exclude.is_match(&relative)
        }) {
            continue;
        }
        if let Some(id) = row.get::<_, Option<String>>(1)? {
            if row.get::<_, bool>(2)? {
                current.push(id.clone());
            }
            history.insert(id);
        } else {
            errors.push(path);
        }
    }
    if !current.is_empty() {
        tx.execute(
            "DELETE FROM documents WHERE source_id=?1 AND id IN (SELECT value FROM json_each(?2))",
            params![source_id, serde_json::to_string(&current)?],
        )?;
    }
    if !history.is_empty() {
        let ids = serde_json::to_string(&history)?;
        tx.execute("DELETE FROM evidence_snapshots WHERE source_id=?1 AND document_id IN (SELECT value FROM json_each(?2))", params![source_id, ids])?;
        tx.execute("DELETE FROM research_documents WHERE source_id=?1 AND document_id IN (SELECT value FROM json_each(?2))", params![source_id, ids])?;
    }
    if !errors.is_empty() {
        tx.execute("DELETE FROM scan_errors WHERE source_id=?1 AND path IN (SELECT value FROM json_each(?2))", params![source_id, serde_json::to_string(&errors)?])?;
    }
    Ok(())
}

/// Match configured and canonical source roots, including after the leaf is
/// removed. This is shared by ingestion identity and watcher event routing.
pub fn relative_source_path(root: &Path, path: &Path) -> Option<String> {
    if path.exists() {
        let canonical_root = std::fs::canonicalize(root).ok()?;
        let canonical_path = std::fs::canonicalize(path).ok()?;
        return canonical_path
            .strip_prefix(canonical_root)
            .ok()
            .map(|relative| relative.to_string_lossy().replace('\\', "/"));
    }
    SourceRoots::new(root).relative(path)
}

/// Recursively walk a directory, collecting all file paths (sorted).
fn walk_directory(root: &Path, excluded_subtrees: &GlobSet) -> Result<Vec<PathBuf>, CoreError> {
    walk_subtree(root, root, excluded_subtrees)
}

fn walk_subtree(
    root: &Path,
    start: &Path,
    excluded_subtrees: &GlobSet,
) -> Result<Vec<PathBuf>, CoreError> {
    let mut files = Vec::new();
    let mut directories = vec![start.to_path_buf()];
    while let Some(directory) = directories.pop() {
        for entry in fs::read_dir(directory)? {
            let entry = entry?;
            let kind = entry.file_type()?;
            let path = entry.path();
            if kind.is_dir() {
                let relative = path.strip_prefix(root).expect("descendant of scan root");
                // Only patterns ending in /** cover the entire subtree. A bare
                // directory name can match a file without excluding its children.
                let mut subtree = relative.to_string_lossy().replace('\\', "/");
                subtree.push('/');
                if !excluded_subtrees.is_match(&subtree) {
                    directories.push(path);
                }
            } else if kind.is_file() {
                files.push(path);
            }
        }
    }
    files.sort();
    Ok(files)
}

/// Resolve the final filesystem state after debounce. A move may be delivered
/// as a pair, two independent events, or only a directory notification.
/// Expand only the affected subtrees, using the source/path index for removals.
pub fn watched_files<'a>(
    db: &Database,
    source_id: &str,
    paths: impl Iterator<Item = &'a PathBuf>,
) -> Result<Vec<PathBuf>, CoreError> {
    let source = db.get_source(source_id)?;
    if !source.watch_enabled {
        return Ok(Vec::new());
    }
    let root = Path::new(&source.root_path);
    fs::read_dir(root)?;
    let privacy = db.load_privacy_config()?;
    let excludes = source
        .exclude_globs
        .iter()
        .chain(&privacy.exclude_patterns)
        .filter(|glob| glob.ends_with("/**"))
        .cloned()
        .collect::<Vec<_>>();
    let subtrees = build_glob_set(&excludes)?;
    let mut files = std::collections::BTreeSet::new();
    let mut expanded = HashSet::<PathBuf>::new();
    let mut paths = paths.collect::<Vec<_>>();
    paths.sort_unstable();
    for path in paths {
        if path.ancestors().any(|p| expanded.contains(p)) {
            continue;
        }
        let Some(relative) = relative_source_path(root, path) else {
            continue;
        };
        if relative.is_empty() {
            continue;
        }
        match fs::symlink_metadata(path) {
            Ok(meta) if meta.is_file() => {
                files.insert(path.clone());
                continue;
            }
            Ok(meta) if meta.is_dir() => {
                if !subtrees.is_match(format!("{relative}/")) && path.starts_with(root) {
                    match walk_subtree(root, path, &subtrees) {
                        Ok(children) => files.extend(children),
                        Err(error) => {
                            warn!(
                                "Could not inspect moved directory {}: {error}",
                                path.display()
                            );
                            continue;
                        }
                    }
                } else {
                    continue;
                }
            }
            Ok(_) => continue,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                warn!("Could not inspect watched path {}: {error}", path.display());
                continue;
            }
        }
        // A replacement directory may contain fewer children than the old
        // one. Include its indexed descendants as well as its live files.
        let conn = db.conn();
        let aliases = source_document_path_aliases(&conn, source_id, &path.to_string_lossy())?;
        let mut statement = conn.prepare_cached(
            "SELECT path FROM documents WHERE source_id=?1 AND path=?2
             UNION ALL SELECT path FROM documents WHERE source_id=?1 AND path>=?3 AND path<?4
             UNION ALL SELECT path FROM scan_errors WHERE source_id=?1 AND path=?2
             UNION ALL SELECT path FROM scan_errors WHERE source_id=?1 AND path>=?3 AND path<?4",
        )?;
        for alias in aliases {
            // Use a binary prefix range; folder names can contain SQL wildcards.
            let (separator, upper) = if cfg!(windows) && alias.contains('\\') {
                ('\\', ']')
            } else {
                ('/', '0')
            };
            let rows = statement.query_map(
                params![
                    source_id,
                    &alias,
                    format!("{alias}{separator}"),
                    format!("{alias}{upper}")
                ],
                |row| row.get::<_, String>(0),
            )?;
            for found in rows {
                files.insert(PathBuf::from(found?));
            }
        }
        expanded.insert(path.clone());
    }
    Ok(files.into_iter().collect())
}

/// A delayed removal must never delete an atomic save or purge a disconnected
/// volume. None means that an existing live document was actually removed.
pub fn reconcile_watched_file(
    db: &Database,
    source_id: &str,
    path: &Path,
) -> Result<Option<IngestFileResult>, CoreError> {
    let source = db.get_source(source_id)?;
    let root = Path::new(&source.root_path);
    if !source.watch_enabled || relative_source_path(root, path).is_none() {
        return Ok(Some(IngestFileResult::Unchanged));
    }
    if path.try_exists()? {
        return ingest_single_file(db, source_id, path).map(Some);
    }
    fs::read_dir(root)?;
    let config = db.load_privacy_config()?;
    let path_str = path.to_string_lossy();
    let removed = db.delete_document_with_scan_privacy(
        &source,
        &path_str,
        &config,
        &privacy::config_fingerprint(&config)?,
    )?;
    db.clear_scan_error(source_id, &path_str)?;
    Ok((!removed).then_some(IngestFileResult::Unchanged))
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sources::CreateSourceInput;
    use std::fs;
    use tempfile::TempDir;

    #[test]
    fn text_fingerprint_and_extraction_use_the_same_snapshot() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("snapshot.md");
        fs::write(&path, "# First revision").unwrap();
        let input = ScanInput::read(&path).unwrap();
        fs::write(&path, "# Concurrent revision").unwrap();
        let parsed = input.parse_text(&path, None).unwrap().unwrap();
        assert_eq!(
            parsed.content_hash,
            blake3::hash(b"# First revision").to_hex().as_str()
        );
        assert!(parsed
            .chunks
            .iter()
            .any(|chunk| chunk.content.contains("First revision")));
    }

    #[test]
    fn scan_prunes_only_completely_excluded_subtrees() {
        let root = TempDir::new().unwrap();
        for directory in [
            "node_modules",
            "src/node_modules",
            "src/target",
            "src/targeted",
        ] {
            let path = root.path().join(directory);
            fs::create_dir_all(&path).unwrap();
            fs::write(path.join("keep.txt"), "text").unwrap();
        }
        let excluded =
            build_glob_set(&["**/node_modules/**".into(), "src/target/**".into()]).unwrap();
        assert_eq!(
            walk_directory(root.path(), &excluded).unwrap(),
            [root.path().join("src/targeted/keep.txt")]
        );
    }

    #[test]
    fn image_ocr_failure_is_not_cached_as_complete_extraction() {
        let root = TempDir::new().unwrap();
        let image = root.path().join("scan.png");
        fs::write(&image, b"image fixture").unwrap();
        let mut config = crate::ocr::OcrConfig {
            enabled: true,
            model_path: root.path().join("missing-models").to_string_lossy().into(),
            ..Default::default()
        };
        let mut parsed =
            crate::parse::parse_image(&image, "image/png", &config, None, 2000).unwrap();
        assert!(!parsed.chunks.is_empty());
        assert!(parsed.metadata.contains_key("parse_warnings"));
        mark_ingestion_fingerprint(&mut parsed, "same-config");
        assert!(!parsed.metadata.contains_key("ingestion_fingerprint"));
        config.enabled = false;
        let mut disabled =
            crate::parse::parse_image(&image, "image/png", &config, None, 2000).unwrap();
        mark_ingestion_fingerprint(&mut disabled, "disabled-config");
        assert_eq!(
            disabled
                .metadata
                .get("ingestion_fingerprint")
                .map(String::as_str),
            Some("disabled-config")
        );
    }

    fn test_db() -> Database {
        let db = Database::open_memory().expect("open in-memory db");
        db.save_embedder_config(&crate::embed::EmbedderConfig {
            provider: "tfidf".into(),
            ..crate::embed::EmbedderConfig::default()
        })
        .expect("set tfidf config for test");
        db
    }

    fn create_test_source(
        db: &Database,
        dir: &Path,
        include: Vec<String>,
        exclude: Vec<String>,
    ) -> String {
        db.add_source(CreateSourceInput {
            root_path: dir.to_string_lossy().to_string(),
            include_globs: include,
            exclude_globs: exclude,
            watch_enabled: false,
        })
        .expect("add source")
        .id
    }

    fn vault_path() -> PathBuf {
        let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
        manifest
            .join("..")
            .join("..")
            .join("testdata")
            .join("sample_vault")
    }

    fn source_reference(db: &Database, source: &str) -> crate::evidence::EvidenceRef {
        crate::search::search(
            db,
            &crate::models::SearchQuery {
                text: "needle".into(),
                filters: Default::default(),
                limit: 20,
                offset: 0,
            },
        )
        .unwrap()
        .evidence_cards
        .into_iter()
        .find(|card| card.source_id.to_string() == source)
        .unwrap()
        .evidence_ref
        .unwrap()
    }

    #[test]
    fn watcher_removal_resolves_missing_aliases_without_cross_source_deletion() {
        use crate::{research_workspace as research, search::resolve_evidence_ref};
        let folder = TempDir::new().unwrap();
        let actual_root = folder.path().join("actual");
        fs::create_dir_all(actual_root.join("inner")).unwrap();
        #[allow(unused_mut)]
        let mut roots = vec![actual_root.join("inner").join("..")];
        #[cfg(unix)]
        {
            let alias = folder.path().join("linked");
            std::os::unix::fs::symlink(&actual_root, &alias).unwrap();
            roots.push(alias);
        }
        for root in roots {
            for stored_canonical in [false, true] {
                let file = actual_root.join("removed.md");
                let unrelated = actual_root.join("unrelated.md");
                fs::write(&file, "needle Original evidence 500.").unwrap();
                fs::write(&unrelated, "Unrelated source document remains indexed.").unwrap();
                let canonical = fs::canonicalize(&file)
                    .unwrap()
                    .to_string_lossy()
                    .to_string();
                let configured = root.join("removed.md").to_string_lossy().to_string();
                let db = test_db();
                let source = create_test_source(&db, &root, vec![], vec![]);
                let parent = create_test_source(&db, folder.path(), vec![], vec![]);
                ingest_single_file(&db, &source, &file).unwrap();
                ingest_single_file(&db, &source, &unrelated).unwrap();
                let original = source_reference(&db, &source);
                fs::write(&file, "needle Updated evidence 600.").unwrap();
                ingest_single_file(&db, &source, &file).unwrap();
                ingest_single_file(&db, &parent, &file).unwrap();
                let parent_reference = source_reference(&db, &parent);
                if stored_canonical {
                    db.conn()
                        .execute(
                            "UPDATE documents SET path=?2 WHERE id=?1",
                            params![original.document_id.to_string(), canonical],
                        )
                        .unwrap();
                }
                let current = source_reference(&db, &source);
                let research = research::create(
                    &db,
                    research::CreateResearchSet {
                        title: "Watcher evidence".into(),
                        questions: vec!["needle".into()],
                        documents: vec![current.clone()],
                    },
                )
                .unwrap();
                fs::remove_file(&file).unwrap();
                let event_path = if stored_canonical {
                    &configured
                } else {
                    &canonical
                };
                assert!(db.delete_document_in_source(&source, event_path).unwrap());
                assert!(db
                    .get_document_in_source(&source, event_path)
                    .unwrap()
                    .is_none());
                assert!(crate::search::search(
                    &db,
                    &crate::models::SearchQuery {
                        text: "needle".into(),
                        filters: Default::default(),
                        limit: 20,
                        offset: 0,
                    }
                )
                .unwrap()
                .evidence_cards
                .iter()
                .all(|card| card.source_id.to_string() != source));
                for reference in [&original, &current] {
                    assert_eq!(
                        resolve_evidence_ref(&db, reference)
                            .unwrap()
                            .evidence_ref
                            .unwrap()
                            .status,
                        "missing"
                    );
                }
                assert!(resolve_evidence_ref(&db, &original)
                    .unwrap()
                    .content
                    .contains("500"));
                assert!(research::get(&db, &research.summary.id).unwrap().documents[0].unavailable);
                assert!(!db.delete_document_in_source(&source, event_path).unwrap());
                assert!(db
                    .get_document_in_source(&source, &unrelated.to_string_lossy())
                    .unwrap()
                    .is_some());
                assert_eq!(
                    resolve_evidence_ref(&db, &parent_reference)
                        .unwrap()
                        .evidence_ref
                        .unwrap()
                        .status,
                    "current"
                );
                assert!(db.forget_document_in_source(&source, event_path).unwrap());
                assert!(resolve_evidence_ref(&db, &original).is_err());
                assert!(resolve_evidence_ref(&db, &current).is_err());
                assert!(research::get(&db, &research.summary.id)
                    .unwrap()
                    .documents
                    .is_empty());
                assert!(resolve_evidence_ref(&db, &parent_reference).is_ok());
            }
        }
    }

    #[test]
    fn markdown_navigation_uses_only_indexable_links_and_preserves_v5_revisions() {
        let db = test_db();
        let folder = TempDir::new().unwrap();
        let file = folder.path().join("links.md");
        let source = create_test_source(&db, folder.path(), vec![], vec![]);
        fs::write(
            &file,
            "---\nnexa_internal_links: forged.md\nparser_profile: bogus\n---\n\
            [doc](../dir/a%20b.md#anchor) [[另一页|别名]] [duplicate](../dir/a%20b.md)\n\
            [url](https://example.org) ![logo](logo.png) ![[picture.jpg]] [local](/private.md)\n\
            \x60[code](inline.md)\x60\n~~~\n[[fenced]]\n~~~\n[secret](alice@example.com)",
        )
        .unwrap();
        scan_source(&db, &source).unwrap();
        let read = || {
            db.conn().query_row("SELECT index_revision,json_extract(metadata,'$.nexa_internal_links'),json_extract(metadata,'$.nexaInternalLinksVersion') FROM documents WHERE source_id=?1", [&source], |row| Ok((row.get::<_,String>(0)?,row.get::<_,String>(1)?,row.get::<_,String>(2)?))).unwrap()
        };
        let before = read();
        assert_eq!(before.1, r#"["../dir/a%20b.md","另一页"]"#);
        assert_eq!(before.2, "1");
        db.conn().execute("UPDATE documents SET metadata=json_remove(json_set(metadata,'$.parser_profile','native-v5'),'$.nexa_internal_links','$.nexaInternalLinksVersion')",[]).unwrap();
        scan_source(&db, &source).unwrap();
        assert_eq!(before, read());
        assert_eq!(scan_source(&db, &source).unwrap().files_skipped, 1);
    }

    #[test]
    fn source_edits_revoke_omitted_documents_and_reject_in_flight_scans() {
        use crate::sources::UpdateSourceInput;
        let db = test_db();
        let folder = TempDir::new().unwrap();
        let old = folder.path().join("secret.md");
        let keep = folder.path().join("keep.md");
        fs::write(&old, "needle first revision").unwrap();
        fs::write(&keep, "public record").unwrap();
        let id = create_test_source(&db, folder.path(), vec![], vec![]);
        scan_source(&db, &id).unwrap();
        let reference = source_reference(&db, &id);
        fs::write(&old, "needle second revision").unwrap();
        scan_source(&db, &id).unwrap();
        let pending = folder.path().join("pending.md");
        fs::write(&pending, "should not enter the index").unwrap();
        let interrupted = scan_source_with_progress(&db, &id, |progress| {
            if progress.current == 0 {
                db.update_source(
                    &id,
                    UpdateSourceInput {
                        root_path: None,
                        include_globs: Some(vec!["keep.md".into()]),
                        exclude_globs: None,
                        watch_enabled: None,
                    },
                )
                .unwrap();
            }
        });
        assert!(matches!(interrupted, Err(CoreError::Conflict(_))));
        assert!(crate::search::resolve_evidence_ref(&db, &reference).is_err());
        assert_eq!(db.get_index_stats().unwrap().total_documents, 1);
        assert!(db
            .get_document_in_source(&id, &keep.to_string_lossy())
            .unwrap()
            .is_some());
        assert!(db.source_index_health().unwrap()[0].last_scan.is_none());
        let replacement = TempDir::new().unwrap();
        db.update_source(
            &id,
            UpdateSourceInput {
                root_path: Some(replacement.path().to_string_lossy().into()),
                include_globs: None,
                exclude_globs: None,
                watch_enabled: None,
            },
        )
        .unwrap();
        assert_eq!(db.get_index_stats().unwrap().total_documents, 0);
        assert!(db.integrity_check().unwrap());
    }

    #[test]
    fn watcher_reconciles_moved_subtrees_and_preserves_an_offline_source() {
        let db = test_db();
        let folder = TempDir::new().unwrap();
        let root = folder.path().join("watched");
        let original = root.join("draft_%");
        let renamed = root.join("approved");
        fs::create_dir_all(&original).unwrap();
        fs::write(original.join("letter.md"), "letter").unwrap();
        fs::write(root.join("draft_%other.md"), "unrelated").unwrap();
        let id = db
            .add_source(CreateSourceInput {
                root_path: root.to_string_lossy().into(),
                include_globs: vec![],
                exclude_globs: vec![],
                watch_enabled: true,
            })
            .unwrap()
            .id;
        scan_source(&db, &id).unwrap();
        fs::rename(&original, &renamed).unwrap();
        let moved = renamed.join("letter.md");
        let events = [&original, &renamed, &moved];
        let files = watched_files(&db, &id, events.into_iter()).unwrap();
        assert_eq!(files.len(), 2);
        for path in files {
            reconcile_watched_file(&db, &id, &path).unwrap();
        }
        assert_eq!(db.get_index_stats().unwrap().total_documents, 2);
        assert!(db
            .get_document_in_source(&id, &moved.to_string_lossy())
            .unwrap()
            .is_some());
        fs::rename(&root, folder.path().join("offline")).unwrap();
        assert!(reconcile_watched_file(&db, &id, &moved).is_err());
        assert!(scan_source(&db, &id).is_err());
        assert_eq!(db.get_index_stats().unwrap().total_documents, 2);
    }

    #[test]
    fn scan_privacy_removal_revokes_alias_history_by_identity() {
        use crate::search::resolve_evidence_ref;
        let folder = TempDir::new().unwrap();
        fs::create_dir(folder.path().join("inner")).unwrap();
        let root = folder.path().join("inner").join("..");
        let file = folder.path().join("removed.md");
        fs::write(&file, "needle contact alice@example.com").unwrap();
        let canonical = fs::canonicalize(&file)
            .unwrap()
            .to_string_lossy()
            .to_string();
        let db = test_db();
        let disabled = PrivacyConfig {
            enabled: false,
            ..Default::default()
        };
        db.save_privacy_config(&disabled).unwrap();
        let source = create_test_source(&db, &root, vec![], vec![]);
        ingest_single_file(&db, &source, &file).unwrap();
        let original = source_reference(&db, &source);
        fs::write(&file, "needle contact bob@example.com").unwrap();
        ingest_single_file(&db, &source, &file).unwrap();
        let current = source_reference(&db, &source);
        // A prior revision can have a spelling unrelated to the current event;
        // deletion must purge it through document identity, not just path text.
        db.conn().execute("UPDATE evidence_snapshots SET document_path='old-root/removed.md' WHERE document_id=?1", [original.document_id.to_string()]).unwrap();
        fs::remove_file(&file).unwrap();
        let strict = PrivacyConfig::default();
        let scope = db.get_source(&source).unwrap();
        assert!(matches!(
            db.delete_document_with_scan_privacy(&scope, &canonical, &strict, "stale-policy"),
            Err(CoreError::Conflict(_))
        ));
        assert!(resolve_evidence_ref(&db, &current).is_ok());
        assert!(db
            .delete_document_with_scan_privacy(
                &scope,
                &canonical,
                &strict,
                &privacy::config_fingerprint(&disabled).unwrap()
            )
            .unwrap());
        assert!(resolve_evidence_ref(&db, &original).is_err());
        assert!(resolve_evidence_ref(&db, &current).is_err());

        // A later stricter cleanup also reaches a file with archives only.
        fs::write(&file, "needle archived contact alice@example.com").unwrap();
        ingest_single_file(&db, &source, &file).unwrap();
        let archived = source_reference(&db, &source);
        fs::remove_file(&file).unwrap();
        db.conn()
            .execute(
                "DELETE FROM documents WHERE id=?1",
                [archived.document_id.to_string()],
            )
            .unwrap();
        assert!(resolve_evidence_ref(&db, &archived).is_ok());
        assert!(!db
            .delete_document_with_scan_privacy(
                &scope,
                &canonical,
                &strict,
                &privacy::config_fingerprint(&disabled).unwrap()
            )
            .unwrap());
        assert!(resolve_evidence_ref(&db, &archived).is_err());
    }

    // ── Scan sample vault ───────────────────────────────────────────────

    #[test]
    fn test_scan_sample_vault() {
        let vp = vault_path();
        if !vp.exists() {
            eprintln!("Skipping: test vault not found at {}", vp.display());
            return;
        }

        let db = test_db();
        let source_id = create_test_source(&db, &vp, vec![], vec![]);

        let result = scan_source(&db, &source_id).expect("scan_source");

        assert_eq!(result.source_id, source_id);
        // 4 files: 2 in docs/, 2 in notes/
        assert!(
            result.files_scanned >= 4,
            "expected >= 4 files scanned, got {}",
            result.files_scanned
        );
        assert_eq!(result.files_added, result.files_scanned);
        assert_eq!(result.files_updated, 0);
        assert_eq!(result.files_skipped, 0);
    }

    // ── Incremental scanning ────────────────────────────────────────────

    #[test]
    fn test_incremental_scan_skips_unchanged() {
        let tmp = TempDir::new().unwrap();
        let file = tmp.path().join("hello.md");
        fs::write(
            &file,
            "# Hello\n\nThis is a test document with enough content to pass the \
             minimum chunk size threshold for parsing. It needs at least fifty \
             characters to not be discarded by the chunker.",
        )
        .unwrap();

        let db = test_db();
        let sid = create_test_source(&db, tmp.path(), vec![], vec![]);

        // First scan — adds the file.
        let r1 = scan_source(&db, &sid).unwrap();
        assert_eq!(r1.files_added, 1);
        assert_eq!(r1.files_skipped, 0);

        // Second scan — same content, should skip.
        let r2 = scan_source(&db, &sid).unwrap();
        assert_eq!(r2.files_added, 0);
        assert_eq!(r2.files_skipped, 1);
        assert_eq!(r2.files_updated, 0);
        // Preserve size and mtime deliberately. Change time must invalidate the
        // metadata shortcut, or filesystems without it must fall back to hashing.
        let mtime = filetime::FileTime::from_last_modification_time(&fs::metadata(&file).unwrap());
        let mut bytes = fs::read(&file).unwrap();
        bytes[2] = b'Y';
        fs::write(&file, bytes).unwrap();
        filetime::set_file_mtime(&file, mtime).unwrap();
        assert_eq!(scan_source(&db, &sid).unwrap().files_updated, 1);
    }

    #[test]
    fn extraction_cache_invalidates_on_content_and_ocr_policy_changes() {
        let tmp = TempDir::new().unwrap();
        let path = tmp.path().join("notes.txt");
        fs::write(&path, "First source fact.").unwrap();
        let db = test_db();
        let source = create_test_source(&db, tmp.path(), vec![], vec![]);
        assert_eq!(scan_source(&db, &source).unwrap().files_added, 1);
        let before = db
            .get_document_in_source(&source, &path.to_string_lossy())
            .unwrap()
            .unwrap();
        assert!(!before.ingestion_fingerprint.is_empty());
        assert_eq!(scan_source(&db, &source).unwrap().files_skipped, 1);
        assert!(matches!(
            ingest_single_file(&db, &source, &path).unwrap(),
            IngestFileResult::Unchanged
        ));
        let mut ocr = db.load_ocr_config().unwrap();
        ocr.enabled = !ocr.enabled;
        db.save_ocr_config(&ocr).unwrap();
        assert_eq!(scan_source(&db, &source).unwrap().files_updated, 1);
        let after = db
            .get_document_in_source(&source, &path.to_string_lossy())
            .unwrap()
            .unwrap();
        assert_ne!(before.ingestion_fingerprint, after.ingestion_fingerprint);
        assert_eq!(before.id, after.id);
        assert_eq!(scan_source(&db, &source).unwrap().files_skipped, 1);
        fs::write(&path, "Second source fact.").unwrap();
        assert!(matches!(
            ingest_single_file(&db, &source, &path).unwrap(),
            IngestFileResult::Updated
        ));
    }

    #[test]
    fn unreadable_watcher_inputs_back_off_until_metadata_or_policy_changes() {
        let tmp = TempDir::new().unwrap();
        let path = tmp.path().join("blocked.txt");
        fs::write(&path, [0xef, 0xbb, 0xbf, 0xff]).unwrap();
        let db = test_db();
        let source = create_test_source(&db, tmp.path(), vec![], vec![]);
        assert!(ingest_single_file(&db, &source, &path).is_err());
        let profile = || {
            let input: String = db
                .conn()
                .query_row(
                    "SELECT input_fingerprint FROM scan_errors WHERE source_id=?1",
                    [&source],
                    |row| row.get(0),
                )
                .unwrap();
            input.split(':').next().unwrap().to_string()
        };
        let seed_unreadable = || {
            let fingerprint = unreadable_input_fingerprint(&path, &profile());
            for _ in 0..3 {
                db.upsert_scan_error(
                    &source,
                    &path.to_string_lossy(),
                    "Permission denied",
                    &fingerprint,
                )
                .unwrap();
            }
        };
        seed_unreadable();
        for _ in 0..2 {
            assert_eq!(
                ingest_single_file(&db, &source, &path).unwrap(),
                IngestFileResult::Unchanged
            );
        }
        assert_eq!(db.get_scan_errors(&source).unwrap()[0].error_count, 3);
        assert!(reindex_single_file(&db, &source, &path).is_err());
        seed_unreadable();
        let mut ocr = db.load_ocr_config().unwrap();
        ocr.enabled = !ocr.enabled;
        db.save_ocr_config(&ocr).unwrap();
        assert!(ingest_single_file(&db, &source, &path).is_err());
        assert_eq!(db.get_scan_errors(&source).unwrap()[0].error_count, 1);
        seed_unreadable();
        fs::write(&path, "Recovered source content changed size and metadata.").unwrap();
        assert_eq!(
            ingest_single_file(&db, &source, &path).unwrap(),
            IngestFileResult::Added
        );
        assert!(db.get_scan_errors(&source).unwrap().is_empty());
    }

    #[test]
    fn scan_backoff_retries_immediately_after_file_or_extraction_policy_changes() {
        let tmp = TempDir::new().unwrap();
        let path = tmp.path().join("broken.txt");
        fs::write(&path, [0xef, 0xbb, 0xbf, 0xff]).unwrap();
        let db = test_db();
        let source = create_test_source(&db, tmp.path(), vec![], vec![]);
        for _ in 0..3 {
            assert_eq!(scan_source(&db, &source).unwrap().files_failed, 1);
        }
        assert_eq!(scan_source(&db, &source).unwrap().files_skipped, 1);
        let mut ocr = db.load_ocr_config().unwrap();
        ocr.enabled = !ocr.enabled;
        db.save_ocr_config(&ocr).unwrap();
        assert_eq!(scan_source(&db, &source).unwrap().files_failed, 1);
        assert_eq!(db.get_scan_errors(&source).unwrap()[0].error_count, 1);
        for _ in 0..2 {
            scan_source(&db, &source).unwrap();
        }
        fs::write(&path, "Recovered text is searchable immediately.").unwrap();
        assert!(matches!(
            ingest_single_file(&db, &source, &path).unwrap(),
            IngestFileResult::Added
        ));
        assert!(db.get_scan_errors(&source).unwrap().is_empty());
    }

    #[test]
    fn test_incremental_scan_detects_changes() {
        let tmp = TempDir::new().unwrap();
        let file = tmp.path().join("doc.md");
        fs::write(
            &file,
            "# Original\n\nOriginal content that is long enough to be a valid \
             chunk for the parser to process correctly and not be discarded.",
        )
        .unwrap();

        let db = test_db();
        let sid = create_test_source(&db, tmp.path(), vec![], vec![]);

        let r1 = scan_source(&db, &sid).unwrap();
        assert_eq!(r1.files_added, 1);

        // Modify file content so the hash changes.
        fs::write(
            &file,
            "# Modified\n\nCompletely different content that should trigger an \
             update because the blake3 hash will differ from the original text.",
        )
        .unwrap();

        let r2 = scan_source(&db, &sid).unwrap();
        assert_eq!(r2.files_updated, 1);
        assert_eq!(r2.files_added, 0);
        assert_eq!(r2.files_skipped, 0);
    }

    // ── Glob filtering ──────────────────────────────────────────────────

    #[test]
    fn test_glob_include_filter() {
        let tmp = TempDir::new().unwrap();
        fs::write(
            tmp.path().join("readme.md"),
            "# Readme\n\nMarkdown file with plenty of content to satisfy the \
             minimum chunk size requirement for the parser to accept it.",
        )
        .unwrap();
        fs::write(
            tmp.path().join("notes.txt"),
            "Plain text notes that are long enough to pass the minimum chunk \
             size in the parser so they actually produce at least one chunk.",
        )
        .unwrap();
        fs::write(
            tmp.path().join("data.log"),
            "2025-07-15 10:00:00 INFO Log entry data with plenty of content \
             here to meet minimum requirements for chunking algorithm.",
        )
        .unwrap();

        let db = test_db();
        let sid = create_test_source(&db, tmp.path(), vec!["**/*.md".to_string()], vec![]);

        let result = scan_source(&db, &sid).unwrap();
        assert_eq!(result.files_scanned, 1, "only .md files should be scanned");
        assert_eq!(result.files_added, 1);
    }

    #[test]
    fn test_glob_exclude_filter() {
        let tmp = TempDir::new().unwrap();
        fs::write(
            tmp.path().join("readme.md"),
            "# Readme\n\nA markdown file with enough content to be parsed into \
             at least one chunk by the parser for indexing purposes.",
        )
        .unwrap();
        fs::write(
            tmp.path().join("notes.txt"),
            "Some plain text notes that contain enough words and characters to \
             pass as a valid parseable chunk in the plain text chunker.",
        )
        .unwrap();
        fs::create_dir_all(tmp.path().join("logs")).unwrap();
        fs::write(
            tmp.path().join("logs").join("app.log"),
            "2025-07-15 10:00:00 INFO Log file entry with timestamp and plenty \
             of text to ensure the chunk size minimum is met by the parser.",
        )
        .unwrap();

        let db = test_db();
        let sid = create_test_source(&db, tmp.path(), vec![], vec!["**/*.log".to_string()]);

        let result = scan_source(&db, &sid).unwrap();
        assert_eq!(result.files_scanned, 2, "log files should be excluded");
    }

    #[test]
    fn test_scan_source_skips_code_files_for_embedding() {
        let tmp = TempDir::new().unwrap();
        fs::write(
            tmp.path().join("notes.md"),
            "# Notes\n\nMarkdown content with enough detail to produce a chunk for \
             the knowledge index while source code files are ignored.",
        )
        .unwrap();
        fs::create_dir_all(tmp.path().join("src")).unwrap();
        fs::write(
            tmp.path().join("src").join("app.ts"),
            "export const answer = 42;\nconsole.log(answer);\n",
        )
        .unwrap();

        let db = test_db();
        let sid = create_test_source(&db, tmp.path(), vec![], vec![]);

        let result = scan_source(&db, &sid).unwrap();
        assert_eq!(
            result.files_scanned, 1,
            "only non-code files should be scanned"
        );
        assert_eq!(result.files_added, 1);
        assert_eq!(result.files_skipped, 1);

        let docs = db.get_document_paths_for_source(&sid).unwrap();
        assert_eq!(docs.len(), 1);
        assert!(docs.keys().any(|path| path.ends_with("notes.md")));
        assert!(docs.keys().all(|path| !path.ends_with("app.ts")));
    }

    #[test]
    fn test_scan_source_skips_compiled_and_unknown_binary_files_without_errors() {
        let tmp = TempDir::new().unwrap();
        fs::write(
            tmp.path().join("notes.md"),
            "# Notes\n\nReadable knowledge content remains indexable while generated binary files are ignored safely.",
        )
        .unwrap();
        fs::write(
            tmp.path().join("module.pyc"),
            [0xA7, 0x0D, 0x0D, 0x0A, 0xFF, 0xFE],
        )
        .unwrap();
        fs::write(tmp.path().join("cache.bin"), b"binary\0payload").unwrap();

        let db = test_db();
        let sid = create_test_source(&db, tmp.path(), vec![], vec![]);

        let result = scan_source(&db, &sid).unwrap();
        assert_eq!(result.files_scanned, 1);
        assert_eq!(result.files_added, 1);
        assert_eq!(result.files_skipped, 2);
        assert_eq!(result.files_failed, 0);
        assert!(result.errors.is_empty());
    }

    #[test]
    fn scan_and_watcher_skip_office_locks_and_binary_text_and_clear_old_errors() {
        let tmp = TempDir::new().unwrap();
        let db = test_db();
        let sid = create_test_source(&db, tmp.path(), vec![], vec![]);
        for name in [
            "~$培训.docx",
            "~$核算.xlsx",
            "~$演示.pptx",
            "cache.txt",
            "cache.csv",
        ] {
            let path = tmp.path().join(name);
            fs::write(&path, b"binary\0payload").unwrap();
            db.upsert_scan_error(&sid, &path.to_string_lossy(), "old parse error", "")
                .unwrap();
        }
        fs::write(
            tmp.path().join("readable.txt"),
            "Readable knowledge remains searchable.",
        )
        .unwrap();
        let result = scan_source(&db, &sid).unwrap();
        assert_eq!(result.files_failed, 0, "{:?}", result.errors);
        assert_eq!(result.files_added, 1);
        assert_eq!(result.files_skipped, 5);
        assert!(db.get_scan_errors(&sid).unwrap().is_empty());
        for name in ["~$培训.docx", "cache.txt"] {
            assert!(matches!(
                ingest_single_file(&db, &sid, &tmp.path().join(name)).unwrap(),
                IngestFileResult::Unchanged
            ));
        }
    }

    #[test]
    fn test_code_include_glob_is_skipped_for_embedding() {
        let tmp = TempDir::new().unwrap();
        fs::write(
            tmp.path().join("app.ts"),
            "export function main() {\n  return 'not embedded';\n}\n",
        )
        .unwrap();

        let db = test_db();
        let sid = create_test_source(&db, tmp.path(), vec!["**/*.ts".to_string()], vec![]);

        let result = scan_source(&db, &sid).unwrap();
        assert_eq!(result.files_scanned, 0);
        assert_eq!(result.files_added, 0);
        assert_eq!(result.files_skipped, 1);
        assert!(db.get_document_paths_for_source(&sid).unwrap().is_empty());
    }

    // ── Error handling ──────────────────────────────────────────────────

    #[test]
    fn test_scan_missing_path() {
        let db = test_db();

        // Insert a source with a non-existent path directly (bypassing
        // add_source validation).
        let id = uuid::Uuid::new_v4().to_string();
        {
            let conn = db.conn();
            conn.execute(
                "INSERT INTO sources (id, kind, root_path) \
                 VALUES (?1, 'local_folder', '/nonexistent/path/abc123')",
                params![&id],
            )
            .unwrap();
        }

        let result = scan_source(&db, &id);
        assert!(result.is_err());
        match result.unwrap_err() {
            CoreError::InvalidInput(msg) => {
                assert!(
                    msg.contains("does not exist"),
                    "expected 'does not exist' in: {msg}"
                );
            }
            other => panic!("expected InvalidInput, got: {other:?}"),
        }
    }

    // ── Document CRUD ───────────────────────────────────────────────────

    #[test]
    fn test_document_crud_via_db() {
        let tmp = TempDir::new().unwrap();
        let file = tmp.path().join("test.md");
        fs::write(
            &file,
            "# Test\n\nSome content for the test document that is long enough \
             to meet the minimum chunk size requirement for parsing.",
        )
        .unwrap();

        let db = test_db();
        let sid = create_test_source(&db, tmp.path(), vec![], vec![]);

        // Parse and insert.
        let parsed = parse_file(
            &file,
            None,
            #[cfg(feature = "video")]
            None,
            None,
            None,
            None,
        )
        .unwrap();
        let doc_id = db.insert_document(&sid, &parsed).unwrap();
        assert!(!doc_id.is_empty());

        // Lookup by path — should find the document.
        let found = db.get_document_by_path(&parsed.file_path).unwrap();
        assert!(found.is_some());
        let (fid, fhash) = found.unwrap();
        assert_eq!(fid, doc_id);
        assert_eq!(fhash, parsed.content_hash);

        // Lookup missing path — should return None.
        let missing = db.get_document_by_path("/no/such/file.md").unwrap();
        assert!(missing.is_none());

        // Update with new content.
        fs::write(
            &file,
            "# Updated\n\nNew content for the updated test document that should \
             produce a different blake3 content hash value now.",
        )
        .unwrap();
        let parsed2 = parse_file(
            &file,
            None,
            #[cfg(feature = "video")]
            None,
            None,
            None,
            None,
        )
        .unwrap();
        db.update_document(&doc_id, &parsed2).unwrap();

        let (_, new_hash) = db
            .get_document_by_path(&parsed2.file_path)
            .unwrap()
            .unwrap();
        assert_ne!(new_hash, parsed.content_hash);
        assert_eq!(new_hash, parsed2.content_hash);

        // Delete all docs for source.
        let deleted = db.delete_documents_for_source(&sid).unwrap();
        assert_eq!(deleted, 1);

        let gone = db.get_document_by_path(&parsed2.file_path).unwrap();
        assert!(gone.is_none());
    }

    // ── FTS integration ─────────────────────────────────────────────────

    #[test]
    fn test_ingested_chunks_are_fts_searchable() {
        let tmp = TempDir::new().unwrap();
        fs::write(
            tmp.path().join("searchable.md"),
            "# Searchable\n\nThis document contains the unique sentinel word \
             xylophonezebra that we will search for in the full-text index.",
        )
        .unwrap();

        let db = test_db();
        let sid = create_test_source(&db, tmp.path(), vec![], vec![]);

        scan_source(&db, &sid).unwrap();

        let conn = db.conn();
        let count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM fts_chunks WHERE fts_chunks MATCH 'xylophonezebra'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(count, 1, "FTS should find the ingested chunk");
    }

    // ── Embedding integration ───────────────────────────────────────────

    #[test]
    fn test_embed_source_after_scan() {
        let vp = vault_path();
        if !vp.exists() {
            eprintln!("Skipping: test vault not found at {}", vp.display());
            return;
        }

        let db = test_db();
        let sid = create_test_source(&db, &vp, vec![], vec![]);

        // Scan first to populate chunks.
        let scan = scan_source(&db, &sid).unwrap();
        assert!(scan.files_added > 0);

        // Now embed.
        let embed = embed_source(&db, &sid).unwrap();
        assert_eq!(embed.source_id, sid);
        assert!(embed.chunks_embedded > 0, "should embed at least one chunk");
        assert_eq!(embed.model, "tfidf-v1");
    }

    #[test]
    fn test_all_chunks_get_embeddings() {
        let tmp = TempDir::new().unwrap();
        fs::write(
            tmp.path().join("file1.md"),
            "# File One\n\nFirst document with enough content to satisfy \
             the minimum chunk size requirement for the parser to accept it.",
        )
        .unwrap();
        fs::write(
            tmp.path().join("file2.md"),
            "# File Two\n\nSecond document also with plenty of content to \
             be properly chunked and indexed by the ingestion pipeline.",
        )
        .unwrap();

        let db = test_db();
        let sid = create_test_source(&db, tmp.path(), vec![], vec![]);
        scan_source(&db, &sid).unwrap();

        let embed = embed_source(&db, &sid).unwrap();
        assert!(embed.chunks_embedded > 0);

        // Every chunk should now have an embedding.
        let missing = db
            .count_chunks_without_embeddings_for_source(&sid, "tfidf-v1")
            .unwrap();
        assert_eq!(missing, 0, "all source chunks should have embeddings");
    }

    #[test]
    fn test_rebuild_embeddings_clears_and_reembeds() {
        let tmp = TempDir::new().unwrap();
        fs::write(
            tmp.path().join("doc.md"),
            "# Rebuild Test\n\nDocument used to verify that rebuild_embeddings \
             deletes existing vectors and creates fresh ones from scratch.",
        )
        .unwrap();

        let db = test_db();
        let sid = create_test_source(&db, tmp.path(), vec![], vec![]);
        scan_source(&db, &sid).unwrap();

        // Initial embed.
        let e1 = embed_source(&db, &sid).unwrap();
        assert!(e1.chunks_embedded > 0);

        // Rebuild.
        let rebuild = rebuild_embeddings(&db).unwrap();
        assert!(rebuild.chunks_embedded > 0);
        assert_eq!(rebuild.chunks_skipped, 0);
        assert_eq!(rebuild.model, "tfidf-v1");

        // All chunks should still have embeddings after rebuild.
        let missing = db
            .count_chunks_without_embeddings_for_source(&sid, "tfidf-v1")
            .unwrap();
        assert_eq!(missing, 0);
    }

    #[test]
    fn test_incremental_embedding() {
        let tmp = TempDir::new().unwrap();
        fs::write(
            tmp.path().join("first.md"),
            "# First\n\nInitial document with enough text to be parsed and \
             chunked properly by the ingestion system for embedding.",
        )
        .unwrap();

        let db = test_db();
        let sid = create_test_source(&db, tmp.path(), vec![], vec![]);
        scan_source(&db, &sid).unwrap();

        let e1 = embed_source(&db, &sid).unwrap();
        let initial_embedded = e1.chunks_embedded;
        assert!(initial_embedded > 0);

        // Add a second file.
        fs::write(
            tmp.path().join("second.md"),
            "# Second\n\nA brand new document added after the first embedding \
             run to verify that only new chunks get embedded incrementally.",
        )
        .unwrap();

        // Re-scan picks up the new file.
        let scan2 = scan_source(&db, &sid).unwrap();
        assert_eq!(scan2.files_added, 1);

        // Embed again — should only embed the new chunks.
        let e2 = embed_source(&db, &sid).unwrap();
        assert!(e2.chunks_embedded > 0, "new chunks should be embedded");

        // No chunks should be missing.
        let missing = db
            .count_chunks_without_embeddings_for_source(&sid, "tfidf-v1")
            .unwrap();
        assert_eq!(missing, 0);
    }

    #[test]
    fn test_embedding_job_is_strictly_source_scoped() {
        let first = TempDir::new().unwrap();
        let second = TempDir::new().unwrap();
        fs::write(
            first.path().join("first.md"),
            "# First source\n\nEnough source-specific content to create a searchable chunk for the first source.",
        )
        .unwrap();
        fs::write(
            second.path().join("second.md"),
            "# Second source\n\nEnough different content to create a searchable chunk for the second source.",
        )
        .unwrap();

        let db = test_db();
        let first_id = create_test_source(&db, first.path(), vec![], vec![]);
        let second_id = create_test_source(&db, second.path(), vec![], vec![]);
        scan_source(&db, &first_id).unwrap();
        scan_source(&db, &second_id).unwrap();

        crate::embedding_job::run_source(
            &db,
            &first_id,
            crate::embedding_job::EmbeddingJobLimits {
                batch_size: 1,
                max_intra_threads: 1,
            },
            &crate::embedding_job::NoopEmbeddingJobControl,
        )
        .unwrap();

        assert_eq!(
            db.count_chunks_without_embeddings_for_source(&first_id, "tfidf-v1")
                .unwrap(),
            0
        );
        assert!(
            db.count_chunks_without_embeddings_for_source(&second_id, "tfidf-v1")
                .unwrap()
                > 0,
            "embedding one source must not mutate another source"
        );
    }

    #[test]
    fn racing_new_document_parses_keep_the_live_revision_and_identity() {
        let tmp = TempDir::new().unwrap();
        let file = tmp.path().join("racing.md");
        let parse = || {
            parse_file(
                &file,
                None,
                #[cfg(feature = "video")]
                None,
                None,
                None,
                None,
            )
            .unwrap()
        };
        fs::write(
            &file,
            "# Earlier\n\nOld evidence oldsentinel from the watcher.",
        )
        .unwrap();
        let old = parse();
        fs::write(
            &file,
            "# Current\n\nCurrent evidence newsentinel from the scan.",
        )
        .unwrap();
        let current = parse();
        let db = test_db();
        let sid = create_test_source(&db, tmp.path(), vec![], vec![]);
        // The first writer wins the identity, but not permanently the content.
        let id = db.insert_document(&sid, &old).unwrap();
        let counts = commit_new_documents(&db, &sid, std::slice::from_ref(&current)).unwrap();
        assert_eq!(counts.updated, 1);
        assert_eq!(
            db.get_document_by_path(&current.file_path)
                .unwrap()
                .unwrap(),
            (id.clone(), current.content_hash.clone())
        );
        // In the inverse order the older writer must not revert current content.
        assert_eq!(db.insert_document(&sid, &old).unwrap(), id);
        assert_eq!(
            db.get_document_by_path(&current.file_path)
                .unwrap()
                .unwrap()
                .1,
            current.content_hash
        );
        let conn = db.conn();
        assert_eq!(
            conn.query_row(
                "SELECT COUNT(*) FROM fts_chunks WHERE fts_chunks MATCH 'newsentinel'",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
            1
        );
        assert_eq!(
            conn.query_row(
                "SELECT COUNT(*) FROM fts_chunks WHERE fts_chunks MATCH 'oldsentinel'",
                [],
                |r| r.get::<_, i64>(0)
            )
            .unwrap(),
            0
        );
    }

    #[test]
    fn a_third_file_revision_cannot_be_reported_as_successful_indexing() {
        let tmp = TempDir::new().unwrap();
        let file = tmp.path().join("changing.md");
        let parse = || {
            parse_file(
                &file,
                None,
                #[cfg(feature = "video")]
                None,
                None,
                None,
                None,
            )
            .unwrap()
        };
        fs::write(&file, "# One\n\nFirst content.").unwrap();
        let first = parse();
        fs::write(&file, "# Two\n\nSecond content.").unwrap();
        let second = parse();
        let db = test_db();
        let sid = create_test_source(&db, tmp.path(), vec![], vec![]);
        let id = db.insert_document(&sid, &first).unwrap();
        fs::write(
            &file,
            "# Three\n\nThird content changed during both parses.",
        )
        .unwrap();
        assert!(matches!(
            db.insert_document(&sid, &second),
            Err(CoreError::Conflict(_))
        ));
        assert_eq!(
            db.get_document_by_path(&first.file_path)
                .unwrap()
                .unwrap()
                .0,
            id
        );
    }

    #[test]
    fn prefetch_preserves_case_distinct_document_identities() {
        let tmp = TempDir::new().unwrap();
        let db = test_db();
        let sid = create_test_source(&db, tmp.path(), vec![], vec![]);
        let paths = [
            ("upper-document", tmp.path().join("Foo.md")),
            ("lower-document", tmp.path().join("foo.md")),
        ];
        // Seed persisted identities without requiring machine-wide changes
        // to NTFS case-sensitivity settings in the test runner.
        for (id, path) in &paths {
            db.conn().execute(
                "INSERT INTO documents (id,source_id,path,title,mime_type,file_size,modified_at,content_hash) VALUES (?1,?2,?3,?4,'text/markdown',0,datetime('now'),?4)",
                params![id, sid, path.to_string_lossy(), id],
            ).unwrap();
        }
        let prefetched = db.get_document_paths_for_source(&sid).unwrap();
        assert_eq!(prefetched.len(), 2);
        for (id, path) in paths {
            assert_eq!(
                prefetched[&document_lookup_key(&path.to_string_lossy())].id,
                id
            );
        }
    }

    #[test]
    fn repeated_scan_of_nested_paths_is_unchanged() {
        let tmp = TempDir::new().unwrap();
        fs::create_dir(tmp.path().join("nested")).unwrap();
        fs::write(
            tmp.path().join("nested/evidence.md"),
            "# Nested\n\nOriginal nested evidence needle must be indexed exactly once.",
        )
        .unwrap();
        let db = test_db();
        let sid = create_test_source(&db, tmp.path(), vec![], vec![]);
        assert_eq!(scan_source(&db, &sid).unwrap().files_added, 1);
        let before = db.get_document_paths_for_source(&sid).unwrap();
        let repeated =
            scan_source(&db, &sid).expect("nested Windows paths must match the prefetch identity");
        assert_eq!(repeated.files_skipped, 1);
        assert_eq!(repeated.files_added, 0);
        assert_eq!(
            db.get_document_paths_for_source(&sid)
                .unwrap()
                .values()
                .next()
                .unwrap()
                .id,
            before.values().next().unwrap().id
        );
    }

    #[test]
    fn scan_tolerates_watcher_inserts_after_prefetch() {
        use std::cell::Cell;
        let tmp = TempDir::new().unwrap();
        for i in 0..10 {
            fs::write(
                tmp.path().join(format!("file_{i}.md")),
                format!("# File {i}\n\nConcurrent watcher evidence needle {i} remains searchable."),
            )
            .unwrap();
        }
        let db = test_db();
        let sid = create_test_source(&db, tmp.path(), vec![], vec![]);
        let inserted = Cell::new(false);
        let result = scan_source_with_progress(&db, &sid, |progress| {
            // The scan has classified nine files using its empty prefetch.
            // A watcher commits those same paths before the scan's batch.
            if progress.current == 10 && !inserted.replace(true) {
                for i in 0..10 {
                    ingest_single_file(&db, &sid, &tmp.path().join(format!("file_{i}.md")))
                        .unwrap();
                }
            }
        });
        assert!(
            result.is_ok(),
            "scan must tolerate a concurrent watcher: {result:?}"
        );
        assert!(inserted.get());
        let conn = db.conn();
        let documents: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM documents WHERE source_id=?1",
                [&sid],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(documents, 10);
        let chunks: i64 = conn
            .query_row("SELECT COUNT(*) FROM chunks", [], |r| r.get(0))
            .unwrap();
        assert_eq!(chunks, 10, "duplicate scans must retain one set of chunks");
    }

    #[test]
    fn test_batch_insert_documents() {
        let tmp = TempDir::new().unwrap();
        for i in 0..100 {
            fs::write(
                tmp.path().join(format!("doc_{:03}.md", i)),
                format!(
                    "# Document {i}\n\nThis is test document number {i} with enough \
                     content to pass the minimum chunk size requirement for parsing.",
                ),
            )
            .unwrap();
        }

        let db = test_db();
        let sid = create_test_source(&db, tmp.path(), vec![], vec![]);

        // Parse all files.
        let mut parsed_docs: Vec<crate::parse::ParsedDocument> = Vec::new();
        for entry in fs::read_dir(tmp.path()).unwrap() {
            let path = entry.unwrap().path();
            if path.is_file() {
                parsed_docs.push(
                    parse_file(
                        &path,
                        None,
                        #[cfg(feature = "video")]
                        None,
                        None,
                        None,
                        None,
                    )
                    .unwrap(),
                );
            }
        }
        assert_eq!(parsed_docs.len(), 100);

        let count = batch_insert_documents(&db, &sid, &parsed_docs).unwrap();
        assert_eq!(count, 100);

        // Verify all documents exist.
        for parsed in &parsed_docs {
            let found = db.get_document_by_path(&parsed.file_path).unwrap();
            assert!(
                found.is_some(),
                "Document {} should exist",
                parsed.file_path
            );
        }
    }

    #[test]
    fn test_scan_source_prefetch_many_files() {
        let tmp = TempDir::new().unwrap();
        for i in 0..10 {
            fs::write(
                tmp.path().join(format!("file_{}.md", i)),
                format!(
                    "# File {i}\n\nContent of file number {i} with sufficient text to \
                     pass the minimum chunk size requirement for the parser.",
                ),
            )
            .unwrap();
        }

        let db = test_db();
        let sid = create_test_source(&db, tmp.path(), vec![], vec![]);

        // First scan adds all files.
        let r1 = scan_source(&db, &sid).unwrap();
        assert_eq!(r1.files_added, 10);

        // Second scan — pre-fetched paths/hashes make all lookups skip.
        let r2 = scan_source(&db, &sid).unwrap();
        assert_eq!(r2.files_skipped, 10);
        assert_eq!(r2.files_added, 0);
        assert_eq!(r2.files_updated, 0);
    }

    #[cfg(feature = "video")]
    #[test]
    fn unchanged_media_is_classified_before_any_ffmpeg_work() {
        let tmp = TempDir::new().unwrap();
        let path = tmp.path().join("unchanged.mp4");
        fs::write(
            &path,
            b"invalid video bytes are sufficient for hash preflight",
        )
        .unwrap();
        let path_string = path.to_string_lossy().to_string();
        let hash = hash_file_content(&path).unwrap();
        let existing = HashMap::from([(
            document_lookup_key(&path_string),
            IndexedDocument {
                id: "doc-1".into(),
                scan_file_identity: None,
                content_hash: hash,
                parser_profile: NATIVE_PARSER_PROFILE.into(),
                parsed_hash: String::new(),
                ingestion_fingerprint: "test-profile".into(),
                redaction_profile: privacy::redaction_fingerprint(&PrivacyConfig::default())
                    .unwrap(),
            },
        )]);
        let video = crate::video::VideoConfig {
            enabled: true,
            ffmpeg_path: Some("/definitely/missing/ffmpeg".into()),
            ..crate::video::VideoConfig::default()
        };

        let classification = classify_file(
            &path,
            &existing,
            &PrivacyConfig::default(),
            &privacy::config_fingerprint(&PrivacyConfig::default()).unwrap(),
            Some(&crate::ocr::OcrConfig::default()),
            Some(&video),
            Some(&crate::app_settings::SpeechToTextConfig::default()),
            None,
            None,
            &crate::knowledge_services::KnowledgeServicesConfig::default(),
            "test-profile",
            ScanInput::read(&path),
        )
        .unwrap();

        assert!(matches!(classification, FileClassification::Unchanged));
    }
}
