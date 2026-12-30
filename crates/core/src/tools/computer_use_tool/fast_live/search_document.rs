//! Optional, local proof for a two-stage search. The UIA document object
//! can establish a change, never the identity or trustworthiness of a site.
use super::*;
use crate::db::Database;

#[derive(Clone, Copy)]
pub(in crate::tools) struct SearchDocument {
    pub(in crate::tools) receiver: (u64, u32, u64),
    pub(in crate::tools) epoch: InputEpoch,
    pub(in crate::tools) id: blake3::Hash,
}

impl Desktop {
    /// Only the still-pending, delivered Enter may probe its original editor.
    /// This neither publishes a frame nor changes the readback baseline.
    pub(in crate::tools) async fn submitted_search_busy(
        &self,
        field: FormField,
        epoch: InputEpoch,
        db: &Database,
        deadline: Instant,
    ) -> Option<bool> {
        if !epoch.is_monitored() || physical_epoch() != epoch || Instant::now() >= deadline {
            return None;
        }
        let (window, mapping) = {
            let frames = self.frames.lock().ok()?;
            let before = (*self.before_input.lock().ok()?)?;
            let frame = frames.back()?;
            let window = frame.visible_foreground()?;
            if before.dispatch_epoch != Some(epoch)
                || before.delivered_at.is_none()
                || before.number != frame.number
                || frame.epoch != epoch
                || before.target != Some(identity(window))
                || !frame.published
                || frame.reviewing
                || frame.redacted
                || frame.framing != Framing::Full
                || frame.effective_start().elapsed() >= self.max_age
            {
                return None;
            }
            (window.clone(), frame.capture_mapping())
        };
        let db = db.clone();
        let (busy, lease) = self
            .probe
            .run(deadline, move |client, active| {
                let lease = db.privacy_lease(&Default::default()).ok()?;
                let valid = || active() && !lease.is_revoked() && physical_epoch() == epoch;
                if !valid() || !mapping.current() {
                    return None;
                }
                let busy = field.submitted_search_busy(client, &window, valid)?;
                (valid() && mapping.current()).then_some((busy, lease))
            })
            .await
            .ok()?;
        (!lease.is_revoked() && physical_epoch() == epoch).then_some(busy)
    }

    /// This is called only for an explicitly staged search, before the
    /// result click and on its readback. It never starts a camera capture.
    pub(in crate::tools) async fn search_document(
        &self,
        number: u64,
        db: &Database,
    ) -> Option<SearchDocument> {
        let epoch = physical_epoch();
        if !epoch.is_monitored() {
            return None;
        }
        let (window, mapping, point) = {
            let frames = self.frames.lock().ok()?;
            let frame = frames.back()?;
            if frame.number != number
                || !frame.published
                || frame.reviewing
                || frame.epoch != epoch
                || number <= self.invalid_through.load(AtomicOrdering::Acquire)
                || frame.effective_start().elapsed() >= self.max_age
                || !matches!(frame.framing, Framing::Full | Framing::Display(_))
                || frame.redacted && !masking::locator_mask_known(frame)
            {
                return None;
            }
            let window = frame.visible_foreground()?;
            let point = (
                window.x.saturating_add_unsigned(window.width / 2),
                window.y.saturating_add_unsigned(window.height / 2),
            );
            label::project_hint(frame, window, point)?;
            (window.clone(), frame.capture_mapping(), point)
        };
        let receiver = identity(&window);
        let db = db.clone();
        let deadline = Instant::now() + Duration::from_millis(90);
        let (id, lease) = self
            .probe
            .run(deadline, move |client, active| {
                let lease = db.privacy_lease(&Default::default()).ok()?;
                let valid = || active() && !lease.is_revoked() && physical_epoch() == epoch;
                if !valid()
                    || !mapping.current()
                    || platform::foreground_receiver() != Some(receiver)
                {
                    return None;
                }
                let id = FormField::search_document_id(client, &window, point, valid)?;
                if !valid()
                    || !mapping.current()
                    || platform::foreground_receiver() != Some(receiver)
                {
                    return None;
                }
                Some((id, lease))
            })
            .await
            .ok()?;
        (!lease.is_revoked()
            && physical_epoch() == epoch
            && self.inventory_foreground(number) == Some(receiver))
        .then_some(SearchDocument {
            receiver,
            epoch,
            id,
        })
    }
}
