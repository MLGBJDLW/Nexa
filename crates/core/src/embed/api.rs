//! Provider-specific request adapters behind one validated embedding boundary.
use super::Embedder;
use crate::embedding_provider_catalog::{
    find_embedding_provider, normalize_base_url, EmbeddingApiStyle,
};
use crate::error::CoreError;
use serde::Deserialize;
use serde_json::{json, Value};
use std::io::Read;
use std::sync::atomic::{AtomicBool, Ordering};

const MAX_RESPONSE_BYTES: u64 = 16 * 1024 * 1024;

fn shared_http_client() -> Result<reqwest::blocking::Client, CoreError> {
    // Authorization belongs to each request. The uncredentialed transport can
    // reuse TCP/TLS connections across model changes and simultaneous queries.
    static CLIENT: std::sync::Mutex<Option<(u64, reqwest::blocking::Client)>> =
        std::sync::Mutex::new(None);
    let mut cached = CLIENT
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let proxy = crate::llm::transport::proxy_settings_fingerprint();
    if let Some((_, client)) = cached
        .as_ref()
        .filter(|(fingerprint, _)| *fingerprint == proxy)
    {
        return Ok(client.clone());
    }
    let client = std::thread::Builder::new()
        .name("nexa-embedding-http".into())
        .spawn(|| {
            reqwest::blocking::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .timeout(std::time::Duration::from_secs(60))
                .build()
        })?
        .join()
        .map_err(|_| CoreError::Embedding("HTTP client initialization stopped".into()))?
        .map_err(|error| CoreError::Embedding(format!("HTTP client init: {error}")))?;
    *cached = Some((proxy, client.clone()));
    Ok(client)
}

// Jina's public inventory includes the publisher namespace. The request
// schema uses bare IDs, while saved settings retain their original identity.
fn jina_request_model(model: &str) -> &str {
    model.strip_prefix("jina-ai/").unwrap_or(model)
}

fn retrieval_task_profile(base_url: &str, model: &str) -> &'static str {
    if base_url.trim_end_matches('/') == "http://localhost:11434/v1"
        && find_embedding_provider(base_url)
            .and_then(|provider| provider.find_model(model))
            .is_some_and(|row| {
                matches!(
                    row.id.as_str(),
                    "embeddinggemma" | "embeddinggemma-2" | "embeddinggemma-biomed"
                )
            })
    {
        return "embeddinggemma-retrieval-v1";
    }
    if base_url.trim_end_matches('/') == "https://api.jina.ai/v1" {
        return match jina_request_model(model) {
            "jina-code-embeddings-0.5b" | "jina-code-embeddings-1.5b" => "jina-nl2code-v1",
            "jina-clip-v2" => "jina-query-only-v1",
            "jina-clip-v1"
            | "jina-embeddings-v2-base-en"
            | "jina-embeddings-v2-base-es"
            | "jina-embeddings-v2-base-de"
            | "jina-embeddings-v2-base-zh"
            | "jina-embeddings-v2-base-code" => "jina-no-task-v1",
            _ => "plain",
        };
    }
    if base_url.trim_end_matches('/') != "https://openrouter.ai/api/v1" {
        return "plain";
    }
    match model {
        "google/gemini-embedding-2" | "google/gemini-embedding-2-preview" => {
            "gemini-2-retrieval-v1"
        }
        // Preserve the identity of previously indexed vectors after retirement.
        "nvidia/llama-nemotron-embed-vl-1b-v2:free" => "nvidia-query-passage-v1",
        "cohere/embed-5-fast"
        | "cohere/embed-5-pro"
        | "cohere/embed-v4"
        | "cohere/embed-english-v3.0"
        | "cohere/embed-multilingual-v3.0" => "cohere-search-input-type-v1",
        "perplexity/pplx-embed-v2-context-0.6b" | "perplexity/pplx-embed-v2-context-9b" => {
            "perplexity-dense-retrieval-v2"
        }
        _ => "plain",
    }
}

pub struct ApiEmbedder {
    api_key: String,
    base_url: String,
    model: String,
    dimensions: usize,
    request_dimensions: bool,
    dimension_parameter: Option<String>,
    style: EmbeddingApiStyle,
    batch_size: usize,
    max_input_characters: Option<usize>,
    space_id: String,
    single_input_only: AtomicBool,
}

#[derive(Debug)]
struct ApiFailure {
    error: CoreError,
    retryable: bool,
    isolate_inputs: bool,
}

impl From<CoreError> for ApiFailure {
    fn from(error: CoreError) -> Self {
        Self {
            error,
            retryable: false,
            isolate_inputs: false,
        }
    }
}

impl ApiEmbedder {
    fn space_identity(
        base_url: &str,
        model: &str,
        dimensions: usize,
        style: EmbeddingApiStyle,
    ) -> String {
        let mut identity = json!(["api-v2", base_url, model, dimensions, style]);
        let profile = retrieval_task_profile(base_url, model);
        if profile != "plain" {
            identity.as_array_mut().unwrap().push(json!(profile));
        }
        format!(
            "api-v2:{model}:{}",
            blake3::hash(identity.to_string().as_bytes()).to_hex()
        )
    }

    /// Resolve the same identity without an HTTP client or credentials. Used by
    /// index readiness before a provider call or while editing unsaved settings.
    pub fn configured_space_id(config: &super::EmbedderConfig) -> String {
        let base = normalize_base_url(if config.api_base_url.is_empty() {
            "https://api.openai.com/v1"
        } else {
            &config.api_base_url
        });
        let model = if config.api_model.is_empty() {
            "text-embedding-3-small"
        } else {
            config.api_model.trim()
        };
        let preset = find_embedding_provider(&base);
        let dimensions = if config.vector_dimensions > 0 {
            config.vector_dimensions as usize
        } else {
            preset
                .and_then(|provider| provider.find_model(model))
                .map(|model| model.dimensions)
                .unwrap_or(1536)
        };
        Self::space_identity(
            &base,
            model,
            dimensions,
            preset.map(|preset| preset.api_style).unwrap_or_default(),
        )
    }

    pub fn new(
        api_key: String,
        base_url: Option<String>,
        model: Option<String>,
        dimensions: Option<usize>,
    ) -> Result<Self, CoreError> {
        let base_url =
            normalize_base_url(base_url.as_deref().unwrap_or("https://api.openai.com/v1"));
        let endpoint = url::Url::parse(&base_url)
            .map_err(|_| CoreError::Embedding("Invalid embedding API URL".into()))?;
        if !matches!(endpoint.scheme(), "http" | "https")
            || !endpoint.username().is_empty()
            || endpoint.password().is_some()
            || endpoint.query().is_some()
            || endpoint.fragment().is_some()
        {
            return Err(CoreError::Embedding("Embedding API URL must be an HTTP(S) base URL without credentials, query or fragment".into()));
        }
        let loopback = endpoint.host_str().is_some_and(|host| {
            host == "localhost"
                || host
                    .trim_matches(['[', ']'])
                    .parse::<std::net::IpAddr>()
                    .is_ok_and(|ip| ip.is_loopback())
        });
        if api_key.trim().is_empty() && !loopback {
            return Err(CoreError::Embedding(
                "API key is required for a remote embedding endpoint".into(),
            ));
        }
        let model = model
            .unwrap_or_else(|| "text-embedding-3-small".into())
            .trim()
            .to_string();
        if model.is_empty() {
            return Err(CoreError::Embedding("Embedding model is required".into()));
        }
        let preset = find_embedding_provider(&base_url);
        let catalog_model = preset.and_then(|provider| provider.find_model(&model));
        if let Some(model) = catalog_model {
            model.ensure_available()?;
        }
        let dimensions = dimensions
            .or_else(|| catalog_model.map(|model| model.dimensions))
            .unwrap_or(1536);
        if dimensions == 0 || dimensions > 65536 {
            return Err(CoreError::Embedding(
                "Embedding dimensions must be between 1 and 65536".into(),
            ));
        }
        if let Some(model) = catalog_model {
            let valid = if !model.supports_dimension_override {
                dimensions == model.dimensions
            } else if !model.allowed_dimensions.is_empty() {
                model.allowed_dimensions.contains(&dimensions)
            } else {
                dimensions >= model.min_dimensions.unwrap_or(1)
                    && dimensions <= model.max_dimensions.unwrap_or(model.dimensions)
            };
            if !valid {
                return Err(CoreError::Embedding(format!(
                    "Unsupported dimensions {dimensions} for {}",
                    model.id
                )));
            }
        }
        let request_dimensions =
            catalog_model.is_none_or(|model| model.supports_dimension_override);
        let dimension_parameter = catalog_model.and_then(|model| model.dimension_parameter.clone());
        let style = preset.map(|preset| preset.api_style).unwrap_or_default();
        // Batch sizes come from the bundled operation catalog. The fallback
        // for custom endpoints need not cap providers that accept larger batches.
        let batch_size = catalog_model
            .and_then(|model| model.max_batch_size)
            .or_else(|| preset.map(|preset| preset.max_batch_size))
            .unwrap_or(100)
            .max(1);
        // Query/document task semantics are versioned together. Credentials are
        // excluded; endpoints and dimensions are not interchangeable vector spaces.
        let space_id = Self::space_identity(&base_url, &model, dimensions, style);
        Ok(Self {
            api_key,
            base_url,
            model,
            dimensions,
            request_dimensions,
            dimension_parameter,
            style,
            batch_size,
            max_input_characters: catalog_model.and_then(|row| row.max_input_characters),
            space_id,
            single_input_only: AtomicBool::new(false),
        })
    }

    fn validate_inputs(&self, texts: &[&str]) -> Result<(), CoreError> {
        if let Some(limit) = self.max_input_characters {
            if texts.iter().any(|text| text.chars().nth(limit).is_some()) {
                return Err(CoreError::Embedding(format!(
                    "Each input to {} must contain at most {limit} characters.",
                    self.model
                )));
            }
        }
        Ok(())
    }

    fn request(&self, texts: &[&str], query: bool) -> (String, Value) {
        let (suffix, mut body) = match self.style {
            EmbeddingApiStyle::Cohere => (
                "/embed".into(),
                json!({"model": self.model, "texts": texts, "input_type": if query { "search_query" } else { "search_document" }, "embedding_types": ["float"]}),
            ),
            EmbeddingApiStyle::Gemini => {
                let model = format!("models/{}", self.model.trim_start_matches("models/"));
                let requests: Vec<_> = texts
                    .iter()
                    .map(|text| {
                        // Keep the original REST fields for older deployments.
                        // They remain supported alongside the newer embedContentConfig.
                        let mut request =
                            json!({"model": model, "outputDimensionality": self.dimensions});
                        let text = if self.model.starts_with("gemini-embedding-2") {
                            if query {
                                format!("task: search result | query: {text}")
                            } else {
                                format!("title: none | text: {text}")
                            }
                        } else {
                            request["taskType"] = json!(if query {
                                "RETRIEVAL_QUERY"
                            } else {
                                "RETRIEVAL_DOCUMENT"
                            });
                            text.to_string()
                        };
                        request["content"] = json!({"parts": [{"text": text}]});
                        request
                    })
                    .collect();
                (
                    format!("/{model}:batchEmbedContents"),
                    json!({"requests": requests}),
                )
            }
            _ => (
                "/embeddings".into(),
                json!({"input": texts, "model": self.model}),
            ),
        };
        match self.style {
            EmbeddingApiStyle::Voyage => {
                body["input_type"] = json!(if query { "query" } else { "document" });
            }
            EmbeddingApiStyle::Jina => {
                body["model"] = json!(jina_request_model(&self.model));
                let task = match (retrieval_task_profile(&self.base_url, &self.model), query) {
                    ("jina-no-task-v1", _) | ("jina-query-only-v1", false) => None,
                    ("jina-nl2code-v1", true) => Some("nl2code.query"),
                    ("jina-nl2code-v1", false) => Some("nl2code.passage"),
                    (_, true) => Some("retrieval.query"),
                    (_, false) => Some("retrieval.passage"),
                };
                if let Some(task) = task {
                    body["task"] = json!(task);
                }
            }
            _ => {}
        }
        if self.base_url == "https://openrouter.ai/api/v1" {
            body["encoding_format"] = json!("float");
        }
        match retrieval_task_profile(&self.base_url, &self.model) {
            "gemini-2-retrieval-v1" | "embeddinggemma-retrieval-v1" => {
                body["input"] = json!(texts
                    .iter()
                    .map(|text| if query {
                        format!("task: search result | query: {text}")
                    } else {
                        format!("title: none | text: {text}")
                    })
                    .collect::<Vec<_>>());
            }
            "perplexity-dense-retrieval-v2" => {
                // A flat batch keeps each indexed passage independent. Nested
                // inputs would group unrelated passages into a single document.
                body["input_type"] = json!(if query { "query" } else { "document" });
            }
            "cohere-search-input-type-v1" => {
                body["input_type"] = json!(if query {
                    "search_query"
                } else {
                    "search_document"
                });
            }
            _ => {}
        }
        if self.request_dimensions && self.style != EmbeddingApiStyle::Gemini {
            let parameter = self.dimension_parameter.as_deref().unwrap_or(
                if matches!(
                    self.style,
                    EmbeddingApiStyle::Voyage | EmbeddingApiStyle::Cohere
                ) {
                    "output_dimension"
                } else {
                    "dimensions"
                },
            );
            body[parameter] = json!(self.dimensions);
        }
        (format!("{}{suffix}", self.base_url), body)
    }

    fn decode(&self, bytes: &[u8], expected: usize) -> Result<Vec<Vec<f32>>, ApiFailure> {
        // Deserialize straight into numeric buffers. Large embedding arrays
        // otherwise occupy two complete JSON trees before conversion to f32.
        #[derive(Deserialize)]
        struct Embeddings<T> {
            embeddings: T,
        }

        let malformed = |message: &str| {
            ApiFailure::from(CoreError::Embedding(format!(
                "Invalid embedding response: {message}"
            )))
        };
        let alignment = |message: &str| ApiFailure {
            isolate_inputs: true,
            ..malformed(message)
        };
        if bytes.trim_ascii_start().first() != Some(&b'{') {
            return Err(malformed("expected a JSON object"));
        }
        let vectors: Vec<Vec<f32>> = match self.style {
            EmbeddingApiStyle::Cohere => {
                #[derive(Deserialize)]
                struct CohereVectors {
                    float: Vec<Vec<f32>>,
                }
                serde_json::from_slice::<Embeddings<CohereVectors>>(bytes)
                    .map_err(|_| malformed("missing or invalid float embeddings"))?
                    .embeddings
                    .float
            }
            EmbeddingApiStyle::Gemini => {
                #[derive(Deserialize)]
                struct GeminiVector {
                    values: Vec<f32>,
                }
                serde_json::from_slice::<Embeddings<Vec<GeminiVector>>>(bytes)
                    .map_err(|_| malformed("missing or invalid embeddings"))?
                    .embeddings
                    .into_iter()
                    .map(|entry| entry.values)
                    .collect()
            }
            _ => {
                #[derive(Deserialize)]
                struct IndexedVector {
                    #[serde(default)]
                    index: Option<usize>,
                    embedding: Vec<f32>,
                }
                #[derive(Deserialize)]
                struct IndexedResponse {
                    data: Vec<IndexedVector>,
                }
                let mut data = serde_json::from_slice::<IndexedResponse>(bytes)
                    .map_err(|_| malformed("missing or invalid indexed vectors"))?
                    .data;
                data.sort_unstable_by_key(|entry| entry.index);
                if data.iter().enumerate().any(|(index, entry)| {
                    entry.index != Some(index)
                        && !(expected == 1 && data.len() == 1 && entry.index.is_none())
                }) {
                    return Err(alignment("duplicate, missing or out-of-range input index"));
                }
                data.into_iter().map(|entry| entry.embedding).collect()
            }
        };
        if vectors.len() != expected {
            return Err(alignment("vector count does not match input count"));
        }
        if vectors.iter().any(|vector| {
            vector.len() != self.dimensions || vector.iter().any(|value| !value.is_finite())
        }) {
            return Err(malformed(&format!("expected {} finite dimensions per input; check the selected model and rebuild its index", self.dimensions)));
        }
        Ok(vectors)
    }

    fn call_api(&self, texts: &[&str], query: bool) -> Result<Vec<Vec<f32>>, ApiFailure> {
        let (url, body) = self.request(texts, query);
        let mut request = shared_http_client()?.post(url).json(&body);
        if !self.api_key.trim().is_empty() {
            request = if self.style == EmbeddingApiStyle::Gemini {
                request.header("x-goog-api-key", &self.api_key)
            } else {
                request.bearer_auth(&self.api_key)
            };
        }
        let response = request.send().map_err(|error| ApiFailure {
            retryable: error.is_timeout() || error.is_connect(),
            isolate_inputs: false,
            error: CoreError::Embedding(format!("API request failed: {}", error.without_url())),
        })?;
        let status = response.status();
        if !status.is_success() {
            // Error bodies can echo source text or credentials. Do not read
            // them or let a redirect resend documents to another endpoint.
            let delay = crate::error::retry_after_secs(response.headers());
            let code = status.as_u16();
            let error = match code {
                429 | 529 => CoreError::RateLimited {
                    retry_after_secs: delay.unwrap_or(5),
                },
                _ => {
                    let reason = match code {
                        300..=399 => "Use the final embedding endpoint URL in Settings.",
                        401 | 403 => "Check the embedding API key and account access.",
                        404 => "Check the embedding endpoint and model ID.",
                        400 | 422 => "Check the embedding model, input and vector dimensions.",
                        413 => "The embedding provider rejected the input size.",
                        _ => "The embedding provider rejected the request.",
                    };
                    CoreError::ProviderUnavailable {
                        status: code,
                        message: match delay {
                            Some(seconds) => format!("{reason} Retry after {seconds}s."),
                            None => reason.into(),
                        },
                    }
                }
            };
            return Err(ApiFailure {
                // Return explicit cooldowns to the caller. Do not block the
                // indexing worker or issue short retries during the cooldown.
                retryable: (code == 429 || status.is_server_error()) && delay.unwrap_or(0) == 0,
                isolate_inputs: false,
                error,
            });
        }
        let too_large = || {
            ApiFailure::from(CoreError::Embedding(
                "Embedding response exceeds 16 MiB".into(),
            ))
        };
        let length = response.content_length().unwrap_or(0);
        if length > MAX_RESPONSE_BYTES {
            return Err(too_large());
        }
        let mut bytes = Vec::with_capacity(length as usize);
        response
            .take(MAX_RESPONSE_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| CoreError::Embedding(format!("API response read: {error}")))?;
        if bytes.len() as u64 > MAX_RESPONSE_BYTES {
            return Err(too_large());
        }
        self.decode(&bytes, texts.len())
    }

    fn call_api_with_retry(
        &self,
        texts: &[&str],
        query: bool,
    ) -> Result<Vec<Vec<f32>>, ApiFailure> {
        for attempt in 0..=3 {
            match self.call_api(texts, query) {
                Ok(result) => return Ok(result),
                Err(failure) if failure.retryable && attempt < 3 => {
                    std::thread::sleep(std::time::Duration::from_millis(200 * 2u64.pow(attempt)))
                }
                Err(failure) => return Err(failure),
            }
        }
        unreachable!()
    }
}

impl Embedder for ApiEmbedder {
    fn model_name(&self) -> &str {
        &self.model
    }
    fn vector_space_id(&self) -> &str {
        &self.space_id
    }
    fn dimensions(&self) -> usize {
        self.dimensions
    }
    fn embed(&self, text: &str) -> Result<Vec<f32>, CoreError> {
        self.embed_batch(&[text])?
            .into_iter()
            .next()
            .ok_or_else(|| CoreError::Embedding("Empty response from API".into()))
    }
    fn embed_query(&self, text: &str) -> Result<Vec<f32>, CoreError> {
        self.validate_inputs(&[text])?;
        self.call_api_with_retry(&[text], true)
            .map_err(|failure| failure.error)?
            .into_iter()
            .next()
            .ok_or_else(|| CoreError::Embedding("Empty response from API".into()))
    }
    fn embed_batch(&self, texts: &[&str]) -> Result<Vec<Vec<f32>>, CoreError> {
        // Reject invalid input before the first billable batch, including
        // when the offending text would fall in a later request.
        self.validate_inputs(texts)?;
        let mut vectors = Vec::with_capacity(texts.len());
        for batch in texts.chunks(self.batch_size) {
            if !self.single_input_only.load(Ordering::Relaxed) {
                match self.call_api_with_retry(batch, false) {
                    Ok(result) => {
                        vectors.extend(result);
                        continue;
                    }
                    Err(failure) if batch.len() > 1 && failure.isolate_inputs => {
                        // Never guess vector order in an ambiguous success response.
                        // One input per request establishes alignment independently;
                        // remember this endpoint limitation for the rest of the job.
                        self.single_input_only.store(true, Ordering::Relaxed);
                        tracing::warn!("Embedding endpoint returned ambiguous batch alignment; switching this job to validated single-input requests");
                    }
                    Err(failure) => return Err(failure.error),
                }
            }
            for text in batch {
                vectors.extend(
                    self.call_api_with_retry(&[text], false)
                        .map_err(|failure| failure.error)?,
                );
            }
        }
        Ok(vectors)
    }
}

pub fn test_api_connection(
    api_key: &str,
    base_url: &str,
    model: &str,
    dimensions: u32,
) -> Result<bool, CoreError> {
    let embedder = ApiEmbedder::new(
        api_key.into(),
        Some(base_url.into()),
        Some(model.into()),
        (dimensions > 0).then_some(dimensions as usize),
    )?;
    embedder.embed_query("connection test")?;
    embedder.embed("connection test")?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::embedding_provider_catalog::find_embedding_model;
    use std::io::Write;
    use std::net::TcpListener;

    #[test]
    fn running_embedder_tracks_proxy_replacement() {
        // Isolate the process environment from simultaneous provider tests.
        const FIXTURE: &str = "NEXA_EMBEDDING_PROXY_TEST";
        if std::env::var_os(FIXTURE).is_none() {
            let result = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "embed::api::tests::running_embedder_tracks_proxy_replacement",
                ])
                .env(FIXTURE, "1")
                .output()
                .unwrap();
            assert!(
                result.status.success(),
                "{}",
                String::from_utf8_lossy(&result.stdout)
            );
            return;
        }
        for key in [
            "REQUEST_METHOD",
            "NO_PROXY",
            "no_proxy",
            "all_proxy",
            "ALL_PROXY",
        ] {
            std::env::remove_var(key);
        }
        let embedder = client("http://nexa-proxy-test.invalid/v1", "fixture", 1);
        for value in [1, 2] {
            let (proxy, peer) = server(vec![json!({"data":[{"index":0,"embedding":[value]}]})]);
            std::env::set_var("http_proxy", &proxy);
            std::env::set_var("HTTP_PROXY", &proxy);
            assert_eq!(embedder.embed_query("sample").unwrap(), [value as f32]);
            let requests = peer.join().unwrap();
            assert!(requests[0]
                .0
                .contains("http://nexa-proxy-test.invalid/v1/embeddings"));
        }
    }

    #[test]
    fn router_retrieval_semantics_and_numeric_transport_are_endpoint_scoped() {
        let router = "https://openrouter.ai/api/v1";
        let google = client(router, "google/gemini-embedding-2", 3072);
        assert_eq!(
            google.request(&["question"], true).1["input"][0],
            "task: search result | query: question"
        );
        assert_eq!(
            google.request(&["document"], false).1["input"][0],
            "title: none | text: document"
        );
        assert_eq!(
            google.request(&["document"], false).1["encoding_format"],
            "float"
        );
        let local = client("http://localhost:11434/v1", "embeddinggemma", 256);
        assert_eq!(
            local.request(&["question"], true).1["input"][0],
            "task: search result | query: question"
        );
        assert_eq!(local.request(&["document"], false).1["dimensions"], 256);
        assert_eq!(
            local.request(&["document"], false).1["input"][0],
            "title: none | text: document"
        );
        let base = "http://localhost:11434/v1";
        for tag in ["embeddinggemma-2:270m", "embeddinggemma-biomed:latest"] {
            let embedder =
                ApiEmbedder::new(String::new(), Some(base.into()), Some(tag.into()), None).unwrap();
            assert_eq!(embedder.dimensions(), 768);
            let (_, query) = embedder.request(&["question"], true);
            assert_eq!(query["model"], tag);
            assert_eq!(query["input"][0], "task: search result | query: question");
            assert_eq!(
                embedder.request(&["doc"], false).1["input"][0],
                "title: none | text: doc"
            );
            assert_ne!(
                embedder.vector_space_id(),
                client(base, "embeddinggemma", 768).vector_space_id()
            );
            assert_eq!(
                client("https://private.example/v1", tag, 768)
                    .request(&["doc"], false)
                    .1["input"][0],
                "doc"
            );
        }
        let old_identity = json!([
            "api-v2",
            router,
            "google/gemini-embedding-2",
            3072,
            EmbeddingApiStyle::Openai
        ]);
        assert!(!google.vector_space_id().ends_with(
            &blake3::hash(old_identity.to_string().as_bytes())
                .to_hex()
                .to_string()
        ));
        let retired = "nvidia/llama-nemotron-embed-vl-1b-v2:free";
        assert!(matches!(
            ApiEmbedder::new("key".into(), Some(router.into()), Some(retired.into()), None),
            Err(CoreError::InvalidInput(message)) if message.contains("retired")
        ));
        let private = client("https://private.example/v1", retired, 2048);
        assert_eq!(private.model_name(), retired);
        for (model, dimensions, expected_override) in [
            ("cohere/embed-5-fast", 2048, Some(2048)),
            ("cohere/embed-5-pro", 2048, Some(2048)),
            ("cohere/embed-v4", 512, Some(512)),
            ("cohere/embed-english-v3.0", 1024, None),
            ("cohere/embed-multilingual-v3.0", 1024, None),
        ] {
            let cohere = client(router, model, dimensions);
            let (_, document) = cohere.request(&["document"], false);
            assert_eq!(
                cohere.request(&["question"], true).1["input_type"],
                "search_query"
            );
            assert_eq!(document["input_type"], "search_document");
            assert_eq!(
                document.get("dimensions").and_then(Value::as_u64),
                expected_override
            );
        }
        for (model, dimension_parameter) in [
            ("perplexity/pplx-embed-v2-context-0.6b", None),
            ("perplexity/pplx-embed-v2-context-9b", Some(json!(1024))),
        ] {
            let embedder = client(router, model, 1024);
            let (_, documents) = embedder.request(&["alpha", "beta"], false);
            assert_eq!(documents["input"], json!(["alpha", "beta"]));
            assert_eq!(documents["input_type"], "document");
            assert_eq!(documents["encoding_format"], "float");
            assert_eq!(documents.get("dimensions"), dimension_parameter.as_ref());
            assert_eq!(
                embedder.request(&["question"], true).1["input_type"],
                "query"
            );
        }
        let private = client(
            "https://private.example/v1",
            "google/gemini-embedding-2",
            3072,
        );
        assert_eq!(
            private.request(&["document"], false).1["input"][0],
            "document"
        );
        assert!(private
            .request(&["document"], false)
            .1
            .get("encoding_format")
            .is_none());
        let config = super::super::EmbedderConfig {
            provider: "api".into(),
            api_base_url: router.into(),
            api_model: retired.into(),
            ..Default::default()
        };
        assert_eq!(config.max_chunk_chars(), Some(1008));
        let perplexity = client(router, "perplexity/pplx-embed-v1-4b", 2560);
        let response = json!({"data":[{"index":0,"embedding":vec![127;2560]}]});
        let bytes = serde_json::to_vec(&response).unwrap();
        assert_eq!(perplexity.decode(&bytes, 1).unwrap()[0].len(), 2560);
        assert!(perplexity
            .decode(br#"{"data":[{"index":0,"embedding":"binary"}]}"#, 1)
            .is_err());
    }

    fn client(base: &str, model: &str, dimensions: usize) -> ApiEmbedder {
        ApiEmbedder::new(
            "test-key".into(),
            Some(base.into()),
            Some(model.into()),
            Some(dimensions),
        )
        .unwrap()
    }

    #[test]
    fn tokenhub_embeddings_respect_character_limits_and_regional_spaces() {
        let cn = "https://tokenhub.tencentmaas.com/v1";
        let intl = "https://tokenhub-intl.tencentcloudmaas.com/v1";
        let valid = "文🦀".repeat(1000);
        let oversize = format!("{valid}!");
        for (id, dimensions) in [
            ("kinfra-text-embedding-0.6b", 1024),
            ("kinfra-text-embedding-4b", 2560),
        ] {
            let local = client(cn, id, dimensions);
            let global = client(intl, id, dimensions);
            assert_ne!(local.vector_space_id(), global.vector_space_id());
            for mut embedder in [local, global] {
                assert_eq!(embedder.batch_size, 128);
                let (base, peer) = server(vec![json!({
                    "data": [{"index": 0, "embedding": vec![0.5; dimensions]}]
                })]);
                embedder.base_url = base;
                let mut texts = vec!["ok"; embedder.batch_size];
                texts.push(&oversize);
                for result in [
                    embedder.embed_query(&oversize).unwrap_err(),
                    embedder.embed_batch(&texts).unwrap_err(),
                ] {
                    assert!(result.to_string().contains("2000 characters"));
                }
                assert_eq!(embedder.embed_query(&valid).unwrap().len(), dimensions);
                let requests = peer.join().unwrap();
                assert!(requests[0].0.starts_with("POST /embeddings "));
                assert_eq!(requests[0].1, json!({"model":id, "input":[valid]}));
            }
            let custom = client("https://custom.example/v1", id, dimensions);
            custom.validate_inputs(&[&oversize]).unwrap();
        }
    }

    #[test]
    fn titan_routes_validate_dimension_choices_before_sending_text_requests() {
        let base = "https://openrouter.ai/api/v1";
        for (model, dimensions) in [
            ("amazon/titan-embed-text-v1", vec![1536]),
            ("amazon/titan-embed-text-v2", vec![1024, 512, 256]),
        ] {
            for dimensions in dimensions {
                let embedder = client(base, model, dimensions);
                let (url, body) = embedder.request(&["document"], false);
                assert_eq!(url, "https://openrouter.ai/api/v1/embeddings");
                assert_eq!(body["input"], json!(["document"]));
                assert_eq!(body["model"], model);
                if model.ends_with("text-v1") {
                    assert!(body.get("dimensions").is_none());
                } else {
                    assert_eq!(body["dimensions"], dimensions);
                }
            }
            assert!(ApiEmbedder::new(
                "fixture-key".into(),
                Some(base.into()),
                Some(model.into()),
                Some(768)
            )
            .is_err());
        }
    }

    #[test]
    fn provider_requests_preserve_retrieval_tasks_and_dimension_dialects() {
        for model in ["embed-v5.0-pro", "embed-v5.0-fast"] {
            let embedder = client("https://api.cohere.com/v2", model, 2048);
            let (url, body) = embedder.request(&["query"], true);
            assert_eq!(url, "https://api.cohere.com/v2/embed");
            assert_eq!(body["model"], model);
            assert_eq!(body["output_dimension"], 2048);
            assert_eq!(body["input_type"], "search_query");
            assert_eq!(
                embedder.request(&["document"], false).1["input_type"],
                "search_document"
            );
        }
        let voyage = client("https://api.voyageai.com/v1", "voyage-code-4", 512);
        let (_, body) = voyage.request(&["query"], true);
        assert_eq!(body["input_type"], "query");
        assert_eq!(body["output_dimension"], 512);
        assert!(body.get("dimensions").is_none());
        assert_eq!(
            voyage.request(&["document"], false).1["input_type"],
            "document"
        );
        for (model, dimensions) in [("voyage-3-lite", 512), ("voyage-large-2", 1536)] {
            let embedder = client("https://api.voyageai.com/v1", model, dimensions);
            let (_, body) = embedder.request(&["query"], true);
            assert_eq!(body["model"], model);
            assert_eq!(body["input_type"], "query");
            assert!(body.get("output_dimension").is_none());
        }
        let cohere = client("https://api.cohere.com/v2", "embed-v4.0", 256);
        let (url, body) = cohere.request(&["query"], true);
        assert_eq!(url, "https://api.cohere.com/v2/embed");
        assert_eq!(body["texts"], json!(["query"]));
        assert_eq!(body["input_type"], "search_query");
        assert_eq!(body["embedding_types"], json!(["float"]));
        let jina = client(
            "https://api.jina.ai/v1",
            "jina-embeddings-v5-text-small",
            256,
        );
        assert_eq!(
            jina.request(&["document"], false).1["task"],
            "retrieval.passage"
        );
        assert_eq!(jina.request(&["query"], true).1["task"], "retrieval.query");
        let base = "https://api.jina.ai/v1";
        for (model, dims, query, passage) in [
            (
                "jina-ai/jina-embeddings-v5.1-omni-small",
                512,
                Some("retrieval.query"),
                Some("retrieval.passage"),
            ),
            (
                "jina-ai/jina-code-embeddings-1.5b",
                512,
                Some("nl2code.query"),
                Some("nl2code.passage"),
            ),
            ("jina-clip-v2", 512, Some("retrieval.query"), None),
            ("jina-ai/jina-clip-v1", 768, None, None),
            ("jina-embeddings-v2-base-zh", 768, None, None),
        ] {
            let client = client(base, model, dims);
            assert_eq!(client.model_name(), model);
            for (is_query, task) in [(true, query), (false, passage)] {
                let body = client.request(&["text"], is_query).1;
                assert_eq!(body["model"], model.trim_start_matches("jina-ai/"));
                assert_eq!(body.get("task").and_then(Value::as_str), task);
                assert_eq!(
                    body.get("dimensions").and_then(Value::as_u64),
                    (dims == 512).then_some(512)
                );
            }
        }
        for model in ["mistral-embed", "mistral-embed-2312"] {
            let mistral = ApiEmbedder::new(
                "fixture-key".into(),
                Some("https://api.mistral.ai/v1".into()),
                Some(model.into()),
                None,
            )
            .unwrap();
            assert_eq!(mistral.dimensions, 1024);
            let (_, body) = mistral.request(&["document"], false);
            assert_eq!(body["model"], model);
            assert!(body.get("dimensions").is_none());
        }
        for model in ["codestral-embed", "codestral-embed-2505"] {
            let (_, body) =
                client("https://api.mistral.ai/v1", model, 3072).request(&["code"], false);
            assert_eq!(body["model"], model);
            assert_eq!(body["output_dimension"], 3072);
            assert!(body.get("dimensions").is_none());
        }
        let custom = client("https://api.voyageai.com/v1", "voyage-3.5", 512);
        assert_eq!(custom.request(&["code"], false).1["output_dimension"], 512);
    }

    #[test]
    fn gemini_batches_one_vector_per_input_and_uses_model_specific_tasks() {
        let gemini = client(
            "https://generativelanguage.googleapis.com/v1beta",
            "gemini-embedding-001",
            768,
        );
        let (url, body) = gemini.request(&["one", "two"], false);
        assert!(url.ends_with("/models/gemini-embedding-001:batchEmbedContents"));
        assert_eq!(body["requests"].as_array().unwrap().len(), 2);
        assert_eq!(body["requests"][1]["content"]["parts"][0]["text"], "two");
        assert_eq!(body["requests"][0]["taskType"], "RETRIEVAL_DOCUMENT");
        assert_eq!(body["requests"][0]["outputDimensionality"], 768);
        let gemini2 = client(
            "https://generativelanguage.googleapis.com/v1beta",
            "gemini-embedding-2",
            768,
        );
        let body = gemini2.request(&["find me"], true).1;
        assert!(body["requests"][0].get("taskType").is_none());
        assert_eq!(
            body["requests"][0]["content"]["parts"][0]["text"],
            "task: search result | query: find me"
        );
    }

    #[test]
    fn space_identity_changes_with_endpoint_model_or_dimensions_but_not_keys() {
        let a = client("https://api.openai.com/v1", "text-embedding-3-small", 512);
        let rotated = ApiEmbedder::new(
            "rotated".into(),
            Some("https://API.OPENAI.COM/v1/".into()),
            Some("text-embedding-3-small".into()),
            Some(512),
        )
        .unwrap();
        assert_eq!(a.vector_space_id(), rotated.vector_space_id());
        assert_eq!(a.model_name(), "text-embedding-3-small");
        for other in [
            client("https://api.openai.com/v1", "text-embedding-3-small", 256),
            client("https://api.openai.com/v1", "text-embedding-3-large", 512),
            client("https://other.example/v1", "text-embedding-3-small", 512),
        ] {
            assert_ne!(a.vector_space_id(), other.vector_space_id());
        }
        assert_ne!(
            a.vector_space_id(),
            a.model_name(),
            "legacy model-only rows must not be reused"
        );
    }

    #[test]
    fn voyage_namespace_alias_keeps_saved_dimensions_and_vector_identity() {
        let base = "https://openrouter.ai/api/v1";
        for suffix in [
            "voyage-4",
            "voyage-4-large",
            "voyage-4-lite",
            "voyage-code-4",
            "voyage-multimodal-3.5",
        ] {
            let old = format!("voyageai/{suffix}");
            let canonical = format!("mongodb/{suffix}");
            assert_eq!(find_embedding_model(base, &old).unwrap().dimensions, 1024);
            assert_eq!(
                find_embedding_model(base, &canonical).unwrap().dimensions,
                1024
            );
            let original = client(base, &old, 1024);
            assert_eq!(original.model_name(), old);
            assert_eq!(
                original.vector_space_id(),
                ApiEmbedder::space_identity(base, &old, 1024, EmbeddingApiStyle::Openai)
            );
            assert_eq!(original.request(&["query"], false).1["model"], old);
        }
    }

    #[test]
    fn fixed_and_provider_specific_dimensions_are_validated_before_requests() {
        for (base, model, dimension) in [
            ("https://api.mistral.ai/v1", "mistral-embed", 512),
            (
                "https://api.siliconflow.com/v1",
                "Qwen/Qwen3-Embedding-4B",
                2560,
            ),
            (
                "https://workspace.cn-beijing.maas.aliyuncs.com/compatible-mode/v1",
                "text-embedding-v4",
                123,
            ),
            ("https://api.jina.ai/v1", "jina-embeddings-v3", 16),
            (
                "https://generativelanguage.googleapis.com/v1beta",
                "gemini-embedding-2",
                64,
            ),
        ] {
            assert!(ApiEmbedder::new(
                "key".into(),
                Some(base.into()),
                Some(model.into()),
                Some(dimension)
            )
            .is_err());
        }
    }

    #[test]
    fn malformed_vectors_never_enter_the_index() {
        let c = client("http://localhost:1234/v1", "custom", 2);
        for response in [
            json!([[[0, [1, 2]]]]),
            json!({"data":[]}),
            json!({"data":[{"index":1,"embedding":[1,2]}]}),
            json!({"data":[{"index":0,"embedding":[1]}]}),
            json!({"data":[{"index":0,"embedding":[1e39,2]}]}),
            json!({"data":[{"index":0,"embedding":[1,2]},{"index":0,"embedding":[3,4]}]}),
        ] {
            assert!(c
                .decode(&serde_json::to_vec(&response).unwrap(), 1)
                .is_err());
        }
        assert_eq!(
            c.decode(br#"{"data":[{"embedding":[1,2]}],"extra":null}"#, 1)
                .unwrap(),
            vec![vec![1., 2.]]
        );
        assert_eq!(
            c.decode(
                br#"{"data":[{"index":1,"embedding":[3,4]},{"index":0,"embedding":[1,2]}]}"#,
                2
            )
            .unwrap(),
            vec![vec![1., 2.], vec![3., 4.]]
        );
        let cohere = client("https://api.cohere.com/v2", "embed-v4.0", 256);
        assert!(cohere
            .decode(br#"{"embeddings":{"float":[[1,2]]}}"#, 1)
            .is_err());
        let response = json!({"embeddings":{"float":[vec![0.125;256]]}, "meta":{"billed_units":{"input_tokens":10}}});
        assert_eq!(
            cohere
                .decode(&serde_json::to_vec(&response).unwrap(), 1)
                .unwrap(),
            vec![vec![0.125; 256]]
        );
    }

    type TestServer = (String, std::thread::JoinHandle<Vec<(String, Value)>>);

    fn server(responses: Vec<Value>) -> TestServer {
        server_with_status("200 OK", responses)
    }

    fn server_with_status(status: &'static str, responses: Vec<Value>) -> TestServer {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        listener.set_nonblocking(true).unwrap();
        let thread = std::thread::spawn(move || {
            let mut requests = Vec::new();
            for response in responses {
                let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
                let mut socket = loop {
                    if let Ok((socket, _)) = listener.accept() {
                        break socket;
                    }
                    assert!(std::time::Instant::now() < deadline, "missing API request");
                    std::thread::sleep(std::time::Duration::from_millis(5));
                };
                socket.set_nonblocking(false).unwrap();
                socket
                    .set_read_timeout(Some(std::time::Duration::from_secs(5)))
                    .unwrap();
                let mut bytes = Vec::new();
                let (header, body) = loop {
                    let mut buffer = [0; 4096];
                    let read = socket.read(&mut buffer).unwrap();
                    assert!(read > 0);
                    bytes.extend_from_slice(&buffer[..read]);
                    if let Some(end) = bytes.windows(4).position(|part| part == b"\r\n\r\n") {
                        let header = String::from_utf8(bytes[..end].to_vec()).unwrap();
                        let length: usize = header
                            .lines()
                            .find_map(|line| {
                                line.to_ascii_lowercase()
                                    .strip_prefix("content-length:")
                                    .map(|value| value.trim().parse().unwrap())
                            })
                            .unwrap();
                        if bytes.len() >= end + 4 + length {
                            break (
                                header,
                                serde_json::from_slice(&bytes[end + 4..end + 4 + length]).unwrap(),
                            );
                        }
                    }
                };
                requests.push((header, body));
                let body = response.to_string();
                write!(socket, "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
            }
            requests
        });
        (base, thread)
    }

    #[test]
    fn embedding_errors_respect_cooldowns_and_never_echo_source_text() {
        for (status, code) in [
            ("307 Temporary Redirect\r\nLocation: /redirected", 307),
            ("401 Unauthorized", 401),
            ("429 Too Many Requests\r\nRetry-After: 23", 429),
            ("503 Service Unavailable\r\nRetry-After: 23", 503),
        ] {
            let (base, peer) = server_with_status(status, vec![json!({"error":"private text"})]);
            let failure = client(&base, "custom", 2)
                .call_api(&["private text"], false)
                .unwrap_err();
            assert!(!failure.retryable);
            assert!(!failure.error.to_string().contains("private text"));
            match failure.error {
                CoreError::RateLimited {
                    retry_after_secs: 23,
                } => assert_eq!(code, 429),
                CoreError::ProviderUnavailable { status, .. } => assert_eq!(code, status),
                other => panic!("Unexpected error: {other}"),
            }
            assert_eq!(peer.join().unwrap().len(), 1);
        }
    }

    #[test]
    fn real_http_honors_qwen_batch_limit_and_input_order() {
        let response = |count| json!({"data":(0..count).rev().map(|index| json!({"index":index,"embedding":vec![index as f32;64]})).collect::<Vec<_>>()});
        let (base, server) = server(vec![response(10), response(1)]);
        let mut c = client(
            "https://dashscope.aliyuncs.com/compatible-mode/v1",
            "text-embedding-v4",
            64,
        );
        c.base_url = base;
        let vectors = c.embed_batch(&["text"; 11]).unwrap();
        assert_eq!(vectors.len(), 11);
        assert_eq!(vectors[9][0], 9.);
        let requests = server.join().unwrap();
        assert_eq!(requests[0].1["input"].as_array().unwrap().len(), 10);
        assert_eq!(requests[1].1["input"].as_array().unwrap().len(), 1);
        assert!(requests[0].0.starts_with("POST /embeddings "));
        assert!(requests[0]
            .0
            .to_ascii_lowercase()
            .contains("authorization: bearer test-key"));
    }

    #[test]
    fn real_http_supports_keyless_local_auth() {
        let (base, local) = server(vec![json!({"data":[{"index":0,"embedding":[1,2]}]})]);
        let c = ApiEmbedder::new(String::new(), Some(base), Some("local".into()), Some(2)).unwrap();
        assert_eq!(c.embed_query("query").unwrap(), vec![1., 2.]);
        assert!(!local.join().unwrap()[0]
            .0
            .to_ascii_lowercase()
            .contains("authorization:"));
        assert!(ApiEmbedder::new(
            String::new(),
            Some("https://example.com/v1".into()),
            None,
            None
        )
        .is_err());
    }

    #[test]
    fn ambiguous_batch_indices_are_recovered_by_isolated_requests_without_guessing_order() {
        let (base, local) = server(vec![
            json!({"data":[{"index":0,"embedding":[9,9]},{"index":0,"embedding":[8,8]}]}),
            json!({"data":[{"index":0,"embedding":[1,2]}]}),
            json!({"data":[{"index":0,"embedding":[3,4]}]}),
            json!({"data":[{"index":0,"embedding":[5,6]}]}),
            json!({"data":[{"index":0,"embedding":[7,8]}]}),
        ]);
        let c = client(&base, "custom", 2);
        assert_eq!(
            c.embed_batch(&["one", "two"]).unwrap(),
            vec![vec![1., 2.], vec![3., 4.]]
        );
        assert_eq!(
            c.embed_batch(&["three", "four"]).unwrap(),
            vec![vec![5., 6.], vec![7., 8.]]
        );
        let requests = local.join().unwrap();
        assert_eq!(requests.len(), 5);
        for (request, expected) in requests[1..].iter().zip(["one", "two", "three", "four"]) {
            assert_eq!(request.1["input"], json!([expected]));
        }
    }

    #[test]
    fn real_http_gemini_uses_compatible_rest_fields_for_query_and_batch() {
        // The original EmbedContentRequest REST fields remain supported by
        // Google's current schema. Reject newer envelopes to cover older API
        // deployments as well: https://ai.google.dev/api/embeddings#EmbedContentRequest
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase", deny_unknown_fields)]
        struct RestEmbedRequest {
            model: String,
            content: Value,
            output_dimensionality: usize,
            task_type: Option<String>,
        }

        for model in ["gemini-embedding-001", "gemini-embedding-2"] {
            let (base, native) = server(vec![
                json!({"embeddings":[{"values":vec![1.;128]}]}),
                json!({"embeddings":[{"values":vec![2.;128]}, {"values":vec![3.;128]}]}),
            ]);
            let mut c = client(
                "https://generativelanguage.googleapis.com/v1beta",
                model,
                128,
            );
            c.base_url = base;
            assert_eq!(c.embed_query("query").unwrap(), vec![1.; 128]);
            assert_eq!(
                c.embed_batch(&["one", "two"]).unwrap(),
                vec![vec![2.; 128], vec![3.; 128]]
            );
            let requests = native.join().unwrap();
            for (index, (header, body)) in requests.into_iter().enumerate() {
                assert!(header.starts_with(&format!("POST /models/{model}:batchEmbedContents ")));
                let header = header.to_ascii_lowercase();
                assert!(header.contains("x-goog-api-key: test-key"));
                assert!(!header.contains("authorization:"));
                let batch: Vec<RestEmbedRequest> =
                    serde_json::from_value(body["requests"].clone()).unwrap();
                let texts = if index == 0 {
                    vec!["query"]
                } else {
                    vec!["one", "two"]
                };
                assert_eq!(batch.len(), texts.len());
                for (request, text) in batch.into_iter().zip(texts) {
                    assert_eq!(request.model, format!("models/{model}"));
                    assert_eq!(request.output_dimensionality, 128);
                    let expected_text = if model == "gemini-embedding-2" {
                        assert!(request.task_type.is_none());
                        if index == 0 {
                            format!("task: search result | query: {text}")
                        } else {
                            format!("title: none | text: {text}")
                        }
                    } else {
                        assert_eq!(
                            request.task_type.as_deref(),
                            Some(if index == 0 {
                                "RETRIEVAL_QUERY"
                            } else {
                                "RETRIEVAL_DOCUMENT"
                            })
                        );
                        text.to_string()
                    };
                    assert_eq!(request.content["parts"][0]["text"], expected_text);
                }
            }
        }
    }
}
