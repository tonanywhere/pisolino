use super::*;
use std::time::{Duration, Instant};

#[test]
fn expired_or_submillisecond_idle_timers_never_poll_immediately() {
    let now = Instant::now();
    assert_eq!(poll_timeout(Some(now)), Some(Duration::from_millis(1)));
    assert_eq!(
        poll_timeout(Some(now + Duration::from_micros(500))),
        Some(Duration::from_millis(1))
    );
    assert_eq!(poll_timeout(None), None);
}
