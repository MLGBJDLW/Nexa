use crate::{
    conversation::AgentConfig,
    db::Database,
    error::CoreError,
    video_provider_catalog::{video_provider_presets, VideoProviderPreset},
};
use rusqlite::OptionalExtension;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const SETTINGS_KEY: &str = "video_generation_routes";

#[derive(Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct SavedRoutes {
    provider_id: String,
    models: BTreeMap<String, String>,
    accounts: BTreeMap<String, VideoAccount>,
}

#[derive(Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct VideoAccount {
    connection_id: Option<String>,
    encrypted_key: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoSettingsView {
    pub provider_id: String,
    pub models: BTreeMap<String, String>,
    pub accounts: BTreeMap<String, VideoAccountView>,
    pub connections: Vec<VideoConnection>,
    pub presets: Vec<VideoModelOptions>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoModelOptions {
    provider_id: String,
    models: Vec<VideoModelOption>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoModelOption {
    model_id: String,
    display_name: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoAccountView {
    pub connection_id: Option<String>,
    pub has_key: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoConnection {
    pub id: String,
    pub name: String,
    pub provider_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SaveVideoSettings {
    pub provider_id: String,
    pub model_id: String,
    pub connection_id: Option<String>,
    /// None preserves the current independent key. Empty removes it.
    pub api_key: Option<String>,
}

fn read(conn: &rusqlite::Connection) -> Result<SavedRoutes, CoreError> {
    let table_exists: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='app_config')",
        [],
        |row| row.get(0),
    )?;
    if !table_exists {
        return Ok(SavedRoutes::default());
    }
    let json: Option<String> = conn
        .query_row(
            "SELECT value FROM app_config WHERE key=?1",
            [SETTINGS_KEY],
            |row| row.get(0),
        )
        .optional()?;
    Ok(match json {
        Some(value) => serde_json::from_str(&value)?,
        None => SavedRoutes::default(),
    })
}

pub(crate) fn presets() -> Result<Vec<&'static VideoProviderPreset>, CoreError> {
    Ok(video_provider_presets()?
        .iter()
        .filter(|p| {
            matches!(
                p.api_style.as_str(),
                "openrouter_video_v1"
                    | "runway_tasks"
                    | "minimax_video_v1"
                    | "minimax_video_v2"
                    | "ark_video_v3"
            )
        })
        .collect())
}

pub(crate) fn selectable_preset(
    model: &str,
    provider: Option<&str>,
) -> Result<Option<&'static VideoProviderPreset>, CoreError> {
    Ok(presets()?.into_iter().find(|p| {
        provider.is_none_or(|id| id == p.provider_id)
            && p.models.iter().any(|m| m.model_id == model && m.selectable)
    }))
}

impl SavedRoutes {
    // Keep stale IDs visible for repair in Settings, but do not advertise or
    // implicitly submit them as defaults for new generation jobs.
    fn available_default(&self, provider: &str) -> Result<Option<String>, CoreError> {
        let Some(model) = self.models.get(provider) else {
            return Ok(None);
        };
        Ok(selectable_preset(model, Some(provider))?.map(|_| model.clone()))
    }
}

fn scope(config: &AgentConfig) -> Option<String> {
    if config.api_key.trim().is_empty() {
        return None;
    }
    source_scope(&config.provider, config.base_url.as_deref())
}

fn source_scope(provider: &str, endpoint: Option<&str>) -> Option<String> {
    // Only the pay-as-you-go Beijing route can be explicitly bound to Ark
    // video. Coding, agent plans and custom chat hosts have separate scopes.
    if provider == "doubao"
        && endpoint.is_some_and(|url| {
            url.trim().trim_end_matches('/') == super::adapters::ArkVideoAdapter::BASE
        })
    {
        return Some("bytedance".into());
    }
    if endpoint.is_none_or(|s| s.trim().is_empty()) && provider != "openrouter" {
        return None;
    }
    let provider = crate::provider_credentials::scope(provider, endpoint)?;
    matches!(provider.as_str(), "openrouter" | "runway" | "minimax").then_some(provider)
}

#[cfg(test)]
#[test]
fn ark_video_only_accepts_explicit_pay_as_you_go_connections() {
    let base = super::adapters::ArkVideoAdapter::BASE;
    assert_eq!(
        source_scope("doubao", Some(base)).as_deref(),
        Some("bytedance")
    );
    assert_eq!(source_scope("custom", Some(base)), None);
    for url in [
        "https://ark.cn-beijing.volces.com/api/plan/v3",
        "https://ark.cn-beijing.volces.com/api/coding/v3",
        "https://ark.cn-beijing.volces.com.example/api/v3",
        "https://ark.cn-beijing.volces.com/api/v3?other=true",
    ] {
        assert_eq!(source_scope("doubao", Some(url)), None);
    }
}

impl Database {
    fn stored_video_connections(&self) -> Result<Vec<(VideoConnection, String)>, CoreError> {
        let conn = self.conn();
        let mut query = conn.prepare("SELECT id,name,provider,base_url,api_key FROM agent_configs WHERE trim(api_key) <> '' ORDER BY name,id")?;
        let rows = query.query_map([], |row| {
            let provider: String = row.get(2)?;
            let base: Option<String> = row.get(3)?;
            let Some(provider_id) = source_scope(&provider, base.as_deref()) else {
                return Ok(None);
            };
            Ok(Some((
                VideoConnection {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    provider_id,
                },
                row.get(4)?,
            )))
        })?;
        let mut result = Vec::new();
        for row in rows {
            if let Some(account) = row? {
                result.push(account);
            }
        }
        Ok(result)
    }

    fn saved_video_keys(&self, provider: &str) -> Result<Vec<String>, CoreError> {
        self.stored_video_connections()?
            .into_iter()
            .filter(|(account, _)| account.provider_id == provider)
            .map(|(_, key)| crate::crypto::decrypt_api_key(&key))
            .collect()
    }

    pub fn video_generation_settings(&self) -> Result<VideoSettingsView, CoreError> {
        let routes = read(&self.conn())?;
        let connections = self
            .stored_video_connections()?
            .into_iter()
            .map(|(account, _)| account)
            .collect();
        Ok(VideoSettingsView {
            presets: presets()?
                .into_iter()
                .map(|p| VideoModelOptions {
                    provider_id: p.provider_id.clone(),
                    models: p
                        .models
                        .iter()
                        .filter(|m| m.selectable)
                        .map(|m| VideoModelOption {
                            model_id: m.model_id.clone(),
                            display_name: m.display_name.clone(),
                        })
                        .collect(),
                })
                .collect(),
            provider_id: if routes.provider_id.is_empty() {
                "openrouter".into()
            } else {
                routes.provider_id
            },
            models: routes.models,
            accounts: routes
                .accounts
                .into_iter()
                .map(|(id, a)| {
                    (
                        id,
                        VideoAccountView {
                            connection_id: a.connection_id,
                            has_key: !a.encrypted_key.is_empty(),
                        },
                    )
                })
                .collect(),
            connections,
        })
    }

    pub fn save_video_generation_settings(
        &self,
        input: SaveVideoSettings,
    ) -> Result<VideoSettingsView, CoreError> {
        if selectable_preset(&input.model_id, Some(&input.provider_id))?.is_none() {
            return Err(CoreError::InvalidInput(
                "Choose a supported video provider and model.".into(),
            ));
        }
        if let Some(id) = &input.connection_id {
            if scope(&self.get_agent_config(id)?).as_deref() != Some(input.provider_id.as_str()) {
                return Err(CoreError::InvalidInput(
                    "The selected connection is not scoped to this video provider.".into(),
                ));
            }
        }
        if input
            .api_key
            .as_ref()
            .is_some_and(|s| s.len() > 4096 || s.trim().contains(['\r', '\n']))
        {
            return Err(CoreError::InvalidInput("Invalid video API key.".into()));
        }
        let mut conn = self.conn();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        tx.execute_batch("CREATE TABLE IF NOT EXISTS app_config (key TEXT PRIMARY KEY NOT NULL, value TEXT NOT NULL, updated_at TEXT NOT NULL DEFAULT (datetime('now')))")?;
        let mut routes = read(&tx)?;
        routes
            .models
            .insert(input.provider_id.clone(), input.model_id);
        let account = routes
            .accounts
            .entry(input.provider_id.clone())
            .or_default();
        account.connection_id = input.connection_id;
        if account.connection_id.is_some() {
            account.encrypted_key.clear();
        } else if let Some(key) = input.api_key {
            account.encrypted_key = crate::crypto::encrypt_api_key(key.trim())?;
        }
        routes.provider_id = input.provider_id;
        tx.execute("INSERT INTO app_config(key,value) VALUES (?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value, updated_at=datetime('now')",
            rusqlite::params![SETTINGS_KEY, serde_json::to_string(&routes)?])?;
        tx.commit()?;
        drop(conn);
        self.video_generation_settings()
    }

    pub(crate) fn video_generation_defaults(&self) -> Result<(String, Option<String>), CoreError> {
        let routes = read(&self.conn())?;
        let provider = if routes.provider_id.is_empty() {
            "openrouter"
        } else {
            routes.provider_id.as_str()
        };
        Ok((provider.to_owned(), routes.available_default(provider)?))
    }

    pub(crate) fn video_provider_default_model(
        &self,
        provider: &str,
    ) -> Result<Option<String>, CoreError> {
        read(&self.conn())?.available_default(provider)
    }

    pub(crate) fn video_generation_key(
        &self,
        provider: &str,
        explicit_connection: Option<&str>,
    ) -> Result<String, CoreError> {
        let mut routes = read(&self.conn())?;
        let account = routes.accounts.remove(provider).unwrap_or_default();
        if let Some(id) = explicit_connection.or(account.connection_id.as_deref()) {
            let config = self.get_agent_config(id)?;
            if scope(&config).as_deref() == Some(provider) {
                return Ok(config.api_key);
            }
            return Err(CoreError::InvalidInput(
                "The selected connection is not scoped to this video provider.".into(),
            ));
        }
        if !account.encrypted_key.is_empty() {
            return crate::crypto::decrypt_api_key(&account.encrypted_key);
        }
        if provider == "bytedance" {
            return Err(CoreError::InvalidInput(
                "Choose an Ark Beijing connection or configure a dedicated video API key.".into(),
            ));
        }
        let mut keys = self.saved_video_keys(provider)?.into_iter();
        let key = keys.next().ok_or_else(|| {
            CoreError::InvalidInput(format!(
                "Configure a {provider} connection in video generation settings."
            ))
        })?;
        if keys.any(|other| other != key) {
            return Err(CoreError::InvalidInput(format!(
                "Choose a {provider} connection in video settings or supply provider_config_id."
            )));
        }
        Ok(key)
    }

    pub(crate) fn video_recovery_keys(
        &self,
        provider: &str,
        explicit_connection: Option<&str>,
    ) -> Result<Vec<String>, CoreError> {
        if explicit_connection.is_some() {
            return Ok(vec![
                self.video_generation_key(provider, explicit_connection)?
            ]);
        }
        let mut keys = self.saved_video_keys(provider)?;
        if let Some(account) = read(&self.conn())?.accounts.get(provider) {
            if !account.encrypted_key.is_empty() {
                keys.push(crate::crypto::decrypt_api_key(&account.encrypted_key)?);
            }
        }
        keys.sort();
        keys.dedup();
        Ok(keys)
    }
}
