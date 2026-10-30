use crate::supervisor::*;
use std::time::{Duration, Instant};

#[test]
fn expired_or_submillisecond_deadlines_never_poll_immediately() {
    let now = Instant::now();
    assert_eq!(milliseconds(Some(now)), 1);
    assert_eq!(milliseconds(Some(now + Duration::from_micros(500))), 1);
    assert_eq!(milliseconds(None), -1);
}

#[test]
fn delivered_shutdown_request_is_recorded_and_cancelling_resets_it() {
    let mut queue = InputQueue::default();
    queue.push_shutdown(&[3]);
    assert!(!queue.shutdown_delivered());
    queue.bytes.drain(..1);
    queue.consume(1);
    assert!(queue.shutdown_delivered());
    queue.cancel_shutdown();
    assert!(!queue.shutdown_delivered());
}

#[test]
fn cancelling_shutdown_input_preserves_user_bytes() {
    let mut queue = InputQueue::default();
    queue.push_user(b"before");
    queue.push_shutdown(&[3]);
    queue.push_user(b"after");
    queue.cancel_shutdown();
    assert_eq!(
        queue.bytes.iter().copied().collect::<Vec<_>>(),
        b"beforeafter"
    );
}

#[test]
fn cancelling_shutdown_input_after_partial_flush_preserves_remaining_user_bytes() {
    let mut queue = InputQueue::default();
    queue.push_user(b"before");
    queue.push_shutdown(&[3]);
    queue.push_user(b"after");
    queue.bytes.drain(..4);
    queue.consume(4);
    queue.cancel_shutdown();
    assert_eq!(queue.bytes.iter().copied().collect::<Vec<_>>(), b"reafter");
}
