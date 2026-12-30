use std::time::Duration;

pub(super) fn next_poll(busy: Option<bool>, remaining: Duration) -> Option<u64> {
    let ms = remaining.as_millis().min(80) as u64;
    (busy == Some(true) && ms > 0).then_some(ms)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_search_busy_wait_only_extends_a_known_disabled_editor() {
        for (enabled_at, expected) in [
            (None, 240),
            (Some(0), 240),
            (Some(800), 800),
            (Some(5000), 1000),
        ] {
            let mut now = 240;
            while let Some(ms) = next_poll(
                enabled_at.map(|time| now < time),
                Duration::from_millis(1000 - now),
            ) {
                now += ms;
            }
            assert_eq!(now, expected);
        }
    }
}
