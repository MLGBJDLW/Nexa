//! Scheduling for text API requests with an explicit wait_for=change.
//! Times are relative to native delivery. No first capture before the
//! application's minimum settle time, no overlapping GDI captures.
#[derive(Clone, Copy)]
pub(super) struct Schedule {
    deadline: u64,
    next: u64,
    step: u64,
}

impl Schedule {
    pub(super) fn new(budget: u64, minimum: u64) -> Self {
        Self {
            deadline: budget.max(minimum),
            next: minimum.max(60),
            // A longer native settle is not itself an unsuccessful poll.
            // Give it the first short interval once it has actually ended.
            step: if minimum > 60 { 0 } else { 60 },
        }
    }

    pub(super) fn sleep_ms(self, now: u64) -> u64 {
        self.next.min(self.deadline).saturating_sub(now)
    }

    pub(super) fn expired(self, now: u64) -> bool {
        now >= self.deadline
    }

    pub(super) fn sampled(&mut self, began: u64, ended: u64) {
        self.step = (self.step + 60).min(240);
        // Pay for work within the interval. Give a slow compositor at
        // least half of the last read cost idle, even after an overrun.
        let cost = ended.saturating_sub(began);
        let rest = (cost / 2).max(10);
        self.next = began
            .saturating_add(self.step)
            .max(ended.saturating_add(rest));
        // Near expiry the mandatory final read can serve as the next poll.
        if self.deadline.saturating_sub(self.next) <= cost {
            self.next = self.deadline;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fast_desktop_change_poll_respects_floor_absolute_deadline_and_backpressure() {
        let mut plan = Schedule::new(800, 240);
        assert_eq!(plan.sleep_ms(0), 240);
        plan.sampled(240, 295);
        assert_eq!(plan.sleep_ms(295), 27);
        plan.sampled(360, 640);
        assert_eq!(plan.sleep_ms(640), 160);
        plan.sampled(780, 850);
        assert_eq!(plan.sleep_ms(850), 0);
        assert!(plan.expired(850));
        let zero = Schedule::new(0, 0);
        assert!(zero.expired(0));
        let floor = Schedule::new(30, 150);
        assert_eq!(floor.sleep_ms(0), 150);
        assert!(floor.expired(150));
    }
}
