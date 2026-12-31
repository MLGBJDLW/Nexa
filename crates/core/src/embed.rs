//! TF-IDF embedding module for local vector search.
//!
//! Provides a trait-based pluggable embedder design with a concrete
//! TF-IDF implementation that requires no external services.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use rusqlite::params;
use serde::{Deserialize, Serialize};

use crate::db::Database;
use crate::error::CoreError;

// ── Embedder Config ─────────────────────────────────────────────────

/// Persisted configuration that determines which embedder the application
/// uses and how it's parameterised.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmbedderConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connection_id: Option<String>,
    /// `"local"` | `"api"` | `"tfidf"`
    pub provider: String,
    pub api_key: String,
    pub api_base_url: String,
    pub api_model: String,
    pub model_path: String,
    pub vector_dimensions: u32,
    /// Which local ONNX model to use. Defaults to `"MultilingualMiniLM"`.
    #[serde(default)]
    pub local_model: String,
}

pub(crate) fn write_embedder_config(
    conn: &rusqlite::Connection,
    config: &EmbedderConfig,
) -> Result<(), CoreError> {
    if config.provider == "api" {
        if let Some(model) = crate::embedding_provider_catalog::find_embedding_model(
            &config.api_base_url,
            &config.api_model,
        ) {
            model.ensure_available()?;
        }
    }
    let pairs: &[(&str, String)] = &[
        ("provider", config.provider.clone()),
        (
            "connection_id",
            config.connection_id.clone().unwrap_or_default(),
        ),
        (
            "api_key",
            if config.connection_id.is_some() {
                String::new()
            } else {
                crate::crypto::encrypt_api_key(&config.api_key)?
            },
        ),
        ("api_base_url", config.api_base_url.clone()),
        ("api_model", config.api_model.clone()),
        ("model_path", config.model_path.clone()),
        ("vector_dimensions", config.vector_dimensions.to_string()),
        ("local_model", config.local_model.clone()),
    ];
    for (key, value) in pairs {
        conn.execute(
            "INSERT INTO embedder_config (key, value)
                 VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
    }
    Ok(())
}

impl Default for EmbedderConfig {
    fn default() -> Self {
        Self {
            connection_id: None,
            provider: "local".into(),
            api_key: String::new(),
            api_base_url: "https://api.openai.com/v1".into(),
            api_model: "text-embedding-3-small".into(),
            model_path: String::new(),
            vector_dimensions: 384,
            local_model: LocalEmbeddingModel::default().to_config_str().to_string(),
        }
    }
}

impl EmbedderConfig {
    pub(crate) fn max_chunk_chars(&self) -> Option<usize> {
        let existing = self.local_embedding_model().max_chunk_chars().max(1500);
        match self.provider.as_str() {
            "local" => Some(existing),
            "api" => crate::embedding_provider_catalog::find_embedding_model(
                &self.api_base_url,
                &self.api_model,
            )
            .map(|model| {
                // Keep every split chunk within both serving limits. Reserve
                // template tokens and budget four UTF-8 bytes per character.
                let token_bound = model
                    .effective_input_tokens
                    .map(|tokens| (tokens.saturating_sub(64) / 4).clamp(1, 2000))
                    .unwrap_or(existing);
                token_bound.min(model.max_input_characters.unwrap_or(usize::MAX))
            })
            .or(Some(existing)),
            _ => Some(existing),
        }
    }

    /// Parse the `local_model` field into a [`LocalEmbeddingModel`].
    pub fn local_embedding_model(&self) -> LocalEmbeddingModel {
        LocalEmbeddingModel::from_config_str(&self.local_model)
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EmbeddingIndexStatus {
    pub total_chunks: usize,
    pub indexed_chunks: usize,
    pub legacy_chunks: usize,
    pub needs_rebuild: bool,
}

/// Create the appropriate embedder based on an [`EmbedderConfig`].
///
/// - `"local"` → [`OnnxEmbedder`] (downloads model on first use)
/// - `"api"`   → [`ApiEmbedder`] (OpenAI-compatible)
/// - `"tfidf"` → returns an error; TF-IDF requires corpus-based
///   construction via [`TfIdfEmbedder::build_from_corpus`] so this
///   factory cannot create one directly. Callers should handle TF-IDF
///   separately.
pub fn create_embedder(config: &EmbedderConfig) -> Result<Arc<dyn Embedder>, CoreError> {
    create_embedder_with_limits(config, EmbeddingRuntimeLimits::default())
}

/// Resource limits applied while constructing an embedding runtime.
///
/// Embedding is background work in the desktop application. Keeping its ONNX
/// thread pool deliberately small prevents a single indexing job from
/// starving the agent runtime and renderer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EmbeddingRuntimeLimits {
    pub max_intra_threads: usize,
}

impl Default for EmbeddingRuntimeLimits {
    fn default() -> Self {
        Self {
            max_intra_threads: 2,
        }
    }
}

#[cfg(feature = "local-embeddings")]
struct LocalRuntime {
    dir: PathBuf,
    model: LocalEmbeddingModel,
    limits: EmbeddingRuntimeLimits,
    files: [Option<(u64, Option<std::time::SystemTime>)>; 2],
    embedder: Arc<OnnxEmbedder>,
}

#[cfg(feature = "local-embeddings")]
static LOCAL_RUNTIME: std::sync::Mutex<Option<LocalRuntime>> = std::sync::Mutex::new(None);

#[cfg(feature = "local-embeddings")]
fn local_model_directory(
    config: &EmbedderConfig,
    model: &LocalEmbeddingModel,
) -> Result<PathBuf, CoreError> {
    if config.model_path.is_empty() {
        default_model_dir_for(model)
    } else {
        Ok(PathBuf::from(&config.model_path))
    }
}

#[cfg(feature = "local-embeddings")]
pub(crate) fn release_unused_local_runtime(config: &EmbedderConfig) {
    let mut cache = LOCAL_RUNTIME.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(cached) = cache.as_ref() {
        let model = config.local_embedding_model();
        if config.provider != "local"
            || cached.model != model
            || local_model_directory(config, &model).ok().as_ref() != Some(&cached.dir)
        {
            *cache = None;
        }
    }
}

/// Create an embedder with explicit runtime resource limits.
pub fn create_embedder_with_limits(
    config: &EmbedderConfig,
    _limits: EmbeddingRuntimeLimits,
) -> Result<Arc<dyn Embedder>, CoreError> {
    match config.provider.as_str() {
        "local" => {
            #[cfg(not(feature = "local-embeddings"))]
            {
                tracing::warn!(
                    "local embeddings are disabled at compile time; falling back to TF-IDF"
                );
                Ok(Arc::new(TfIdfEmbedder::build_from_corpus(&[])))
            }
            #[cfg(feature = "local-embeddings")]
            {
                let model = config.local_embedding_model();
                let dir = local_model_directory(config, &model)?;
                let mut cache = LOCAL_RUNTIME.lock().unwrap_or_else(|e| e.into_inner());
                let files = ["model.onnx", "tokenizer.json"].map(|name| {
                    let metadata = std::fs::metadata(dir.join(name)).ok()?;
                    metadata
                        .is_file()
                        .then(|| (metadata.len(), metadata.modified().ok()))
                });
                if files.iter().all(Option::is_some) {
                    if let Some(cached) = cache.as_ref() {
                        if cached.dir == dir
                            && cached.model == model
                            && cached.limits == _limits
                            && cached.files == files
                        {
                            return Ok(cached.embedder.clone());
                        }
                    }
                    // Release the previous session before loading a different model.
                    *cache = None;
                    let embedder = Arc::new(OnnxEmbedder::new_with_limits(
                        Some(dir.clone()),
                        model.clone(),
                        _limits,
                    )?);
                    *cache = Some(LocalRuntime {
                        dir,
                        model,
                        limits: _limits,
                        files,
                        embedder: embedder.clone(),
                    });
                    Ok(embedder)
                } else {
                    *cache = None;
                    tracing::warn!(
                        "ONNX model not available, falling back to TF-IDF — \
                     search quality will be degraded. \
                     Download the model in Settings."
                    );
                    Ok(Arc::new(TfIdfEmbedder::build_from_corpus(&[])))
                }
            }
        }
        "api" => {
            let base_url = if config.api_base_url.is_empty() {
                None
            } else {
                Some(config.api_base_url.clone())
            };
            let model = if config.api_model.is_empty() {
                None
            } else {
                Some(config.api_model.clone())
            };
            let dims = if config.vector_dimensions > 0 {
                Some(config.vector_dimensions as usize)
            } else {
                None
            };
            let embedder = ApiEmbedder::new(config.api_key.clone(), base_url, model, dims)?;
            Ok(Arc::new(embedder))
        }
        "tfidf" => Err(CoreError::InvalidInput(
            "TF-IDF embedder requires corpus construction; use embed_source() directly".into(),
        )),
        other => Err(CoreError::InvalidInput(format!(
            "Unknown embedder provider: {other}"
        ))),
    }
}

/// Check whether the local ONNX model files exist in the default (or given) directory.
pub fn check_local_model_exists(model_path: Option<&str>) -> bool {
    check_local_model_exists_for(model_path, &LocalEmbeddingModel::default())
}

/// Check whether a specific local ONNX model's files exist.
pub fn check_local_model_exists_for(model_path: Option<&str>, model: &LocalEmbeddingModel) -> bool {
    let dir = match model_path {
        Some(p) if !p.is_empty() => PathBuf::from(p),
        _ => match default_model_dir_for(model) {
            Ok(d) => d,
            Err(_) => return false,
        },
    };
    dir.join("model.onnx").is_file() && dir.join("tokenizer.json").is_file()
}

/// Remove only files owned by the local embedding model. A custom directory may
/// contain unrelated files; never recursively remove it. Report the exact failed
/// file (including Windows sharing violations) instead of claiming deletion.
pub fn delete_local_model_for(
    model_path: Option<&str>,
    model: &LocalEmbeddingModel,
) -> Result<(), CoreError> {
    let dir = match model_path.filter(|path| !path.trim().is_empty()) {
        Some(path) => PathBuf::from(path),
        None => default_model_dir_for(model)?,
    };
    // Serialize deletion with construction, including custom paths shared
    // between model presets. Active callers retain their own session handle.
    #[cfg(feature = "local-embeddings")]
    let mut cache = LOCAL_RUNTIME.lock().unwrap_or_else(|e| e.into_inner());
    #[cfg(feature = "local-embeddings")]
    if cache.as_ref().is_some_and(|cached| cached.dir == dir) {
        *cache = None;
    }
    for filename in ["model.onnx", "tokenizer.json"] {
        let path = dir.join(filename);
        match std::fs::remove_file(&path) {
            Ok(()) => (),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
            Err(error) => {
                return Err(CoreError::Embedding(format!(
                    "Cannot delete {}: {error}. Stop indexing or other model operations and retry.",
                    path.display()
                )));
            }
        }
    }
    // Removing an empty managed/custom directory is optional. Another task may
    // create an unrelated file between the removals; retain it without failure.
    if dir.is_dir() && std::fs::read_dir(&dir)?.next().is_none() {
        match std::fs::remove_dir(&dir) {
            Ok(()) => (),
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::DirectoryNotEmpty
                ) => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

/// Download the local ONNX model files to the default (or given) directory.
pub fn download_local_model(model_path: Option<&str>) -> Result<(), CoreError> {
    download_local_model_for(model_path, &LocalEmbeddingModel::default())
}

/// Download a specific local ONNX model's files.
pub fn download_local_model_for(
    model_path: Option<&str>,
    model: &LocalEmbeddingModel,
) -> Result<(), CoreError> {
    download_local_model_for_with_progress(
        model_path,
        model,
        "https://hf-mirror.com",
        |_| {},
        &AtomicBool::new(false),
    )
}

/// Progress information emitted during model download.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadProgress {
    pub filename: String,
    pub bytes_downloaded: u64,
    pub total_bytes: Option<u64>,
    pub file_index: usize,
    pub total_files: usize,
}

/// Download a specific local ONNX model's files, reporting progress via a callback.
pub fn download_local_model_for_with_progress(
    model_path: Option<&str>,
    model: &LocalEmbeddingModel,
    hf_mirror_base: &str,
    on_progress: impl Fn(DownloadProgress),
    cancel: &AtomicBool,
) -> Result<(), CoreError> {
    let dir = match model_path {
        Some(p) if !p.is_empty() => PathBuf::from(p),
        _ => default_model_dir_for(model)?,
    };
    download_model_files_with_progress(&dir, model, hf_mirror_base, on_progress, cancel)
}

// ── Embedder trait ──────────────────────────────────────────────────

/// Pluggable embedding interface.
pub trait Embedder: Send + Sync {
    /// Human-readable model identifier (e.g. `"tfidf-v1"`).
    fn model_name(&self) -> &str;

    /// Storage/search identity; distinct endpoints or preprocessing must not
    /// share vectors merely because they advertise the same model name.
    fn vector_space_id(&self) -> &str {
        self.model_name()
    }

    /// Dimensionality of the output vectors.
    fn dimensions(&self) -> usize;

    /// Embed a single text into a dense vector.
    fn embed(&self, text: &str) -> Result<Vec<f32>, CoreError>;

    /// Embed a batch of texts.
    fn embed_batch(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>, CoreError>;

    /// Embed a search query. Models with asymmetric query/document prompts
    /// can override this while symmetric embedders keep the default behavior.
    fn embed_query(&self, text: &str) -> Result<Vec<f32>, CoreError> {
        self.embed(text)
    }

    /// Embed documents for indexing.
    fn embed_documents(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>, CoreError> {
        self.embed_batch(texts)
    }
}

// ── TF-IDF Embedder ─────────────────────────────────────────────────

/// Maximum vocabulary size (and therefore vector dimensionality).
const MAX_DIMENSIONS: usize = 2048;

/// Basic English stop words filtered during tokenization.
const STOP_WORDS: &[&str] = &[
    "a", "an", "and", "are", "as", "at", "be", "but", "by", "for", "from", "had", "has", "have",
    "he", "her", "his", "how", "if", "in", "into", "is", "it", "its", "me", "my", "no", "nor",
    "not", "of", "on", "or", "our", "out", "own", "she", "so", "than", "that", "the", "their",
    "them", "then", "there", "these", "they", "this", "to", "too", "up", "us", "very", "was", "we",
    "were", "what", "when", "where", "which", "who", "whom", "why", "will", "with", "would", "you",
    "your",
];

/// TF-IDF based embedder that builds a vocabulary from a corpus.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TfIdfEmbedder {
    pub vocabulary: HashMap<String, usize>,
    pub idf: Vec<f32>,
    pub dimensions: usize,
}

impl TfIdfEmbedder {
    /// Build a new embedder from a corpus of documents.
    ///
    /// 1. Tokenizes every document.
    /// 2. Selects the top `MAX_DIMENSIONS` most frequent terms as vocabulary.
    /// 3. Computes IDF for each term.
    pub fn build_from_corpus(documents: &[&str]) -> Self {
        let total_docs = documents.len() as f32;

        // Tokenize all documents.
        let tokenized: Vec<Vec<String>> = documents.iter().map(|d| tokenize(d)).collect();

        // Count total occurrences of each term across all documents.
        let mut global_freq: HashMap<String, usize> = HashMap::new();
        // Count how many documents contain each term (for IDF).
        let mut doc_freq: HashMap<String, usize> = HashMap::new();

        for tokens in &tokenized {
            for token in tokens {
                *global_freq.entry(token.clone()).or_insert(0) += 1;
            }
            // Unique terms in this document.
            let unique: HashSet<&String> = tokens.iter().collect();
            for term in unique {
                *doc_freq.entry(term.clone()).or_insert(0) += 1;
            }
        }

        // Sort by frequency descending, take top MAX_DIMENSIONS.
        let mut freq_list: Vec<(String, usize)> = global_freq.into_iter().collect();
        freq_list.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        freq_list.truncate(MAX_DIMENSIONS);

        let dimensions = freq_list.len();
        let mut vocabulary = HashMap::with_capacity(dimensions);
        let mut idf = Vec::with_capacity(dimensions);

        for (idx, (term, _)) in freq_list.iter().enumerate() {
            vocabulary.insert(term.clone(), idx);
            let df = *doc_freq.get(term).unwrap_or(&0) as f32;
            idf.push((total_docs / (1.0 + df)).ln());
        }

        Self {
            vocabulary,
            idf,
            dimensions,
        }
    }

    /// Reconstruct an embedder from a previously saved vocabulary and IDF.
    pub fn from_vocabulary(vocabulary: HashMap<String, usize>, idf: Vec<f32>) -> Self {
        let dimensions = vocabulary.len();
        Self {
            vocabulary,
            idf,
            dimensions,
        }
    }
}

impl Embedder for TfIdfEmbedder {
    fn model_name(&self) -> &str {
        "tfidf-v1"
    }

    fn dimensions(&self) -> usize {
        self.dimensions
    }

    fn embed(&self, text: &str) -> Result<Vec<f32>, CoreError> {
        if self.dimensions == 0 {
            return Ok(vec![]);
        }

        let tokens = tokenize(text);
        if tokens.is_empty() {
            return Ok(vec![0.0; self.dimensions]);
        }

        // Compute term frequency for this text.
        let mut tf_counts: HashMap<&str, f32> = HashMap::new();
        let total_tokens = tokens.len() as f32;
        for tok in &tokens {
            *tf_counts.entry(tok.as_str()).or_insert(0.0) += 1.0;
        }

        // Build TF-IDF vector.
        let mut vector = vec![0.0f32; self.dimensions];
        for (term, &count) in &tf_counts {
            if let Some(&idx) = self.vocabulary.get(*term) {
                let tf = count / total_tokens;
                vector[idx] = tf * self.idf[idx];
            }
        }

        // L2 normalize.
        l2_normalize(&mut vector);
        Ok(vector)
    }

    fn embed_batch(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>, CoreError> {
        texts.iter().map(|t| self.embed(t)).collect()
    }
}

// ── Tokenization ────────────────────────────────────────────────────

/// Tokenize text into lowercase terms.
///
/// - Splits on non-alphanumeric boundaries.
/// - Keeps individual CJK characters as tokens.
/// - Removes English tokens shorter than 2 characters.
/// - Filters common English stop words.
fn tokenize(text: &str) -> Vec<String> {
    let stop: HashSet<&str> = STOP_WORDS.iter().copied().collect();
    let lower = text.to_lowercase();
    let mut tokens = Vec::new();
    let mut current = String::new();

    for ch in lower.chars() {
        if is_cjk(ch) {
            // Flush any accumulated ASCII word.
            if !current.is_empty() {
                push_if_valid(&mut tokens, &current, &stop);
                current.clear();
            }
            // Each CJK character is its own token.
            tokens.push(ch.to_string());
        } else if ch.is_alphanumeric() {
            current.push(ch);
        } else {
            // Separator — flush current word.
            if !current.is_empty() {
                push_if_valid(&mut tokens, &current, &stop);
                current.clear();
            }
        }
    }
    // Flush trailing word.
    if !current.is_empty() {
        push_if_valid(&mut tokens, &current, &stop);
    }

    tokens
}

/// Push a token if it passes length and stop-word filters.
fn push_if_valid(tokens: &mut Vec<String>, word: &str, stop: &HashSet<&str>) {
    if word.len() >= 2 && !stop.contains(word) {
        tokens.push(word.to_owned());
    }
}

/// Returns `true` if the character is in the CJK Unified Ideographs block.
fn is_cjk(ch: char) -> bool {
    matches!(ch as u32,
        0x4E00..=0x9FFF   // CJK Unified Ideographs
        | 0x3400..=0x4DBF // Extension A
        | 0xF900..=0xFAFF // Compatibility Ideographs
    )
}

// ── Vector utilities ────────────────────────────────────────────────

/// L2 (Euclidean) normalize a vector in place.
fn l2_normalize(v: &mut [f32]) {
    let norm = vector_norm(v);
    if norm > 0.0 {
        for x in v.iter_mut() {
            *x /= norm;
        }
    }
}

pub(crate) fn vector_norm(vector: &[f32]) -> f32 {
    vector.iter().map(|x| x * x).sum::<f32>().sqrt()
}

/// Cosine similarity between two vectors.
///
/// Returns 0.0 if either vector has zero magnitude.
pub fn cosine_similarity(a: &[f32], b: &[f32]) -> f32 {
    debug_assert_eq!(a.len(), b.len(), "vectors must have equal length");
    let dot: f32 = a.iter().zip(b.iter()).map(|(x, y)| x * y).sum();
    let norm_a = vector_norm(a);
    let norm_b = vector_norm(b);
    if norm_a == 0.0 || norm_b == 0.0 {
        return 0.0;
    }
    dot / (norm_a * norm_b)
}

/// Serialize an f32 vector to a little-endian byte blob (for SQLite BLOB).
pub fn vector_to_blob(vec: &[f32]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(vec.len() * 4);
    for &v in vec {
        bytes.extend_from_slice(&v.to_le_bytes());
    }
    bytes
}

/// Deserialize a little-endian byte blob back into an f32 vector.
pub fn blob_to_vector(blob: &[u8]) -> Vec<f32> {
    blob.as_chunks::<4>()
        .0
        .iter()
        .map(|chunk| f32::from_le_bytes(*chunk))
        .collect()
}

// ── Database operations ─────────────────────────────────────────────

const UPSERT_EMBEDDING: &str =
    "INSERT INTO embeddings (id, chunk_id, model, vector, dimensions, vector_norm, norm_revision)
     VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0)
     ON CONFLICT(chunk_id, model) DO UPDATE SET
        revision = embeddings.revision + 1, norm_revision = embeddings.revision + 1,
        vector = excluded.vector, vector_norm = excluded.vector_norm,
        dimensions = excluded.dimensions, created_at = datetime('now')";

impl Database {
    /// Store (upsert) a vector embedding for a chunk.
    /// Prefer [`Database::batch_store_embeddings`] for bulk indexing.
    pub fn store_embedding(
        &self,
        chunk_id: &str,
        model: &str,
        vector: &[f32],
    ) -> Result<(), CoreError> {
        self.store_vectors(std::iter::once((chunk_id, model, vector)))
    }

    /// Store multiple embeddings in a single transaction for bulk operations.
    ///
    /// Much faster than calling `store_embedding` in a loop, as SQLite
    /// transactions are expensive per-call.
    pub fn batch_store_embeddings(
        &self,
        embeddings: &[(String, String, Vec<f32>)],
    ) -> Result<(), CoreError> {
        self.store_vectors(
            embeddings
                .iter()
                .map(|(chunk, model, v)| (chunk.as_str(), model.as_str(), v.as_slice())),
        )
    }

    fn store_vectors<'a>(
        &self,
        vectors: impl Iterator<Item = (&'a str, &'a str, &'a [f32])>,
    ) -> Result<(), CoreError> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        let mut statement = tx.prepare_cached(UPSERT_EMBEDDING)?;
        let mut index = tx.prepare_cached(
            "UPDATE embedding_search_codes SET code=?3 WHERE model=?1 AND chunk_id=?2",
        )?;
        for (chunk_id, model, vector) in vectors {
            let blob = vector_to_blob(vector);
            let id = uuid::Uuid::new_v4().to_string();
            let norm = vector_norm(vector);
            statement.execute(rusqlite::params![
                id,
                chunk_id,
                model,
                blob,
                vector.len() as i64,
                norm
            ])?;
            index.execute(rusqlite::params![
                model,
                chunk_id,
                crate::search::quantized::pack(vector, norm)
            ])?;
        }
        drop(index);
        drop(statement);
        tx.commit()?;
        crate::vector_store::notify_sync();
        Ok(())
    }

    /// Retrieve the embedding vector for a specific chunk + model.
    pub fn get_embedding(
        &self,
        chunk_id: &str,
        model: &str,
    ) -> Result<Option<Vec<f32>>, CoreError> {
        let conn = self.conn();
        let mut stmt =
            conn.prepare("SELECT vector FROM embeddings WHERE chunk_id = ?1 AND model = ?2")?;
        let mut rows = stmt.query(rusqlite::params![chunk_id, model])?;
        match rows.next()? {
            Some(row) => {
                let blob: Vec<u8> = row.get(0)?;
                Ok(Some(blob_to_vector(&blob)))
            }
            None => Ok(None),
        }
    }

    pub fn has_embeddings_for_space(&self, space: &str) -> Result<bool, CoreError> {
        Ok(self.conn().query_row(
            "SELECT EXISTS(SELECT 1 FROM embeddings WHERE model = ?1)",
            [space],
            |row| row.get(0),
        )?)
    }

    pub fn embedding_index_status(
        &self,
        config: &EmbedderConfig,
    ) -> Result<EmbeddingIndexStatus, CoreError> {
        let total_chunks = self.count_all_chunks()?;
        let conn = self.conn();
        let space = ApiEmbedder::configured_space_id(config);
        let indexed_chunks: usize = conn.query_row(
            "SELECT COUNT(*) FROM embeddings WHERE model = ?1",
            [&space],
            |row| row.get(0),
        )?;
        let legacy_model = if config.api_model.is_empty() {
            "text-embedding-3-small"
        } else {
            config.api_model.trim()
        };
        let legacy_chunks = conn.query_row(
            "SELECT COUNT(*) FROM embeddings WHERE model = ?1",
            [legacy_model],
            |row| row.get(0),
        )?;
        Ok(EmbeddingIndexStatus {
            total_chunks,
            indexed_chunks,
            legacy_chunks,
            needs_rebuild: indexed_chunks < total_chunks,
        })
    }

    /// Retrieve all embeddings for a given model as `(chunk_id, vector)` pairs.
    pub fn get_all_embeddings(&self, model: &str) -> Result<Vec<(String, Vec<f32>)>, CoreError> {
        let conn = self.conn();
        let mut stmt = conn.prepare("SELECT chunk_id, vector FROM embeddings WHERE model = ?1")?;
        let rows = stmt.query_map(rusqlite::params![model], |row| {
            let chunk_id: String = row.get(0)?;
            let blob: Vec<u8> = row.get(1)?;
            Ok((chunk_id, blob))
        })?;

        let mut results = Vec::new();
        for row in rows {
            let (chunk_id, blob) = row?;
            results.push((chunk_id, blob_to_vector(&blob)));
        }
        Ok(results)
    }

    /// Delete all embeddings belonging to chunks of a given document.
    pub fn delete_embeddings_for_document(&self, document_id: &str) -> Result<(), CoreError> {
        let conn = self.conn();
        conn.execute(
            "DELETE FROM embeddings WHERE chunk_id IN (
                SELECT id FROM chunks WHERE document_id = ?1
            )",
            rusqlite::params![document_id],
        )?;
        Ok(())
    }

    /// Read the [`EmbedderConfig`] from the `embedder_config` key-value table.
    ///
    /// Returns `EmbedderConfig::default()` if the table does not exist or
    /// no rows are present.
    pub fn get_embedder_config(&self) -> Result<EmbedderConfig, CoreError> {
        let conn = self.conn();

        let table_exists: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='embedder_config')",
            [],
            |row| row.get(0),
        )?;
        if !table_exists {
            return Ok(EmbedderConfig::default());
        }

        let mut stmt = conn.prepare("SELECT key, value FROM embedder_config")?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;

        let mut config = EmbedderConfig::default();
        for row in rows {
            let (key, value) = row?;
            match key.as_str() {
                "provider" => config.provider = value,
                "api_key" => {
                    config.api_key = crate::crypto::decrypt_api_key(&value).unwrap_or(value);
                }
                "connection_id" if !value.is_empty() => config.connection_id = Some(value),
                "api_base_url" => config.api_base_url = value,
                "api_model" => config.api_model = value,
                "model_path" => config.model_path = value,
                "vector_dimensions" => {
                    config.vector_dimensions = value.parse::<u32>().unwrap_or(384);
                }
                "local_model" => config.local_model = value,
                _ => {} // ignore unknown keys for forward compat
            }
        }
        Ok(config)
    }

    /// Persist an [`EmbedderConfig`] to the `embedder_config` key-value table.
    pub fn save_embedder_config(&self, config: &EmbedderConfig) -> Result<(), CoreError> {
        let mut conn = self.conn();
        let transaction = conn.transaction()?;
        write_embedder_config(&transaction, config)?;
        transaction.commit()?;
        drop(conn);
        #[cfg(feature = "local-embeddings")]
        release_unused_local_runtime(config);
        Ok(())
    }

    /// Construct an execution copy without materializing a connection key in settings.
    pub fn runtime_embedder_config(&self) -> Result<EmbedderConfig, CoreError> {
        let mut config = self.get_embedder_config()?;
        self.resolve_embedder_credential(&mut config)?;
        Ok(config)
    }

    /// Persist the embedder's vocabulary and IDF so it can be restored later.
    ///
    /// Uses a lightweight `model_state` table (auto-created on first call).
    pub fn save_embedder_state(
        &self,
        model: &str,
        vocabulary: &HashMap<String, usize>,
        idf: &[f32],
    ) -> Result<(), CoreError> {
        let conn = self.conn();
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS model_state (
                model TEXT PRIMARY KEY,
                vocab_json TEXT NOT NULL,
                idf_json TEXT NOT NULL,
                updated_at TEXT NOT NULL DEFAULT (datetime('now'))
            )",
        )?;
        let vocab_json = serde_json::to_string(vocabulary)?;
        let idf_json = serde_json::to_string(idf)?;
        conn.execute(
            "INSERT INTO model_state (model, vocab_json, idf_json)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(model) DO UPDATE SET
                vocab_json = excluded.vocab_json,
                idf_json = excluded.idf_json,
                updated_at = datetime('now')",
            rusqlite::params![model, vocab_json, idf_json],
        )?;
        Ok(())
    }

    /// Load a previously saved embedder state.
    ///
    /// Returns `None` if the model has never been saved.
    #[allow(clippy::type_complexity)]
    pub fn load_embedder_state(
        &self,
        model: &str,
    ) -> Result<Option<(HashMap<String, usize>, Vec<f32>)>, CoreError> {
        let conn = self.conn();
        // Table might not exist yet.
        let table_exists: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='model_state')",
            [],
            |row| row.get(0),
        )?;
        if !table_exists {
            return Ok(None);
        }

        let mut stmt =
            conn.prepare("SELECT vocab_json, idf_json FROM model_state WHERE model = ?1")?;
        let mut rows = stmt.query(rusqlite::params![model])?;
        match rows.next()? {
            Some(row) => {
                let vocab_json: String = row.get(0)?;
                let idf_json: String = row.get(1)?;
                let vocabulary: HashMap<String, usize> = serde_json::from_str(&vocab_json)?;
                let idf: Vec<f32> = serde_json::from_str(&idf_json)?;
                Ok(Some((vocabulary, idf)))
            }
            None => Ok(None),
        }
    }
}

// ── Local Embedding Model Selection ──────────────────────────────────

/// Selectable local ONNX embedding model.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub enum LocalEmbeddingModel {
    /// ~46 MB, 384-dim, 50+ languages. Default, fast.
    #[default]
    MultilingualMiniLM,
    /// ~470 MB, 768-dim, 100+ languages. Balanced legacy option.
    MultilingualE5Base,
    /// ~614 MB INT8, 1024-dim, 100+ languages. 32K-capable; capped to 8K here.
    Qwen3Embedding06B,
}

impl LocalEmbeddingModel {
    pub fn model_name(&self) -> &str {
        match self {
            Self::MultilingualMiniLM => "paraphrase-multilingual-MiniLM-L12-v2",
            Self::MultilingualE5Base => "multilingual-e5-base",
            Self::Qwen3Embedding06B => "Qwen3-Embedding-0.6B",
        }
    }

    pub fn dimensions(&self) -> usize {
        match self {
            Self::MultilingualMiniLM => 384,
            Self::MultilingualE5Base => 768,
            Self::Qwen3Embedding06B => 1024,
        }
    }

    pub fn max_length(&self) -> usize {
        match self {
            Self::MultilingualMiniLM => 128,
            Self::MultilingualE5Base => 512,
            Self::Qwen3Embedding06B => 8192,
        }
    }

    pub fn model_url(&self) -> &str {
        match self {
            Self::MultilingualMiniLM => "https://huggingface.co/sentence-transformers/paraphrase-multilingual-MiniLM-L12-v2/resolve/main/onnx/model.onnx",
            Self::MultilingualE5Base => "https://huggingface.co/intfloat/multilingual-e5-base/resolve/main/onnx/model.onnx",
            Self::Qwen3Embedding06B => "https://huggingface.co/onnx-community/Qwen3-Embedding-0.6B-ONNX/resolve/main/onnx/model_quantized.onnx",
        }
    }

    pub fn tokenizer_url(&self) -> &str {
        match self {
            Self::MultilingualMiniLM => "https://huggingface.co/sentence-transformers/paraphrase-multilingual-MiniLM-L12-v2/resolve/main/tokenizer.json",
            Self::MultilingualE5Base => "https://huggingface.co/intfloat/multilingual-e5-base/resolve/main/tokenizer.json",
            Self::Qwen3Embedding06B => "https://huggingface.co/onnx-community/Qwen3-Embedding-0.6B-ONNX/resolve/main/tokenizer.json",
        }
    }

    /// Conservative max chars per chunk: ~3 chars/token for multilingual safety (CJK).
    pub fn max_chunk_chars(&self) -> usize {
        match self {
            Self::Qwen3Embedding06B => 6000,
            _ => self.max_length() * 3,
        }
    }

    /// Parse from string stored in DB / config.
    pub fn from_config_str(s: &str) -> Self {
        match s {
            "multilingual-e5-base" | "MultilingualE5Base" => Self::MultilingualE5Base,
            "Qwen3-Embedding-0.6B" | "Qwen3Embedding06B" => Self::Qwen3Embedding06B,
            _ => Self::MultilingualMiniLM, // default
        }
    }

    /// String suitable for storing in config.
    pub fn to_config_str(&self) -> &str {
        match self {
            Self::MultilingualMiniLM => "MultilingualMiniLM",
            Self::MultilingualE5Base => "MultilingualE5Base",
            Self::Qwen3Embedding06B => "Qwen3Embedding06B",
        }
    }
}

#[cfg(feature = "local-embeddings")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EmbeddingInputKind {
    Query,
    Document,
}

#[cfg(feature = "local-embeddings")]
fn prepare_embedding_input(
    model: &LocalEmbeddingModel,
    kind: EmbeddingInputKind,
    text: &str,
) -> String {
    match (model, kind) {
        (LocalEmbeddingModel::MultilingualE5Base, EmbeddingInputKind::Query) => {
            format!("query: {text}")
        }
        (LocalEmbeddingModel::MultilingualE5Base, EmbeddingInputKind::Document) => {
            format!("passage: {text}")
        }
        (LocalEmbeddingModel::Qwen3Embedding06B, EmbeddingInputKind::Query) => format!(
            "Instruct: Given a web search query, retrieve relevant passages that answer the query\nQuery:{text}"
        ),
        _ => text.to_string(),
    }
}

/// Public constant: default ONNX model name used for embedding lookup.
/// This now delegates to `LocalEmbeddingModel::default().model_name()`
/// but callers that import the constant directly can still work.
pub const ONNX_MODEL_NAME: &str = "paraphrase-multilingual-MiniLM-L12-v2";

/// ONNX-based sentence embedder with configurable model selection.
///
/// Produces L2-normalized embeddings suitable for semantic similarity
/// search.  Model files are downloaded from HuggingFace on first use
/// and cached locally.
#[cfg(feature = "local-embeddings")]
pub struct OnnxEmbedder {
    session: std::sync::Mutex<ort::session::Session>,
    tokenizer: tokenizers::Tokenizer,
    model: LocalEmbeddingModel,
}

#[cfg(feature = "local-embeddings")]
impl OnnxEmbedder {
    /// Create a new ONNX embedder.
    ///
    /// If `model_dir` is `None`, uses the default cache path at
    /// `<data_dir>/<APP_DIR>/models/<model_name>/`.
    /// Downloads model files from HuggingFace when not already present.
    pub fn new(model_dir: Option<PathBuf>, model: LocalEmbeddingModel) -> Result<Self, CoreError> {
        Self::new_with_limits(model_dir, model, EmbeddingRuntimeLimits::default())
    }

    /// Create a new ONNX embedder with a bounded intra-op thread pool.
    pub fn new_with_limits(
        model_dir: Option<PathBuf>,
        model: LocalEmbeddingModel,
        limits: EmbeddingRuntimeLimits,
    ) -> Result<Self, CoreError> {
        let dir = match model_dir {
            Some(d) => d,
            None => default_model_dir_for(&model)?,
        };

        let model_path = dir.join("model.onnx");
        let tokenizer_path = dir.join("tokenizer.json");

        if !model_path.exists() || !tokenizer_path.exists() {
            return Err(CoreError::Embedding(
                "ONNX model not downloaded. Please download the model \
                 in Settings before using local embeddings."
                    .into(),
            ));
        }

        let available_threads = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1);
        let num_threads = limits.max_intra_threads.max(1).min(available_threads);
        tracing::info!(
            "Loading ONNX model from {} (intra_threads={})",
            model_path.display(),
            num_threads
        );
        let session = ort::session::Session::builder()
            .map_err(|e| CoreError::Embedding(format!("session builder: {e}")))?
            .with_intra_threads(num_threads)
            .map_err(|e| CoreError::Embedding(format!("set intra threads: {e}")))?
            .commit_from_file(&model_path)
            .map_err(|e| CoreError::Embedding(format!("load ONNX model: {e}")))?;

        tracing::info!("Loading tokenizer from {}", tokenizer_path.display());
        let mut tokenizer = tokenizers::Tokenizer::from_file(&tokenizer_path)
            .map_err(|e| CoreError::Embedding(format!("load tokenizer: {e}")))?;

        tokenizer
            .with_truncation(Some(tokenizers::TruncationParams {
                max_length: model.max_length(),
                ..Default::default()
            }))
            .map_err(|e| CoreError::Embedding(format!("set truncation: {e}")))?;

        let mut padding = tokenizer.get_padding().cloned().unwrap_or_default();
        if model == LocalEmbeddingModel::Qwen3Embedding06B {
            padding.direction = tokenizers::PaddingDirection::Left;
            if let Some((token, id)) = ["<|endoftext|>", "<|im_end|>"]
                .into_iter()
                .find_map(|token| tokenizer.token_to_id(token).map(|id| (token, id)))
            {
                padding.pad_id = id;
                padding.pad_token = token.to_string();
            }
        }
        tokenizer.with_padding(Some(padding));

        Ok(Self {
            session: std::sync::Mutex::new(session),
            tokenizer,
            model,
        })
    }
}

#[cfg(feature = "local-embeddings")]
impl Embedder for OnnxEmbedder {
    fn model_name(&self) -> &str {
        self.model.model_name()
    }

    fn dimensions(&self) -> usize {
        self.model.dimensions()
    }

    fn embed(&self, text: &str) -> Result<Vec<f32>, CoreError> {
        let prepared = prepare_embedding_input(&self.model, EmbeddingInputKind::Query, text);
        let results = self.embed_batch(&[prepared.as_str()])?;
        results
            .into_iter()
            .next()
            .ok_or_else(|| CoreError::Embedding("empty result from embed_batch".into()))
    }

    fn embed_batch(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>, CoreError> {
        if texts.is_empty() {
            return Ok(vec![]);
        }

        let encodings = self
            .tokenizer
            .encode_batch(texts.to_vec(), true)
            .map_err(|e| CoreError::Embedding(format!("tokenization: {e}")))?;

        let batch_size = encodings.len();
        let seq_len = encodings[0].get_ids().len();

        let mut input_ids = ndarray::Array2::<i64>::zeros((batch_size, seq_len));
        let mut attention_mask = ndarray::Array2::<i64>::zeros((batch_size, seq_len));
        let mut token_type_ids = ndarray::Array2::<i64>::zeros((batch_size, seq_len));
        let mut position_ids = ndarray::Array2::<i64>::zeros((batch_size, seq_len));

        for (i, enc) in encodings.iter().enumerate() {
            let mut position = 0_i64;
            for (j, &id) in enc.get_ids().iter().enumerate() {
                input_ids[[i, j]] = id as i64;
            }
            for (j, &mask) in enc.get_attention_mask().iter().enumerate() {
                attention_mask[[i, j]] = mask as i64;
                if mask != 0 {
                    position_ids[[i, j]] = position;
                    position += 1;
                }
            }
            for (j, &tid) in enc.get_type_ids().iter().enumerate() {
                token_type_ids[[i, j]] = tid as i64;
            }
        }

        let input_ids_tensor = ort::value::Tensor::from_array(input_ids)
            .map_err(|e| CoreError::Embedding(format!("input_ids tensor: {e}")))?;
        let attention_mask_tensor = ort::value::Tensor::from_array(attention_mask)
            .map_err(|e| CoreError::Embedding(format!("attention_mask tensor: {e}")))?;
        let mut session = self
            .session
            .lock()
            .map_err(|e| CoreError::Embedding(format!("session lock: {e}")))?;

        // Not all models accept token_type_ids (e.g. newer/higher-end models).
        // Inspect the session inputs to decide whether to include it.
        let has_token_type_ids = session
            .inputs()
            .iter()
            .any(|i| i.name() == "token_type_ids");
        let has_position_ids = session.inputs().iter().any(|i| i.name() == "position_ids");

        let mut inputs = ort::inputs! {
            "input_ids" => input_ids_tensor,
            "attention_mask" => attention_mask_tensor
        };
        if has_token_type_ids {
            let token_type_ids_tensor = ort::value::Tensor::from_array(token_type_ids)
                .map_err(|e| CoreError::Embedding(format!("token_type_ids tensor: {e}")))?;
            inputs.push(("token_type_ids".into(), token_type_ids_tensor.into()));
        }
        if has_position_ids {
            let position_ids_tensor = ort::value::Tensor::from_array(position_ids)
                .map_err(|e| CoreError::Embedding(format!("position_ids tensor: {e}")))?;
            inputs.push(("position_ids".into(), position_ids_tensor.into()));
        }
        let outputs = session
            .run(inputs)
            .map_err(|e| CoreError::Embedding(format!("inference: {e}")))?;

        // last_hidden_state: [batch, seq_len, hidden_size]
        let hidden = outputs[0]
            .try_extract_array::<f32>()
            .map_err(|e| CoreError::Embedding(format!("extract output: {e}")))?;
        if hidden.ndim() != 3 {
            return Err(CoreError::Embedding(format!(
                "expected rank-3 last_hidden_state, got rank {}",
                hidden.ndim()
            )));
        }
        let hidden_size = hidden.shape()[2];

        // Qwen3 uses the last non-padding token. Encoder-style models use
        // attention-mask mean pooling. All vectors are L2-normalized.
        let mut results = Vec::with_capacity(batch_size);
        for i in 0..batch_size {
            let mask = encodings[i].get_attention_mask();
            let mut pooled = vec![0.0f32; hidden_size];
            if self.model == LocalEmbeddingModel::Qwen3Embedding06B {
                let last_token = mask
                    .iter()
                    .rposition(|value| *value != 0)
                    .ok_or_else(|| CoreError::Embedding("empty attention mask".into()))?;
                for k in 0..hidden_size {
                    pooled[k] = hidden[ndarray::IxDyn(&[i, last_token, k])];
                }
            } else {
                let mut mask_sum = 0.0f32;
                for j in 0..seq_len {
                    let weight = mask[j] as f32;
                    mask_sum += weight;
                    for k in 0..hidden_size {
                        pooled[k] += hidden[ndarray::IxDyn(&[i, j, k])] * weight;
                    }
                }
                if mask_sum > 0.0 {
                    for value in &mut pooled {
                        *value /= mask_sum;
                    }
                }
            }

            l2_normalize(&mut pooled);
            results.push(pooled);
        }

        Ok(results)
    }

    fn embed_query(&self, text: &str) -> Result<Vec<f32>, CoreError> {
        self.embed(text)
    }

    fn embed_documents(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>, CoreError> {
        let prepared: Vec<String> = texts
            .iter()
            .map(|text| prepare_embedding_input(&self.model, EmbeddingInputKind::Document, text))
            .collect();
        let input_texts: Vec<&str> = prepared.iter().map(String::as_str).collect();
        self.embed_batch(&input_texts)
    }
}

/// Default cache directory for a specific ONNX model.
pub fn default_model_dir_for(model: &LocalEmbeddingModel) -> Result<PathBuf, CoreError> {
    crate::local_storage::resolve_model_dir(model.model_name())
}

/// Default root used by managed local model downloads.
pub fn default_model_root() -> Result<PathBuf, CoreError> {
    crate::local_storage::model_root()
}

/// Download model files with progress reporting.
fn download_model_files_with_progress(
    target_dir: &Path,
    model: &LocalEmbeddingModel,
    hf_mirror_base: &str,
    on_progress: impl Fn(DownloadProgress),
    cancel: &AtomicBool,
) -> Result<(), CoreError> {
    use std::time::Duration;

    std::fs::create_dir_all(target_dir)?;

    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(600))
        .connect_timeout(Duration::from_secs(30))
        .user_agent(crate::USER_AGENT)
        .build()
        .map_err(|e| CoreError::Embedding(format!("create HTTP client: {e}")))?;

    let files = [
        (model.model_url(), "model.onnx"),
        (model.tokenizer_url(), "tokenizer.json"),
    ];

    let total_files = files.len();

    for (file_index, (primary_url, filename)) in files.iter().enumerate() {
        let dest = target_dir.join(filename);
        if dest.is_file() {
            tracing::info!("{filename} already exists, skipping download");
            continue;
        }

        let urls = embedding_download_urls(primary_url, hf_mirror_base);
        let response = download_embedding_response(&client, &urls, filename)?;

        let progress = DownloadProgress {
            filename: filename.to_string(),
            bytes_downloaded: 0,
            total_bytes: response.content_length(),
            file_index,
            total_files,
        };
        save_embedding_download(response, &dest, progress, &on_progress, cancel)?;
    }

    Ok(())
}

fn save_embedding_download(
    mut body: impl std::io::Read,
    dest: &Path,
    mut progress: DownloadProgress,
    on_progress: impl Fn(DownloadProgress),
    cancel: &AtomicBool,
) -> Result<(), CoreError> {
    use std::io::Write;
    let parent = dest
        .parent()
        .ok_or_else(|| CoreError::InvalidInput("Missing model directory".into()))?;
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    let mut buffer = [0; 64 * 1024];
    let mut last_report = std::time::Instant::now();
    on_progress(progress.clone());
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(CoreError::Embedding("download cancelled".into()));
        }
        let count = body.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        file.write_all(&buffer[..count])?;
        progress.bytes_downloaded += count as u64;
        if last_report.elapsed() >= std::time::Duration::from_millis(100) {
            on_progress(progress.clone());
            last_report = std::time::Instant::now();
        }
    }
    if progress.bytes_downloaded == 0
        || progress
            .total_bytes
            .is_some_and(|size| size != progress.bytes_downloaded)
    {
        return Err(CoreError::Embedding(format!(
            "Incomplete download for {}",
            progress.filename
        )));
    }
    file.as_file().sync_all()?;
    match file.persist_noclobber(dest) {
        Ok(_) => {}
        Err(error) if error.error.kind() == std::io::ErrorKind::AlreadyExists && dest.is_file() => {
        }
        Err(error) => return Err(error.error.into()),
    }
    tracing::info!(
        "Downloaded {} ({} bytes)",
        progress.filename,
        progress.bytes_downloaded
    );
    on_progress(progress);
    Ok(())
}

/// Try to download a single file, returning the response on success.
fn download_single(
    client: &reqwest::blocking::Client,
    url: &str,
    filename: &str,
) -> Result<reqwest::blocking::Response, String> {
    tracing::info!("Downloading {filename} from {url}");
    let response = client
        .get(url)
        .send()
        .map_err(|e| format!("network error: {e}"))?;

    if !response.status().is_success() {
        return Err(format!("HTTP {}", response.status()));
    }

    Ok(response)
}

fn push_unique_download_url(urls: &mut Vec<String>, url: String) {
    if !urls.iter().any(|candidate| candidate == &url) {
        urls.push(url);
    }
}

fn embedding_download_urls(primary_url: &str, hf_mirror_base: &str) -> Vec<String> {
    let mut urls = Vec::new();
    let hf_path = primary_url.strip_prefix("https://huggingface.co/");
    let hf_endpoint = std::env::var("HF_ENDPOINT")
        .ok()
        .map(|value| value.trim().trim_end_matches('/').to_string())
        .filter(|value| !value.is_empty());

    if let (Some(path), Some(endpoint)) = (hf_path, hf_endpoint.as_deref()) {
        push_unique_download_url(&mut urls, format!("{endpoint}/{path}"));
    } else {
        push_unique_download_url(&mut urls, primary_url.to_string());
    }

    if let Some(path) = hf_path {
        let mirror = hf_mirror_base.trim().trim_end_matches('/');
        if !mirror.is_empty() {
            push_unique_download_url(&mut urls, format!("{mirror}/{path}"));
        }
    }
    push_unique_download_url(&mut urls, primary_url.to_string());
    urls
}

fn download_embedding_response(
    client: &reqwest::blocking::Client,
    urls: &[String],
    filename: &str,
) -> Result<reqwest::blocking::Response, CoreError> {
    let mut errors = Vec::new();
    for (index, url) in urls.iter().enumerate() {
        match download_single(client, url, filename) {
            Ok(response) => return Ok(response),
            Err(error) => {
                errors.push(format!("{url}: {error}"));
                if let Some(next_url) = urls.get(index + 1) {
                    tracing::warn!(
                        "Embedding download failed for {filename} ({error}); retrying via {next_url}"
                    );
                }
            }
        }
    }

    Err(CoreError::Embedding(format!(
        "download {filename} failed: {}",
        errors.join("; ")
    )))
}

// Provider dialects share one validated API boundary and vector-space identity.
mod api;
pub use api::{test_api_connection, ApiEmbedder};

// ── Tests ───────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_model_deletion_preserves_unrelated_files_and_is_repeatable() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["model.onnx", "tokenizer.json", "notes.txt"] {
            std::fs::write(dir.path().join(name), b"fixture").unwrap();
        }
        let model = LocalEmbeddingModel::default();
        assert!(check_local_model_exists_for(dir.path().to_str(), &model));
        delete_local_model_for(dir.path().to_str(), &model).unwrap();
        assert!(!check_local_model_exists_for(dir.path().to_str(), &model));
        assert_eq!(
            std::fs::read(dir.path().join("notes.txt")).unwrap(),
            b"fixture"
        );
        delete_local_model_for(dir.path().to_str(), &model).unwrap();
    }

    #[test]
    fn local_model_deletion_reports_the_failed_target() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("model.onnx")).unwrap();
        std::fs::write(dir.path().join("tokenizer.json"), b"fixture").unwrap();
        let error = delete_local_model_for(dir.path().to_str(), &LocalEmbeddingModel::default())
            .unwrap_err()
            .to_string();
        assert!(error.contains("model.onnx"));
        assert!(error.contains("retry"));
        assert!(dir.path().join("tokenizer.json").is_file());
    }

    // ── tokenization ────────────────────────────────────────────────

    #[test]
    fn test_tokenize_basic_english() {
        let tokens = tokenize("Hello, World! This is a test.");
        assert!(tokens.contains(&"hello".to_string()));
        assert!(tokens.contains(&"world".to_string()));
        assert!(tokens.contains(&"test".to_string()));
        // Stop words removed.
        assert!(!tokens.contains(&"this".to_string()));
        assert!(!tokens.contains(&"is".to_string()));
        assert!(!tokens.contains(&"a".to_string()));
    }

    #[test]
    fn test_tokenize_removes_short_tokens() {
        let tokens = tokenize("I am a go-to x y z person");
        // "i", "x", "y", "z" are single chars → removed.
        assert!(!tokens.contains(&"i".to_string()));
        assert!(!tokens.contains(&"x".to_string()));
        // "am" is a stop word? No, but it's 2 chars and not a stop word — kept.
        assert!(tokens.contains(&"go".to_string()));
        assert!(tokens.contains(&"person".to_string()));
    }

    #[test]
    fn test_tokenize_cjk_characters() {
        let tokens = tokenize("Hello 你好世界 test");
        assert!(tokens.contains(&"hello".to_string()));
        assert!(tokens.contains(&"你".to_string()));
        assert!(tokens.contains(&"好".to_string()));
        assert!(tokens.contains(&"世".to_string()));
        assert!(tokens.contains(&"界".to_string()));
        assert!(tokens.contains(&"test".to_string()));
    }

    #[test]
    fn test_tokenize_mixed_punctuation() {
        let tokens = tokenize("email@example.com http://foo.bar/baz?q=1");
        // Should split on @ . : / ? =
        assert!(tokens.contains(&"email".to_string()));
        assert!(tokens.contains(&"example".to_string()));
        assert!(tokens.contains(&"com".to_string()));
        assert!(tokens.contains(&"http".to_string()));
        assert!(tokens.contains(&"foo".to_string()));
        assert!(tokens.contains(&"bar".to_string()));
        assert!(tokens.contains(&"baz".to_string()));
    }

    // ── TF-IDF construction ─────────────────────────────────────────

    #[test]
    fn test_build_from_corpus() {
        let docs = vec![
            "the cat sat on the mat",
            "the dog chased the cat",
            "the bird flew over the mat",
        ];
        let embedder = TfIdfEmbedder::build_from_corpus(&docs);
        assert!(embedder.dimensions > 0);
        assert!(embedder.dimensions <= MAX_DIMENSIONS);
        assert_eq!(embedder.vocabulary.len(), embedder.dimensions);
        assert_eq!(embedder.idf.len(), embedder.dimensions);
    }

    #[test]
    fn test_build_from_empty_corpus() {
        let embedder = TfIdfEmbedder::build_from_corpus(&[]);
        assert_eq!(embedder.dimensions, 0);
    }

    #[test]
    fn test_from_vocabulary_roundtrip() {
        let docs = vec!["rust is fast", "python is easy"];
        let original = TfIdfEmbedder::build_from_corpus(&docs);
        let restored =
            TfIdfEmbedder::from_vocabulary(original.vocabulary.clone(), original.idf.clone());
        assert_eq!(original.dimensions, restored.dimensions);

        let v1 = original.embed("rust is great").unwrap();
        let v2 = restored.embed("rust is great").unwrap();
        assert_eq!(v1, v2);
    }

    // ── embed ───────────────────────────────────────────────────────

    #[test]
    fn test_embed_produces_normalized_vector() {
        let docs = vec![
            "machine learning algorithms",
            "deep learning neural networks",
            "natural language processing",
        ];
        let embedder = TfIdfEmbedder::build_from_corpus(&docs);
        let vec = embedder.embed("machine learning").unwrap();

        // Non-zero vector.
        assert!(vec.iter().any(|&v| v != 0.0));

        // L2 norm ≈ 1.0
        let norm: f32 = vec.iter().map(|x| x * x).sum::<f32>().sqrt();
        assert!(
            (norm - 1.0).abs() < 1e-5,
            "expected unit vector, got norm={}",
            norm
        );
    }

    #[test]
    fn test_embed_empty_text() {
        let embedder = TfIdfEmbedder::build_from_corpus(&["hello world"]);
        let vec = embedder.embed("").unwrap();
        assert!(vec.iter().all(|&v| v == 0.0));
    }

    #[test]
    fn test_embed_batch() {
        let docs = vec!["alpha beta", "gamma delta"];
        let embedder = TfIdfEmbedder::build_from_corpus(&docs);
        let results = embedder.embed_batch(&["alpha", "gamma"]).unwrap();
        assert_eq!(results.len(), 2);
        for v in &results {
            assert_eq!(v.len(), embedder.dimensions);
        }
    }

    // ── cosine similarity ───────────────────────────────────────────

    #[test]
    fn test_cosine_similarity_identical() {
        let a = vec![1.0, 2.0, 3.0];
        let sim = cosine_similarity(&a, &a);
        assert!((sim - 1.0).abs() < 1e-5);
    }

    #[test]
    fn test_cosine_similarity_orthogonal() {
        let a = vec![1.0, 0.0, 0.0];
        let b = vec![0.0, 1.0, 0.0];
        let sim = cosine_similarity(&a, &b);
        assert!(sim.abs() < 1e-5);
    }

    #[test]
    fn test_cosine_similarity_opposite() {
        let a = vec![1.0, 2.0, 3.0];
        let b = vec![-1.0, -2.0, -3.0];
        let sim = cosine_similarity(&a, &b);
        assert!((sim + 1.0).abs() < 1e-5);
    }

    #[test]
    fn test_cosine_similarity_zero_vector() {
        let a = vec![1.0, 2.0];
        let zero = vec![0.0, 0.0];
        assert_eq!(cosine_similarity(&a, &zero), 0.0);
        assert_eq!(cosine_similarity(&zero, &a), 0.0);
    }

    #[test]
    fn test_cosine_similar_documents() {
        // Larger corpus so IDF values distinguish topics properly.
        let docs = vec![
            "rust compiler systems performance memory safety",
            "cpp compiler systems performance memory management",
            "python scripting dynamic typing interpreted language",
            "javascript scripting dynamic typing web browser",
            "cooking recipes food kitchen ingredients preparation",
            "baking pastry dessert oven flour sugar",
        ];
        let embedder = TfIdfEmbedder::build_from_corpus(&docs);

        let v_rust = embedder.embed("rust compiler systems performance").unwrap();
        let v_cpp = embedder.embed("cpp compiler systems performance").unwrap();
        let v_cooking = embedder.embed("cooking recipes food kitchen").unwrap();

        let sim_related = cosine_similarity(&v_rust, &v_cpp);
        let sim_unrelated = cosine_similarity(&v_rust, &v_cooking);

        assert!(
            sim_related > sim_unrelated,
            "related topics should be more similar: related={} vs unrelated={}",
            sim_related,
            sim_unrelated
        );
    }

    // ── vector serialization ────────────────────────────────────────

    #[test]
    fn test_vector_blob_roundtrip() {
        let original = vec![1.0f32, -2.5, 3.15, 0.0, f32::MAX, f32::MIN];
        let blob = vector_to_blob(&original);
        assert_eq!(blob.len(), original.len() * 4);
        let restored = blob_to_vector(&blob);
        assert_eq!(original, restored);
    }

    #[test]
    fn test_vector_blob_empty() {
        let empty: Vec<f32> = vec![];
        let blob = vector_to_blob(&empty);
        assert!(blob.is_empty());
        let restored = blob_to_vector(&blob);
        assert!(restored.is_empty());
    }

    // ── DB operations ───────────────────────────────────────────────

    fn setup_db_with_chunk() -> (Database, String, String) {
        let db = Database::open_memory().unwrap();
        let (source_id, doc_id, chunk_id) = {
            let conn = db.conn();
            let source_id = uuid::Uuid::new_v4().to_string();
            conn.execute(
                "INSERT INTO sources (id, kind, root_path) VALUES (?1, 'local_folder', '/tmp/test')",
                rusqlite::params![&source_id],
            )
            .unwrap();

            let doc_id = uuid::Uuid::new_v4().to_string();
            conn.execute(
                "INSERT INTO documents (id, source_id, path, title, mime_type, file_size, modified_at, content_hash)
                 VALUES (?1, ?2, '/tmp/test.md', 'Test', 'text/plain', 100, datetime('now'), 'hash')",
                rusqlite::params![&doc_id, &source_id],
            )
            .unwrap();

            let chunk_id = uuid::Uuid::new_v4().to_string();
            conn.execute(
                "INSERT INTO chunks (id, document_id, chunk_index, kind, content, start_offset, end_offset, line_start, line_end, content_hash)
                 VALUES (?1, ?2, 0, 'text', 'hello world', 0, 11, 1, 1, 'chash')",
                rusqlite::params![&chunk_id, &doc_id],
            )
            .unwrap();

            (source_id, doc_id, chunk_id)
        };
        let _ = source_id;
        (db, doc_id, chunk_id)
    }

    #[test]
    fn legacy_api_index_requires_rebuild_without_spending_a_query_request() {
        use std::io::{Read, Write};
        use std::sync::atomic::AtomicUsize;
        use std::sync::Arc;
        let (db, document, chunk) = setup_db_with_chunk();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let config = EmbedderConfig {
            provider: "api".into(),
            api_key: String::new(),
            api_model: "same-name".into(),
            api_base_url: format!("http://{}/v1", listener.local_addr().unwrap()),
            vector_dimensions: 2,
            ..Default::default()
        };
        db.save_embedder_config(&config).unwrap();
        db.store_embedding(&chunk, "same-name", &[-1., 0.]).unwrap();
        let space = ApiEmbedder::configured_space_id(&config);
        let actual = create_embedder(&config).unwrap();
        assert_eq!(space, actual.vector_space_id());
        let before = db.embedding_index_status(&config).unwrap();
        assert_eq!(
            (
                before.total_chunks,
                before.indexed_chunks,
                before.legacy_chunks
            ),
            (1, 0, 1)
        );
        assert!(before.needs_rebuild);
        let stop = Arc::new(AtomicBool::new(false));
        let calls = Arc::new(AtomicUsize::new(0));
        let (server_stop, server_calls) = (stop.clone(), calls.clone());
        let server = std::thread::spawn(move || {
            while !server_stop.load(Ordering::SeqCst) {
                if let Ok((mut socket, _)) = listener.accept() {
                    // Windows inherits the listener's nonblocking flag.
                    socket.set_nonblocking(false).unwrap();
                    socket
                        .set_read_timeout(Some(std::time::Duration::from_secs(3)))
                        .unwrap();
                    let mut received = Vec::new();
                    loop {
                        let mut buffer = [0; 4096];
                        let read = socket.read(&mut buffer).unwrap();
                        assert!(read > 0);
                        received.extend_from_slice(&buffer[..read]);
                        if let Some(end) = received.windows(4).position(|part| part == b"\r\n\r\n")
                        {
                            let headers = String::from_utf8_lossy(&received[..end]);
                            let length: usize = headers
                                .lines()
                                .find_map(|line| {
                                    line.to_ascii_lowercase()
                                        .strip_prefix("content-length:")
                                        .map(|value| value.trim().parse().unwrap())
                                })
                                .unwrap();
                            if received.len() >= end + 4 + length {
                                break;
                            }
                        }
                    }
                    server_calls.fetch_add(1, Ordering::SeqCst);
                    let body = r#"{"data":[{"index":0,"embedding":[1,0]}]}"#;
                    write!(socket, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
                } else {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
            }
        });
        let query = crate::models::SearchQuery {
            text: "hello".into(),
            filters: Default::default(),
            limit: 10,
            offset: 0,
        };
        let before_search = crate::search::hybrid_search(&db, &query).unwrap();
        let before_calls = calls.load(Ordering::SeqCst);
        let source: String = db
            .conn()
            .query_row(
                "SELECT source_id FROM documents WHERE id = ?1",
                [&document],
                |row| row.get(0),
            )
            .unwrap();
        crate::embedding_job::embed_source(&db, &source).unwrap();
        let after_search = crate::search::hybrid_search(&db, &query).unwrap();
        stop.store(true, Ordering::SeqCst);
        server.join().unwrap();
        assert_eq!(
            before_calls, 0,
            "legacy-only rows must not cause paid queries"
        );
        assert!(before_search.search_mode.starts_with("fts"));
        assert_eq!(
            calls.load(Ordering::SeqCst),
            2,
            "one document batch, then one useful query"
        );
        assert!(!after_search.evidence_cards.is_empty());
        assert!(after_search.search_mode.starts_with("hybrid"));
        let ready = db.embedding_index_status(&config).unwrap();
        assert_eq!((ready.indexed_chunks, ready.legacy_chunks), (1, 1));
        assert!(!ready.needs_rebuild);
        let other = EmbedderConfig {
            api_base_url: "https://other.example/v1".into(),
            ..config
        };
        assert!(db.embedding_index_status(&other).unwrap().needs_rebuild);
        assert!(db
            .get_all_embeddings(&ApiEmbedder::configured_space_id(&other))
            .unwrap()
            .is_empty());
    }

    #[test]
    fn test_store_and_get_embedding() {
        let (db, _doc_id, chunk_id) = setup_db_with_chunk();
        let vector = vec![0.1, 0.2, 0.3, 0.4];

        db.store_embedding(&chunk_id, "tfidf-v1", &vector).unwrap();
        let result = db.get_embedding(&chunk_id, "tfidf-v1").unwrap();

        assert!(result.is_some());
        assert_eq!(result.unwrap(), vector);
    }

    #[test]
    fn test_get_embedding_not_found() {
        let (db, _doc_id, _chunk_id) = setup_db_with_chunk();
        let result = db.get_embedding("nonexistent", "tfidf-v1").unwrap();
        assert!(result.is_none());
    }

    #[test]
    fn test_store_embedding_upsert() {
        let (db, _doc_id, chunk_id) = setup_db_with_chunk();

        db.store_embedding(&chunk_id, "tfidf-v1", &[1.0, 2.0])
            .unwrap();
        db.store_embedding(&chunk_id, "tfidf-v1", &[3.0, 4.0])
            .unwrap();

        let result = db.get_embedding(&chunk_id, "tfidf-v1").unwrap().unwrap();
        assert_eq!(result, vec![3.0, 4.0]);
    }

    #[test]
    fn test_get_all_embeddings() {
        let (db, _doc_id, chunk_id) = setup_db_with_chunk();
        db.store_embedding(&chunk_id, "tfidf-v1", &[1.0, 2.0])
            .unwrap();

        let all = db.get_all_embeddings("tfidf-v1").unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].0, chunk_id);
        assert_eq!(all[0].1, vec![1.0, 2.0]);
    }

    #[test]
    fn test_delete_embeddings_for_document() {
        let (db, doc_id, chunk_id) = setup_db_with_chunk();
        db.store_embedding(&chunk_id, "tfidf-v1", &[1.0]).unwrap();

        db.delete_embeddings_for_document(&doc_id).unwrap();

        let result = db.get_embedding(&chunk_id, "tfidf-v1").unwrap();
        assert!(result.is_none());
    }

    #[test]
    fn test_save_and_load_embedder_state() {
        let db = Database::open_memory().unwrap();

        let mut vocab = HashMap::new();
        vocab.insert("hello".to_string(), 0);
        vocab.insert("world".to_string(), 1);
        let idf = vec![1.5, 0.8];

        db.save_embedder_state("tfidf-v1", &vocab, &idf).unwrap();
        let loaded = db.load_embedder_state("tfidf-v1").unwrap();

        assert!(loaded.is_some());
        let (loaded_vocab, loaded_idf) = loaded.unwrap();
        assert_eq!(loaded_vocab, vocab);
        assert_eq!(loaded_idf, idf);
    }

    #[test]
    fn test_load_embedder_state_not_found() {
        let db = Database::open_memory().unwrap();
        let result = db.load_embedder_state("nonexistent").unwrap();
        assert!(result.is_none());
    }

    #[test]
    fn test_save_embedder_state_upsert() {
        let db = Database::open_memory().unwrap();

        let mut vocab1 = HashMap::new();
        vocab1.insert("old".to_string(), 0);
        db.save_embedder_state("tfidf-v1", &vocab1, &[1.0]).unwrap();

        let mut vocab2 = HashMap::new();
        vocab2.insert("new".to_string(), 0);
        db.save_embedder_state("tfidf-v1", &vocab2, &[2.0]).unwrap();

        let (loaded_vocab, loaded_idf) = db.load_embedder_state("tfidf-v1").unwrap().unwrap();
        assert_eq!(loaded_vocab, vocab2);
        assert_eq!(loaded_idf, vec![2.0]);
    }

    #[test]
    fn test_batch_store_embeddings() {
        let (db, doc_id, chunk_id) = setup_db_with_chunk();

        // Add a second chunk.
        let chunk_id_2 = {
            let conn = db.conn();
            let id = uuid::Uuid::new_v4().to_string();
            conn.execute(
                "INSERT INTO chunks (id, document_id, chunk_index, kind, content, \
                 start_offset, end_offset, line_start, line_end, content_hash) \
                 VALUES (?1, ?2, 1, 'text', 'second chunk content', 0, 20, 1, 1, 'chash2')",
                rusqlite::params![&id, &doc_id],
            )
            .unwrap();
            id
        };

        let batch = vec![
            (
                chunk_id.clone(),
                "tfidf-v1".to_string(),
                vec![0.1, 0.2, 0.3],
            ),
            (
                chunk_id_2.clone(),
                "tfidf-v1".to_string(),
                vec![0.4, 0.5, 0.6],
            ),
        ];

        db.batch_store_embeddings(&batch).unwrap();

        let v1 = db.get_embedding(&chunk_id, "tfidf-v1").unwrap().unwrap();
        assert_eq!(v1, vec![0.1, 0.2, 0.3]);

        let v2 = db.get_embedding(&chunk_id_2, "tfidf-v1").unwrap().unwrap();
        assert_eq!(v2, vec![0.4, 0.5, 0.6]);
    }

    // ── ONNX embedder ──────────────────────────────────────────────

    #[test]
    fn test_qwen3_embedding_model_contract() {
        let model = LocalEmbeddingModel::from_config_str("Qwen3Embedding06B");
        assert_eq!(model, LocalEmbeddingModel::Qwen3Embedding06B);
        assert_eq!(model.model_name(), "Qwen3-Embedding-0.6B");
        assert_eq!(model.dimensions(), 1024);
        assert_eq!(model.max_length(), 8192);
        assert!(model.model_url().ends_with("model_quantized.onnx"));
    }

    #[test]
    fn incomplete_model_downloads_leave_no_visible_or_temporary_files() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("model.onnx");
        let size = 160_000;
        let progress = DownloadProgress {
            filename: "model.onnx".into(),
            bytes_downloaded: 0,
            total_bytes: Some(size),
            file_index: 0,
            total_files: 2,
        };
        let cancel = AtomicBool::new(false);
        let data = vec![42_u8; size as usize];
        assert!(
            save_embedding_download(&data[..64], &path, progress.clone(), |_| {}, &cancel).is_err()
        );
        assert_eq!(directory.path().read_dir().unwrap().count(), 0);
        assert!(save_embedding_download(
            data.as_slice(),
            &path,
            progress.clone(),
            |_| cancel.store(true, Ordering::Relaxed),
            &cancel
        )
        .is_err());
        assert_eq!(directory.path().read_dir().unwrap().count(), 0);
        cancel.store(false, Ordering::Relaxed);
        save_embedding_download(data.as_slice(), &path, progress, |_| {}, &cancel).unwrap();
        assert_eq!(std::fs::read(path).unwrap(), data);
    }

    #[test]
    fn test_every_embedding_file_uses_the_configured_huggingface_mirror() {
        for model in [
            LocalEmbeddingModel::MultilingualMiniLM,
            LocalEmbeddingModel::MultilingualE5Base,
            LocalEmbeddingModel::Qwen3Embedding06B,
        ] {
            for primary_url in [model.model_url(), model.tokenizer_url()] {
                let urls = embedding_download_urls(primary_url, "https://hf-mirror.example/");
                let path = primary_url
                    .strip_prefix("https://huggingface.co/")
                    .expect("HuggingFace model URL");

                assert!(urls.iter().any(|url| url == primary_url));
                assert!(urls
                    .iter()
                    .any(|url| url == &format!("https://hf-mirror.example/{path}")));
            }
        }
    }

    #[test]
    #[cfg(feature = "local-embeddings")]
    fn test_asymmetric_embedding_inputs_match_model_contracts() {
        assert_eq!(
            prepare_embedding_input(
                &LocalEmbeddingModel::MultilingualE5Base,
                EmbeddingInputKind::Query,
                "refund policy",
            ),
            "query: refund policy"
        );
        assert_eq!(
            prepare_embedding_input(
                &LocalEmbeddingModel::MultilingualE5Base,
                EmbeddingInputKind::Document,
                "refund policy",
            ),
            "passage: refund policy"
        );
        assert_eq!(
            prepare_embedding_input(
                &LocalEmbeddingModel::Qwen3Embedding06B,
                EmbeddingInputKind::Query,
                "退款政策",
            ),
            "Instruct: Given a web search query, retrieve relevant passages that answer the query\nQuery:退款政策"
        );
        assert_eq!(
            prepare_embedding_input(
                &LocalEmbeddingModel::Qwen3Embedding06B,
                EmbeddingInputKind::Document,
                "退款政策",
            ),
            "退款政策"
        );
    }

    #[test]
    #[cfg(feature = "local-embeddings")]
    #[ignore] // requires model download (~46 MB)
    fn test_onnx_embed_dimensions() {
        let model = LocalEmbeddingModel::default();
        let config = EmbedderConfig::default();
        let embedder = create_embedder(&config).unwrap();
        assert!(Arc::ptr_eq(&embedder, &create_embedder(&config).unwrap()));
        let vec = embedder.embed("hello world").unwrap();
        assert_eq!(vec.len(), model.dimensions());

        let norm: f32 = vec.iter().map(|x| x * x).sum::<f32>().sqrt();
        assert!(
            (norm - 1.0).abs() < 1e-4,
            "expected unit vector, got norm={norm}"
        );
    }

    #[test]
    #[cfg(feature = "local-embeddings")]
    #[ignore] // requires model download (~46 MB)
    fn test_onnx_cosine_similarity() {
        let embedder = OnnxEmbedder::new(None, LocalEmbeddingModel::default()).unwrap();
        let v1 = embedder.embed("the cat sat on the mat").unwrap();
        let v2 = embedder.embed("a cat was sitting on a mat").unwrap();
        let v3 = embedder
            .embed("quantum physics and the theory of relativity")
            .unwrap();

        let sim_similar = cosine_similarity(&v1, &v2);
        let sim_different = cosine_similarity(&v1, &v3);

        assert!(
            sim_similar > sim_different,
            "similar texts should score higher: similar={sim_similar} vs different={sim_different}"
        );
    }

    #[test]
    #[cfg(feature = "local-embeddings")]
    #[ignore] // requires model download (~46 MB)
    fn test_onnx_embed_batch() {
        let embedder = OnnxEmbedder::new(None, LocalEmbeddingModel::default()).unwrap();
        let vecs = embedder
            .embed_batch(&["hello world", "goodbye world", "rust programming"])
            .unwrap();
        assert_eq!(vecs.len(), 3);
        for v in &vecs {
            assert_eq!(v.len(), LocalEmbeddingModel::default().dimensions());
        }
    }
}
