//! Host-bound storage for private controls, history and audit records.
//! No picture or action arguments enter a control recovery note.
use crate::{db::Database, error::CoreError};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::borrow::Cow;
pub(crate) mod task;

const PREFIX: &str = "nexa-bar:v1:";
// Mark old rows separately so sealing them does not retroactively put
// user history under the 30-day expiry of new private bar messages.
pub(crate) const LEGACY_SEAL: &str = "nexa-migrated:v1:";
const TTL: i64 = 30 * 86400;

/// Archived text and audit records use SQLite BLOBs so user text cannot
/// impersonate ciphertext. Old TEXT and empty fields remain readable.
pub(crate) fn register(conn: &rusqlite::Connection) -> rusqlite::Result<()> {
    use rusqlite::{
        functions::FunctionFlags,
        types::{Value as SqlValue, ValueRef},
    };
    let flags = FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_INNOCUOUS;
    let supported =
        cfg!(any(windows, target_os = "android")) && conn.path().is_some_and(|s| !s.is_empty());
    conn.create_scalar_function("nexa_seal_history", 4, flags, move |ctx| {
        let Some(raw) = ctx.get::<Option<String>>(3)? else {
            return Ok(SqlValue::Null);
        };
        if !supported || raw.is_empty() {
            return Ok(SqlValue::Text(raw));
        }
        let text = seal(
            ctx.get_raw(0).as_str()?,
            ctx.get_raw(1).as_str()?,
            ctx.get_raw(2).as_str()?,
            &raw,
        )
        .map_err(|_| rusqlite::Error::UserFunctionError("Cannot seal local history".into()))?;
        Ok(SqlValue::Blob(text.into_bytes()))
    })?;
    conn.create_scalar_function("nexa_read_history", 4, flags, |ctx| match ctx.get_raw(3) {
        ValueRef::Null => Ok(None),
        ValueRef::Blob(bytes) => {
            let text = std::str::from_utf8(bytes)
                .map_err(|_| rusqlite::Error::UserFunctionError("Invalid local history".into()))?;
            open(
                ctx.get_raw(0).as_str()?,
                ctx.get_raw(1).as_str()?,
                ctx.get_raw(2).as_str()?,
                text,
            )
            .map(Some)
            .map_err(|_| rusqlite::Error::UserFunctionError("Cannot open local history".into()))
        }
        _ => ctx.get::<String>(3).map(Some),
    })?;
    // Branch and rewind re-key live records in the same transaction as the
    // copied image references. Never copy a seal bound to another message.
    // This operation is reserved for direct application statements.
    conn.create_scalar_function(
        "nexa_copy_control",
        6,
        FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DIRECTONLY,
        |ctx| {
            let source = ctx.get_raw(0).as_str()?;
            let id = ctx.get_raw(1).as_str()?;
            let field = ctx.get_raw(2).as_str()?;
            let Some(value) = ctx.get::<Option<String>>(3)? else {
                return Ok(None);
            };
            let destination = ctx.get_raw(4).as_str()?;
            let target = ctx.get_raw(5).as_str()?;
            let result = match field {
                "artifacts" => artifacts(source, id, Some(value), false)
                    .and_then(|v| artifacts(destination, target, v, true)),
                "archive.content" => {
                    store(destination, target, "content", &value).map(|s| Some(s.into_owned()))
                }
                "content" | "thinking" => load(source, id, field, value).and_then(|v| {
                    store(destination, target, field, &v).map(|s| Some(s.into_owned()))
                }),
                _ => Err(failed()),
            };
            result.map_err(|_| {
                rusqlite::Error::UserFunctionError("Cannot transfer protected message".into())
            })
        },
    )?;
    Ok(())
}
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

pub(crate) fn seal(chat: &str, id: &str, field: &str, text: &str) -> Result<String, CoreError> {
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

pub(crate) fn open(chat: &str, id: &str, field: &str, stored: &str) -> Result<String, CoreError> {
    let encoded = stored.strip_prefix(PREFIX).ok_or_else(failed)?;
    #[cfg(windows)]
    let clear = {
        use base64::{engine::general_purpose::STANDARD, Engine};
        protect(&STANDARD.decode(encoded).map_err(|_| failed())?, true)?
    };
    #[cfg(not(windows))]
    if !encoded.starts_with("enc:v2:") {
        return Err(failed());
    }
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
    if chat.starts_with("fast-control-") {
        if let Some(sealed) = value.strip_prefix(LEGACY_SEAL) {
            return open(chat, id, &format!("legacy.{field}"), sealed);
        }
        if value.starts_with(PREFIX) {
            return open(chat, id, field, &value);
        }
    }
    Ok(value)
}

pub(crate) const ARTIFACT_TEXT: [(&str, &str); 2] = [
    (
        crate::conversation::LLM_CONTEXT_CONTENT_ARTIFACT_KEY,
        "content",
    ),
    ("computerUseInstructions", "instructions"),
];

/// Storage privacy operates on the value inside a validated envelope. Keep
/// migrated records outside the 30-day expiry even when a policy changes.
pub(crate) fn project_text(
    chat: &str,
    id: &str,
    field: &str,
    stored: String,
    project: impl FnOnce(&str) -> String,
) -> Result<String, CoreError> {
    if !chat.starts_with("fast-control-")
        || !(stored.starts_with(PREFIX) || stored.starts_with(LEGACY_SEAL))
    {
        return Ok(project(&stored));
    }
    let clear = load(chat, id, field, stored.clone())?;
    let safe = project(&clear);
    if safe == clear {
        return Ok(stored);
    }
    if stored.starts_with(LEGACY_SEAL) {
        let encoded = seal(chat, id, &format!("legacy.{field}"), &safe)?;
        Ok(format!("{LEGACY_SEAL}{encoded}"))
    } else {
        seal(chat, id, field, &safe)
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
    for (key, field) in ARTIFACT_TEXT {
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
    #[serde(default)]
    pub task: task::Checklist,
    /// Binding only. No model answer, old image, click or input grant.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) lookup: Option<task::LookupBinding>,
    /// Only an admitted continuation can share an earlier notebook.
    /// For a new or legacy task the owner is the current turn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) task_id: Option<String>,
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
        if !(2..=crate::tools::verified_sequence::MAX_NAMED_STEPS).contains(&steps.len())
            || sequence["total"].as_u64()? != steps.len() as u64
        {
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
/// Both the terminal UI and the durable checkpoint must agree on whether
/// a delivered input needs reconciliation. This is never permission to retry.
pub(crate) fn input_uncertain(a: &Value, error: bool) -> bool {
    // A phone receipt also sets may_have_occurred for a *confirmed*
    // write. A verified prefix followed by a withheld step is known,
    // while an unverified step always requires reconciliation.
    let accounted = a
        .get("sequence")
        .and_then(BatchProgress::read)
        .is_some_and(|b| {
            b.verified > 0
                && b.unverified == 0
                && (b.withheld == 1 || (!error && b.not_started == 0))
        });
    let phone = &a["result"];
    let confirmed_phone = !error
        && a["kind"] == "phoneObservation"
        && phone["actionAccepted"] == true
        && phone["actionPerformed"] == true
        && phone["actionOutcomeUnknown"] == false
        && (phone["textMatched"] == true
            || phone["screenChanged"] == true
            || task::verified_phone_event(phone)
            || (phone["verified"] == true && phone["inputMethod"] == "package_intent"));
    a["data"]["evidence"]["uncertain"] == true
        || a["actionOutcomeUnknown"] == true
        || phone["actionOutcomeUnknown"] == true
        || (a["sideEffect"] == "may_have_occurred" && !accounted && !confirmed_phone)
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
        let uncertain = artifacts.is_some_and(|a| input_uncertain(a, error));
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
        if self.task.pending() && !self.uncertain {
            text.push(' ');
            text.push_str(&self.task.prompt());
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
        db.execute("INSERT INTO control_resume_notes(conversation_id,turn_id,sealed_note,expires_at,pending,resumed,task_id,paused)
            SELECT ?1,?2,?3,unixepoch()+?4,?5,?6,?7,?8 FROM conversation_turns WHERE id=?2 AND conversation_id=?1
            ON CONFLICT(conversation_id,turn_id) DO UPDATE SET sealed_note=excluded.sealed_note, expires_at=excluded.expires_at,
                pending=excluded.pending,resumed=excluded.resumed,task_id=excluded.task_id,paused=excluded.paused",
            params![chat,turn,sealed,TTL,note.task.pending() || note.uncertain,note.task.resumed,
                note.task_id.as_deref().unwrap_or(turn), note.uncertain || note.task.paused])?;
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
    let enc:Option<(String,String)>=db.query_row("SELECT sealed_note,task_id FROM control_resume_notes WHERE conversation_id=?1 AND turn_id=?2
            AND (expires_at>unixepoch() OR EXISTS (SELECT 1 FROM agent_task_runs WHERE conversation_id=?1 AND turn_id=?2 AND finished_at IS NULL))",params![chat,turn],|r|Ok((r.get(0)?,r.get(1)?))).optional()?;
    enc.map(|(blob, owner)| {
        let note: Note = serde_json::from_str(&open(chat, turn, "note", &blob)?)?;
        if note.task_id.as_deref().unwrap_or(turn) != owner {
            return Err(failed());
        }
        Ok(note)
    })
    .transpose()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(windows)]
    #[test]
    fn control_history_archive_and_audit_survive_restart_and_reject_cross_owner_reads() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("history.db");
        let db = Database::new(&path).unwrap();
        db.conn().execute_batch("INSERT INTO conversations(id,provider,model) VALUES('c','p','m');
            INSERT INTO conversation_checkpoints(id,conversation_id,label,message_count,estimated_tokens) VALUES('cp','c','fixture',1,30);
            INSERT INTO archived_messages(id,checkpoint_id,conversation_id,role,content)
              VALUES('a','cp','c','user','ordinary message');
            INSERT INTO agent_traces(id,conversation_id,started_at,model_id,trace_json,error_message)
              VALUES('t','c','2026-12-26','model','{}','private error');").unwrap();
        let p = db.create_user_preference("Use metric units").unwrap();
        assert!(p.pinned);
        let conn = db.conn();
        let protected: bool = conn.query_row("SELECT
            (SELECT typeof(content)='blob' FROM archived_messages WHERE id='a') AND
            (SELECT typeof(trace_json)='blob' AND typeof(error_message)='blob' FROM agent_traces WHERE id='t') AND
            (SELECT typeof(content)='blob' FROM user_memories WHERE id=?1)",[&p.id],|r| r.get(0)).unwrap();
        assert!(protected);
        assert!(conn.query_row("SELECT nexa_read_history('other',id,'archive.content',content) FROM archived_messages",[], |r|r.get::<_,String>(0)).is_err());
        drop(conn);
        drop(db);
        let db = Database::new(&path).unwrap();
        assert_eq!(
            db.restore_checkpoint("cp").unwrap()[0].content,
            "ordinary message"
        );
        assert_eq!(
            db.list_user_memories().unwrap()[0].content,
            "Use metric units"
        );
        let branch = db.branch_checkpoint("cp").unwrap().conversation;
        assert_eq!(
            db.get_messages(&branch.id).unwrap()[0].content,
            "ordinary message"
        );
    }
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
