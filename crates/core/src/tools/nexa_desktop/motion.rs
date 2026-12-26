//! Poll a bounded local patch. A quiet interval permits readback only.
//! The next gesture still requires independent target and epoch checks.
use super::{invalid, settle, stopped, CoreError, Desktop, Instant, ToolExecutionContext, Value};
use serde_json::json;

#[derive(Default)]
struct Stability {
    previous: Option<blake3::Hash>,
    since: u64,
    changed: bool,
}
impl Stability {
    fn sample(&mut self, ms: u64, hash: blake3::Hash) -> bool {
        if self.previous != Some(hash) {
            self.changed |= self.previous.is_some();
            self.previous = Some(hash);
            self.since = ms;
            return false;
        }
        // A delayed start is common in browser compositors. Give an
        // unchanged surface two extra frames before accepting it.
        ms.saturating_sub(self.since) >= if self.changed { 55 } else { 105 }
    }
}

pub(super) async fn wait(
    ctx: &ToolExecutionContext<'_>,
    camera: &Desktop,
    budget: u64,
) -> Result<Value, CoreError> {
    let start = Instant::now();
    let mut stability = Stability::default();
    let limit = budget.min(1200);
    let Some(probe) = camera.motion_probe() else {
        settle(ctx, limit.min(110)).await?;
        return Ok(json!({"state":"unavailable","waitMs":start.elapsed().as_millis() as u64}));
    };
    let mut probe = probe;
    let mut count = 0;
    let status = loop {
        if stopped(ctx) {
            return Err(invalid("Stopped while waiting for readback."));
        }
        let elapsed = start.elapsed().as_millis() as u64;
        if elapsed >= limit {
            break "timeout";
        }
        let (p, hash) = tokio::task::spawn_blocking(move || {
            let hash = probe();
            (probe, hash)
        })
        .await
        .map_err(|_| invalid("The local stability check was interrupted."))?;
        probe = p;
        let Some(hash) = hash else {
            break "unavailable";
        };
        count += 1;
        let now = start.elapsed().as_millis() as u64;
        if stability.sample(now, hash) {
            break if stability.changed {
                "settled"
            } else {
                "quiet"
            };
        }
        settle(ctx, limit.saturating_sub(now).min(28)).await?;
    };
    Ok(json!({"state":status,"samples":count,"waitMs":start.elapsed().as_millis() as u64}))
}

#[test]
fn fast_wheel_waits_for_settling_and_does_not_treat_a_first_change_as_quiet() {
    let hash = |x: u8| blake3::hash(&[x]);
    let mut s = Stability::default();
    assert!(!s.sample(0, hash(1)));
    assert!(!s.sample(55, hash(1)));
    assert!(!s.sample(80, hash(2)));
    assert!(!s.sample(130, hash(3)));
    assert!(!s.sample(165, hash(3)));
    assert!(s.sample(190, hash(3)));
    let mut still = Stability::default();
    assert!(!still.sample(0, hash(2)));
    assert!(still.sample(110, hash(2)));
}
