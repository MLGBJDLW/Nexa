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
    let (latest, mut pending) = watch::channel::<Option<LiveSnapshot>>(None);
    let owner_for_db = owner.clone();
    let writer = tokio::spawn(async move {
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
    });
    let mut final_event = None;
    super::forward_live_events(events, || super::terminal_live_event(&manager, &owner, &id), |event| {
        let terminal = matches!(&event.kind, LiveEventKind::State { phase, .. } if phase.is_terminal());
        let checkpoint = chat && (matches!(&event.kind, LiveEventKind::Entry { entry } if entry.complete)
            || matches!(&event.kind, LiveEventKind::Delegations { pending } if !pending.is_empty()));
        if terminal || checkpoint {
            if let Ok(snapshot) = manager.snapshot(&owner, &id) {
                latest.send_replace(Some(snapshot));
            }
        }
        if terminal { final_event = Some(event); } else { emit(&event); }
        std::future::ready(())
    }).await;
    drop(latest);
    let _ = writer.await;
    if let Some(event) = final_event {
        emit(&event);
    }
}
