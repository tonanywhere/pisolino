use super::*;

fn drain(hibernation: &mut Hibernation) -> Vec<u8> {
    let mut out = Vec::new();
    while !hibernation.pending().is_empty() {
        let chunk = hibernation.pending().to_vec();
        hibernation.wrote(chunk.len());
        out.extend(chunk);
    }
    out
}

#[test]
fn user_input_before_delivery_cancels_and_keeps_user_bytes() {
    let mut h = Hibernation::default();
    h.user_input(b"before");
    h.observe(ShutdownStatus::Requested);
    h.shutdown_input(&[3]);
    assert!(h.user_input(b"after"));
    assert!(!h.active());
    assert_eq!(drain(&mut h), b"beforeafter");
}

#[test]
fn partial_flush_then_cancel_keeps_remaining_user_bytes() {
    let mut h = Hibernation::default();
    h.user_input(b"before");
    h.observe(ShutdownStatus::Requested);
    h.shutdown_input(&[3]);
    h.wrote(4);
    assert!(h.user_input(b"after"));
    assert_eq!(drain(&mut h), b"reafter");
}

#[test]
fn flush_up_to_the_shutdown_bytes_still_allows_cancel() {
    let mut h = Hibernation::default();
    h.user_input(b"before");
    h.observe(ShutdownStatus::Requested);
    h.shutdown_input(&[3]);
    h.wrote(6);
    assert!(h.user_input(b"after"));
    assert_eq!(drain(&mut h), b"after");
}

#[test]
fn user_input_after_delivery_does_not_cancel() {
    let mut h = Hibernation::default();
    h.observe(ShutdownStatus::Requested);
    h.shutdown_input(&[3]);
    h.wrote(1);
    assert!(!h.user_input(b"x"));
    assert!(h.exit_is_hibernation());
    assert_eq!(drain(&mut h), b"x");
}

#[test]
fn preparing_is_not_a_hibernation_and_input_cancels_it() {
    let mut h = Hibernation::default();
    h.observe(ShutdownStatus::Preparing);
    assert!(h.active());
    assert!(!h.exit_is_hibernation());
    assert!(h.user_input(b"x"));
}

#[test]
fn acceptance_holds_queued_input_for_the_wake() {
    let mut h = Hibernation::default();
    h.user_input(b"typed");
    h.observe(ShutdownStatus::Preparing);
    h.observe(ShutdownStatus::Accepted);
    assert!(h.pending().is_empty());
    assert_eq!(h.queued(), 5);
    assert!(h.exit_is_hibernation());
    assert_eq!(h.into_wake_input(), b"typed");
}

#[test]
fn acceptance_drops_undelivered_shutdown_bytes() {
    let mut h = Hibernation::default();
    h.observe(ShutdownStatus::Requested);
    h.shutdown_input(&[3]);
    h.observe(ShutdownStatus::Accepted);
    assert!(h.pending().is_empty());
    assert!(h.into_wake_input().is_empty());
}

#[test]
fn accepted_interrupt_is_held_and_other_input_reaches_the_client() {
    let mut h = Hibernation::default();
    h.observe(ShutdownStatus::Accepted);
    assert!(!h.user_input(&[3]));
    assert!(!h.user_input(b"x"));
    assert_eq!(h.pending(), b"x");
    h.observe(ShutdownStatus::Accepted);
    assert_eq!(h.into_wake_input(), [3, b'x']);
}

#[test]
fn revoked_acceptance_returns_held_input_first() {
    let mut h = Hibernation::default();
    h.user_input(b"old");
    h.observe(ShutdownStatus::Accepted);
    h.user_input(b"new");
    h.observe(ShutdownStatus::NotRequested);
    assert_eq!(drain(&mut h), b"oldnew");
    assert!(!h.exit_is_hibernation());
}

#[test]
fn lost_acceptance_keeps_held_input() {
    let mut h = Hibernation::default();
    h.user_input(b"old");
    h.observe(ShutdownStatus::Accepted);
    h.observe(ShutdownStatus::Requested);
    assert!(h.pending().is_empty());
    assert!(h.exit_is_hibernation());
    assert_eq!(h.into_wake_input(), b"old");
}
