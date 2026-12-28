//! Configured JSON search transports. Each instance binds exactly one saved account.
use super::{SearchProvider, SearchProviderContext};
use crate::app_settings::{WebSearchCustomProviderConfig, WebSearchCustomProviderPreset};
use crate::web_search::{
    SearchEngine, SearchLanguage, SearchProviderFailure, SearchRegion, SearchRequest,
    SearchResultItem, TimeRange,
};
use async_trait::async_trait;
use reqwest::header::ACCEPT;

pub(crate) fn account_redirect_policy() -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(|attempt| {
        // Keep account headers and queries at the configured origin.
        if attempt
            .previous()
            .first()
            .is_some_and(|first| first.origin() != attempt.url().origin())
        {
            attempt.stop()
        } else {
            reqwest::redirect::Policy::limited(3).redirect(attempt)
        }
    })
}

impl From<WebSearchCustomProviderPreset> for SearchEngine {
    fn from(preset: WebSearchCustomProviderPreset) -> Self {
        match preset {
            WebSearchCustomProviderPreset::Deepseek => SearchEngine::Deepseek,
            WebSearchCustomProviderPreset::Bailian => SearchEngine::Bailian,
            WebSearchCustomProviderPreset::Brave => SearchEngine::Brave,
            WebSearchCustomProviderPreset::Tavily => SearchEngine::Tavily,
            WebSearchCustomProviderPreset::AnySearch => SearchEngine::AnySearch,
            WebSearchCustomProviderPreset::SerpApiGoogle => SearchEngine::SerpApiGoogle,
            WebSearchCustomProviderPreset::Searxng => SearchEngine::Searxng,
        }
    }
}

pub(super) struct ApiProvider<'a> {
    preset: WebSearchCustomProviderPreset,
    account: Option<&'a WebSearchCustomProviderConfig>,
}

impl<'a> ApiProvider<'a> {
    pub(super) fn unconfigured(preset: WebSearchCustomProviderPreset) -> Self {
        Self {
            preset,
            account: None,
        }
    }

    pub(super) fn configured(account: &'a WebSearchCustomProviderConfig) -> Self {
        Self {
            preset: account.preset,
            account: Some(account),
        }
    }
}

#[async_trait]
impl SearchProvider for ApiProvider<'_> {
    fn engine(&self) -> SearchEngine {
        self.preset.into()
    }

    fn supports_time_range(&self, time_range: TimeRange) -> bool {
        match self.preset {
            WebSearchCustomProviderPreset::Deepseek => false,
            WebSearchCustomProviderPreset::Bailian => bailian_freshness(time_range).is_some(),
            WebSearchCustomProviderPreset::Brave => time_range_for_brave(time_range).is_some(),
            WebSearchCustomProviderPreset::Tavily | WebSearchCustomProviderPreset::AnySearch => {
                time_range_word(time_range).is_some()
            }
            WebSearchCustomProviderPreset::SerpApiGoogle => {
                time_range_for_serpapi(time_range).is_some()
            }
            WebSearchCustomProviderPreset::Searxng => time_range_for_searxng(time_range).is_some(),
        }
    }

    async fn search(
        &self,
        request: &SearchRequest,
        ctx: &SearchProviderContext<'_>,
    ) -> Result<Vec<SearchResultItem>, SearchProviderFailure> {
        let provider = self
            .account
            .filter(|account| account.enabled && account.is_configured())
            .ok_or_else(|| {
                SearchProviderFailure::new(
                    self.engine(),
                    "not_configured",
                    "Select a configured search provider account in settings.",
                )
            })?;
        let client = ctx.client;
        match provider.preset {
            WebSearchCustomProviderPreset::Deepseek => {
                crate::web_search::providers::deepseek::search(provider, request).await
            }
            WebSearchCustomProviderPreset::Bailian => {
                search_bailian_provider(provider, request, client).await
            }
            WebSearchCustomProviderPreset::Brave => {
                search_brave_provider(provider, request, client).await
            }
            WebSearchCustomProviderPreset::Tavily => {
                search_tavily_provider(provider, request, client).await
            }
            WebSearchCustomProviderPreset::AnySearch => {
                search_anysearch_provider(provider, request, client).await
            }
            WebSearchCustomProviderPreset::SerpApiGoogle => {
                search_serpapi_google_provider(provider, request, client).await
            }
            WebSearchCustomProviderPreset::Searxng => {
                search_searxng_provider(provider, request, client).await
            }
        }
    }
}

fn custom_provider_failure(
    provider: &WebSearchCustomProviderConfig,
    code: impl Into<String>,
    message: impl Into<String>,
) -> SearchProviderFailure {
    SearchProviderFailure::new(SearchEngine::from(provider.preset), code, message)
}

async fn fetch_custom_json(
    provider: &WebSearchCustomProviderConfig,
    request_builder: reqwest::RequestBuilder,
) -> Result<serde_json::Value, SearchProviderFailure> {
    let response = request_builder.send().await.map_err(|e| {
        custom_provider_failure(
            provider,
            "request_failed",
            format!("{} request failed: {}", provider.name, e.without_url()),
        )
    })?;
    let status = response.status();
    let retry_after = super::retry_after_secs(response.headers());
    if status.as_u16() == 401 || status.as_u16() == 403 {
        return Err(custom_provider_failure(
            provider,
            "auth_failed",
            format!(
                "{} returned HTTP {status}; check the configured API key or endpoint",
                provider.name
            ),
        ));
    }
    if status.as_u16() == 429 {
        return Err(custom_provider_failure(
            provider,
            "rate_limited",
            format!("{} returned HTTP {status}", provider.name),
        )
        .with_retry_after(retry_after));
    }
    if !status.is_success() {
        return Err(custom_provider_failure(
            provider,
            "http_status",
            format!("{} returned HTTP {status}", provider.name),
        ));
    }
    response.json::<serde_json::Value>().await.map_err(|e| {
        custom_provider_failure(
            provider,
            "body_read_failed",
            format!(
                "{} response JSON could not be read: {}",
                provider.name,
                e.without_url()
            ),
        )
    })
}

fn value_string(value: &serde_json::Value, key: &str) -> String {
    value
        .get(key)
        .and_then(|value| value.as_str())
        .unwrap_or_default()
        .trim()
        .to_string()
}

fn first_value_string(value: &serde_json::Value, keys: &[&str]) -> String {
    keys.iter()
        .map(|key| value_string(value, key))
        .find(|value| !value.is_empty())
        .unwrap_or_default()
}

async fn endpoint(
    provider: &WebSearchCustomProviderConfig,
) -> Result<reqwest::Url, SearchProviderFailure> {
    let base = provider.effective_base_url().ok_or_else(|| {
        custom_provider_failure(
            provider,
            "not_configured",
            format!("{} endpoint is not configured", provider.name),
        )
    })?;
    crate::tools::fetch_url_tool::validate_url_for_fetch(&base)
        .await
        .map_err(|error| custom_provider_failure(provider, "invalid_base_url", error))
}

fn parse_items(
    provider: &WebSearchCustomProviderConfig,
    json: &serde_json::Value,
    path: &str,
    url_key: &str,
    snippet_keys: &[&str],
    limit: usize,
) -> Vec<SearchResultItem> {
    json.pointer(path)
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .take(limit)
        .enumerate()
        .filter_map(|(index, item)| {
            custom_result_item(
                provider,
                index + 1,
                value_string(item, "title"),
                value_string(item, url_key),
                first_value_string(item, snippet_keys),
            )
        })
        .collect()
}

fn custom_result_item(
    provider: &WebSearchCustomProviderConfig,
    rank: usize,
    title: String,
    url: String,
    snippet: String,
) -> Option<SearchResultItem> {
    let url_info = crate::web_search::providers::public_url_info(&url)?;
    Some(SearchResultItem {
        image: None,
        rank: 0,
        title: if title.trim().is_empty() {
            url_info.source.clone()
        } else {
            crate::web_search::providers::normalize_space(&title)
        },
        url: url_info.url,
        display_url: url_info.display_url,
        snippet: crate::web_search::providers::normalize_space(&snippet),
        source: url_info.source,
        engine: provider.preset.into(),
        provider_rank: rank,
        resolved: true,
        confidence: "high".to_string(),
    })
}

fn language_code(language: SearchLanguage) -> &'static str {
    match language {
        SearchLanguage::Zh => "zh",
        SearchLanguage::En | SearchLanguage::Auto => "en",
    }
}

fn country_code(region: SearchRegion) -> &'static str {
    match region {
        SearchRegion::MainlandCn => "cn",
        SearchRegion::Global | SearchRegion::Auto => "us",
    }
}

fn time_range_for_serpapi(time_range: TimeRange) -> Option<&'static str> {
    match time_range {
        TimeRange::Day => Some("qdr:d"),
        TimeRange::Week => Some("qdr:w"),
        TimeRange::Month => Some("qdr:m"),
        TimeRange::Year => Some("qdr:y"),
        TimeRange::Any => None,
    }
}

fn time_range_for_brave(time_range: TimeRange) -> Option<&'static str> {
    match time_range {
        TimeRange::Day => Some("pd"),
        TimeRange::Week => Some("pw"),
        TimeRange::Month => Some("pm"),
        TimeRange::Year => Some("py"),
        TimeRange::Any => None,
    }
}

fn time_range_word(time_range: TimeRange) -> Option<&'static str> {
    match time_range {
        TimeRange::Day => Some("day"),
        TimeRange::Week => Some("week"),
        TimeRange::Month => Some("month"),
        TimeRange::Year => Some("year"),
        TimeRange::Any => None,
    }
}

fn time_range_for_searxng(time_range: TimeRange) -> Option<&'static str> {
    match time_range {
        TimeRange::Day => Some("day"),
        TimeRange::Month => Some("month"),
        TimeRange::Year => Some("year"),
        TimeRange::Any | TimeRange::Week => None,
    }
}

fn bailian_freshness(time_range: TimeRange) -> Option<u16> {
    match time_range {
        TimeRange::Week => Some(7),
        TimeRange::Month => Some(30),
        TimeRange::Year => Some(365),
        TimeRange::Any | TimeRange::Day => None,
    }
}

// DashScope returns the actual sources. Its Chat Completions compatibility
// endpoint only reports usage, so never extract URLs from generated prose.
// https://help.aliyun.com/zh/model-studio/web-search
async fn search_bailian_provider(
    provider: &WebSearchCustomProviderConfig,
    request: &SearchRequest,
    client: &reqwest::Client,
) -> Result<Vec<SearchResultItem>, SearchProviderFailure> {
    let url = endpoint(provider).await?;
    let mut options = serde_json::json!({
        "search_strategy":"turbo", "forced_search":true, "enable_source":true
    });
    if let Some(days) = bailian_freshness(request.time_range) {
        options["freshness"] = days.into();
    }
    if let Some(site) = &request.site {
        options["assigned_site_list"] = serde_json::json!([site]);
    }
    let body = serde_json::json!({
        "model": "qwen3.5-flash",
        "input":{"messages":[{"role":"user","content":[{"text":request.query}]}]},
        "parameters":{"enable_search":true, "enable_thinking": false, "max_tokens":64, "search_options":options}
    });
    let json = fetch_custom_json(
        provider,
        client
            .post(url)
            .bearer_auth(provider.api_key.trim())
            .timeout(std::time::Duration::from_secs(30))
            .json(&body),
    )
    .await?;
    let path = "/output/search_info/search_results";
    if !json.pointer(path).is_some_and(serde_json::Value::is_array) {
        return Err(custom_provider_failure(provider, "missing_sources",
            "DashScope did not return search sources. Check the selected region and web search availability."));
    }
    Ok(parse_items(
        provider,
        &json,
        path,
        "url",
        &["snippet", "summary", "site_name"],
        request.limit,
    ))
}

async fn search_brave_provider(
    provider: &WebSearchCustomProviderConfig,
    request: &SearchRequest,
    client: &reqwest::Client,
) -> Result<Vec<SearchResultItem>, SearchProviderFailure> {
    let mut url = endpoint(provider).await?;
    url.query_pairs_mut()
        .append_pair("q", &request.effective_query)
        .append_pair("count", &request.limit.min(20).to_string())
        .append_pair("country", country_code(request.region))
        .append_pair("search_lang", language_code(request.language));
    if let Some(freshness) = time_range_for_brave(request.time_range) {
        url.query_pairs_mut().append_pair("freshness", freshness);
    }

    let json = fetch_custom_json(
        provider,
        client
            .get(url)
            .header(ACCEPT, "application/json")
            .header("X-Subscription-Token", provider.api_key.trim()),
    )
    .await?;
    Ok(parse_items(
        provider,
        &json,
        "/web/results",
        "url",
        &["description"],
        usize::MAX,
    ))
}

async fn search_tavily_provider(
    provider: &WebSearchCustomProviderConfig,
    request: &SearchRequest,
    client: &reqwest::Client,
) -> Result<Vec<SearchResultItem>, SearchProviderFailure> {
    let url = endpoint(provider).await?;
    let mut body = serde_json::json!({
        "query": request.effective_query,
        "search_depth": "basic",
        "max_results": request.limit.min(20),
        "include_answer": false,
        "include_images": false,
    });
    if let Some(time_range) = time_range_word(request.time_range) {
        if let Some(body) = body.as_object_mut() {
            body.insert("time_range".to_string(), serde_json::json!(time_range));
        }
    }
    let json = fetch_custom_json(
        provider,
        client
            .post(url)
            .header(ACCEPT, "application/json")
            .bearer_auth(provider.api_key.trim())
            .json(&body),
    )
    .await?;
    Ok(parse_items(
        provider,
        &json,
        "/results",
        "url",
        &["content"],
        usize::MAX,
    ))
}

async fn search_anysearch_provider(
    provider: &WebSearchCustomProviderConfig,
    request: &SearchRequest,
    client: &reqwest::Client,
) -> Result<Vec<SearchResultItem>, SearchProviderFailure> {
    let url = endpoint(provider).await?;
    let mut body = serde_json::json!({
        "query": request.effective_query,
        "max_results": request.limit.min(100),
        "language": match request.language {
            SearchLanguage::Zh => "zh-CN",
            SearchLanguage::En | SearchLanguage::Auto => "en",
        },
        "zone": match request.region {
            SearchRegion::MainlandCn => "cn",
            SearchRegion::Global | SearchRegion::Auto => "intl",
        },
    });
    if let Some(freshness) = time_range_word(request.time_range) {
        if let Some(body) = body.as_object_mut() {
            body.insert(
                "constraint".to_string(),
                serde_json::json!({ "freshness": freshness }),
            );
        }
    }

    let mut request_builder = client
        .post(url)
        .header(ACCEPT, "application/json")
        .json(&body);
    let api_key = provider.api_key.trim();
    if !api_key.is_empty() {
        request_builder = request_builder.bearer_auth(api_key);
    }

    let json = fetch_custom_json(provider, request_builder).await?;
    Ok(parse_items(
        provider,
        &json,
        "/results",
        "url",
        &["description", "content", "raw_content"],
        usize::MAX,
    ))
}

async fn search_serpapi_google_provider(
    provider: &WebSearchCustomProviderConfig,
    request: &SearchRequest,
    client: &reqwest::Client,
) -> Result<Vec<SearchResultItem>, SearchProviderFailure> {
    let mut url = endpoint(provider).await?;
    {
        let mut query = url.query_pairs_mut();
        query
            .append_pair("engine", "google")
            .append_pair("q", &request.effective_query)
            .append_pair("api_key", provider.api_key.trim())
            .append_pair("num", &request.limit.min(20).to_string())
            .append_pair("hl", language_code(request.language))
            .append_pair("gl", country_code(request.region));
        if let Some(tbs) = time_range_for_serpapi(request.time_range) {
            query.append_pair("tbs", tbs);
        }
    }

    let json =
        fetch_custom_json(provider, client.get(url).header(ACCEPT, "application/json")).await?;
    Ok(parse_items(
        provider,
        &json,
        "/organic_results",
        "link",
        &["snippet"],
        usize::MAX,
    ))
}

async fn search_searxng_provider(
    provider: &WebSearchCustomProviderConfig,
    request: &SearchRequest,
    client: &reqwest::Client,
) -> Result<Vec<SearchResultItem>, SearchProviderFailure> {
    let mut url = endpoint(provider).await?;
    if !url.path().trim_end_matches('/').ends_with("/search") {
        let base_path = url.path().trim_end_matches('/');
        url.set_path(&format!("{base_path}/search"));
    }
    {
        let mut query = url.query_pairs_mut();
        query
            .append_pair("q", &request.effective_query)
            .append_pair("format", "json")
            .append_pair("pageno", "1")
            .append_pair("language", language_code(request.language));
        if let Some(time_range) = time_range_for_searxng(request.time_range) {
            query.append_pair("time_range", time_range);
        }
    }

    let json =
        fetch_custom_json(provider, client.get(url).header(ACCEPT, "application/json")).await?;
    Ok(parse_items(
        provider,
        &json,
        "/results",
        "url",
        &["content"],
        request.limit.min(20),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_settings::WebSearchConfig;
    use crate::web_search::build_search_request;
    use crate::web_search::providers::{configured_provider, provider_for_engine};

    fn request() -> SearchRequest {
        build_search_request(
            serde_json::from_value(serde_json::json!({
                "query":"nexa", "time_range":"week"
            }))
            .unwrap(),
        )
        .unwrap()
    }

    #[tokio::test]
    async fn all_search_engines_have_adapters_and_api_engines_need_an_enabled_account() {
        let client = reqwest::Client::new();
        let ctx = SearchProviderContext { client: &client };
        for engine in [
            SearchEngine::Baidu,
            SearchEngine::Sogou,
            SearchEngine::Google,
            SearchEngine::Bing,
            SearchEngine::DuckDuckGo,
        ] {
            assert_eq!(provider_for_engine(engine).engine(), engine);
        }
        let accounts = WebSearchConfig::default().custom_providers;
        assert_eq!(accounts.len(), 7);
        for account in accounts {
            let engine = SearchEngine::from(account.preset);
            for provider in [provider_for_engine(engine), configured_provider(&account)] {
                assert_eq!(provider.engine(), engine);
                assert_eq!(
                    provider.supports_time_range(TimeRange::Week),
                    !matches!(engine, SearchEngine::Deepseek | SearchEngine::Searxng)
                );
                let failure = provider.search(&request(), &ctx).await.unwrap_err();
                assert_eq!(failure.engine, engine);
                assert_eq!(failure.code, "not_configured");
            }
        }
    }

    #[tokio::test]
    async fn account_requests_follow_redirects_only_at_the_configured_origin() {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let other = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/original", listener.local_addr().unwrap());
        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(account_redirect_policy())
            .timeout(std::time::Duration::from_secs(3))
            .build()
            .unwrap();
        let server = async {
            let other_url = format!("http://{}/other", other.local_addr().unwrap());
            for (expected, location) in
                [("/original", "/renamed"), ("/renamed", other_url.as_str())]
            {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut reader = BufReader::new(&mut socket);
                let mut headers = String::new();
                while !headers.ends_with("\r\n\r\n") {
                    assert_ne!(reader.read_line(&mut headers).await.unwrap(), 0);
                }
                assert!(headers.starts_with(&format!("GET {expected} ")));
                let reply = format!("HTTP/1.1 302 Found\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                socket.write_all(reply.as_bytes()).await.unwrap();
            }
        };
        let (response, ()) = tokio::time::timeout(std::time::Duration::from_secs(5), async {
            tokio::join!(client.get(url).send(), server)
        })
        .await
        .unwrap();
        let response = response.unwrap();
        assert_eq!(response.status(), reqwest::StatusCode::FOUND);
        assert_eq!(response.url().path(), "/renamed");
    }

    #[tokio::test]
    async fn configured_search_accounts_send_their_wire_format_and_normalize_results() {
        use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        // An explicit loopback HTTP proxy answers every request to the documentation IP.
        let client = reqwest::Client::builder()
            .no_proxy()
            .proxy(
                reqwest::Proxy::http(format!("http://{}", listener.local_addr().unwrap())).unwrap(),
            )
            .timeout(std::time::Duration::from_secs(5))
            .build()
            .unwrap();
        let ctx = SearchProviderContext { client: &client };
        for mut account in WebSearchConfig::default().custom_providers {
            let preset = account.preset;
            if preset == WebSearchCustomProviderPreset::Deepseek {
                continue; // DeepSeek's dedicated transport has its own wire/retry tests.
            }
            account.base_url = Some("http://192.0.2.1/search".into());
            account.enabled = true;
            account.api_key = "fixture".into();
            let request = request();
            let provider = configured_provider(&account);
            let server = async {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut reader = BufReader::new(&mut socket);
                let mut headers = String::new();
                while !headers.ends_with("\r\n\r\n") {
                    assert_ne!(reader.read_line(&mut headers).await.unwrap(), 0);
                }
                let headers = headers.to_ascii_lowercase();
                let length = headers
                    .lines()
                    .find_map(|line| line.strip_prefix("content-length: "))
                    .unwrap_or("0")
                    .parse::<usize>()
                    .unwrap();
                let mut body = vec![0; length];
                reader.read_exact(&mut body).await.unwrap();
                let body = String::from_utf8(body).unwrap();
                match preset {
                    WebSearchCustomProviderPreset::Tavily
                    | WebSearchCustomProviderPreset::AnySearch => {
                        assert!(
                            headers.starts_with("post ")
                                && headers.contains("authorization: bearer fixture")
                        );
                        let json: serde_json::Value = serde_json::from_str(&body).unwrap();
                        assert_eq!(json["query"], "nexa");
                        let range = if preset == WebSearchCustomProviderPreset::Tavily {
                            &json["time_range"]
                        } else {
                            &json["constraint"]["freshness"]
                        };
                        assert_eq!(range, "week");
                    }
                    WebSearchCustomProviderPreset::Bailian => {
                        assert!(
                            headers.starts_with("post ")
                                && headers.contains("authorization: bearer fixture")
                        );
                        let json: serde_json::Value = serde_json::from_str(&body).unwrap();
                        assert_eq!(json["input"]["messages"][0]["content"][0]["text"], "nexa");
                        assert_eq!(json["parameters"]["enable_search"], true);
                        assert_eq!(
                            json["parameters"]["search_options"],
                            serde_json::json!({
                                "forced_search": true, "enable_source": true, "search_strategy": "turbo", "freshness": 7
                            })
                        );
                    }
                    WebSearchCustomProviderPreset::Brave => assert!(
                        headers.contains("freshness=pw")
                            && headers.contains("x-subscription-token: fixture")
                    ),
                    WebSearchCustomProviderPreset::SerpApiGoogle => assert!(
                        headers.contains("engine=google") && headers.contains("api_key=fixture")
                    ),
                    WebSearchCustomProviderPreset::Searxng => {
                        assert!(headers.contains("format=json") && !headers.contains("time_range="))
                    }
                    WebSearchCustomProviderPreset::Deepseek => {
                        panic!("unexpected DeepSeek request")
                    }
                }
                let url = "https://example.com/docs";
                let payload = match preset {
                    WebSearchCustomProviderPreset::Bailian => serde_json::json!({
                        "output": {"choices": [{"message":{"content":"https://unsupported.invalid/"}}],
                            "search_info": {"search_results": [
                                {"title":"Nexa", "url":url, "site_name":"Documentation"},
                                {"url":"file:///private"}
                            ]}}
                    }),
                    WebSearchCustomProviderPreset::Brave => serde_json::json!({
                        "web": {"results": [{"title":"Nexa", "url":url, "description":"Documentation"}]}
                    }),
                    WebSearchCustomProviderPreset::SerpApiGoogle => serde_json::json!({
                        "organic_results": [{"title":"Nexa", "link":url, "snippet":"Documentation"}]
                    }),
                    WebSearchCustomProviderPreset::AnySearch => serde_json::json!({
                        "results": [{"title":"Nexa", "url":url, "raw_content":"Documentation"}]
                    }),
                    _ => serde_json::json!({
                        "results": [{"title":"Nexa", "url":url, "content":"Documentation"}]
                    }),
                }.to_string();
                let reply = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}", payload.len());
                socket.write_all(reply.as_bytes()).await.unwrap();
            };
            let (results, ()) = tokio::time::timeout(std::time::Duration::from_secs(10), async {
                tokio::join!(provider.search(&request, &ctx), server)
            })
            .await
            .unwrap();
            let results = results.unwrap();
            assert_eq!(results.len(), 1);
            assert_eq!(results[0].engine, SearchEngine::from(preset));
            assert_eq!(results[0].provider_rank, 1);
            assert_eq!(results[0].url, "https://example.com/docs");
            assert_eq!(results[0].snippet, "Documentation");
        }
    }
}
