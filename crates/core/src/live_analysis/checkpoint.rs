use crate::{
    db_executor::DatabaseExecutor,
    live_analysis::{LiveEvent, LiveEventKind, LiveRecord, LiveSessionManager, LiveSnapshot},
};
use tokio::sync::watch;

/// A single writer per session coalesces checkpoints. Audio never waits for the
/// SQLite worker. The last write is ordered after every earlier checkpoint.
pub async fn forward_persisted_live_events(
    manager: LiveSessionManager,
    owner: String,
    id: String,
    chat: bool,
    db: DatabaseExecutor,
    events: tokio::sync::broadcast::Receiver<LiveEvent>,
    mut emit: impl FnMut(&LiveEvent),
) {
    // The meeting journal observes every mutation directly. The broadcast
    // below may skip UI frames, and must never overwrite that durable prefix.
    let session = manager.session(&owner, &id).ok();
    let journal = session
        .as_ref()
        .and_then(|session| session.archive.as_ref());
    let (latest, mut pending) = watch::channel::<Option<LiveSnapshot>>(None);
    let owner_for_db = owner.clone();
    let writer = journal.is_none().then(|| {
        tokio::spawn(async move {
            while pending.changed().await.is_ok() {
                let snapshot = pending.borrow_and_update().clone();
                let Some(snapshot) = snapshot else { continue };
                let owner = owner_for_db.clone();
                let session_id = snapshot.id.clone();
                let result = db
                    .write_control(move |db| {
                        if snapshot.phase.is_terminal() {
                            db.save_live_record(
                                &owner,
                                &LiveRecord {
                                    snapshot,
                                    summary: None,
                                },
                            )
                        } else {
                            db.save_duplex_transcript(&owner, &snapshot)
                        }
                    })
                    .await;
                if let Err(error) = result {
                    tracing::warn!(%session_id, %error, "Failed to save Live transcript");
                }
            }
        })
    });
    let mut final_event = None;
    super::forward_live_events(events, || super::terminal_live_event(&manager, &owner, &id), |event| {
        let terminal = matches!(&event.kind, LiveEventKind::State { phase, .. } if phase.is_terminal());
        let checkpoint = chat && (matches!(&event.kind, LiveEventKind::Entry { entry } if entry.complete)
            || matches!(&event.kind, LiveEventKind::Delegations { pending } if !pending.is_empty()));
        if writer.is_some() && (terminal || checkpoint) {
            if let Ok(snapshot) = manager.snapshot(&owner, &id) {
                latest.send_replace(Some(snapshot));
            }
        }
        if terminal { final_event = Some(event); } else { emit(&event); }
        std::future::ready(())
    }).await;
    drop(latest);
    if let Some(writer) = writer {
        let _ = writer.await;
    }
    if let Some(mut event) = final_event {
        if let Some(journal) = journal {
            if let Err(error) = journal.finish().await {
                event.kind = LiveEventKind::State {
                    phase: super::LivePhase::Error,
                    error: Some(format!("Could not save Live transcript: {error}")),
                };
            }
        }
        emit(&event);
    }
}
