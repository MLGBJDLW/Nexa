//! Timing only. A zero delay requests a full observation, never a success
//! receipt or authority to send another input.
use std::time::Duration;

pub(super) fn probe_delay(
    fast: bool,
    form_matched: bool,
    changed: bool,
    elapsed: Duration,
    stable: Option<Duration>,
) -> Duration {
    let (quiet, unchanged, poll) = if fast { (32, 112, 16) } else { (150, 400, 50) };
    let ms = Duration::from_millis;
    let Some(stable) = stable else {
        return ms(poll);
    };
    if (form_matched && stable >= ms(48))
        || (changed && stable >= ms(quiet))
        || (!changed && elapsed >= ms(unchanged))
    {
        Duration::ZERO
    } else if form_matched {
        ms(16)
    } else {
        ms(poll)
    }
}

#[test]
fn early_readback_requires_a_stable_form_match() {
    let ms = Duration::from_millis;
    for changed in [false, true] {
        assert_eq!(
            probe_delay(false, true, changed, ms(90), Some(ms(47))),
            ms(16)
        );
        assert_eq!(
            probe_delay(false, true, changed, ms(90), Some(ms(48))),
            ms(0)
        );
        assert_eq!(
            probe_delay(false, false, changed, ms(90), Some(ms(48))),
            ms(50)
        );
        // Loading or losing the bridge cannot count as a stable probe.
        assert_eq!(probe_delay(false, false, changed, ms(900), None), ms(50));
    }
    for (fast, quiet, unchanged, interval) in [(false, 150, 400, 50), (true, 32, 112, 16)] {
        assert_eq!(
            probe_delay(fast, false, true, ms(500), Some(ms(quiet - 1))),
            ms(interval)
        );
        assert_eq!(
            probe_delay(fast, false, true, ms(500), Some(ms(quiet))),
            ms(0)
        );
        assert_eq!(
            probe_delay(fast, false, false, ms(unchanged - 1), Some(ms(250))),
            ms(interval)
        );
        assert_eq!(
            probe_delay(fast, false, false, ms(unchanged), Some(ms(250))),
            ms(0)
        );
    }
}
