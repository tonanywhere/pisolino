use super::*;
use std::time::{Duration, Instant};

#[test]
fn expired_or_submillisecond_idle_timers_never_poll_immediately() {
    let now = Instant::now();
    assert_eq!(milliseconds(Some(now)), 1);
    assert_eq!(milliseconds(Some(now + Duration::from_micros(500))), 1);
    assert_eq!(milliseconds(None), -1);
}
