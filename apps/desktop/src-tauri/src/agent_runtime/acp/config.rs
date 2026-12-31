//! ACP config categories guide the UI; opaque IDs and advertised values own
//! correctness. Full replacements avoid retaining options from an old model.
use super::{catalog::Model, error, Result};
use nexa_core::external_agent::ExternalAgentLaunch;
use serde::Serialize;
use serde_json::Value;

pub(super) const LEGACY_MODE: &str = "@nexa/mode";

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ConfigOption {
    pub id: String,
    pub name: String,
    pub category: Option<String>,
    pub current_value: String,
    pub options: Vec<Choice>,
}
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Choice {
    pub value: String,
    pub name: String,
}

fn append_choices(
    values: &Value,
    depth: usize,
    model_choices: bool,
    result: &mut Vec<Choice>,
) -> Result<()> {
    if depth > 8 {
        return Err(error("ACP option groups are too deeply nested"));
    }
    for value in values
        .as_array()
        .ok_or_else(|| error("Invalid ACP select options"))?
    {
        if let Some(group) = value.get("options") {
            append_choices(group, depth + 1, model_choices, result)?;
        } else {
            // The transport bounds the whole catalog frame. A provider can
            // legitimately aggregate thousands of individually small models.
            if !model_choices && result.len() >= 1500 {
                return Err(error("ACP option catalog too large"));
            }
            let id = value["value"]
                .as_str()
                .filter(|id| !id.is_empty() && id.len() <= 1024)
                .ok_or_else(|| error("Invalid ACP option value"))?;
            result.push(Choice {
                value: id.into(),
                name: value["name"]
                    .as_str()
                    .unwrap_or(id)
                    .chars()
                    .take(200)
                    .collect(),
            });
        }
    }
    Ok(())
}
pub(super) fn parse(value: &Value) -> Result<Vec<ConfigOption>> {
    let mut result = Vec::new();
    if let Some(options) = value.get("configOptions") {
        for option in options
            .as_array()
            .filter(|values| values.len() <= 64)
            .ok_or_else(|| error("Invalid ACP config options"))?
        {
            // Boolean config is not advertised by this v1 client. Unknown future
            // types stay unavailable instead of receiving guessed values.
            if option["type"] != "select" {
                continue;
            }
            let id = option["id"]
                .as_str()
                .filter(|id| !id.is_empty() && id.len() <= 1024)
                .ok_or_else(|| error("ACP config option has no id"))?;
            if result.iter().any(|item: &ConfigOption| item.id == id) {
                return Err(error("Duplicate ACP config option id"));
            }
            let mut item = ConfigOption {
                id: id.into(),
                name: option["name"]
                    .as_str()
                    .unwrap_or(id)
                    .chars()
                    .take(200)
                    .collect(),
                category: option["category"].as_str().map(str::to_owned),
                current_value: option["currentValue"]
                    .as_str()
                    .ok_or_else(|| error("ACP select option has no current value"))?
                    .into(),
                options: Vec::new(),
            };
            let model_choices = is_model(&item);
            append_choices(&option["options"], 0, model_choices, &mut item.options)?;
            result.push(item);
        }
    } else if let Some(modes) = value.get("modes") {
        let options = modes["availableModes"]
            .as_array()
            .ok_or_else(|| error("Invalid ACP modes"))?
            .iter()
            .take(64)
            .map(|mode| {
                let id = mode["id"]
                    .as_str()
                    .filter(|id| !id.is_empty())
                    .ok_or_else(|| error("Invalid ACP mode id"))?;
                Ok(Choice {
                    value: id.into(),
                    name: mode["name"]
                        .as_str()
                        .unwrap_or(id)
                        .chars()
                        .take(200)
                        .collect(),
                })
            })
            .collect::<Result<Vec<_>>>()?;
        result.push(ConfigOption {
            id: LEGACY_MODE.into(),
            name: "Mode".into(),
            category: Some("mode".into()),
            current_value: modes["currentModeId"].as_str().unwrap_or_default().into(),
            options,
        });
    }
    Ok(result)
}
pub(super) fn is_model(option: &ConfigOption) -> bool {
    option.category.as_deref() == Some("model")
        || (option.category.is_none() && option.id == "model")
}
pub(super) fn is_thought(option: &ConfigOption) -> bool {
    option.category.as_deref() == Some("thought_level")
        || (option.category.is_none()
            && matches!(
                option.id.as_str(),
                "reasoning_effort" | "effort" | "thought_level"
            ))
}

pub(super) fn model_scoped(option: &ConfigOption) -> bool {
    is_thought(option) || option.category.as_deref() == Some("model_config")
}

/// Changing a provider or mode can replace the complete model catalog.
/// Apply dependent settings only after the actual session confirms it.
pub(super) fn needs_session(options: &[ConfigOption], launch: &ExternalAgentLaunch) -> bool {
    options.iter().any(|option| {
        !is_model(option)
            && !model_scoped(option)
            && launch.config_options.get(&option.id).is_some_and(|value| {
                *value != option.current_value
                    && option.options.iter().any(|choice| choice.value == *value)
            })
    })
}

pub(super) fn initial_values(
    options: &[ConfigOption],
    setup: super::catalog::Setup<'_>,
) -> Vec<Value> {
    let changing_provider = needs_session(options, setup.launch);
    let model = options.iter().find(|o| is_model(o));
    let thought = options.iter().find(|o| is_thought(o));
    let current = model
        .map(|option| option.current_value.as_str())
        .unwrap_or(super::catalog::DEFAULT_MODEL);
    let same_model = !changing_provider && setup.model.is_none_or(|selected| selected == current);
    let saved_matches = setup
        .launch
        .config_options_model
        .as_deref()
        .is_none_or(|saved| saved == current);
    // Initial values are ordered by the agent, never by BTreeMap keys.
    options
        .iter()
        .filter_map(|option| {
            if option.id == LEGACY_MODE {
                return None;
            }
            let value = if is_model(option) {
                if changing_provider || model?.id != option.id {
                    return None;
                }
                setup
                    .model
                    .filter(|id| *id != super::catalog::DEFAULT_MODEL)?
            } else if is_thought(option) {
                if !same_model || thought?.id != option.id {
                    return None;
                }
                // The agent may normalize a default reasoning level, so defer
                // that choice to the existing post-setup configuration path.
                setup.effort.filter(|level| *level != "default")?
            } else {
                if model_scoped(option) && !(same_model && saved_matches) {
                    return None;
                }
                setup.launch.config_options.get(&option.id)?.as_str()
            };
            (value != option.current_value
                && option.options.iter().any(|choice| choice.value == value))
            .then(|| serde_json::json!({"configId":option.id,"type":"id","value":value}))
        })
        .collect()
}
pub(super) fn models(options: &[ConfigOption]) -> Option<(String, String, Vec<Model>)> {
    let option = options.iter().find(|option| is_model(option))?;
    let mut seen = std::collections::HashSet::new();
    Some((
        option.id.clone(),
        option.current_value.clone(),
        option
            .options
            .iter()
            .filter(|choice| seen.insert(choice.value.as_str()))
            .map(|choice| Model {
                id: choice.value.clone(),
                name: choice.name.clone(),
                reasoning_efforts: vec![],
            })
            .collect(),
    ))
}

impl super::Catalog {
    /// Settings saves the selected model and only the requested options the
    /// runtime confirmed. Bind worker discovery to that same launch.
    pub(crate) fn checked_launch(
        &self,
        mut launch: ExternalAgentLaunch,
        selected: Option<&str>,
    ) -> ExternalAgentLaunch {
        launch.config_options = self
            .config_options
            .iter()
            .filter(|option| !is_thought(option) && launch.config_options.contains_key(&option.id))
            .map(|option| (option.id.clone(), option.current_value.clone()))
            .collect();
        launch.config_options_model = selected
            .filter(|id| !id.is_empty())
            .or_else(|| self.models.first().map(|model| model.id.as_str()))
            .map(str::to_owned);
        launch
    }
}

#[test]
fn checked_acp_launch_matches_only_the_saved_account_and_options() {
    use nexa_core::external_agent::{preset, registry};
    use serde_json::json;
    let db = nexa_core::db::Database::open_memory().unwrap();
    let adapter = registry::launch_identity(&preset("hermes").unwrap());
    let input = serde_json::from_value(json!({
        "name":"Profile", "provider":"hermes", "apiKey":"", "model":"p:a", "isDefault":false
    }))
    .unwrap();
    let catalog = super::Catalog {
        models: vec![Model {
            id: "p:a".into(),
            name: "A".into(),
            reasoning_efforts: vec![],
        }],
        config_options: parse(&json!({"configOptions":[
            {"id":"provider","type":"select","currentValue":"p","options":[{"value":"p"}]},
            {"id":"effort","type":"select","currentValue":"high","options":[{"value":"high"}]}
        ]}))
        .unwrap(),
        commands: vec![],
        auth_methods: vec![],
        requires_authentication: false,
        setup_error: None,
    };
    let launch = ExternalAgentLaunch {
        authentication_method: Some("personal".into()),
        config_options: [
            ("provider".into(), "p".into()),
            ("effort".into(), "high".into()),
        ]
        .into(),
        ..Default::default()
    };
    let checked = catalog.checked_launch(launch.clone(), None);
    db.record_acp_discovery("hermes", &checked, &["p:a".into()], &adapter)
        .unwrap();
    let mut saved = launch;
    saved.config_options.remove("effort");
    let profile = db.save_external_agent_profile(&input, &saved).unwrap();
    let mut saved = db.external_agent_launch(&profile.id).unwrap();
    assert_eq!(
        db.verified_acp_models("hermes", &saved).unwrap().unwrap(),
        ["p:a"]
    );
    saved.authentication_method = Some("work".into());
    assert!(db.verified_acp_models("hermes", &saved).unwrap().is_none());
    assert!(db
        .record_acp_discovery("hermes", &checked, &[], "other-version")
        .is_err());
    db.record_acp_discovery("hermes", &checked, &[], &adapter)
        .unwrap();
    assert!(db
        .verified_acp_models("hermes", &checked)
        .unwrap()
        .is_none());
}
