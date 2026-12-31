//! Explicit structured decisions, separate from text-generating agent models.

use std::collections::BTreeMap;
use std::sync::OnceLock;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::error::CoreError;

#[path = "system_one_openai.rs"]
mod openai;

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemOneConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connection_id: Option<String>,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_provider")]
    pub provider: String,
    #[serde(default)]
    pub api_key: String,
    #[serde(default = "default_model")]
    pub model: String,
    #[serde(default)]
    pub base_url: Option<String>,
}

impl std::fmt::Debug for SystemOneConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SystemOneConfig")
            .field("enabled", &self.enabled)
            .field("provider", &self.provider)
            .field("model", &self.model)
            .field("credential_configured", &!self.api_key.is_empty())
            .finish()
    }
}

fn default_provider() -> String {
    "typesafe".into()
}
fn default_model() -> String {
    "jev-latest".into()
}

impl Default for SystemOneConfig {
    fn default() -> Self {
        Self {
            connection_id: None,
            enabled: false,
            provider: default_provider(),
            api_key: String::new(),
            model: String::new(),
            base_url: None,
        }
    }
}

impl SystemOneConfig {
    pub fn is_configured(&self) -> bool {
        self.enabled
            && !self.api_key.trim().is_empty()
            && !self.model.trim().is_empty()
            && endpoint(self).is_ok()
            && catalog_model(&self.provider, self.model.trim()).is_ok()
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemOnePreset {
    pub id: String,
    pub name: String,
    pub base_url: String,
    #[serde(default)]
    pub requires_listed_model: bool,
    pub models: Vec<SystemOneModel>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemOneModel {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub status: String,
    pub resolved_model: Option<String>,
}

pub fn presets() -> &'static [SystemOnePreset] {
    static PRESETS: OnceLock<Vec<SystemOnePreset>> = OnceLock::new();
    PRESETS.get_or_init(|| {
        serde_json::from_str(include_str!(
            "../../../shared/system-one-provider-presets.json"
        ))
        .expect("valid System One presets")
    })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Question {
    Noul {
        instructions: Value,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        criteria: Option<BTreeMap<String, Value>>,
    },
    Choice {
        instructions: Value,
        criteria: BTreeMap<String, Value>,
    },
    Score {
        instructions: Value,
        criteria: Vec<Value>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DecisionRequest {
    pub state: Value,
    pub questions: BTreeMap<String, Question>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

fn description(value: &Value) -> bool {
    value.is_string() || value.is_object() || value.is_array()
}

impl DecisionRequest {
    pub fn validate(&self) -> Result<(), CoreError> {
        if !description(&self.state) || self.questions.is_empty() {
            return Err(CoreError::InvalidInput(
                "System One needs text/structured state and at least one question.".into(),
            ));
        }
        if self
            .model
            .as_ref()
            .is_some_and(|model| model.trim().is_empty())
        {
            return Err(CoreError::InvalidInput(
                "System One model cannot be empty.".into(),
            ));
        }
        for question in self.questions.values() {
            let (instructions, valid_criteria) = match question {
                Question::Noul {
                    instructions,
                    criteria,
                } => (
                    instructions,
                    criteria.as_ref().is_none_or(|criteria| {
                        criteria.iter().all(|(key, value)| {
                            matches!(key.as_str(), "true" | "false") && description(value)
                        })
                    }),
                ),
                Question::Choice {
                    instructions,
                    criteria,
                } => (
                    instructions,
                    !criteria.is_empty()
                        && criteria.len() <= 255
                        && criteria
                            .values()
                            .all(|value| value.is_null() || description(value)),
                ),
                Question::Score {
                    instructions,
                    criteria,
                } => (
                    instructions,
                    (2..=10).contains(&criteria.len()) && criteria.iter().all(description),
                ),
            };
            if !description(instructions) || !valid_criteria {
                return Err(CoreError::InvalidInput("Invalid System One question: use Noul with optional true/false criteria, Choice with 1-255 options, or Score with 2-10 ordered levels; descriptions accept text, objects or arrays.".into()));
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Answer {
    // A refusal is an explicit outcome, never a negative or zero-valued answer.
    Refusal {},
    Noul {
        noul: f64,
    },
    Choice {
        choice: String,
        probabilities: BTreeMap<String, f64>,
        confidence: f64,
    },
    Score {
        score: f64,
        probabilities: BTreeMap<String, f64>,
        confidence: f64,
        legend: BTreeMap<String, Value>,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DecisionUsage {
    pub input_tokens: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cost: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DecisionResponse {
    pub model: String,
    pub answers: BTreeMap<String, Answer>,
    pub usage: DecisionUsage,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub annotations: Vec<Value>,
}

fn probability(value: f64) -> bool {
    value.is_finite() && (0.0..=1.0).contains(&value)
}

fn distribution(
    probabilities: &BTreeMap<String, f64>,
    expected: impl Iterator<Item = String>,
) -> bool {
    let keys: std::collections::BTreeSet<_> = expected.collect();
    probabilities
        .keys()
        .cloned()
        .collect::<std::collections::BTreeSet<_>>()
        == keys
        && probabilities.values().copied().all(probability)
        && (probabilities.values().sum::<f64>() - 1.0).abs() <= 0.001
}

impl DecisionResponse {
    fn validate(&self, request: &DecisionRequest) -> Result<(), CoreError> {
        let valid = !self.model.trim().is_empty()
            && self
                .usage
                .cost
                .is_none_or(|cost| cost.is_finite() && cost >= 0.0)
            && self.answers.len() == request.questions.len()
            && request.questions.iter().all(|(id, question)| {
                match (question, self.answers.get(id)) {
                    (_, Some(Answer::Refusal {})) => true,
                    (Question::Noul { .. }, Some(Answer::Noul { noul })) => probability(*noul),
                    (
                        Question::Choice { criteria, .. },
                        Some(Answer::Choice {
                            choice,
                            probabilities,
                            confidence,
                        }),
                    ) => {
                        probability(*confidence)
                            && distribution(probabilities, criteria.keys().cloned())
                            && probabilities.get(choice).is_some_and(|selected| {
                                probabilities.values().all(|p| p <= &(selected + 0.000001))
                            })
                    }
                    (
                        Question::Score { criteria, .. },
                        Some(Answer::Score {
                            score,
                            probabilities,
                            confidence,
                            legend,
                        }),
                    ) => {
                        probability(*confidence)
                            && score.is_finite()
                            && (0.0..=(criteria.len() - 1) as f64).contains(score)
                            && distribution(
                                probabilities,
                                (0..criteria.len()).map(|index| index.to_string()),
                            )
                            && legend.keys().eq(probabilities.keys())
                            && (score
                                - probabilities
                                    .iter()
                                    .map(|(index, p)| index.parse::<f64>().unwrap_or(f64::NAN) * p)
                                    .sum::<f64>())
                            .abs()
                                <= 0.001
                    }
                    _ => false,
                }
            });
        if valid {
            Ok(())
        } else {
            Err(CoreError::InvalidInput("System One returned answers that do not match the requested types, options or probability ranges.".into()))
        }
    }
}

pub(crate) fn base_endpoint(config: &SystemOneConfig) -> Result<reqwest::Url, CoreError> {
    let preset = presets()
        .iter()
        .find(|preset| preset.id == config.provider)
        .ok_or_else(|| CoreError::InvalidInput("Unknown System One provider.".into()))?;
    let base = config
        .base_url
        .as_deref()
        .map(str::trim)
        .filter(|url| !url.is_empty())
        .unwrap_or(&preset.base_url);
    let url = reqwest::Url::parse(base).map_err(|_| {
        CoreError::InvalidInput(
            "Enter the provider's HTTPS System One base URL in Settings.".into(),
        )
    })?;
    let host_matches = if preset.base_url.is_empty() {
        // Workspace routes and shared credentials use the same region allowlist.
        crate::provider_credentials::feature_endpoint(
            &config.provider,
            Some(base),
            "systemOne",
            &preset.id,
            &preset.base_url,
        )
        .is_some()
    } else {
        reqwest::Url::parse(&preset.base_url)
            .is_ok_and(|expected| url.host_str() == expected.host_str())
    };
    let path = url.path().trim_end_matches('/');
    let expected_path = if config.provider.starts_with("alibaba-model-studio-") {
        "/compatible-mode/v1"
    } else if config.provider == "openrouter" {
        "/api/v1"
    } else {
        "/v1"
    };
    if url.scheme() != "https"
        || !host_matches
        || path != expected_path
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || url.port_or_known_default() != Some(443)
    {
        return Err(CoreError::InvalidInput("System One base URL must match the selected provider and region, without credentials, query or fragment.".into()));
    }
    Ok(url)
}

fn endpoint(config: &SystemOneConfig) -> Result<reqwest::Url, CoreError> {
    let mut url = base_endpoint(config)?;
    let operation = match config.provider.as_str() {
        "openrouter" | "openai" | "jina" => "decisions",
        _ => "systemone",
    };
    url.set_path(&format!("{}/{operation}", url.path().trim_end_matches('/')));
    Ok(url)
}

impl crate::db::Database {
    /// Resolve a saved chat key for this request. The settings row retains only
    /// an explicit override, so key rotation and deletion apply immediately.
    pub fn resolve_system_one_credential(
        &self,
        config: &mut SystemOneConfig,
    ) -> Result<(), CoreError> {
        if let Some(id) = &config.connection_id {
            config.api_key.clear();
            if config.enabled {
                config.api_key = self.bound_capability_key(id, |source| {
                    crate::capability_credentials::matches_system_one(source, config)
                })?;
            }
            return Ok(());
        }
        if !config.enabled || !config.api_key.trim().is_empty() {
            return Ok(());
        }
        let Ok(base) = base_endpoint(config) else {
            return Ok(());
        };
        let scope = crate::provider_credentials::scope;
        let target = scope(&config.provider, Some(base.as_str()));
        if let Some(source) = self
            .list_agent_configs()?
            .into_iter()
            .filter(|source| {
                !source.api_key.trim().is_empty()
                    && scope(&source.provider, source.base_url.as_deref()) == target
            })
            .min_by_key(|source| !source.is_default)
        {
            config.api_key = source.api_key;
        }
        Ok(())
    }
}

fn catalog_model(
    provider: &str,
    model: &str,
) -> Result<Option<&'static SystemOneModel>, CoreError> {
    let preset = presets().iter().find(|preset| preset.id == provider);
    let entry = preset.and_then(|preset| preset.models.iter().find(|row| row.id == model));
    if preset.is_some_and(|p| p.requires_listed_model) && entry.is_none() {
        return Err(CoreError::InvalidInput(format!(
            "Select a supported decision model for {provider} in Settings."
        )));
    }
    if (provider == "siliconflow-cn" && model == "diffusiongemma")
        || entry.is_some_and(|row| row.status == "removed")
    {
        return Err(CoreError::InvalidInput(format!("The selected structured decision model '{model}' has been retired on {provider}. Choose an available model in Settings. No paid route was selected automatically.")));
    }
    Ok(entry)
}

fn prepare_request(
    config: &SystemOneConfig,
    request: &DecisionRequest,
    policy: &crate::privacy::ChatPrivacyPolicy,
) -> Result<DecisionRequest, CoreError> {
    request.validate()?;
    let model = request.model.as_deref().unwrap_or(&config.model).trim();
    let catalog_model = catalog_model(&config.provider, model)?;
    if config.provider == "tencent-tokenhub-cn" && request.questions.len() > 64 {
        return Err(CoreError::InvalidInput(
            "TokenHub accepts up to 64 questions per decision request.".into(),
        ));
    }
    if config.provider == "baseten" {
        // https://docs.baseten.co/reference/inference-api/system-one
        let mut options = 0;
        for question in request.questions.values() {
            options += match question {
                Question::Choice { criteria, .. } => criteria.len(),
                Question::Score { criteria, .. } => criteria.len(),
                Question::Noul { criteria, .. } => {
                    if criteria.as_ref().is_some_and(|items| items.len() == 1) {
                        return Err(CoreError::InvalidInput(
                            "Baseten yes/no criteria need both true and false descriptions.".into(),
                        ));
                    }
                    2
                }
            };
            if options > 512 {
                return Err(CoreError::InvalidInput(
                    "Baseten accepts up to 512 options across all decision questions.".into(),
                ));
            }
        }
    }
    // The hosted request schema has stricter limits than the model card.
    // https://api.jina.ai/openapi.json (DecisionRequest, ChoiceQuestion)
    if config.provider == "jina"
        && (request.questions.len() > 128
            || request.questions.values().any(|question| {
                matches!(question, Question::Choice { criteria, .. } if criteria.len() < 2)
            }))
    {
        return Err(CoreError::InvalidInput(
            "Jina Decisions accepts up to 128 questions with at least two options per choice.".into(),
        ));
    }
    let mut state = request.state.clone();
    policy.redact_data(&mut state);
    let mut questions = BTreeMap::new();
    for (index, question) in request.questions.values().enumerate() {
        let redact = |value: &Value| {
            let mut projected = value.clone();
            policy.redact_data(&mut projected);
            projected
        };
        // Correlation keys belong to the host. Move user-provided choice keys
        // into redacted descriptions, then generate new transport identities.
        let projected = match question {
            Question::Noul {
                instructions,
                criteria,
            } => Question::Noul {
                instructions: redact(instructions),
                criteria: criteria.as_ref().map(|items| {
                    items
                        .iter()
                        .map(|(key, value)| (key.clone(), redact(value)))
                        .collect()
                }),
            },
            Question::Choice {
                instructions,
                criteria,
            } => Question::Choice {
                instructions: redact(instructions),
                criteria: criteria
                    .iter()
                    .enumerate()
                    .map(|(option_index, (label, value))| {
                        (
                            format!("c{option_index}"),
                            redact(&json!({"label":label,"description":value})),
                        )
                    })
                    .collect(),
            },
            Question::Score {
                instructions,
                criteria,
            } => Question::Score {
                instructions: redact(instructions),
                criteria: criteria.iter().map(redact).collect(),
            },
        };
        questions.insert(format!("q{index}"), projected);
    }
    let projected = DecisionRequest {
        state,
        questions,
        model: Some(
            if config.provider == "openrouter" {
                catalog_model
                    .and_then(|row| row.resolved_model.as_deref())
                    .unwrap_or(model)
            } else {
                model
            }
            .to_owned(),
        ),
    };
    projected.validate()?;
    Ok(projected)
}

pub async fn evaluate(
    db: &crate::db::Database,
    request: DecisionRequest,
    cancellation: &tokio_util::sync::CancellationToken,
) -> Result<DecisionResponse, CoreError> {
    let mut config = db.load_app_config()?.system_one;
    db.resolve_system_one_credential(&mut config)?;
    if !config.enabled || config.api_key.trim().is_empty() {
        return Err(CoreError::InvalidInput("Enable a System One provider and add its API key under Settings > Providers > Structured decisions.".into()));
    }
    let url = endpoint(&config)?;
    let lease = db.privacy_lease(cancellation)?;
    let projected = prepare_request(&config, &request, &lease.policy)?;
    let client = reqwest::Client::builder()
        .user_agent(crate::USER_AGENT)
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(60))
        .build()
        .map_err(|_| CoreError::Internal("Could not initialize System One transport.".into()))?;
    let mut response = tokio::select! {
        biased;
        _ = cancellation.cancelled() => return Err(CoreError::Cancelled("System One evaluation cancelled.".into())),
        _ = lease.cancelled() => return Err(CoreError::Cancelled("Privacy changed during System One evaluation.".into())),
        response = lease.scope(send(&client, url, &config, &projected)) => response?,
    };
    lease.ensure_current()?;
    restore_answer_identity(&request, &mut response);
    response.validate(&request)?;
    Ok(response)
}

fn restore_answer_identity(request: &DecisionRequest, response: &mut DecisionResponse) {
    response.answers = request
        .questions
        .iter()
        .enumerate()
        .map(|(index, (id, question))| {
            let mut answer = response
                .answers
                .remove(&format!("q{index}"))
                .expect("validated question identity");
            match (question, &mut answer) {
                (
                    Question::Choice { criteria, .. },
                    Answer::Choice {
                        choice,
                        probabilities,
                        ..
                    },
                ) => {
                    let identities: BTreeMap<_, _> = criteria
                        .keys()
                        .enumerate()
                        .map(|(index, key)| (format!("c{index}"), key.clone()))
                        .collect();
                    *choice = identities[choice].clone();
                    *probabilities = std::mem::take(probabilities)
                        .into_iter()
                        .map(|(key, probability)| (identities[&key].clone(), probability))
                        .collect();
                }
                (Question::Score { criteria, .. }, Answer::Score { legend, .. }) => {
                    *legend = criteria
                        .iter()
                        .enumerate()
                        .map(|(index, value)| (index.to_string(), value.clone()))
                        .collect();
                }
                _ => {}
            }
            (id.clone(), answer)
        })
        .collect();
}

async fn send(
    client: &reqwest::Client,
    url: reqwest::Url,
    config: &SystemOneConfig,
    request: &DecisionRequest,
) -> Result<DecisionResponse, CoreError> {
    crate::privacy::runtime::ensure_invocation_current()?;
    // Jina and OpenAI use the same path with different request and answer formats.
    let native_openai = config.provider == "openai";
    let wire = if native_openai {
        openai::encode(request)?
    } else {
        serde_json::to_value(request)
            .map_err(|_| CoreError::Internal("Could not serialize the decision request.".into()))?
    };
    let mut response = client
        .post(url)
        .bearer_auth(config.api_key.trim())
        .json(&wire)
        .send()
        .await
        .map_err(|error| {
            if error.is_timeout() {
                CoreError::TransientLlm(
                    "System One request timed out; no automatic retry was sent.".into(),
                )
            } else {
                CoreError::TransientLlm(
                    "System One connection failed; no automatic retry was sent.".into(),
                )
            }
        })?;
    let status = response.status();
    if matches!(status.as_u16(), 429 | 529) {
        let retry_after_secs = crate::error::retry_after_secs(response.headers()).unwrap_or(5);
        return Err(CoreError::RateLimited { retry_after_secs });
    }
    if !status.is_success() {
        // Error bodies may echo credentials or source material. Status is enough
        // to select recovery without recording a second copy of sensitive data.
        return Err(CoreError::ProviderUnavailable { status: status.as_u16(), message: match status.as_u16() {
            401 | 403 => "System One access rejected; check the selected provider, API key and account access.",
            404 => "System One model or endpoint is unavailable for this account.",
            400 | 422 => "System One rejected the state or question schema; check the configured model's constraints.",
            300..=399 => "System One redirects are not followed with API credentials.",
            _ => "System One provider request failed.",
        }.into() });
    }
    const MAX_RESPONSE_BYTES: usize = 16 * 1024 * 1024;
    let mut body = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| CoreError::TransientLlm("System One response was interrupted.".into()))?
    {
        if body.len().saturating_add(chunk.len()) > MAX_RESPONSE_BYTES {
            return Err(CoreError::InvalidInput(
                "System One response exceeds the transport envelope; split the question batch."
                    .into(),
            ));
        }
        body.extend_from_slice(&chunk);
    }
    let result: DecisionResponse = if native_openai {
        openai::decode(&body, request)?
    } else {
        serde_json::from_slice(&body).map_err(|_| {
            CoreError::InvalidInput("System One returned an invalid structured response.".into())
        })?
    };
    result.validate(request)?;
    crate::privacy::runtime::ensure_invocation_current()?;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::{Read, Write};

    fn fixture_config() -> SystemOneConfig {
        SystemOneConfig {
            enabled: true,
            api_key: "fixture-key".into(),
            model: "jev-1.13.0".into(),
            ..Default::default()
        }
    }

    fn mixed_request() -> DecisionRequest {
        serde_json::from_value(json!({"state":{"body":"A supported document"},"questions":{
            "fact":{"type":"noul","instructions":"The evidence supports the claim"},
            "route":{"type":"choice","instructions":{"question":"Select the best label"},"criteria":{"keep":null,"review":"Needs review"}},
            "score":{"type":"score","instructions":"Support level","criteria":["unsupported","partial","supported"]}
        }})).unwrap()
    }

    fn mixed_response() -> Value {
        json!({"model":"jev-1.13.0","answers":{
            "fact":{"type":"noul","noul":0.9},
            "route":{"type":"choice","choice":"keep","probabilities":{"keep":0.8,"review":0.2},"confidence":0.6},
            "score":{"type":"score","score":1.25,"probabilities":{"0":0.0,"1":0.75,"2":0.25},"legend":{"0":"unsupported","1":"partial","2":"supported"},"confidence":0.7}
        },"usage":{"input_tokens":125,"output_tokens":18}})
    }

    fn server(
        status: &str,
        headers: &str,
        response: Value,
    ) -> (reqwest::Url, std::thread::JoinHandle<(String, Value)>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let status = status.to_owned();
        let headers = headers.to_owned();
        let thread = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut bytes = Vec::new();
            let mut buffer = [0; 8192];
            let (header, body) = loop {
                let count = stream.read(&mut buffer).unwrap();
                assert!(count > 0);
                bytes.extend_from_slice(&buffer[..count]);
                if let Some(end) = bytes.windows(4).position(|value| value == b"\r\n\r\n") {
                    let header = String::from_utf8_lossy(&bytes[..end]).to_string();
                    let length: usize = header
                        .lines()
                        .find_map(|line| {
                            line.to_ascii_lowercase()
                                .strip_prefix("content-length:")
                                .map(|length| length.trim().parse().unwrap())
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
            let body_text = response.to_string();
            write!(stream, "HTTP/1.1 {status}\r\nContent-Type: application/json\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body_text}", body_text.len()).unwrap();
            (header, body)
        });
        (
            reqwest::Url::parse(&format!("http://{address}/v1/systemone")).unwrap(),
            thread,
        )
    }

    #[test]
    fn system_one_preserves_partial_refusals_and_source_annotations() {
        let request = mixed_request();
        for id in request.questions.keys() {
            let mut raw = mixed_response();
            raw["answers"][id] = json!({"type":"refusal"});
            raw["annotations"] = json!([{"type":"url_citation","url_citation":{
                "url":"https://example.com/evidence","title":"Evidence","content":"Source excerpt"
            }}]);
            let response: DecisionResponse = serde_json::from_value(raw.clone()).unwrap();
            response.validate(&request).unwrap();
            let serialized = serde_json::to_value(&response).unwrap();
            assert_eq!(serialized["answers"][id], json!({"type":"refusal"}));
            assert_eq!(serialized["annotations"], raw["annotations"]);
            raw["answers"].as_object_mut().unwrap().remove(id);
            assert!(serde_json::from_value::<DecisionResponse>(raw)
                .unwrap()
                .validate(&request)
                .is_err());
        }
    }

    #[test]
    fn system_one_matches_types_probabilities_and_complete_question_identity() {
        let request = mixed_request();
        request.validate().unwrap();
        let raw = mixed_response();
        serde_json::from_value::<DecisionResponse>(raw.clone())
            .unwrap()
            .validate(&request)
            .unwrap();
        for (pointer, value) in [
            ("/answers/fact/noul", json!(1.5)),
            ("/answers/route/choice", json!("missing")),
            ("/answers/route/confidence", json!(-0.1)),
            ("/answers/route/probabilities/keep", json!(0.1)),
            ("/answers/score/score", json!(1.0)),
            ("/answers/score/type", json!("noul")),
        ] {
            let mut invalid = raw.clone();
            *invalid.pointer_mut(pointer).unwrap() = value;
            assert!(
                serde_json::from_value::<DecisionResponse>(invalid)
                    .map_err(CoreError::from)
                    .and_then(|response| response.validate(&request))
                    .is_err(),
                "{pointer}"
            );
        }
        let mut extra = raw.clone();
        extra["answers"]["extra"] = json!({"type":"noul","noul":0.5});
        assert!(serde_json::from_value::<DecisionResponse>(extra)
            .unwrap()
            .validate(&request)
            .is_err());
        let mut missing = raw;
        missing["answers"].as_object_mut().unwrap().remove("fact");
        assert!(serde_json::from_value::<DecisionResponse>(missing)
            .unwrap()
            .validate(&request)
            .is_err());
    }

    #[test]
    fn system_one_preserves_fractional_scores_and_unknown_output_usage() {
        let mut raw = mixed_response();
        raw["usage"]
            .as_object_mut()
            .unwrap()
            .remove("output_tokens");
        let response: DecisionResponse = serde_json::from_value(raw).unwrap();
        response.validate(&mixed_request()).unwrap();
        assert!(response.usage.output_tokens.is_none());
        assert!(serde_json::to_value(response).unwrap()["usage"]
            .get("output_tokens")
            .is_none());
    }

    #[test]
    fn decision_credentials_follow_the_saved_endpoint_and_key_rotation() {
        let db = crate::db::Database::open_memory().unwrap();
        db.conn().execute("INSERT INTO agent_configs (id,name,provider,api_key,base_url,model,is_default) VALUES ('chat','Chat','open_ai','first',NULL,'fixture',1)", []).unwrap();
        let mut config = SystemOneConfig {
            enabled: true,
            provider: "openai".into(),
            model: "gpt-6-luna".into(),
            ..Default::default()
        };
        let resolved = |settings: &SystemOneConfig| {
            let mut runtime = settings.clone();
            db.resolve_system_one_credential(&mut runtime).unwrap();
            runtime.api_key
        };
        assert_eq!(resolved(&config), "first");
        db.conn()
            .execute("UPDATE agent_configs SET api_key='rotated'", [])
            .unwrap();
        assert_eq!(resolved(&config), "rotated");
        config.api_key = "dedicated".into();
        assert_eq!(resolved(&config), "dedicated");
        config.api_key.clear();
        config.provider = "alibaba-model-studio-cn".into();
        config.base_url =
            Some("https://workspace.cn-beijing.maas.aliyuncs.com/compatible-mode/v1".into());
        for endpoint in [
            "https://other.cn-beijing.maas.aliyuncs.com/compatible-mode/v1",
            "https://workspace.ap-southeast-1.maas.aliyuncs.com/compatible-mode/v1",
            "https://token-plan.cn-beijing.maas.aliyuncs.com/compatible-mode/v1",
            "https://user@workspace.cn-beijing.maas.aliyuncs.com/compatible-mode/v1",
        ] {
            db.conn()
                .execute("UPDATE agent_configs SET base_url=?1", [endpoint])
                .unwrap();
            assert!(resolved(&config).is_empty());
        }
        db.conn()
            .execute(
                "UPDATE agent_configs SET base_url=?1",
                [config.base_url.as_deref().unwrap()],
            )
            .unwrap();
        assert_eq!(resolved(&config), "rotated");
        db.conn()
            .execute("DELETE FROM agent_configs WHERE id='chat'", [])
            .unwrap();
        assert!(resolved(&config).is_empty());
    }

    #[test]
    fn alibaba_stable_decision_model_uses_the_existing_workspace_contract() {
        let request: DecisionRequest = serde_json::from_value(json!({
            "model": "decision-model",
            "state": "Customer asks for a refund",
            "questions": {
                "refund": {"type": "noul", "instructions": "Does the customer ask for a refund?"}
            }
        }))
        .unwrap();
        let db = crate::db::Database::open_memory().unwrap();
        let policy = crate::privacy::ChatPrivacyPolicy::load(&db.conn()).unwrap();
        for (provider, region) in [
            ("alibaba-model-studio-cn", "cn-beijing"),
            ("alibaba-model-studio-intl", "ap-southeast-1"),
            ("alibaba-model-studio-us", "us-east-1"),
            ("alibaba-model-studio-de", "eu-central-1"),
            ("alibaba-model-studio-jp", "ap-northeast-1"),
            ("alibaba-model-studio-hk", "cn-hongkong"),
        ] {
            let base = format!("https://workspace.{region}.maas.aliyuncs.com/compatible-mode/v1");
            let config = SystemOneConfig {
                provider: provider.into(),
                base_url: Some(base.clone()),
                model: "decision-model-preview".into(),
                ..Default::default()
            };
            assert_eq!(
                endpoint(&config).unwrap().as_str(),
                format!("{base}/systemone")
            );
            let routed = prepare_request(&config, &request, &policy).unwrap();
            assert_eq!(routed.model.as_deref(), Some("decision-model"));
            assert_eq!(config.model, "decision-model-preview");
            if matches!(region, "cn-beijing" | "ap-southeast-1") {
                assert!(catalog_model(provider, &config.model).is_err());
                assert!(catalog_model(provider, "decision-model-preview-2026-09-24").is_ok());
            }
            let other = if region == "cn-beijing" {
                "us-east-1"
            } else {
                "cn-beijing"
            };
            assert!(endpoint(&SystemOneConfig {
                base_url: Some(base.replace(region, other)),
                ..config
            })
            .is_err());
        }
    }

    #[test]
    fn system_one_endpoint_and_model_catalog_are_provider_and_region_scoped() {
        let mut config = SystemOneConfig::default();
        assert_eq!(
            endpoint(&config).unwrap().as_str(),
            "https://api.typesafe.ai/v1/systemone"
        );
        for base in [
            "http://api.typesafe.ai/v1",
            "https://api.typesafe.ai.evil.test/v1",
            "https://user:secret@api.typesafe.ai/v1",
            "https://api.typesafe.ai/v1?key=secret",
            "https://api.typesafe.ai/v1/other",
        ] {
            config.base_url = Some(base.into());
            assert!(endpoint(&config).is_err(), "{base}");
        }
        config.provider = "alibaba-model-studio-cn".into();
        config.base_url =
            Some("https://workspace.cn-beijing.maas.aliyuncs.com/compatible-mode/v1".into());
        assert!(endpoint(&config).is_ok());
        config.provider = "alibaba-model-studio-intl".into();
        assert!(endpoint(&config).is_err());
        config.provider = "openrouter".into();
        config.base_url = None;
        assert_eq!(
            endpoint(&config).unwrap().as_str(),
            "https://openrouter.ai/api/v1/decisions"
        );
        assert!(catalog_model("openrouter", "nace-ai/drex-max").is_err());
        config.provider = "baseten".into();
        assert_eq!(
            endpoint(&config).unwrap().as_str(),
            "https://inference.baseten.co/v1/systemone"
        );
        assert!(catalog_model("baseten", "baseten/bison-1").is_err());
        assert!(catalog_model("jina", "jina-embeddings-v5.1-omni-small").is_err());
        config.provider = "jina".into();
        assert_eq!(
            endpoint(&config).unwrap().as_str(),
            "https://api.jina.ai/v1/decisions"
        );
        for (id, model) in [
            ("typesafe", "jev-1.13.0"),
            ("jina", "jina-decision-v1"),
            ("openrouter", "typesafe/jev-1.13"),
            ("siliconflow-cn", "Kev-4b"),
            ("siliconflow-international", "Kev-4B"),
        ] {
            assert!(presets()
                .iter()
                .find(|p| p.id == id)
                .unwrap()
                .models
                .iter()
                .any(|m| m.id == model));
        }
    }

    #[test]
    fn system_one_checks_provider_question_and_option_limits_before_dispatch() {
        let db = crate::db::Database::open_memory().unwrap();
        let policy = crate::privacy::ChatPrivacyPolicy::load(&db.conn()).unwrap();
        let config = SystemOneConfig {
            provider: "baseten".into(),
            model: "decision-models/baseten-joey-2b-latest".into(),
            ..fixture_config()
        };
        let mut request = mixed_request();
        let binary = request.questions["fact"].clone();
        let tokenhub = SystemOneConfig {
            provider: "tencent-tokenhub-cn".into(),
            model: "hy-decision-v0.1-flash".into(),
            ..fixture_config()
        };
        request.questions = (0..64).map(|i| (i.to_string(), binary.clone())).collect();
        assert!(prepare_request(&tokenhub, &request, &policy).is_ok());
        request.questions.insert("extra".into(), binary.clone());
        assert!(prepare_request(&tokenhub, &request, &policy).is_err());
        request.questions = (0..256).map(|i| (i.to_string(), binary.clone())).collect();
        assert!(prepare_request(&config, &request, &policy).is_ok());
        request.questions.insert("extra".into(), binary);
        assert!(prepare_request(&config, &request, &policy).is_err());
    }

    #[test]
    fn system_one_projects_source_data_and_uses_opaque_wire_question_ids() {
        let db = crate::db::Database::open_memory().unwrap();
        let token = tokio_util::sync::CancellationToken::new();
        let lease = db.privacy_lease(&token).unwrap();
        let request: DecisionRequest = serde_json::from_value(json!({"state":{"person@example.com":"mail me"},"questions":{
            "person@example.com":{"type":"choice","instructions":"Review person@example.com","criteria":{"person@example.com":null,"review":"safe"}}
        }})).unwrap();
        let config = SystemOneConfig {
            model: "jev-latest".into(),
            ..Default::default()
        };
        let projected = prepare_request(&config, &request, &lease.policy).unwrap();
        assert_eq!(
            projected
                .questions
                .keys()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            ["q0"]
        );
        let serialized = serde_json::to_string(&projected).unwrap();
        assert!(!serialized.contains("person@example.com"));
        assert!(serialized.contains("[EMAIL]"));
        assert!(serialized.contains("\"type\":\"choice\""));
        let router = SystemOneConfig {
            provider: "openrouter".into(),
            ..config
        };
        assert_eq!(
            prepare_request(&router, &request, &lease.policy)
                .unwrap()
                .model
                .as_deref(),
            Some("~typesafe/jev-latest")
        );
        assert_eq!(projected.model.as_deref(), Some("jev-latest"));
    }

    #[test]
    fn system_one_custom_redaction_cannot_change_choice_positions_or_binary_keys() {
        let db = crate::db::Database::open_memory().unwrap();
        let mut policy = db.load_privacy_config().unwrap();
        policy.redact_patterns.push(crate::privacy::RedactRule {
            name: "option identifiers".into(),
            pattern: "option_[0-9]+|true|false".into(),
            replacement: "[PRIVATE]".into(),
        });
        db.save_privacy_config(&policy).unwrap();
        let token = tokio_util::sync::CancellationToken::new();
        let lease = db.privacy_lease(&token).unwrap();
        let request: DecisionRequest = serde_json::from_value(json!({"state":"example","questions":{
            "a":{"type":"choice","instructions":"Choose","criteria":{"option_0":"one","option_1":"two"}},
            "b":{"type":"noul","instructions":"Check","criteria":{"true":"yes","false":"no"}}
        }})).unwrap();
        let config = SystemOneConfig {
            model: "jev-latest".into(),
            ..Default::default()
        };
        let projected = prepare_request(&config, &request, &lease.policy).unwrap();
        let body = serde_json::to_value(&projected).unwrap();
        assert!(body["questions"]["q0"]["criteria"].get("c0").is_some());
        assert!(body["questions"]["q1"]["criteria"].get("true").is_some());
        assert!(!body.to_string().contains("option_0"));
        let mut response: DecisionResponse = serde_json::from_value(json!({"model":"typesafe/jev-1.13","usage":{"input_tokens":12,"cost":0.01},"answers":{
            "q0":{"type":"choice","choice":"c1","probabilities":{"c0":0.1,"c1":0.9},"confidence":0.8},
            "q1":{"type":"noul","noul":0.7}
        }})).unwrap();
        response.validate(&projected).unwrap();
        restore_answer_identity(&request, &mut response);
        response.validate(&request).unwrap();
        let result = serde_json::to_value(response).unwrap();
        assert_eq!(result["answers"]["a"]["choice"], "option_1");
        assert_eq!(result["answers"]["a"]["probabilities"]["option_1"], 0.9);
        assert_eq!(result["usage"]["cost"], 0.01);
    }

    #[tokio::test]
    async fn system_one_wire_sends_typed_body_and_validates_the_real_response() {
        for (provider, model, path) in [
            ("typesafe", "jev-1.13.0", "/v1/systemone"),
            ("jina", "jina-decision-v1", "/v1/decisions"),
            (
                "tencent-tokenhub-cn",
                "hy-decision-v0.1-flash",
                "/v1/systemone",
            ),
            (
                "baseten",
                "decision-models/baseten-bison-latest",
                "/v1/systemone",
            ),
        ] {
            let config = SystemOneConfig {
                provider: provider.into(),
                model: model.into(),
                ..fixture_config()
            };
            assert!(config.is_configured());
            let mut request = mixed_request();
            request.model = Some(model.into());
            let mut response = mixed_response();
            response["model"] = json!(model);
            let (mut url, thread) = server("200 OK", "", response);
            url.set_path(endpoint(&config).unwrap().path());
            let result = send(&reqwest::Client::new(), url, &config, &request)
                .await
                .unwrap();
            assert_eq!(result.model, model);
            let (headers, body) = thread.join().unwrap();
            assert!(headers.starts_with(&format!("POST {path} ")));
            assert!(headers
                .to_ascii_lowercase()
                .contains("authorization: bearer fixture-key"));
            assert!(body.get("messages").is_none());
            assert_eq!(body["model"], model);
            assert_eq!(body["questions"]["score"]["type"], "score");
        }
    }

    #[tokio::test]
    async fn system_one_rate_limits_and_errors_never_echo_private_provider_bodies() {
        let request = mixed_request();
        let (url, thread) = server(
            "529 Overloaded",
            "Retry-After: 12\r\n",
            json!({"secret":"fixture-key"}),
        );
        assert!(matches!(
            send(&reqwest::Client::new(), url, &fixture_config(), &request).await,
            Err(CoreError::RateLimited {
                retry_after_secs: 12
            })
        ));
        thread.join().unwrap();
        let (url, thread) = server("401 Unauthorized", "", json!({"secret":"fixture-key"}));
        let error = send(&reqwest::Client::new(), url, &fixture_config(), &request)
            .await
            .unwrap_err();
        assert!(!error.to_string().contains("fixture-key"));
        thread.join().unwrap();
    }

    #[tokio::test]
    async fn system_one_is_disabled_by_default_and_revocation_stops_physical_dispatch() {
        let db = crate::db::Database::open_memory().unwrap();
        let token = tokio_util::sync::CancellationToken::new();
        assert!(evaluate(&db, mixed_request(), &token)
            .await
            .unwrap_err()
            .to_string()
            .contains("Enable"));
        let lease = db.privacy_lease(&token).unwrap();
        let mut policy = db.load_privacy_config().unwrap();
        policy.redact_patterns.push(crate::privacy::RedactRule {
            name: "new boundary".into(),
            pattern: "private".into(),
            replacement: "[PRIVATE]".into(),
        });
        db.save_privacy_config(&policy).unwrap();
        let result = lease
            .scope(send(
                &reqwest::Client::new(),
                reqwest::Url::parse("http://127.0.0.1:1/v1/systemone").unwrap(),
                &fixture_config(),
                &mixed_request(),
            ))
            .await;
        assert!(matches!(result, Err(CoreError::Cancelled(_))));
    }
}
