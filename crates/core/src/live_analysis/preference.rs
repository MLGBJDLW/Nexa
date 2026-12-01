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
}

impl Database {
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
        let mut conn = self.conn();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let config = crate::conversation::agent_config_on_connection(&tx, &choice.connection_id)?;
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
    fn duplex_preference_persists_and_keeps_its_connection_after_removal() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("voice.db");
        let db = Database::new(&path).unwrap();
        assert_eq!(db.load_duplex_preference().unwrap(), None);
        db.conn().execute(
            "INSERT INTO agent_configs (id,name,provider,model,api_key) VALUES ('voice','Voice','open_ai','text','test-only')", [],
        ).unwrap();
        let selected = DuplexPreference {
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
