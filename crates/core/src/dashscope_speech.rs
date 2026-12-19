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

pub fn is_streaming_asr_model(model: &str) -> bool {
    matches!(
        model.trim(),
        "qwen-audio-3.1-asr-flash-streaming"
            | "qwen-audio-3.0-asr-flash-streaming"
            | "qwen-audio-3.1-asr-flash-message"
            | "fun-asr-realtime"
            | "fun-asr-realtime-2026-02-28"
            | "paraformer-realtime-v2"
    )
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
    if base.trim().is_empty() {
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

/// Fun-ASR accepts one language. Paraformer and the February snapshot have
/// narrower lists than Qwen. Omit unsupported hints and let ASR auto-detect.
pub(crate) fn streaming_languages(model: &str, language: Option<&str>) -> Vec<String> {
    let hints = crate::speech_to_text::transcription_language_hints(language);
    let (supported, limit) = match model.trim() {
        "fun-asr-realtime" => (
            "zh en ja ko vi th id ms tl hi ar fr de es pt ru it nl sv da fi no el pl cs hu ro bg hr sk",
            1,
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
