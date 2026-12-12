//! Android microphone journal. Only ciphertext reaches SQLite, including WAL pages.
//! Chunk and duration advance in one transaction. A killed process leaves an
//! unfinished, seekable recording, never an instruction to reopen the microphone.
use ring::{
    aead, hmac,
    rand::{SecureRandom, SystemRandom},
};
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use serde_json::{json, Value};
use std::path::Path;

type Result<T> = std::result::Result<T, String>;
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

pub fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0; N];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| "Cannot protect the recording")?;
    Ok(bytes)
}

fn session_key(key: &[u8; 32], id: &str) -> Result<aead::LessSafeKey> {
    let key = hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, key), id.as_bytes());
    aead::UnboundKey::new(&aead::AES_256_GCM, key.as_ref())
        .map(aead::LessSafeKey::new)
        .map_err(|_| "Recording key unavailable".into())
}

fn position(offset: u64, at: u64, rate: u32, count: u64) -> aead::Aad<String> {
    aead::Aad::from(format!("nexa-audio-v1/{offset}/{at}/{rate}/{count}"))
}

pub struct Store(Connection);

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        let db = Connection::open(path).map_err(err)?;
        db.busy_timeout(std::time::Duration::from_secs(1))
            .map_err(err)?;
        db.execute_batch(
            "PRAGMA journal_mode=WAL;
            PRAGMA foreign_keys=ON;
            PRAGMA synchronous=FULL;
            CREATE TABLE IF NOT EXISTS recording (
              id TEXT PRIMARY KEY, started TEXT NOT NULL, rate INTEGER NOT NULL,
              samples INTEGER NOT NULL DEFAULT 0, gaps INTEGER NOT NULL DEFAULT 0,
              finished INTEGER NOT NULL DEFAULT 0);
            CREATE TABLE IF NOT EXISTS packet (
              id TEXT NOT NULL REFERENCES recording(id) ON DELETE CASCADE,
              start INTEGER NOT NULL, at_ms INTEGER NOT NULL, samples INTEGER NOT NULL,
              nonce BLOB NOT NULL, sealed BLOB NOT NULL, PRIMARY KEY(id,start));
            CREATE INDEX IF NOT EXISTS packet_clock ON packet(id,at_ms);
            CREATE TABLE IF NOT EXISTS missing (
              id TEXT NOT NULL REFERENCES recording(id) ON DELETE CASCADE,
              start INTEGER NOT NULL, end INTEGER NOT NULL, PRIMARY KEY(id,start));
            CREATE TABLE IF NOT EXISTS recovery (
              id TEXT NOT NULL REFERENCES recording(id) ON DELETE CASCADE,
              start INTEGER NOT NULL, end INTEGER NOT NULL, at_ms INTEGER NOT NULL,
              nonce BLOB NOT NULL, sealed BLOB NOT NULL, PRIMARY KEY(id,start));",
        )
        .map_err(err)?;
        Ok(Self(db))
    }

    pub fn list(&self) -> Result<Value> {
        let mut rows = self
            .0
            .prepare(
                "SELECT id,started,rate,samples,gaps,finished FROM recording
            WHERE samples>0 ORDER BY started DESC",
            )
            .map_err(err)?;
        let mut missing = self
            .0
            .prepare("SELECT start,end FROM missing WHERE id=?1 ORDER BY start")
            .map_err(err)?;
        let items=rows.query_map([], |row| {
            let id:String=row.get(0)?;
            let intervals=missing.query_map([&id],|r|Ok([r.get::<_,u64>(0)?,r.get::<_,u64>(1)?]))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(json!({"scope":"local-phone","sessionId":id, "startedAt":row.get::<_,String>(1)?,
                "sampleRate":row.get::<_,u32>(2)?,"samples":row.get::<_,u64>(3)?, "gaps":row.get::<_,u64>(4)?,
                "finished":row.get::<_,bool>(5)?, "captionGaps":intervals.len(),"captionIntervals":intervals}))
        }).map_err(err)?.collect::<rusqlite::Result<Vec<_>>>().map_err(err)?;
        Ok(Value::Array(items))
    }

    pub fn delete(&self, id: &str) -> Result<()> {
        self.0
            .execute("DELETE FROM recording WHERE id=?1", [id])
            .map_err(err)?;
        Ok(())
    }

    pub fn seek(&self, id: &str, at: u64) -> Result<u64> {
        self.0
            .query_row(
                "SELECT start + min(p.samples, (?2-at_ms)*rate/1000)
            FROM packet p JOIN recording r USING(id) WHERE id=?1 AND at_ms<=?2
            ORDER BY at_ms DESC LIMIT 1",
                params![id, at],
                |r| r.get(0),
            )
            .optional()
            .map(|r| r.unwrap_or(0))
            .map_err(err)
    }

    pub fn preview(&self, id: &str, at: u64, key: &[u8; 32]) -> Result<(Vec<u8>, u32)> {
        let (_, total, _, rate) = self.recovery_position(id)?;
        let mut sample = self.seek(id, at)?;
        if sample >= total {
            sample = total.saturating_sub(u64::from(rate) * 2);
        }
        let end = (sample + u64::from(rate) * 5).min(total);
        let mut clip = Vec::new();
        while sample < end {
            let (offset, _, pcm) = self.read(id, sample, key)?;
            let skip = ((sample - offset) * 2) as usize;
            let take = (pcm.len() - skip).min(((end - sample) * 2) as usize);
            clip.extend_from_slice(&pcm[skip..skip + take]);
            sample += (take / 2) as u64;
        }
        Ok((clip, rate))
    }

    pub fn read(&self, id: &str, sample: u64, key: &[u8; 32]) -> Result<(u64, u64, Vec<u8>)> {
        let (offset, at, count, rate, nonce, mut sealed): (u64, u64, u64, u32, [u8; 12], Vec<u8>) =
            self.0
                .query_row(
                    "SELECT start,at_ms,p.samples,rate,nonce,sealed
                FROM packet p JOIN recording r USING(id)
                WHERE id=?1 AND start<=?2 ORDER BY start DESC LIMIT 1",
                    params![id, sample],
                    |r| {
                        Ok((
                            r.get(0)?,
                            r.get(1)?,
                            r.get(2)?,
                            r.get(3)?,
                            r.get(4)?,
                            r.get(5)?,
                        ))
                    },
                )
                .map_err(err)?;
        if sample - offset >= count || count > 48_000 || sealed.len() != count as usize * 2 + 16 {
            return Err("Missing recording audio".into());
        }
        session_key(key, id)?
            .open_in_place(
                aead::Nonce::assume_unique_for_key(nonce),
                position(offset, at, rate, count),
                &mut sealed,
            )
            .map_err(|_| "Recording authentication failed")?;
        sealed.truncate(count as usize * 2);
        Ok((offset, at, sealed))
    }
}

pub struct Part {
    pub start: u64,
    pub end: u64,
    pub at: u64,
    pub pcm: Vec<u8>,
}

impl Store {
    pub fn recovery_position(&self, id: &str) -> Result<(String, u64, u64, u32)> {
        self.0.query_row(
            "SELECT started,samples,COALESCE((SELECT max(end) FROM recovery WHERE id=?1),0),rate
             FROM recording WHERE id=?1 AND samples>0",[id],
            |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?))).map_err(err)
    }

    pub fn next_part(
        &self,
        id: &str,
        start: u64,
        total: u64,
        rate: u32,
        key: &[u8; 32],
    ) -> Result<Part> {
        let mut part = Part {
            start,
            end: start,
            at: 0,
            pcm: Vec::new(),
        };
        while part.end < total {
            let (offset, at, pcm) = self.read(id, part.end, key)?;
            if offset != part.end {
                return Err("Audio recovery position changed".into());
            }
            if part.end == start {
                part.at = at;
            } else if part.end - start >= u64::from(rate) * 25
                || at > part.at + (part.end - start) * 1000 / u64::from(rate) + 150
            {
                break;
            }
            part.end += pcm.len() as u64 / 2;
            part.pcm.extend_from_slice(&pcm);
        }
        Ok(part)
    }

    // Staging is private to the device and removed with the recording.
    // A retry resumes only after the last successfully committed range.
    pub fn save_part(&self, id: &str, part: &Part, text: String, key: &[u8; 32]) -> Result<()> {
        let nonce = random::<12>()?;
        let mut bytes = text.into_bytes();
        session_key(key, &format!("text/{id}"))?
            .seal_in_place_append_tag(
                aead::Nonce::assume_unique_for_key(nonce),
                position(part.start, part.at, 0, part.end),
                &mut bytes,
            )
            .map_err(|_| "Could not protect the transcript")?;
        self.0
            .execute(
                "INSERT INTO recovery VALUES(?1,?2,?3,?4,?5,?6)",
                params![id, part.start, part.end, part.at, nonce, bytes],
            )
            .map_err(err)?;
        Ok(())
    }

    pub fn recovered_text(
        &self,
        id: &str,
        total: u64,
        key: &[u8; 32],
    ) -> Result<Vec<(u64, String)>> {
        let mut query = self
            .0
            .prepare("SELECT start,end,at_ms,nonce,sealed FROM recovery WHERE id=?1 ORDER BY start")
            .map_err(err)?;
        let rows = query
            .query_map([id], |r| {
                Ok((
                    r.get::<_, u64>(0)?,
                    r.get::<_, u64>(1)?,
                    r.get::<_, u64>(2)?,
                    r.get::<_, [u8; 12]>(3)?,
                    r.get::<_, Vec<u8>>(4)?,
                ))
            })
            .map_err(err)?;
        let key = session_key(key, &format!("text/{id}"))?;
        let mut cursor = 0;
        let mut output = Vec::new();
        for row in rows {
            let (start, end, at, nonce, mut bytes) = row.map_err(err)?;
            if cursor != start || end <= start {
                return Err("Incomplete transcription".into());
            }
            let clear = key
                .open_in_place(
                    aead::Nonce::assume_unique_for_key(nonce),
                    position(start, at, 0, end),
                    &mut bytes,
                )
                .map_err(|_| "Transcript authentication failed")?;
            let text = std::str::from_utf8(clear).map_err(err)?.trim();
            if !text.is_empty() {
                output.push((at, text.to_owned()));
            }
            cursor = end;
        }
        if cursor != total {
            return Err("Incomplete transcription".into());
        }
        if output.is_empty() {
            // A completed but entirely empty pass has no text to resume.
            // Requiring a fresh plan makes another attempt explicit.
            drop(query);
            self.0
                .execute("DELETE FROM recovery WHERE id=?1", [id])
                .map_err(err)?;
        }
        Ok(output)
    }
}

pub struct Writer {
    store: Store,
    id: String,
    rate: u32,
    key: aead::LessSafeKey,
    offset: u64,
}

impl Writer {
    pub fn begin(
        store: Store,
        key: &[u8; 32],
        id: String,
        started: &str,
        rate: u32,
    ) -> Result<Self> {
        let key = session_key(key, &id)?;
        store
            .0
            .execute(
                "INSERT INTO recording(id,started,rate) VALUES(?1,?2,?3)",
                params![id, started, rate],
            )
            .map_err(err)?;
        // Only this connection runs on the dedicated recording writer. A
        // concurrent delete or recovery can own SQLite's single writer lock
        // longer than a normal UI query. The journal and microphone queues
        // can absorb this wait without dropping samples or blocking the UI.
        store
            .0
            .busy_timeout(std::time::Duration::from_secs(11))
            .map_err(err)?;
        Ok(Self {
            store,
            id,
            rate,
            key,
            offset: 0,
        })
    }

    pub fn commit(&mut self, mut packet: Block, gaps: u64) -> Result<()> {
        if packet.pcm.is_empty() {
            return Ok(());
        }
        let count = (packet.pcm.len() / 2) as u64;
        let offset = self.offset;
        let at = packet.at;
        let nonce = random::<12>()?;
        self.key
            .seal_in_place_append_tag(
                aead::Nonce::assume_unique_for_key(nonce),
                position(offset, at, self.rate, count),
                &mut packet.pcm,
            )
            .map_err(|_| "Could not encrypt recording")?;
        let tx = self.store.0.transaction().map_err(err)?;
        let id = &self.id;
        tx.execute(
            "INSERT INTO packet VALUES(?1,?2,?3,?4,?5,?6)",
            params![id, offset, at, count, nonce, packet.pcm],
        )
        .map_err(err)?;
        for (start, end) in packet.missing {
            let (start, end) = (start + offset, end + offset);
            if tx
                .execute(
                    "UPDATE missing SET end=?3 WHERE id=?1 AND end=?2",
                    params![id, start, end],
                )
                .map_err(err)?
                == 0
            {
                tx.execute(
                    "INSERT INTO missing VALUES(?1,?2,?3)",
                    params![id, start, end],
                )
                .map_err(err)?;
            }
        }
        tx.execute(
            "UPDATE recording SET samples=?2,gaps=?3 WHERE id=?1",
            params![id, offset + count, gaps],
        )
        .map_err(err)?;
        tx.commit().map_err(err)?;
        self.offset += count;
        Ok(())
    }

    pub fn finish(mut self, complete: bool, unconfirmed_ms: u64) -> Result<()> {
        if self.offset == 0 {
            return self.store.delete(&self.id);
        }
        // Acquire the writer lock before reading missing intervals. Upgrading
        // a stale WAL read snapshot can fail immediately despite busy_timeout.
        let tx = self
            .store
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(err)?;
        if unconfirmed_ms > 0 {
            // The recognizer only counts packets it accepted. Walk backwards
            // over previously rejected ranges without counting them twice.
            let mut pending = unconfirmed_ms.saturating_mul(u64::from(self.rate)) / 1000;
            let mut cursor = self.offset;
            {
                let mut stmt = tx
                    .prepare("SELECT start,end FROM missing WHERE id=?1 ORDER BY start DESC")
                    .map_err(err)?;
                let mut rows = stmt.query([&self.id]).map_err(err)?;
                while let Some(row) = rows.next().map_err(err)? {
                    let span = cursor.saturating_sub(row.get(1).map_err(err)?);
                    if span > pending {
                        break;
                    }
                    pending -= span;
                    cursor = row.get(0).map_err(err)?;
                }
            }
            let start = cursor.saturating_sub(pending);
            tx.execute(
                "DELETE FROM missing WHERE id=?1 AND end>=?2",
                params![self.id, start],
            )
            .map_err(err)?;
            tx.execute(
                "INSERT INTO missing VALUES(?1,?2,?3)",
                params![self.id, start, self.offset],
            )
            .map_err(err)?;
        }
        tx.execute(
            "UPDATE recording SET finished=?2 WHERE id=?1",
            params![self.id, complete],
        )
        .map_err(err)?;
        tx.commit().map_err(err)
    }
}

#[derive(Default)]
pub struct Block {
    at: u64,
    pcm: Vec<u8>,
    missing: Vec<(u64, u64)>,
}

impl Block {
    pub fn samples(&self) -> u64 {
        (self.pcm.len() / 2) as u64
    }

    pub fn push(&mut self, at: u64, bytes: &[u8], missing: bool) {
        let pos = self.samples();
        if pos == 0 {
            self.at = at;
        }
        self.pcm.extend_from_slice(bytes);
        if missing {
            let end = self.samples();
            if let Some(last) = self.missing.last_mut().filter(|last| last.1 == pos) {
                last.1 = end;
            } else {
                self.missing.push((pos, end));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unconfirmed_speech_skips_earlier_rejected_packets() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("capture.sqlite");
        let mut writer = Writer::begin(
            Store::open(&db).unwrap(),
            &random().unwrap(),
            "meeting".into(),
            "2026-12-11",
            16000,
        )
        .unwrap();
        for i in 0..3 {
            let mut chunk = Block::default();
            chunk.push(i * 1000, &[0; 32000], i == 1);
            writer.commit(chunk, 0).unwrap();
        }
        writer.finish(true, 1500).unwrap();
        let row = &Store::open(&db).unwrap().list().unwrap()[0];
        assert_eq!(row["finished"], true);
        assert_eq!(row["captionIntervals"], json!([[8000, 48000]]));
    }

    #[test]
    fn encrypted_meeting_reopens_at_the_last_commit_and_detects_tampering() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("capture.sqlite");
        let key = random().unwrap();
        let id = "session";
        let mut writer = Writer::begin(
            Store::open(&db).unwrap(),
            &key,
            id.into(),
            "2026-12-11",
            16000,
        )
        .unwrap();
        for (i, at) in [0, 1000, 32000].into_iter().enumerate() {
            let mut chunk = Block::default();
            chunk.push(at, &vec![i as u8; 32_000], i < 2);
            writer.commit(chunk, u64::from(i == 2)).unwrap();
        }
        drop(writer);
        let store = Store::open(&db).unwrap();
        let row = &store.list().unwrap()[0];
        assert_eq!(row["finished"], false);
        assert_eq!(row["captionIntervals"], json!([[0, 32000]]));
        assert_eq!(store.seek(id, 20000).unwrap(), 32000);
        assert_eq!(store.seek(id, 32500).unwrap(), 40000);
        let (clip, rate) = store.preview(id, 32500, &key).unwrap();
        assert_eq!(rate, 16000);
        assert_eq!(clip, vec![2u8; 16000]);
        assert_eq!(store.read(id, 47999, &key).unwrap().2, vec![2u8; 32000]);
        assert!(store.read(id, 48000, &key).is_err());
        assert!(store.read(id, 100, &random().unwrap()).is_err());
        let first = store.next_part(id, 0, 48000, 16000, &key).unwrap();
        assert_eq!((first.start, first.end, first.at), (0, 32000, 0));
        let last = store.next_part(id, first.end, 48000, 16000, &key).unwrap();
        store.save_part(id, &first, "  ".into(), &key).unwrap();
        store.save_part(id, &last, String::new(), &key).unwrap();
        assert!(store.recovered_text(id, 48000, &key).unwrap().is_empty());
        assert_eq!(store.recovery_position(id).unwrap().2, 0);
        store.save_part(id, &first, "opening".into(), &key).unwrap();
        drop(store);
        let store = Store::open(&db).unwrap();
        let (_, total, cursor, rate) = store.recovery_position(id).unwrap();
        assert_eq!((total, cursor, rate), (48000, 32000, 16000));
        assert!(store.recovered_text(id, total, &key).is_err());
        let last = store.next_part(id, cursor, total, rate, &key).unwrap();
        store.save_part(id, &last, "decision".into(), &key).unwrap();
        assert_eq!(
            store.recovered_text(id, total, &key).unwrap(),
            vec![(0, "opening".to_string()), (32000, "decision".into())]
        );
        assert!(store.recovered_text(id, total, &random().unwrap()).is_err());
        store
            .0
            .execute("UPDATE packet SET at_ms=90 WHERE start=0", [])
            .unwrap();
        assert!(store.read(id, 0, &key).is_err());
        store.delete(id).unwrap();
        assert!(store.list().unwrap().as_array().unwrap().is_empty());
        assert!(store.read(id, 16000, &key).is_err());
    }
}
