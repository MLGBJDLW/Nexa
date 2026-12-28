//! The control bar has a private history. Never encrypt ordinary chats,
//! rewrite historical records, or save a desktop picture as recovery state.
use crate::{db::Database, error::CoreError};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::borrow::Cow;

const PREFIX: &str = "nexa-bar:v1:";
const TTL: i64 = 30 * 86400;
fn failed() -> CoreError {
    CoreError::Internal("Private control history is unavailable on this device.".into())
}

#[cfg(windows)]
fn protect(bytes: &[u8], opening: bool) -> Result<Vec<u8>, CoreError> {
    use windows::{
        core::PCWSTR,
        Win32::{
            Foundation::{LocalFree, HLOCAL},
            Security::Cryptography::{
                CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
            },
        },
    };
    let input = CRYPT_INTEGER_BLOB {
        cbData: bytes.len().try_into().map_err(|_| failed())?,
        pbData: bytes.as_ptr().cast_mut(),
    };
    let mut out = CRYPT_INTEGER_BLOB::default();
    // Current-user DPAPI only. No machine-scoped key or fallback plaintext.
    unsafe {
        if opening {
            CryptUnprotectData(
                &input,
                None,
                None,
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        } else {
            CryptProtectData(
                &input,
                PCWSTR::null(),
                None,
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        }
        .map_err(|_| failed())?;
        if out.pbData.is_null() {
            return Err(failed());
        }
        let result = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(out.pbData.cast())));
        Ok(result)
    }
}

fn seal(chat: &str, id: &str, field: &str, text: &str) -> Result<String, CoreError> {
    let clear = serde_json::to_string(&(chat, id, field, text))?;
    #[cfg(windows)]
    {
        use base64::{engine::general_purpose::STANDARD, Engine};
        Ok(format!(
            "{PREFIX}{}",
            STANDARD.encode(protect(clear.as_bytes(), false)?)
        ))
    }
    #[cfg(not(windows))]
    {
        let sealed = crate::crypto::encrypt_api_key(&clear)?;
        if !sealed.starts_with("enc:v2:") {
            return Err(failed());
        }
        Ok(format!("{PREFIX}{sealed}"))
    }
}

fn open(chat: &str, id: &str, field: &str, stored: &str) -> Result<String, CoreError> {
    let encoded = stored.strip_prefix(PREFIX).ok_or_else(failed)?;
    #[cfg(windows)]
    let clear = {
        use base64::{engine::general_purpose::STANDARD, Engine};
        protect(&STANDARD.decode(encoded).map_err(|_| failed())?, true)?
    };
    #[cfg(not(windows))]
    let clear = crate::crypto::decrypt_api_key(encoded)?.into_bytes();
    let (owner, row, kind, text): (String, String, String, String) =
        serde_json::from_slice(&clear).map_err(|_| failed())?;
    if owner != chat || row != id || kind != field {
        return Err(failed());
    }
    Ok(text)
}

pub(crate) fn store<'a>(
    chat: &str,
    id: &str,
    field: &str,
    text: &'a str,
) -> Result<Cow<'a, str>, CoreError> {
    if !cfg!(any(windows, target_os = "android"))
        || !chat.starts_with("fast-control-")
        || text.is_empty()
    {
        return Ok(Cow::Borrowed(text));
    }
    seal(chat, id, field, text).map(Cow::Owned)
}

pub(crate) fn load(chat: &str, id: &str, field: &str, value: String) -> Result<String, CoreError> {
    if chat.starts_with("fast-control-") && value.starts_with(PREFIX) {
        open(chat, id, field, &value)
    } else {
        Ok(value)
    }
}

pub(crate) fn project_artifacts(
    chat: &str,
    id: &str,
    artifacts: &mut Value,
    write: bool,
) -> Result<(), CoreError> {
    if !chat.starts_with("fast-control-") {
        return Ok(());
    }
    // The context reader may select the projected text as the content column.
    // User instructions have their own binding and cannot be substituted for it.
    for (key, field) in [
        (
            crate::conversation::LLM_CONTEXT_CONTENT_ARTIFACT_KEY,
            "content",
        ),
        ("computerUseInstructions", "instructions"),
    ] {
        if let Some(Value::String(text)) = artifacts.get_mut(key) {
            *text = if write {
                store(chat, id, field, text)?.into_owned()
            } else {
                load(chat, id, field, std::mem::take(text))?
            };
        }
    }
    Ok(())
}

pub(crate) fn artifacts(
    chat: &str,
    id: &str,
    raw: Option<String>,
    write: bool,
) -> Result<Option<String>, CoreError> {
    if !chat.starts_with("fast-control-") {
        return Ok(raw);
    }
    let Some(raw) = raw else { return Ok(None) };
    let mut obj: Value = serde_json::from_str(&raw)?;
    project_artifacts(chat, id, &mut obj, write)?;
    Ok(Some(serde_json::to_string(&obj)?))
}

fn prune_notes(conn: &rusqlite::Connection) -> Result<(), CoreError> {
    conn.execute(
        "DELETE FROM control_resume_notes WHERE expires_at <= unixepoch()
         AND NOT EXISTS (SELECT 1 FROM agent_task_runs r WHERE r.turn_id=control_resume_notes.turn_id
                         AND r.conversation_id=control_resume_notes.conversation_id AND r.finished_at IS NULL)",
        [],
    )?;
    Ok(())
}

pub(crate) fn prune(conn: &rusqlite::Connection) -> Result<(), CoreError> {
    prune_notes(conn)?;
    // Only newly protected private bar fields expire. No old plaintext,
    // regular conversation, running task, or user document is removed.
    conn.execute("UPDATE messages SET content='', thinking=NULL, artifacts_json=json_remove(artifacts_json,'$.llmContextContent','$.computerUseInstructions')
        WHERE conversation_id GLOB 'fast-control-*' AND content GLOB 'nexa-bar:v1:*'
        AND unixepoch(created_at) <= unixepoch()-?1
        AND NOT EXISTS(SELECT 1 FROM agent_task_runs t WHERE t.conversation_id=messages.conversation_id AND t.finished_at IS NULL)",
        [TTL])?;
    Ok(())
}

/// A reset note records progress, never previous action arguments or tokens.
#[derive(Default, Debug, Serialize, Deserialize, Clone, PartialEq)]
pub(crate) struct Note {
    pub completed: u32,
    pub failed: u32,
    pub uncertain: bool,
    pub recent: Vec<String>,
    #[serde(default)]
    pub last_batch: Option<BatchProgress>,
}

/// Only the status vector survives a reset. Never carry over a field value,
/// locator, gesture, frame number or prior grant, even after a partial write.
#[derive(Debug, Serialize, Deserialize, Clone, PartialEq)]
pub(crate) struct BatchProgress {
    verified: u8,
    unverified: u8,
    withheld: u8,
    #[serde(rename = "notStarted")]
    not_started: u8,
}

impl BatchProgress {
    fn read(sequence: &Value) -> Option<Self> {
        let steps = sequence["steps"].as_array()?;
        if !(2..=3).contains(&steps.len()) || sequence["total"].as_u64()? != steps.len() as u64 {
            return None;
        }
        let verified = sequence["completed"].as_u64()?;
        if verified > steps.len() as u64 || sequence["replay"] != false {
            return None;
        }
        let mut progress = Self {
            verified: verified as u8,
            unverified: 0,
            withheld: 0,
            not_started: 0,
        };
        for (i, step) in steps.iter().enumerate() {
            match (i.cmp(&(verified as usize)), step["status"].as_str()?) {
                (std::cmp::Ordering::Less, "verified") => {}
                (std::cmp::Ordering::Equal, "unverified") => progress.unverified = 1,
                (std::cmp::Ordering::Equal, "withheld") => progress.withheld = 1,
                (std::cmp::Ordering::Greater, "not_started") => progress.not_started += 1,
                _ => return None,
            }
        }
        Some(progress)
    }
}
impl Note {
    pub fn record(&mut self, name: &str, error: bool, artifacts: Option<&Value>) {
        let action = match name {
            "computer_use" | "nexa_desktop" | "phone_control" => "device",
            "read_file" | "read_files" | "list_dir" | "search_files" | "glob_files" => "files",
            "web_search" | "fetch_url" => "web",
            _ => "tool",
        };
        if action == "device" {
            if let Some(sequence) = artifacts.and_then(|a| a.get("sequence")) {
                self.last_batch = BatchProgress::read(sequence);
                self.uncertain |= self.last_batch.as_ref().is_none_or(|b| b.unverified > 0);
            }
        }
        let uncertain = artifacts.is_some_and(|a| {
            a["data"]["evidence"]["uncertain"] == true
                || a["actionOutcomeUnknown"] == true
                || a["sideEffect"] == "may_have_occurred"
        });
        self.uncertain |= uncertain;
        let state = if uncertain {
            "unconfirmed"
        } else if error {
            "failed"
        } else {
            "returned"
        };
        if error {
            self.failed += 1
        } else if !uncertain {
            self.completed += 1
        }
        if self.recent.len() == 6 {
            self.recent.remove(0);
        }
        self.recent.push(format!("{action}/{state}"));
    }
    pub fn prompt(&self) -> String {
        let mut text = format!("Control checkpoint after context reset. {} tools returned, {} failed. Recent results: {}. Unconfirmed effects: {}. Preserve completed work. Reconcile the latest receipts and obtain fresh observations. This note never authorizes input or replay.",self.completed,self.failed,self.recent.join(", "),self.uncertain);
        if let Some(b) = &self.last_batch {
            text.push_str(&format!(" Last batch in order: {} verified, {} unverified, {} withheld, {} not started. Check unverified effects first. Replan only remaining work from the current request.", b.verified, b.unverified, b.withheld, b.not_started));
        }
        text
    }
}

impl Database {
    pub(crate) fn save_control_note(
        &self,
        chat: &str,
        turn: &str,
        note: &Note,
    ) -> Result<(), CoreError> {
        let sealed = seal(chat, turn, "note", &serde_json::to_string(note)?)?;
        let db = self.conn();
        prune_notes(&db)?;
        db.execute("INSERT INTO control_resume_notes(conversation_id,turn_id,sealed_note,expires_at)
            SELECT ?1,?2,?3,unixepoch()+?4 FROM conversation_turns WHERE id=?2 AND conversation_id=?1
            ON CONFLICT(conversation_id,turn_id) DO UPDATE SET sealed_note=excluded.sealed_note, expires_at=excluded.expires_at",
            params![chat,turn,sealed,TTL])?;
        Ok(())
    }
    pub(crate) fn control_note(&self, chat: &str, turn: &str) -> Result<Option<Note>, CoreError> {
        read_note(&self.conn(), chat, turn)
    }
}

pub(crate) fn read_note(
    db: &rusqlite::Connection,
    chat: &str,
    turn: &str,
) -> Result<Option<Note>, CoreError> {
    let enc:Option<String>=db.query_row("SELECT sealed_note FROM control_resume_notes WHERE conversation_id=?1 AND turn_id=?2
            AND (expires_at>unixepoch() OR EXISTS (SELECT 1 FROM agent_task_runs WHERE conversation_id=?1 AND turn_id=?2 AND finished_at IS NULL))",params![chat,turn],|r|r.get(0)).optional()?;
    enc.map(|blob| Ok(serde_json::from_str(&open(chat, turn, "note", &blob)?)?))
        .transpose()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(windows)]
    #[test]
    fn control_history_separates_messages_fields_and_legacy_chats() {
        let chat = "fast-control-history-fixture";
        let x = store(chat, "1", "content", "private words")
            .unwrap()
            .into_owned();
        assert!(!x.contains("private words"));
        assert_ne!(x, store(chat, "1", "content", "private words").unwrap());
        assert_eq!(
            load(chat, "1", "content", x.clone()).unwrap(),
            "private words"
        );
        assert!(load(chat, "2", "content", x.clone()).is_err());
        assert!(load(chat, "1", "thinking", x).is_err());
        assert_eq!(
            store("ordinary", "1", "content", "plaintext").unwrap(),
            "plaintext"
        );
        assert_eq!(
            load(chat, "2", "content", "legacy".into()).unwrap(),
            "legacy"
        );
    }
    #[test]
    fn control_history_reset_contains_only_bounded_host_facts() {
        let mut note = Note::default();
        for _ in 0..12 {
            note.record("private arbitrary tool", false, None)
        }
        note.record(
            "computer_use",
            true,
            Some(&serde_json::json!({"sideEffect":"may_have_occurred"})),
        );
        assert_eq!(note.recent.len(), 6);
        assert!(note.uncertain);
        assert!(!note.prompt().contains("private arbitrary"));
    }

    #[test]
    fn control_history_retains_only_verified_batch_progress_and_handles_legacy_notes() {
        let mut note: Note = serde_json::from_value(serde_json::json!({
            "completed":1, "failed":0, "uncertain":false, "recent":["device/returned"]
        }))
        .unwrap();
        assert!(note.last_batch.is_none());
        let mut artifact = serde_json::json!({"sequence":{
            "total":3,"completed":1,"replay":false,
            "steps":[{"status":"verified","text":"private value"},{"status":"unverified"},{"status":"not_started"}]
        }});
        note.record("computer_use", true, Some(&artifact));
        assert!(
            note.uncertain
                && note
                    .prompt()
                    .contains("1 verified, 1 unverified, 0 withheld, 1 not started")
        );
        assert!(!serde_json::to_string(&note)
            .unwrap()
            .contains("private value"));
        artifact["sequence"]["completed"] = serde_json::json!(3);
        note.record("nexa_desktop", true, Some(&artifact));
        assert!(note.last_batch.is_none());
    }
}
