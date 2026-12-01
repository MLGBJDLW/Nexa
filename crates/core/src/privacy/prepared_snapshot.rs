//! Per-statement memoization for large chat snapshots. The normal SQLite trigger
//! decides whether a changed value needs projection under its transaction.
use crate::{db::Database, error::CoreError, snapshot_store};
use rusqlite::{types::Value, Connection};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

thread_local! {
    static PENDING: RefCell<Option<Rc<Prepared>>> = const { RefCell::new(None) };
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Field {
    TurnTrace,
    RunArtifacts,
}

impl Field {
    pub(super) fn kind(self) -> &'static str {
        match self {
            Self::TurnTrace => "turn_trace",
            Self::RunArtifacts => "json",
        }
    }
    pub(super) fn preview(self, value: &serde_json::Value) -> Option<String> {
        (self == Self::RunArtifacts).then(|| snapshot_store::task_preview(value))
    }
}

struct Prepared {
    field: Field,
    policy: String,
    raw: String,
    changed: Option<String>,
    frame: Option<Vec<u8>>,
    preview: Option<String>,
    accepted: Cell<bool>,
}

impl Prepared {
    fn safe(&self) -> &str {
        self.changed.as_deref().unwrap_or(&self.raw)
    }
}

struct RestoreScope(Option<Rc<Prepared>>);

impl Drop for RestoreScope {
    fn drop(&mut self) {
        PENDING.with(|scope| scope.replace(self.0.take()));
    }
}

pub(super) fn projected(policy: &str, kind: &str, raw: &str) -> Option<String> {
    PENDING.with_borrow(|pending| {
        let prepared = pending.as_ref()?;
        let matches =
            prepared.policy == policy && prepared.field.kind() == kind && prepared.raw == raw;
        prepared.accepted.set(matches);
        matches.then(|| prepared.safe().to_owned())
    })
}

pub(crate) fn preview(raw: &str) -> Option<String> {
    PENDING.with_borrow(|pending| {
        let prepared = pending.as_ref()?;
        if prepared.accepted.get() && prepared.safe() == raw {
            prepared.preview.clone()
        } else {
            None
        }
    })
}

pub(crate) fn packed(raw: &str) -> Option<Value> {
    PENDING.with_borrow(|pending| {
        let prepared = pending.as_ref()?;
        (prepared.accepted.get() && prepared.safe() == raw).then(|| match &prepared.frame {
            Some(frame) => Value::Blob(frame.clone()),
            None => Value::Text(raw.to_owned()),
        })
    })
}

impl Database {
    pub(crate) fn write_snapshot<T>(
        &self,
        field: Field,
        trace: Option<&serde_json::Value>,
        write: impl FnOnce(&Connection, Option<&str>) -> rusqlite::Result<T>,
    ) -> Result<T, CoreError> {
        let Some(trace) = trace else {
            return Ok(write(&self.conn(), None)?);
        };
        let raw = serde_json::to_string(trace)?;
        if snapshot_store::eligible_size(raw.len()) && !super::disclosure::counting_matches() {
            // Parallel turns share this admission point. Keep only one extra
            // projected snapshot per database while leaving ordinary reads,
            // small writes and privacy changes free to use its connection.
            let mut preparer = self
                .privacy_runs
                .large_snapshot_write
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            // Fetch configuration and revision in one SQLite statement, then
            // release the foreground mutex before parsing, redacting or packing.
            let mut attempt = || -> rusqlite::Result<Option<_>> {
                let policy: Option<String> = self.conn().query_row(
                    &format!("SELECT {}", super::chat_store::POLICY),
                    [],
                    |row| row.get(0),
                )?;
                let Some(policy) = policy else {
                    return Ok(None);
                };
                let (changed, preview) = preparer.prepare_snapshot(&policy, &raw, trace, field)?;
                let frame =
                    snapshot_store::pack_bytes(changed.as_deref().unwrap_or(&raw).as_bytes())?;
                Ok(Some((policy, changed, frame, preview)))
            };
            // A speculative failure cannot change ordinary SQLite behavior,
            // including writes that retain an already projected snapshot.
            if let Ok(Some((policy, changed, frame, preview))) = attempt() {
                let prepared = Rc::new(Prepared {
                    field,
                    policy,
                    raw,
                    changed,
                    frame,
                    preview,
                    accepted: Cell::new(false),
                });
                let _restore =
                    RestoreScope(PENDING.with(|scope| scope.replace(Some(prepared.clone()))));
                return Ok(write(&self.conn(), Some(&prepared.raw))?);
            }
        }
        Ok(write(&self.conn(), Some(&raw))?)
    }
}
