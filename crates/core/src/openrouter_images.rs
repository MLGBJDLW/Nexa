//! Public OpenRouter image discovery. Capabilities belong to the image endpoint,
//! not to similarly named chat models or direct vendor APIs.
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tokio::sync::Mutex;

use crate::error::CoreError;
use crate::image_provider_catalog::ImageModelPreset;

type CatalogCache = Option<(Instant, Arc<[ImageModelPreset]>)>;

pub fn parse_models(value: &Value) -> Vec<ImageModelPreset> {
    let bundled: HashMap<_, _> = bundled_models()
        .iter()
        .map(|model| (model.id.as_str(), model))
        .collect();
    value["data"].as_array().into_iter().flatten().filter_map(|model| {
        let id = model["id"].as_str()?.trim();
        if id.is_empty() { return None; }
        let parameters = &model["supported_parameters"];
        if !parameters.is_object() { return None; }
        let formats: Vec<String> = parameters.get("output_format").map(|format| {
            format["values"].as_array().into_iter().flatten().filter_map(Value::as_str)
                .filter(|format| matches!(*format, "png" | "jpeg" | "webp" | "svg")).map(str::to_string).collect()
        }).unwrap_or_else(|| vec!["png".into()]);
        if formats.is_empty() { return None; }
        if !model.pointer("/architecture/output_modalities").and_then(Value::as_array)?.iter().any(|v| v == "image") { return None; }
        let values = |name: &str| -> Vec<String> { parameters[name]["values"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect() };
        let ratios = values("aspect_ratio");
        let resolutions = values("resolution");
        let mut sizes = vec![json!({"value":"auto", "label":"Auto"})];
        for ratio in &ratios {
            if resolutions.is_empty() { if ratio != "auto" { sizes.push(json!({"value":ratio,"label":ratio})); } }
            else { for resolution in &resolutions { sizes.push(json!({"value":format!("{ratio}|{resolution}"),"label":format!("{ratio} · {resolution}")})); } }
        }
        if ratios.is_empty() { for resolution in resolutions { sizes.push(json!({"value":resolution,"label":resolution})); } }
        let requires_image = parameters.pointer("/input_references/min").and_then(Value::as_u64).unwrap_or(0) > 0;
        let image_only = requires_image && model.pointer("/architecture/input_modalities").and_then(Value::as_array)
            .is_some_and(|inputs| inputs.len() == 1 && inputs[0] == "image");
        let known = bundled.get(id);
        let Value::Object(mut metadata) = json!({"source":"official", "productReadiness":"known", "sizeOptions":sizes,
                "inputModalities":if image_only { vec!["image"] } else if parameters.pointer("/input_references/max").and_then(Value::as_u64).unwrap_or(0) > 0 { vec!["text", "image"] } else { vec!["text"] }, "outputModalities":["image"], "outputFormats":formats, "supportedParameters":parameters,
                "lastVerifiedAt":chrono::Utc::now().format("%Y-%m-%d").to_string()}) else { return None; };
        if let Some(known) = known {
            for key in ["status", "access", "productReadiness", "deprecationDate", "replacementModelId"] {
                if let Some(value) = known.metadata.get(key) {
                    metadata.insert(key.into(), value.clone());
                }
            }
        }
        Some(ImageModelPreset {
            id:id.into(), name:model["name"].as_str().unwrap_or(id).into(),
            recommended:known.is_some_and(|model| model.recommended),
            quality_options:Some(values("quality")), metadata,
        })
    }).collect()
}

pub async fn discover_models() -> Result<Vec<ImageModelPreset>, CoreError> {
    Ok(cached_models().await?.to_vec())
}

/// A tool call needs only one descriptor. Share the cached projection and
/// reserve the owned list for the desktop catalog transfer.
pub(crate) async fn cached_models() -> Result<Arc<[ImageModelPreset]>, CoreError> {
    static CACHE: OnceLock<Mutex<CatalogCache>> = OnceLock::new();
    let mut cache = CACHE.get_or_init(|| Mutex::new(None)).lock().await;
    if let Some((time, models)) = cache.as_ref() {
        if time.elapsed() < Duration::from_secs(600) {
            return Ok(models.clone());
        }
    }
    let mut response = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|e| CoreError::Llm(e.to_string()))?
        .get("https://openrouter.ai/api/v1/images/models")
        .send()
        .await
        .map_err(|e| CoreError::TransientLlm(format!("OpenRouter image discovery failed: {e}")))?
        .error_for_status()
        .map_err(|e| CoreError::Llm(e.to_string()))?;
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|e| CoreError::Parse(e.to_string()))?
    {
        if bytes.len().saturating_add(chunk.len()) > 4 * 1024 * 1024 {
            return Err(CoreError::Parse(
                "OpenRouter image catalog exceeds the size limit".into(),
            ));
        }
        bytes.extend_from_slice(&chunk);
    }
    let value: Value =
        serde_json::from_slice(&bytes).map_err(|e| CoreError::Parse(e.to_string()))?;
    let models: Arc<[ImageModelPreset]> = parse_models(&value).into();
    if models.is_empty() {
        return Err(CoreError::Parse(
            "OpenRouter returned no supported image models".into(),
        ));
    }
    *cache = Some((Instant::now(), models.clone()));
    Ok(models)
}

pub fn catalog_fallback() -> Vec<ImageModelPreset> {
    bundled_models().to_vec()
}

pub(crate) fn bundled_models() -> &'static [ImageModelPreset] {
    crate::image_provider_catalog::bundled_image_provider_presets()
        .iter()
        .find(|preset| preset.api_style == "openrouter_images")
        .map(|preset| preset.models.as_slice())
        .unwrap_or_default()
}

pub fn generation_body(
    model: &ImageModelPreset,
    prompt: &str,
    size: Option<&str>,
    quality: Option<&str>,
    output_format: &str,
) -> Result<Value, CoreError> {
    if model.metadata.get("status").and_then(Value::as_str) == Some("removed") {
        return Err(CoreError::InvalidInput(format!(
            "OpenRouter image model {} was retired. Choose a different model in Settings.",
            model.id
        )));
    }
    let parameters = &model.metadata["supportedParameters"];
    let mut body = json!({"model":model.id});
    if !model
        .metadata
        .get("inputModalities")
        .and_then(Value::as_array)
        .is_some_and(|inputs| inputs.len() == 1 && inputs[0] == "image")
    {
        body["prompt"] = json!(prompt);
    }
    let mut put = |name: &str, value: &str| -> Result<(), CoreError> {
        if value.is_empty() {
            return Ok(());
        }
        let values = parameters[name]["values"].as_array();
        if values.is_some_and(|values| values.iter().any(|v| v == value)) {
            body[name] = json!(value);
            Ok(())
        } else {
            Err(CoreError::InvalidInput(format!(
                "{} does not support {name}={value}",
                model.id
            )))
        }
    };
    if let Some(size) = size.filter(|s| !s.is_empty() && *s != "auto") {
        if let Some((ratio, resolution)) = size.split_once('|') {
            put("aspect_ratio", ratio)?;
            put("resolution", resolution)?;
        } else if size.contains(':') {
            put("aspect_ratio", size)?;
        } else {
            put("resolution", size)?;
        }
    }
    if let Some(quality) = quality.filter(|q| !q.is_empty()) {
        put("quality", quality)?;
    }
    if parameters.get("output_format").is_some() {
        put("output_format", output_format)?;
    } else if output_format != "png" {
        return Err(CoreError::InvalidInput(
            "This OpenRouter model returns PNG and does not expose an output format option".into(),
        ));
    }
    Ok(body)
}

/// The endpoint accepts typed image content parts, never paths or upload IDs.
pub fn set_reference_images(
    body: &mut Value,
    model: &ImageModelPreset,
    references: &[String],
) -> Result<(), CoreError> {
    let descriptor = &model.metadata["supportedParameters"]["input_references"];
    let min = descriptor["min"].as_u64().unwrap_or(0) as usize;
    let max = descriptor["max"].as_u64().unwrap_or(0).min(16) as usize;
    if references.len() < min || references.len() > max {
        return Err(CoreError::InvalidInput(format!(
            "{} requires {min}-{max} reference images; received {}",
            model.id,
            references.len()
        )));
    }
    if !references.is_empty() {
        body["input_references"] = references
            .iter()
            .map(|url| json!({"type":"image_url","image_url":{"url":url}}))
            .collect();
    }
    Ok(())
}

pub fn set_parameter(
    body: &mut Value,
    model: &ImageModelPreset,
    name: &str,
    value: Value,
) -> Result<(), CoreError> {
    let descriptor = &model.metadata["supportedParameters"][name];
    let valid = match descriptor["type"].as_str() {
        Some("enum") => descriptor["values"]
            .as_array()
            .is_some_and(|values| values.contains(&value)),
        Some("range") => value.as_u64().is_some_and(|n| {
            n >= descriptor["min"].as_u64().unwrap_or(0)
                && n <= descriptor["max"].as_u64().unwrap_or(0)
        }),
        _ => false,
    };
    if !valid {
        return Err(CoreError::InvalidInput(format!(
            "{} does not support {name}={value}",
            model.id
        )));
    }
    body[name] = value;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn jpeg_only_models_expose_the_format_accepted_by_the_endpoint() {
        let models = parse_models(
            &json!({"data":[{"id":"sourceful/riverflow-v2.5-fast","architecture":{"output_modalities":["image"]},"supported_parameters":{"output_format":{"type":"enum","values":["jpeg"]}}}]}),
        );
        assert_eq!(models[0].metadata["outputFormats"], json!(["jpeg"]));
        assert_eq!(
            generation_body(&models[0], "a river", None, None, "jpeg").unwrap()["output_format"],
            "jpeg"
        );
        assert!(generation_body(&models[0], "a river", None, None, "png").is_err());
        let bundled = catalog_fallback()
            .into_iter()
            .find(|m| m.id == "sourceful/riverflow-v2.5-fast")
            .unwrap();
        assert_eq!(bundled.metadata["outputFormats"], json!(["jpeg"]));
    }
    #[test]
    fn image_refresh_keeps_the_bundled_recommendation_and_readiness() {
        let models = parse_models(&json!({"data":[{
            "id": "google/gemini-nano-banana-2.1",
            "architecture": {"output_modalities": ["image"]},
            "supported_parameters": {"aspect_ratio": {"values": ["auto", "1:1"]}}
        }]}));
        assert!(models[0].recommended);
        assert_eq!(models[0].metadata["productReadiness"], "product_ready");
        assert_eq!(
            models[0].metadata["sizeOptions"].as_array().unwrap().len(),
            2
        );
        let large = bundled_models()
            .iter()
            .find(|row| row.id == "google/gemini-nano-banana-3")
            .unwrap();
        let body = generation_body(large, "fixture", Some("1:1|8K"), None, "png").unwrap();
        assert_eq!(body["resolution"], "8K");
        assert_eq!(body["aspect_ratio"], "1:1");
    }

    #[test]
    fn image_refresh_preserves_sunset_metadata_without_rewriting_the_request_route() {
        let id = "openai/gpt-image-2";
        let models = parse_models(&json!({"data":[{
            "id": id,
            "architecture": {"output_modalities": ["image"]},
            "supported_parameters": {"aspect_ratio": {"values": ["1:1"]}}
        }]}));
        assert_eq!(models.len(), 1);
        let model = &models[0];
        assert_eq!(model.id, id);
        assert_eq!(model.metadata["status"], "deprecated");
        assert_eq!(model.metadata["deprecationDate"], "2027-02-10");
        assert!(!model.metadata.contains_key("replacementModelId"));
        assert!(!model.recommended);
        let selected = generation_body(model, "fixture", Some("1:1"), None, "png").unwrap();
        assert_eq!(selected["model"], id);
    }

    #[test]
    fn retired_image_models_cannot_serialize_requests_from_stale_or_fallback_catalogs() {
        for id in [
            "openai/gpt-image-1-mini",
            "openai/gpt-5-image",
            "openai/gpt-5-image-mini",
            "microsoft/mai-image-2.5",
            "microsoft/mai-image-2.5-pro",
            "recraft/recraft-v4.1-flash-v2:free",
            "google/gemini-3.1-flash-image-preview",
            "google/gemini-3-pro-image-preview",
        ] {
            let stale = parse_models(&json!({"data":[{
                "id": id,
                "architecture": {"output_modalities": ["image"]},
                "supported_parameters": {"aspect_ratio": {"values": ["1:1"]}}
            }]}));
            let bundled = catalog_fallback()
                .into_iter()
                .find(|row| row.id == id)
                .unwrap();
            assert_eq!(stale.len(), 1);
            for model in [&stale[0], &bundled] {
                assert_eq!(model.id, id);
                assert_eq!(model.metadata["status"], "removed");
                assert!(!model.metadata.contains_key("replacementModelId"));
                assert!(!model.recommended);
                let error = generation_body(model, "fixture", None, None, "png").unwrap_err();
                assert!(error.to_string().contains(id));
            }
        }
    }

    #[test]
    fn image_discovery_filters_unsupported_outputs_and_drives_request_options() {
        let mut source = json!({"id":"vendor/new-image", "name":"New image", "architecture":{"output_modalities":["image"]},"supported_parameters":{"resolution":{"type":"enum","values":["2K"]},"quality":{"type":"enum","values":["high"]}}});
        let models = parse_models(&json!({"data":[source]}));
        assert_eq!(models.len(), 1);
        assert_eq!(
            generation_body(&models[0], "a cat", Some("2K"), Some("high"), "png").unwrap(),
            json!({"model":"vendor/new-image","prompt":"a cat","resolution":"2K","quality":"high"})
        );
        assert!(generation_body(&models[0], "a cat", Some("4K"), None, "png").is_err());
        source["supported_parameters"]["output_format"] = json!({"type":"enum","values":["svg"]});
        let models = parse_models(&json!({"data":[source]}));
        assert_eq!(models[0].metadata["outputFormats"], json!(["svg"]));
        let body = generation_body(&models[0], "a cat", None, None, "svg").unwrap();
        assert_eq!(body["output_format"], "svg");
        assert!(generation_body(&models[0], "a cat", None, None, "png").is_err());
        source["supported_parameters"]["output_format"] = json!({"type":"enum","values":["tiff"]});
        assert!(parse_models(&json!({"data":[source]})).is_empty());
        source["supported_parameters"]["output_format"] = json!({"type":"enum","values":["png"]});
        source["supported_parameters"]["input_references"] =
            json!({"type":"range","min":1,"max":5});
        let models = parse_models(&json!({"data":[source]}));
        assert_eq!(
            models[0].metadata["inputModalities"],
            json!(["text", "image"])
        );
        let mut body = generation_body(&models[0], "edit", None, None, "png").unwrap();
        assert!(set_reference_images(&mut body, &models[0], &[]).is_err());
        let reference = "data:image/png;base64,cGl4ZWxz".to_string();
        set_reference_images(&mut body, &models[0], &[reference.clone()]).unwrap();
        assert_eq!(
            body["input_references"],
            json!([{"type":"image_url","image_url":{"url":reference}}])
        );
        assert!(set_reference_images(&mut body, &models[0], &vec![reference.clone(); 6]).is_err());

        source["architecture"]["input_modalities"] = json!(["image"]);
        source["supported_parameters"] = json!({"input_references":{"min":1,"max":1}});
        let model = &parse_models(&json!({"data":[source]}))[0];
        let mut body = generation_body(model, "remove background", None, None, "png").unwrap();
        assert!(body.get("prompt").is_none());
        assert!(set_reference_images(&mut body, model, &[]).is_err());
        set_reference_images(&mut body, model, &[reference]).unwrap();
    }
}
