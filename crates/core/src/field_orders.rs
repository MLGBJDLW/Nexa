use crate::{db::Database, error::CoreError};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use uuid::Uuid;

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Packet {
    pub id: Uuid,
    pub title: String,
    pub sheet: String,
    pub key_column: String,
    pub field_column: String,
    pub keys: Vec<String>,
    #[serde(default)]
    pub require_photo: bool,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Answer {
    pub key: String,
    pub value: String,
    pub photo: Option<String>,
    #[serde(default)]
    pub unresolved: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewAnswer {
    pub key: String,
    pub value: String,
    pub has_photo: bool,
    pub unresolved: bool,
}

fn can_share(db: &Database, source: &str, packet: &Packet) -> Result<bool, CoreError> {
    let policy = db.load_privacy_config()?;
    let exclusions = crate::ingest::build_glob_set(&policy.exclude_patterns)?;
    let normalized = source.replace('\\', "/");
    if exclusions.is_match(&normalized)
        || normalized
            .match_indices('/')
            .any(|(i, _)| exclusions.is_match(&normalized[i + 1..]))
    {
        return Ok(false);
    }
    let redactor = crate::privacy::ContentRedactor::new(&policy.redact_patterns);
    Ok(!policy.enabled
        || packet
            .keys
            .iter()
            .chain([
                &packet.title,
                &packet.sheet,
                &packet.key_column,
                &packet.field_column,
            ])
            .all(|s| redactor.redact(s) == *s))
}

pub fn offer(db: &Database, device: &str, source: &str, packet: &Packet) -> Result<(), CoreError> {
    let _policy = db.privacy_policy_guard();
    if !can_share(db, source, packet)? {
        return Err(CoreError::InvalidInput(
            "The worksheet or identifiers are protected by privacy settings.".into(),
        ));
    }
    if packet.keys.is_empty() || packet.keys.len() > 500 || packet.key_column == packet.field_column
    {
        return Err(CoreError::InvalidInput(
            "Choose 1–500 unfilled records.".into(),
        ));
    }
    let conn = db.conn();
    let stored = serde_json::to_string(packet)?;
    conn.execute(
        "INSERT INTO field_orders(id, source, device, packet) VALUES (?1,?2,?3,?4) ON CONFLICT(id) DO NOTHING",
        params![
            packet.id.to_string(),
            source,
            device,
            stored
        ],
    )?;
    let same: bool = conn.query_row(
        "SELECT source=?2 AND device=?3 AND packet=?4 FROM field_orders WHERE id=?1",
        params![packet.id.to_string(), source, device, stored],
        |r| r.get(0),
    )?;
    if !same {
        return Err(CoreError::Conflict(
            "This work order ID already belongs to another assignment.".into(),
        ));
    }
    Ok(())
}

pub fn list(db: &Database, scope: &str, mobile: bool) -> Result<Vec<Value>, CoreError> {
    let records = {
        let conn = db.conn();
        let sql = if mobile {
            "SELECT source,packet FROM field_orders WHERE device=?1 ORDER BY created_at DESC, rowid DESC"
        } else {
            "SELECT source,packet FROM field_orders WHERE source=?1 ORDER BY created_at DESC, rowid DESC"
        };
        let mut stmt = conn.prepare(sql)?;
        let rows = stmt.query_map([scope], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?;
        rows.collect::<Result<Vec<_>, _>>()?
    };
    let mut result = Vec::new();
    for (source, stored) in records {
        let packet: Packet = serde_json::from_str(&stored)?;
        if !mobile || can_share(db, &source, &packet)? {
            result.push(json!({"id":packet.id,"title":packet.title,"sheet":packet.sheet,"keyColumn":packet.key_column,"fieldColumn":packet.field_column,"count":packet.keys.len()}));
        }
    }
    Ok(result)
}

pub fn packet(db: &Database, device: &str, id: Uuid) -> Result<Value, CoreError> {
    let (source, stored): (String, String) = db.conn().query_row(
        "SELECT source,packet FROM field_orders WHERE id=?1 AND device=?2",
        params![id.to_string(), device],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let packet: Packet = serde_json::from_str(&stored)?;
    if !can_share(db, &source, &packet)? {
        return Err(CoreError::InvalidInput(
            "This work order is no longer available.".into(),
        ));
    }
    Ok(json!(packet))
}

pub fn respond(db: &Database, device: &str, id: Uuid, answer: &Answer) -> Result<Value, CoreError> {
    if answer.key.chars().count() > 256
        || answer.value.trim().is_empty()
        || answer.value.chars().count() > 2048
    {
        return Err(CoreError::InvalidInput("Invalid field response.".into()));
    }
    if let Some(photo) = &answer.photo {
        use base64::Engine;
        let data = photo
            .strip_prefix("data:image/jpeg;base64,")
            .filter(|data| data.len() < 256 * 1024)
            .and_then(|data| base64::engine::general_purpose::STANDARD.decode(data).ok())
            .filter(|bytes| bytes.starts_with(&[255, 216, 255]) && bytes.ends_with(&[255, 217]));
        if data.is_none() {
            return Err(CoreError::InvalidInput("Invalid field photo.".into()));
        }
    }
    let _policy = db.privacy_policy_guard();
    let stored = packet(db, device, id)?;
    let order: Packet = serde_json::from_value(stored)?;
    if order.require_photo && !answer.unresolved && answer.photo.is_none() {
        return Err(CoreError::InvalidInput(
            "This work order requires a photo or an explanation.".into(),
        ));
    }
    if !order.keys.contains(&answer.key) {
        return Err(CoreError::InvalidInput(
            "Record is outside this work order.".into(),
        ));
    }
    let mut conn = db.conn();
    let tx = conn.transaction()?;
    let existing = tx
        .query_row(
            "SELECT answer, photo, unresolved FROM field_answers WHERE order_id=?1 AND business_key=?2",
            params![id.to_string(), answer.key],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?,r.get::<_,bool>(2)?)),
        )
        .optional()?;
    let status = match existing {
        Some((value, photo, unresolved))
            if value == answer.value
                && photo == answer.photo
                && unresolved == answer.unresolved =>
        {
            "duplicate"
        }
        Some(_) => "conflict",
        None => {
            tx.execute("INSERT INTO field_answers(order_id,business_key,answer,photo,unresolved) VALUES (?1,?2,?3,?4,?5)",
                params![id.to_string(),answer.key,answer.value,answer.photo,answer.unresolved])?;
            "received"
        }
    };
    tx.commit()?;
    Ok(json!({"status":status}))
}

pub fn photo(
    db: &Database,
    source: &str,
    id: Uuid,
    key: &str,
) -> Result<Option<String>, CoreError> {
    Ok(db.conn().query_row("SELECT a.photo FROM field_answers a JOIN field_orders o ON a.order_id=o.id WHERE o.id=?1 AND o.source=?2 AND a.business_key=?3",params![id.to_string(),source,key],|r|r.get(0))?)
}

pub fn answers(
    db: &Database,
    source: &str,
    id: Uuid,
) -> Result<(Packet, Vec<ReviewAnswer>), CoreError> {
    let conn = db.conn();
    let packet: String = conn.query_row(
        "SELECT packet FROM field_orders WHERE id=?1 AND source=?2",
        params![id.to_string(), source],
        |r| r.get(0),
    )?;
    let mut query = conn.prepare(
        "SELECT business_key,answer,photo IS NOT NULL,unresolved FROM field_answers WHERE order_id=?1 ORDER BY rowid",
    )?;
    let answers = query
        .query_map([id.to_string()], |r| {
            Ok(ReviewAnswer {
                key: r.get(0)?,
                value: r.get(1)?,
                has_photo: r.get(2)?,
                unresolved: r.get(3)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok((serde_json::from_str(&packet)?, answers))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn field_answers_survive_restart_and_are_scoped_and_idempotent() {
        let dir = tempfile::tempdir().unwrap();
        let db_file = dir.path().join("jobs.sqlite");
        let db = Database::new(&db_file).unwrap();
        let source = "assets.xlsx";
        let job = Packet {
            id: Uuid::new_v4(),
            title: source.into(),
            sheet: "Assets".into(),
            key_column: "Asset".into(),
            field_column: "Label".into(),
            keys: vec!["asset-A".into()],
            require_photo: false,
        };
        offer(&db, "my-phone", source, &job).unwrap();
        offer(&db, "my-phone", source, &job).unwrap();
        assert_eq!(list(&db, "my-phone", true).unwrap().len(), 1);
        assert!(list(&db, "other-phone", true).unwrap().is_empty());
        assert!(packet(&db, "other-phone", job.id).is_err());
        let mut a = Answer {
            key: "asset-A".into(),
            value: "name".into(),
            photo: None,
            unresolved: false,
        };
        assert!(respond(&db, "other-phone", job.id, &a).is_err());
        assert_eq!(
            respond(&db, "my-phone", job.id, &a).unwrap()["status"],
            "received"
        );
        drop(db);
        let db = Database::new(&db_file).unwrap();
        assert_eq!(
            respond(&db, "my-phone", job.id, &a).unwrap()["status"],
            "duplicate"
        );
        a.value = "other".into();
        assert_eq!(
            respond(&db, "my-phone", job.id, &a).unwrap()["status"],
            "conflict"
        );
        a.key = "unknown".into();
        assert!(respond(&db, "my-phone", job.id, &a).is_err());
        assert!(answers(&db, "another-file", job.id).is_err());
        let (_, answers) = answers(&db, source, job.id).unwrap();
        assert_eq!(answers.len(), 1);
        assert_eq!(answers[0].value, "name");
        let photo_job = Packet {
            id: Uuid::new_v4(),
            require_photo: true,
            ..job
        };
        offer(&db, "my-phone", source, &photo_job).unwrap();
        a.key = "asset-A".into();
        assert!(respond(&db, "my-phone", photo_job.id, &a).is_err());
        a.unresolved = true;
        a.value = "Label unreadable".into();
        assert_eq!(
            respond(&db, "my-phone", photo_job.id, &a).unwrap()["status"],
            "received"
        );
        assert!(self::answers(&db, source, photo_job.id).unwrap().1[0].unresolved);
        let mut policy = db.load_privacy_config().unwrap();
        policy.exclude_patterns.push("assets.xlsx".into());
        db.save_privacy_config(&policy).unwrap();
        a.key = "asset-A".into();
        a.value = "name".into();
        a.unresolved = false;
        assert!(packet(&db, "my-phone", job.id).is_err());
        assert!(respond(&db, "my-phone", job.id, &a).is_err());
    }
}
