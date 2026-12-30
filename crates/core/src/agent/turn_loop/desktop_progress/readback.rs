//! The clock describes an image, not the time spent issuing a tool call.
//! Carry it only along a verified observation chain within this turn.
use std::time::Duration;

#[derive(Clone, Copy)]
pub(crate) struct InputClock {
    pub(crate) frame: u64,
    pub(crate) ms: u64,
}

impl InputClock {
    pub(crate) fn follow(self, source: u64, frame: u64, gap_ms: u64) -> Option<Self> {
        (self.frame == source && frame > source).then_some(Self {
            frame,
            ms: self.ms.saturating_add(gap_ms),
        })
    }

    // Cap elapsed time *since delivery*, including any prior native settling.
    // The watcher subtracts the age of this image and wakes on a candidate.
    pub(crate) fn recheck_budget(self, search: bool) -> Duration {
        let limit: u64 = if search { 640 } else { 320 };
        Duration::from_millis(limit.saturating_sub(self.ms))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_clock_follows_only_a_newer_frame_on_the_same_chain() {
        let click = InputClock { frame: 4, ms: 37 };
        assert!(click.follow(3, 5, 10).is_none());
        assert!(click.follow(4, 4, 10).is_none());
        let next = click.follow(4, 6, 123).unwrap();
        assert_eq!(next.ms, 160);
        assert_eq!(
            next.follow(6, 7, 200).unwrap().recheck_budget(false),
            Duration::ZERO
        );
        assert_eq!(next.recheck_budget(true), Duration::from_millis(480));
    }

    #[test]
    fn replay_delayed_windows_and_search_with_one_read_only_recheck() {
        // A deterministic clock replay, not measurements of a live desktop.
        // Give both arms an immediate local recheck, even for search.
        // A staged candidate can also wake the read before its deadline.
        let mut early = [0; 2];
        let mut waits = Vec::new();
        for (search, first, changes) in [
            (false, 40u64, [0, 70, 100, 180, 240, 300, 500, u64::MAX]),
            (true, 240, [0, 180, 270, 330, 400, 580, 800, u64::MAX]),
        ] {
            for change in changes {
                let age = 40;
                let now = first + age;
                let clock = InputClock {
                    frame: 5,
                    ms: first,
                };
                let cap = clock
                    .recheck_budget(search)
                    .saturating_sub(Duration::from_millis(age));
                let staged = [now, now + 180, now + 520]
                    .into_iter()
                    .find(|&t| t >= change);
                let after = if change <= first {
                    now
                } else {
                    (now + cap.as_millis() as u64).min(staged.unwrap_or(u64::MAX))
                };
                if change != u64::MAX {
                    early[0] += usize::from(now < change);
                    early[1] += usize::from(after < change);
                }
                waits.push(after - now);
            }
        }
        println!(
            "synthetic 14 finite + 2 static, early rechecks {early:?}, added wait ms {waits:?}"
        );
        assert_eq!(early, [9, 2]);
        assert_eq!(waits[0], 0);
        assert_eq!(waits[1], 0);
        assert_eq!(waits[3], 180);
        assert_eq!(waits[7], 240);
        assert_eq!(waits[15], 360);
    }
}
