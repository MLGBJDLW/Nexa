use super::NativeLiveProtocol;
use crate::{db::Database, error::CoreError};
use rusqlite::{params, OptionalExtension, TransactionBehavior};
use serde::{Deserialize, Serialize};

const KEY: &str = "chat_duplex_default";
const ENSURE_TABLE: &str = "CREATE TABLE IF NOT EXISTS app_config (
    key TEXT PRIMARY KEY NOT NULL, value TEXT NOT NULL, updated_at TEXT NOT NULL DEFAULT (datetime('now'))
)";

fn read_preference(conn: &rusqlite::Connection) -> Result<Option<DuplexPreference>, CoreError> {
    let value: Option<String> = conn
        .query_row("SELECT value FROM app_config WHERE key=?1", [KEY], |row| {
            row.get(0)
        })
        .optional()?;
    value
        .map(|json| Ok(serde_json::from_str(&json)?))
        .transpose()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DuplexPreference {
    pub connection_id: String,
    pub protocol: NativeLiveProtocol,
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice: Option<String>,
}

/// Voice-only accounts never enter the text agent configuration registry.
pub const VOICE_ACCOUNT_PREFIX: &str = "voice-account:";
#[derive(Serialize, Deserialize)]
struct VoiceAccount {
    protocol: NativeLiveProtocol,
    base_url: Option<String>,
    encrypted_key: String,
}

fn voice_provider(protocol: NativeLiveProtocol) -> &'static str {
    protocol.route().provider.as_str()
}

fn voice_account_config(
    id: &str,
    account: VoiceAccount,
) -> Result<crate::conversation::AgentConfig, CoreError> {
    let provider = voice_provider(account.protocol);
    let key = crate::crypto::decrypt_api_key(&account.encrypted_key)?;
    let label = &account.protocol.route().account_label;
    let authority = account
        .base_url
        .as_deref()
        .and_then(|url| url::Url::parse(url).ok())
        .and_then(|url| url.host_str().map(str::to_owned));
    let name = authority.map_or_else(
        || format!("{label} · Voice"),
        |host| format!("{label} · {host}"),
    );
    Ok(serde_json::from_value(serde_json::json!({
        "id":id,"name":name,"provider":provider,
        "model":account.protocol.default_model_for_connection(account.base_url.as_deref()),"baseUrl":account.base_url,
        "apiKey":key,"isDefault":false,"createdAt":"","updatedAt":""
    }))?)
}

fn voice_config_on(
    conn: &rusqlite::Connection,
    id: &str,
) -> Result<crate::conversation::AgentConfig, CoreError> {
    if !id.starts_with(VOICE_ACCOUNT_PREFIX) {
        return crate::conversation::agent_config_on_connection(conn, id);
    }
    let value: String =
        conn.query_row("SELECT value FROM app_config WHERE key=?1", [id], |row| {
            row.get(0)
        })?;
    voice_account_config(id, serde_json::from_str(&value)?)
}

impl Database {
    pub fn get_live_connection(
        &self,
        id: &str,
    ) -> Result<crate::conversation::AgentConfig, CoreError> {
        voice_config_on(&self.conn(), id)
    }

    pub fn dedicated_voice_connections(
        &self,
    ) -> Result<Vec<crate::conversation::AgentConfig>, CoreError> {
        let conn = self.conn();
        if !conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='app_config')",
            [],
            |r| r.get::<_, bool>(0),
        )? {
            return Ok(vec![]);
        }
        let mut stmt = conn.prepare(
            "SELECT key,value FROM app_config WHERE key GLOB 'voice-account:*' ORDER BY key",
        )?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        rows.map(|row| {
            let (id, data) = row?;
            voice_account_config(&id, serde_json::from_str(&data)?)
        })
        .collect()
    }

    pub fn save_voice_account(
        &self,
        protocol: NativeLiveProtocol,
        base_url: Option<String>,
        key: &str,
    ) -> Result<String, CoreError> {
        let key = key.trim();
        if key.is_empty() || key.len() > 8192 || key.chars().any(char::is_control) {
            return Err(CoreError::InvalidInput(
                "Enter a valid voice API key".into(),
            ));
        }
        let provider = voice_provider(protocol);
        let provider_type =
            crate::provider_registry::provider_type_for_parts(provider, base_url.as_deref());
        if !NativeLiveProtocol::for_connection(provider_type, base_url.as_deref())
            .contains(&protocol)
        {
            return Err(CoreError::InvalidInput(
                "Select an official voice provider endpoint".into(),
            ));
        }
        let id = format!(
            "{VOICE_ACCOUNT_PREFIX}{provider}:{}",
            blake3::hash(base_url.as_deref().unwrap_or_default().as_bytes()).to_hex()
        );
        let value = VoiceAccount {
            protocol,
            base_url,
            encrypted_key: crate::crypto::encrypt_api_key(key)?,
        };
        let conn = self.conn();
        conn.execute_batch(ENSURE_TABLE)?;
        conn.execute("INSERT INTO app_config(key,value) VALUES (?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value, updated_at=datetime('now')",params![id,serde_json::to_string(&value)?])?;
        Ok(id)
    }

    pub fn remove_voice_account(&self, id: &str) -> Result<(), CoreError> {
        if !id.starts_with(VOICE_ACCOUNT_PREFIX) {
            return Err(CoreError::InvalidInput(
                "Select a dedicated voice account".into(),
            ));
        }
        self.conn()
            .execute("DELETE FROM app_config WHERE key=?1", [id])?;
        Ok(())
    }

    pub fn load_duplex_preference(&self) -> Result<Option<DuplexPreference>, CoreError> {
        let conn = self.conn();
        let exists: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='app_config')",
            [],
            |row| row.get(0),
        )?;
        if !exists {
            return Ok(None);
        }
        // Keep an explicit preference even if the connection was removed. The
        // caller shows a repair action instead of routing audio to another account.
        read_preference(&conn)
    }

    pub fn import_legacy_duplex_preference(
        &self,
        legacy: &DuplexPreference,
    ) -> Result<(DuplexPreference, bool), CoreError> {
        let mut conn = self.conn();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute_batch(ENSURE_TABLE)?;
        let result = match read_preference(&tx)? {
            Some(saved) => (saved, false),
            None => {
                tx.execute(
                    "INSERT INTO app_config(key,value) VALUES (?1,?2)",
                    params![KEY, serde_json::to_string(legacy)?],
                )?;
                (legacy.clone(), true)
            }
        };
        tx.commit()?;
        Ok(result)
    }

    pub fn save_duplex_preference(&self, choice: &DuplexPreference) -> Result<(), CoreError> {
        choice
            .protocol
            .validate_voice(&choice.model, choice.voice.as_deref())
            .map_err(CoreError::InvalidInput)?;
        let mut conn = self.conn();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let config = voice_config_on(&tx, &choice.connection_id)?;
        let provider = crate::provider_registry::provider_type_for_parts(
            &config.provider,
            config.base_url.as_deref(),
        );
        let available = NativeLiveProtocol::duplex_catalog(
            provider,
            config.base_url.as_deref(),
            !config.api_key.trim().is_empty(),
        );
        if crate::external_agent::is_agent_runtime(&config.provider)
            || !available
                .get(&choice.protocol)
                .is_some_and(|models| models.contains(&choice.model.as_str()))
        {
            return Err(CoreError::InvalidInput(
                "This connection does not support the selected voice model.".into(),
            ));
        }
        tx.execute_batch(ENSURE_TABLE)?;
        tx.execute(
            "INSERT INTO app_config(key,value) VALUES (?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value, updated_at=datetime('now')",
            params![KEY, serde_json::to_string(choice)?],
        )?;
        tx.commit()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qwen_omni_default_matches_the_saved_host_without_overriding_a_choice() {
        use crate::live_analysis::NativeLiveConfig;
        let db = Database::open_memory().unwrap();
        let protocol = NativeLiveProtocol::QwenRealtime;
        let workspace_model = "qwen3.8-omni-flash-realtime";
        let legacy_model = "qwen3.5-omni-flash-realtime";
        for (host, workspace) in [
            ("ws-demo.cn-beijing.maas.aliyuncs.com", true),
            ("ws-demo.ap-southeast-1.maas.aliyuncs.com", true),
            ("dashscope.aliyuncs.com", false),
            ("dashscope-intl.aliyuncs.com", false),
        ] {
            let base = format!("https://{host}/compatible-mode/v1");
            let id = db
                .save_voice_account(protocol, Some(base.clone()), "fixture")
                .unwrap();
            let account = db.get_live_connection(&id).unwrap();
            let expected = if workspace {
                workspace_model
            } else {
                legacy_model
            };
            assert_eq!(account.model, expected);
            let catalog = NativeLiveProtocol::duplex_catalog(
                crate::llm::ProviderType::AlibabaModelStudio,
                Some(&base),
                true,
            );
            assert_eq!(catalog[&protocol][0], expected);
            assert_eq!(catalog[&protocol].contains(&workspace_model), workspace);
            let config = NativeLiveConfig {
                protocol,
                model: workspace_model.into(),
                api_key: account.api_key,
                base_url: protocol.connection_endpoint(Some(&base), None).unwrap(),
            };
            let request = config.request();
            if workspace {
                let request = request.unwrap();
                assert_eq!(request.uri().host(), Some(host));
                assert_eq!(
                    request.uri().query(),
                    Some("model=qwen3.8-omni-flash-realtime")
                );
                let mut setup = config.setup("voice", true, true);
                crate::live_analysis::voice_input::configure_recognizer(
                    protocol,
                    &mut setup,
                    "external-asr",
                );
                assert_eq!(
                    setup["session"]["input_audio_transcription"]["model"],
                    "qwen3-asr-flash-realtime"
                );
                assert_eq!(setup["session"]["turn_detection"]["type"], "semantic_vad");
            } else {
                assert!(request.is_err());
            }
            let saved = DuplexPreference {
                connection_id: id,
                protocol,
                model: legacy_model.into(),
                voice: None,
            };
            db.save_duplex_preference(&saved).unwrap();
            assert_eq!(db.load_duplex_preference().unwrap(), Some(saved));
        }
    }

    #[test]
    fn dedicated_accounts_preserve_authority_and_stay_out_of_text_routes() {
        let db = Database::open_memory().unwrap();
        let protocol = NativeLiveProtocol::QwenRealtime;
        let base =
            Some("https://workspace.cn-beijing.maas.aliyuncs.com/compatible-mode/v1".to_owned());
        let key = "voice-test-key";
        assert!(db
            .save_voice_account(protocol, Some("https://example.org/v1".into()), key)
            .is_err());
        let id = db.save_voice_account(protocol, base.clone(), key).unwrap();
        let choice = DuplexPreference {
            voice: Some("Zane".into()),
            connection_id: id.clone(),
            protocol,
            model: "qwen3.8-omni-flash-realtime".into(),
        };
        db.save_duplex_preference(&choice).unwrap();
        assert!(db.get_agent_config(&id).is_err());
        let saved = db.dedicated_voice_connections().unwrap().pop().unwrap();
        assert_eq!(saved.api_key, key);
        assert_eq!(saved.base_url, base);
        assert_eq!(saved.model, choice.model);
        let raw: String = db
            .conn()
            .query_row("SELECT value FROM app_config WHERE key=?1", [&id], |r| {
                r.get(0)
            })
            .unwrap();
        assert!(!raw.contains(key));
        db.remove_voice_account(&id).unwrap();
        assert_eq!(db.load_duplex_preference().unwrap(), Some(choice));
        assert!(db.get_live_connection(&id).is_err());
    }

    #[test]
    fn duplex_preference_persists_and_keeps_its_connection_after_removal() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("voice.db");
        let db = Database::new(&path).unwrap();
        assert_eq!(db.load_duplex_preference().unwrap(), None);
        db.conn().execute(
            "INSERT INTO agent_configs (id,name,provider,model,api_key) VALUES ('voice','Voice','open_ai','text','test-only')", [],
        ).unwrap();
        let selected = DuplexPreference {
            voice: Some("cedar".into()),
            connection_id: "voice".into(),
            protocol: NativeLiveProtocol::OpenAiRealtime,
            model: "gpt-realtime-2.1".into(),
        };
        let old = DuplexPreference {
            connection_id: "formerly-saved".into(),
            ..selected.clone()
        };
        assert_eq!(
            db.import_legacy_duplex_preference(&old).unwrap(),
            (old.clone(), true)
        );
        assert_eq!(db.load_duplex_preference().unwrap(), Some(old.clone()));
        db.save_duplex_preference(&selected).unwrap();
        assert_eq!(
            db.import_legacy_duplex_preference(&old).unwrap(),
            (selected.clone(), false)
        );
        let wrong_model = DuplexPreference {
            model: "unrelated-text-model".into(),
            ..selected.clone()
        };
        assert!(db.save_duplex_preference(&wrong_model).is_err());
        drop(db);
        let db = Database::new(&path).unwrap();
        assert_eq!(
            db.load_duplex_preference().unwrap().as_ref(),
            Some(&selected)
        );
        db.delete_agent_config("voice").unwrap();
        assert!(db.save_duplex_preference(&selected).is_err());
        assert_eq!(db.load_duplex_preference().unwrap(), Some(selected));
    }
}
