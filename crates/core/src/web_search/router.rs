use std::collections::HashSet;

use reqwest::Url;

use super::model::{
    QueryImage, SearchEngine, SearchLanguage, SearchRegion, SearchRequest, SearchType, TimeRange,
    WebSearchArgs, WebSearchProviderProfile, WebSearchReranker, MAX_SEARCH_LIMIT,
};

fn validate_query_image(image: &QueryImage) -> Result<(), String> {
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    const MAX_BYTES: usize = 32 * 1024 * 1024;
    match (&image.url, &image.base64) {
        (Some(url), None) if url.chars().count() <= 8192
            && !url.chars().any(char::is_control)
            && super::providers::public_url_info(url).is_some() => {},
        (None, Some(encoded)) if !encoded.is_empty()
            && encoded.len() <= MAX_BYTES.div_ceil(3) * 4
            && STANDARD.decode(encoded).is_ok_and(|bytes| bytes.len() <= MAX_BYTES) => {},
        _ => return Err("image_to_image requires exactly one public HTTP(S) image.url or raw image.base64 (up to 32 MiB decoded, no data: prefix).".into()),
    }
    if let Some(r) = &image.region {
        if !(0.0 <= r.x_min
            && r.x_min < r.x_max
            && r.x_max <= 1.0
            && 0.0 <= r.y_min
            && r.y_min < r.y_max
            && r.y_max <= 1.0)
        {
            return Err("image.region must be a nonempty rectangle inside [0, 1].".into());
        }
    }
    Ok(())
}

pub fn build_search_request(args: WebSearchArgs) -> Result<SearchRequest, String> {
    let query = args.query.trim();
    if query.is_empty() && args.search_type != SearchType::ImageToImage {
        return Err("web_search requires a non-empty query".to_string());
    }
    match (args.search_type, &args.image) {
        (SearchType::ImageToImage, Some(image)) => validate_query_image(image)?,
        (SearchType::ImageToImage, None) => return Err("image_to_image requires an image".into()),
        (_, Some(_)) => return Err("Only image_to_image accepts an image".into()),
        _ => {}
    }
    if args.search_type != SearchType::Text && !args.engines.is_empty() {
        return Err("Image search uses configured DeepSeek Search only. Omit engines.".into());
    }

    let language = resolve_language(query, args.language);
    let region = resolve_region(language, args.region);
    let provider_profile = args.provider_profile.unwrap_or_default();
    let explicit_engines = !args.engines.is_empty();
    let engines = if args.search_type == SearchType::Text {
        resolve_engines(language, region, provider_profile, &args.engines)?
    } else {
        Vec::new()
    };
    let site = normalize_site(args.site.as_deref())?;
    let effective_query = match site.as_deref() {
        Some(site) => format!("site:{site} {query}"),
        None => query.to_string(),
    };
    let reranker = resolve_reranker(query, args.time_range, args.reranker.unwrap_or_default());

    Ok(SearchRequest {
        search_type: args.search_type,
        image: args.image.map(std::sync::Arc::new),
        query: query.to_string(),
        effective_query,
        limit: args.limit.clamp(1, MAX_SEARCH_LIMIT),
        region,
        language,
        engines,
        explicit_engines,
        time_range: args.time_range,
        site,
        include_snippets: args.include_snippets,
        provider_profile,
        reranker,
    })
}

fn resolve_language(query: &str, requested: SearchLanguage) -> SearchLanguage {
    match requested {
        SearchLanguage::Auto if contains_cjk(query) => SearchLanguage::Zh,
        SearchLanguage::Auto => SearchLanguage::En,
        explicit => explicit,
    }
}

fn resolve_region(language: SearchLanguage, requested: SearchRegion) -> SearchRegion {
    match requested {
        SearchRegion::Auto if language == SearchLanguage::Zh => SearchRegion::MainlandCn,
        SearchRegion::Auto => SearchRegion::Global,
        explicit => explicit,
    }
}

fn resolve_engines(
    language: SearchLanguage,
    region: SearchRegion,
    provider_profile: WebSearchProviderProfile,
    requested: &[String],
) -> Result<Vec<SearchEngine>, String> {
    if requested.is_empty() {
        return Ok(default_engines_for_profile(
            language,
            region,
            provider_profile,
        ));
    }

    let mut engines = Vec::new();
    let mut unknown = Vec::new();
    let mut seen = HashSet::new();
    for engine in requested {
        match SearchEngine::parse(engine) {
            Some(parsed) if !parsed.is_native() => unknown.push(engine.clone()),
            Some(parsed) if seen.insert(parsed) => engines.push(parsed),
            Some(_) => {}
            None => unknown.push(engine.clone()),
        }
    }

    if !unknown.is_empty() {
        return Err(format!(
            "Unsupported search engine(s): {}. Allowed in tool arguments: baidu, sogou, google, bing, duckduckgo. Configure DeepSeek, Bailian, Brave, Tavily, AnySearch, SerpAPI, or SearXNG in settings instead.",
            unknown.join(", ")
        ));
    }
    if engines.is_empty() {
        return Err("No valid search engines were requested".to_string());
    }

    if language == SearchLanguage::Zh || region == SearchRegion::MainlandCn {
        engines.sort_by_key(|engine| match engine {
            SearchEngine::Baidu => 0,
            SearchEngine::Sogou => 1,
            SearchEngine::Google => 2,
            SearchEngine::Bing => 3,
            SearchEngine::DuckDuckGo => 4,
            SearchEngine::Brave
            | SearchEngine::Deepseek
            | SearchEngine::Bailian
            | SearchEngine::Tavily
            | SearchEngine::AnySearch
            | SearchEngine::SerpApiGoogle
            | SearchEngine::Searxng => 5,
        });
    }

    Ok(engines)
}

pub(crate) fn default_engines_for_profile(
    language: SearchLanguage,
    region: SearchRegion,
    provider_profile: WebSearchProviderProfile,
) -> Vec<SearchEngine> {
    let mainland = language == SearchLanguage::Zh || region == SearchRegion::MainlandCn;
    match provider_profile {
        WebSearchProviderProfile::Default | WebSearchProviderProfile::Free if mainland => {
            vec![SearchEngine::Baidu, SearchEngine::Sogou, SearchEngine::Bing]
        }
        WebSearchProviderProfile::Default | WebSearchProviderProfile::Free => {
            vec![
                SearchEngine::Google,
                SearchEngine::DuckDuckGo,
                SearchEngine::Bing,
            ]
        }
        WebSearchProviderProfile::FreeVerified if mainland => vec![
            SearchEngine::Baidu,
            SearchEngine::Sogou,
            SearchEngine::Bing,
            SearchEngine::DuckDuckGo,
        ],
        WebSearchProviderProfile::FreeVerified => vec![
            SearchEngine::Google,
            SearchEngine::Bing,
            SearchEngine::DuckDuckGo,
            SearchEngine::Sogou,
        ],
        WebSearchProviderProfile::MaxEvidence if mainland => vec![
            SearchEngine::Baidu,
            SearchEngine::Sogou,
            SearchEngine::Bing,
            SearchEngine::DuckDuckGo,
        ],
        WebSearchProviderProfile::MaxEvidence => vec![
            SearchEngine::Google,
            SearchEngine::Bing,
            SearchEngine::DuckDuckGo,
            SearchEngine::Sogou,
            SearchEngine::Baidu,
        ],
    }
}

fn resolve_reranker(
    query: &str,
    time_range: TimeRange,
    requested: WebSearchReranker,
) -> WebSearchReranker {
    if requested != WebSearchReranker::Auto {
        return requested;
    }

    let lower = query.to_ascii_lowercase();
    if contains_any(
        &lower,
        &[
            "docs",
            "documentation",
            "api",
            "sdk",
            "reference",
            "guide",
            "manual",
            "release notes",
        ],
    ) {
        return WebSearchReranker::DocsFirst;
    }
    if contains_any(
        &lower,
        &[
            "paper",
            "study",
            "research",
            "journal",
            "arxiv",
            "pubmed",
            "doi",
            "clinical trial",
        ],
    ) {
        return WebSearchReranker::Research;
    }
    if matches!(time_range, TimeRange::Day | TimeRange::Week)
        || contains_any(
            &lower,
            &["news", "latest", "today", "yesterday", "breaking", "report"],
        )
    {
        return WebSearchReranker::NewsBalanced;
    }

    WebSearchReranker::None
}

fn contains_any(value: &str, needles: &[&str]) -> bool {
    needles.iter().any(|needle| value.contains(needle))
}

fn normalize_site(site: Option<&str>) -> Result<Option<String>, String> {
    let Some(site) = site.map(str::trim).filter(|site| !site.is_empty()) else {
        return Ok(None);
    };

    if site.split_whitespace().count() > 1 {
        return Err("site must be a single domain or URL".to_string());
    }

    let host = if site.starts_with("http://") || site.starts_with("https://") {
        Url::parse(site)
            .map_err(|e| format!("Invalid site URL: {e}"))?
            .host_str()
            .ok_or_else(|| "site URL has no host".to_string())?
            .to_string()
    } else {
        site.trim_matches('/').to_string()
    };

    let host = host
        .trim_start_matches("www.")
        .trim()
        .trim_matches('.')
        .to_ascii_lowercase();
    if host.is_empty()
        || host.contains('/')
        || host.contains('\\')
        || host.contains(':')
        || host == "localhost"
    {
        return Err("site must be a public domain such as example.com".to_string());
    }

    Ok(Some(host))
}

fn contains_cjk(value: &str) -> bool {
    value.chars().any(|ch| {
        matches!(
            ch as u32,
            0x3400..=0x4DBF
                | 0x4E00..=0x9FFF
                | 0xF900..=0xFAFF
                | 0x20000..=0x2A6DF
                | 0x2A700..=0x2B73F
                | 0x2B740..=0x2B81F
                | 0x2B820..=0x2CEAF
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::web_search::model::TimeRange;

    fn args(query: &str) -> WebSearchArgs {
        WebSearchArgs {
            search_type: SearchType::Text,
            image: None,
            query: query.to_string(),
            limit: 8,
            region: SearchRegion::Auto,
            language: SearchLanguage::Auto,
            engines: Vec::new(),
            time_range: TimeRange::Any,
            site: None,
            include_snippets: true,
            provider_profile: None,
            reranker: None,
        }
    }

    #[test]
    fn image_queries_reject_wrong_modes_invalid_crops_and_non_public_images() {
        use serde_json::json;
        for invalid in [
            json!({"query":"foo","image":{"url":"https://example.com/"}}),
            json!({"type":"text_to_image","query":"foo","image":{"base64":"YQ=="}}),
            json!({"type":"text_to_image","query":"foo","engines":["bing"]}),
            json!({"type":"text_to_image"}),
            json!({"type":"image_to_image"}),
            json!({"type":"image_to_image","image":{"base64":"YQ==","url":"https://example.com/"}}),
            json!({"type":"image_to_image","image":{"url":"http://localhost/"}}),
            json!({"type":"image_to_image","image":{"url":"https://name:pw@example.com/"}}),
            json!({"type":"image_to_image","image":{"base64":"data:image/png;base64,YQ=="}}),
            json!({"type":"image_to_image","image":{"base64":"YQ==","region":{"x_max":0.5,"x_min":0.6}}}),
            json!({"type":"image_to_image","image":{"base64":"YQ==","region":{"y_max":1.1}}}),
        ] {
            assert!(build_search_request(serde_json::from_value(invalid).unwrap()).is_err());
        }
    }

    #[test]
    fn chinese_queries_route_to_baidu_first() {
        let request = build_search_request(args("人工智能 搜索 引擎")).unwrap();

        assert_eq!(request.language, SearchLanguage::Zh);
        assert_eq!(request.region, SearchRegion::MainlandCn);
        assert_eq!(
            request.engines,
            vec![SearchEngine::Baidu, SearchEngine::Sogou, SearchEngine::Bing]
        );
    }

    #[test]
    fn english_queries_use_google_first_with_global_fallbacks() {
        let request = build_search_request(args("Tauri sidecar external binary")).unwrap();

        assert_eq!(request.language, SearchLanguage::En);
        assert_eq!(request.region, SearchRegion::Global);
        assert_eq!(
            request.engines,
            vec![
                SearchEngine::Google,
                SearchEngine::DuckDuckGo,
                SearchEngine::Bing
            ]
        );
    }

    #[test]
    fn explicit_chinese_engine_list_still_puts_baidu_first() {
        let mut raw = args("中文 搜索");
        raw.engines = vec!["bing".to_string(), "baidu".to_string()];

        let request = build_search_request(raw).unwrap();

        assert_eq!(
            request.engines,
            vec![SearchEngine::Baidu, SearchEngine::Bing]
        );
    }

    #[test]
    fn site_filter_stays_single_focused_query() {
        let mut raw = args("searxng");
        raw.site = Some("https://github.com/search".to_string());

        let request = build_search_request(raw).unwrap();

        assert_eq!(request.site.as_deref(), Some("github.com"));
        assert_eq!(request.effective_query, "site:github.com searxng");
    }

    #[test]
    fn max_evidence_profile_uses_all_native_engines() {
        let mut raw = args("current search coverage");
        raw.provider_profile = Some(WebSearchProviderProfile::MaxEvidence);

        let request = build_search_request(raw).unwrap();

        assert_eq!(
            request.engines,
            vec![
                SearchEngine::Google,
                SearchEngine::Bing,
                SearchEngine::DuckDuckGo,
                SearchEngine::Sogou,
                SearchEngine::Baidu
            ]
        );
    }

    #[test]
    fn auto_reranker_detects_docs_queries() {
        let request = build_search_request(args("tauri api reference")).unwrap();

        assert_eq!(request.reranker, WebSearchReranker::DocsFirst);
    }
}
