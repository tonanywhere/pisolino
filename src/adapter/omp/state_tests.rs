use super::*;
use crate::adapter::omp::tests::snapshot;

#[test]
fn omp_state_requires_saved_history_before_idle() {
    let mut state = OmpState::new("secret".into());
    state.observe(snapshot(
        1,
        "session",
        Some("/tmp/session.jsonl"),
        Some(false),
        Some(false),
        Some(0),
        Some(0),
        Some(0),
        Some(0),
    ));
    assert_eq!(state.state(), AgentState::Unknown);
    assert!(!state.shutdown_eligible());

    state.observe(snapshot(
        2,
        "session",
        Some("/tmp/session.jsonl"),
        Some(true),
        Some(false),
        Some(0),
        Some(0),
        Some(0),
        Some(0),
    ));
    assert_eq!(state.state(), AgentState::Idle);
    assert_eq!(
        state
            .resume_target()
            .map(|target| target.session_id.as_str()),
        Some("session")
    );
}

#[test]
fn omp_state_treats_each_busy_observation_as_busy() {
    for (busy, running_jobs, running_subagents) in [
        (Some(true), Some(0), Some(0)),
        (Some(false), Some(1), Some(0)),
        (Some(false), Some(0), Some(1)),
    ] {
        let mut state = OmpState::new("secret".into());
        state.observe(snapshot(
            1,
            "session",
            Some("/tmp/session.jsonl"),
            Some(true),
            busy,
            Some(0),
            running_jobs,
            running_subagents,
            Some(0),
        ));
        assert_eq!(state.state(), AgentState::Busy);
        assert!(!state.shutdown_eligible());
    }
}

#[test]
fn pending_delivery_keeps_completed_jobs_busy() {
    let mut state = OmpState::new("secret".into());
    state.observe(snapshot(
        1,
        "session",
        Some("/tmp/session.jsonl"),
        Some(true),
        Some(false),
        Some(0),
        Some(0),
        Some(0),
        Some(1),
    ));
    assert_eq!(state.state(), AgentState::Busy);
}

#[test]
fn switching_identity_revokes_the_old_resume_target_until_reconfirmed() {
    let mut state = OmpState::new("secret".into());
    state.observe(snapshot(
        1,
        "old",
        Some("/tmp/old.jsonl"),
        Some(true),
        Some(false),
        Some(0),
        Some(0),
        Some(0),
        Some(0),
    ));
    assert_eq!(state.state(), AgentState::Idle);

    state.observe(snapshot(
        2,
        "new",
        Some("/tmp/new.jsonl"),
        Some(true),
        Some(false),
        Some(0),
        Some(0),
        Some(0),
        Some(0),
    ));
    assert_eq!(state.state(), AgentState::Unknown);
    assert!(state.resume_target().is_none());

    state.observe(snapshot(
        3,
        "new",
        Some("/tmp/new.jsonl"),
        Some(true),
        Some(false),
        Some(0),
        Some(0),
        Some(0),
        Some(0),
    ));
    assert_eq!(state.state(), AgentState::Idle);
    assert_eq!(
        state
            .resume_target()
            .map(|target| target.session_id.as_str()),
        Some("new")
    );
}

#[test]
fn invalid_records_revoke_idle_eligibility() {
    let mut state = OmpState::new("secret".into());
    state.observe(snapshot(
        1,
        "session",
        Some("/tmp/session.jsonl"),
        Some(true),
        Some(false),
        Some(0),
        Some(0),
        Some(0),
        Some(0),
    ));
    assert_eq!(state.state(), AgentState::Idle);

    let mut unsupported = snapshot(
        2,
        "session",
        Some("/tmp/session.jsonl"),
        Some(true),
        Some(false),
        Some(0),
        Some(0),
        Some(0),
        Some(0),
    );
    unsupported.version = Some(2);
    state.observe(unsupported);
    assert_eq!(state.state(), AgentState::Unknown);
    assert!(state.resume_target().is_none());

    let mut missing = snapshot(
        3,
        "session",
        Some("/tmp/session.jsonl"),
        Some(true),
        Some(false),
        Some(0),
        Some(0),
        Some(0),
        Some(0),
    );
    missing.session_id = None;
    state.observe(missing);
    assert_eq!(state.state(), AgentState::Unknown);

    state.disconnect();
    assert_eq!(state.state(), AgentState::Unknown);
}

#[test]
fn transport_eof_keeps_a_confirmed_target_but_blocks_another_shutdown() {
    let mut state = OmpState::new("secret".into());
    state.observe(snapshot(
        1,
        "session",
        Some("/tmp/session.jsonl"),
        Some(true),
        Some(false),
        Some(0),
        Some(0),
        Some(0),
        Some(0),
    ));
    assert_eq!(state.state(), AgentState::Idle);
    let target = state.resume_target().cloned();

    state.transport_eof();

    assert_eq!(state.state(), AgentState::Unknown);
    assert_eq!(state.resume_target(), target.as_ref());
    assert!(!state.shutdown_eligible());
}
