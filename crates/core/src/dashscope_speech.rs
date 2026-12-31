//! DashScope's duplex task protocol, shared by Qwen Audio ASR and TTS.

use serde_json::{json, Value};
use url::Url;

pub fn task_endpoint(base_url: &str) -> Result<String, String> {
    let mut url = Url::parse(base_url.trim()).map_err(|e| format!("Invalid DashScope URL: {e}"))?;
    let scheme = match url.scheme() {
        "https" | "wss" => "wss",
        "http" | "ws" => "ws",
        _ => return Err("DashScope requires an HTTP or WebSocket URL".into()),
    };
    url.set_scheme(scheme)
        .map_err(|_| "Invalid DashScope scheme")?;
    let path = url.path().trim_end_matches('/');
    // Preserve the authority (including workspace domains and custom gateways).
    // Older saved TTS configurations used the HTTP service path.
    let path = if path.is_empty()
        || matches!(
            path,
            "/api/v1/services/audio/tts" | "/api/v1/services/audio/tts/SpeechSynthesizer"
        ) {
        "/api-ws/v1/inference".to_string()
    } else if path.ends_with("/inference") {
        path.to_string()
    } else {
        format!("{path}/inference")
    };
    url.set_path(&path);
    url.set_query(None);
    url.set_fragment(None);
    Ok(url.to_string())
}

pub fn task_message(action: &str, task_id: &str, payload: Value) -> Value {
    json!({"header": {"action": action, "task_id": task_id, "streaming": "duplex"}, "payload": payload})
}

pub fn task_error(event: &Value) -> String {
    event
        .pointer("/header/error_message")
        .and_then(Value::as_str)
        .or_else(|| event.pointer("/payload/message").and_then(Value::as_str))
        .unwrap_or("DashScope speech task failed")
        .to_string()
}

pub const QWEN_AUDIO_4_ASR: &str = "qwen-audio-4-asr-streaming";

pub fn is_streaming_asr_model(model: &str) -> bool {
    matches!(
        model.trim(),
        QWEN_AUDIO_4_ASR
            | "qwen-audio-3.1-asr-flash-streaming"
            | "qwen-audio-3.0-asr-flash-streaming"
            | "qwen-audio-3.1-asr-flash-message"
            | "fun-asr-realtime"
            | "fun-asr-realtime-2026-02-28"
            | "paraformer-realtime-v2"
    )
}

/// Dedicated meeting credentials on a phone may only go to an official
/// workspace, never a URL that merely contains an Alibaba region name.
pub fn is_asr_workspace_endpoint(base: &str) -> bool {
    let Ok(mut url) = Url::parse(base.trim()) else {
        return false;
    };
    if url.scheme() == "wss" && url.set_scheme("https").is_err() {
        return false;
    }
    if !matches!(
        url.path().trim_end_matches('/'),
        "" | "/api-ws/v1" | "/api-ws/v1/inference"
    ) {
        return false;
    }
    url.set_path("/compatible-mode/v1");
    matches!(
        crate::provider_catalog::alibaba_workspace_region(url.as_str()),
        Some("cn-beijing" | "ap-southeast-1" | "eu-central-1")
    )
}

fn qwen4_endpoint(base: &str) -> bool {
    let Ok(url) = Url::parse(base.trim()) else {
        return false;
    };
    let Some(host) = url.host_str() else {
        return false;
    };
    let host = host.trim_end_matches('.');
    if host == "maas.aliyuncs.com"
        || host.ends_with(".maas.aliyuncs.com")
        || host.ends_with(".dashscope.aliyuncs.com")
        || (host.starts_with("dashscope") && host.ends_with(".aliyuncs.com"))
    {
        return is_asr_workspace_endpoint(base);
    }
    // An explicitly configured private relay uses its own credential.
    matches!(url.scheme(), "https" | "wss" | "http" | "ws")
}

fn deployment_region(base: &str) -> Option<&'static str> {
    Url::parse(base.trim())
        .and_then(|url| url.join("/compatible-mode/v1"))
        .ok()
        .and_then(|mut url| {
            if url.scheme() == "wss" {
                url.set_scheme("https").ok()?;
            }
            crate::provider_catalog::alibaba_model_catalog_region(url.as_str())
        })
}

pub(crate) fn retired_asr_model(base: &str, style: &str, model: &str) -> bool {
    crate::speech_credentials::speech_input_presets()
        .iter()
        .any(|route| route.api_style == style && route.retired_model(model))
        && deployment_region(base).is_some()
}

pub(crate) fn streaming_model_available(base: &str, model: &str) -> bool {
    if base.trim().is_empty() || (model.trim() == QWEN_AUDIO_4_ASR && !qwen4_endpoint(base)) {
        return false;
    }
    // Custom gateways don't imply an official deployment region.
    deployment_region(base).is_none_or(|region| {
        crate::speech_credentials::speech_input_presets()
            .iter()
            .find(|route| route.api_style == "dashscope_streaming_asr")
            .and_then(|route| route.resolve_model(Some(model)))
            .is_some_and(|item| item.regions.iter().any(|r| r == region))
    })
}

pub fn is_realtime_asr_model(model: &str) -> bool {
    matches!(
        model.trim(),
        "qwen3-asr-flash-realtime" | "qwen3-asr-flash-realtime-2026-02-10"
    )
}

/// Qwen Audio 4 and Fun-ASR use the same language codes; only Fun-ASR
/// limits the request to a single hint. Never send unsupported locale tags.
pub(crate) fn streaming_languages(model: &str, language: Option<&str>) -> Vec<String> {
    let hints = crate::speech_to_text::transcription_language_hints(language);
    let (supported, limit) = match model.trim() {
        QWEN_AUDIO_4_ASR | "fun-asr-realtime" => (
            "zh en ja ko vi th id ms tl hi ar fr de es pt ru it nl sv da fi no el pl cs hu ro bg hr sk",
            if model.trim() == QWEN_AUDIO_4_ASR { 4 } else { 1 },
        ),
        "fun-asr-realtime-2026-02-28" => ("zh en ja", 1),
        "paraformer-realtime-v2" => ("zh en ja yue ko de fr ru", 4),
        _ => return hints.into_iter().take(4).collect(),
    };
    hints
        .iter()
        .filter_map(|hint| hint.split(['-', '_']).next())
        .map(str::to_ascii_lowercase)
        .filter(|lang| supported.split_whitespace().any(|code| code == lang))
        .take(limit)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qwen_audio_four_uses_workspace_hosts_and_explicit_private_relays() {
        assert!(is_streaming_asr_model(QWEN_AUDIO_4_ASR));
        for base in [
            "https://work.cn-beijing.maas.aliyuncs.com/api-ws/v1/inference",
            "wss://work.ap-southeast-1.maas.aliyuncs.com/api-ws/v1",
        ] {
            assert!(is_asr_workspace_endpoint(base));
            assert!(streaming_model_available(base, QWEN_AUDIO_4_ASR));
            assert!(task_endpoint(base)
                .unwrap()
                .ends_with("/api-ws/v1/inference"));
        }
        for base in [
            "https://dashscope.aliyuncs.com/api-ws/v1/inference",
            "https://dashscope-intl.aliyuncs.com/api-ws/v1/inference",
            "wss://work.eu-central-1.maas.aliyuncs.com/api-ws/v1/inference",
            "wss://work.cn-hongkong.maas.aliyuncs.com/api-ws/v1/inference",
            "https://trial.cn-beijing.maas.aliyuncs.com/api-ws/v1/inference",
            "https://work.cn-beijing.maas.aliyuncs.com/compatible-mode/v1",
            "http://work.cn-beijing.maas.aliyuncs.com/api-ws/v1/inference",
        ] {
            assert!(!streaming_model_available(base, QWEN_AUDIO_4_ASR), "{base}");
        }
        let proxy = "wss://relay.example/provider/inference";
        assert!(!is_asr_workspace_endpoint(proxy));
        assert!(streaming_model_available(proxy, QWEN_AUDIO_4_ASR));
        assert_eq!(
            streaming_languages(QWEN_AUDIO_4_ASR, Some("zh-CN auto en_US xx")),
            ["zh", "en"]
        );
    }

    #[test]
    fn task_endpoints_preserve_region_and_migrate_legacy_tts_paths() {
        let singapore = "wss://workspace.ap-southeast-1.maas.aliyuncs.com/api-ws/v1/inference";
        assert!(streaming_model_available(singapore, "fun-asr-realtime"));
        assert!(!streaming_model_available(
            singapore,
            "paraformer-realtime-v2"
        ));
        assert!(!streaming_model_available(
            "https://dashscope-intl.aliyuncs.com/api-ws/v1/inference",
            "fun-asr-realtime-2026-02-28"
        ));
        let frankfurt = "https://workspace.eu-central-1.maas.aliyuncs.com/api-ws/v1/inference";
        assert!(streaming_model_available(
            frankfurt,
            "qwen-audio-3.0-asr-flash-streaming"
        ));
        assert!(!streaming_model_available(
            frankfurt,
            "qwen-audio-3.1-asr-flash-streaming"
        ));
        assert_eq!(
            streaming_languages("fun-asr-realtime", Some("zh-CN en")),
            ["zh"]
        );
        assert_eq!(
            streaming_languages("paraformer-realtime-v2", Some("es yue")),
            ["yue"]
        );
        for (base, expected) in [
            (
                "https://dashscope.aliyuncs.com/api/v1/services/audio/tts",
                "wss://dashscope.aliyuncs.com/api-ws/v1/inference",
            ),
            (
                "https://workspace.ap-southeast-1.maas.aliyuncs.com/api-ws/v1",
                "wss://workspace.ap-southeast-1.maas.aliyuncs.com/api-ws/v1/inference",
            ),
            (
                "ws://localhost:1234/gateway/inference/",
                "ws://localhost:1234/gateway/inference",
            ),
        ] {
            assert_eq!(task_endpoint(base).unwrap(), expected);
        }
        assert!(task_endpoint("file:///tmp/speech").is_err());
    }
}
