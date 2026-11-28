use super::*;
use crate::adapter::pi::tests::snapshot;

#[test]
fn pi_state_requires_saved_history_before_idle() {
    let mut state = PiState::new("secret".into());
    state.observe(snapshot(
        1,
        "session",
        Some("/tmp/session.jsonl"),
        Some(false),
        Some(false),
    ));
    assert_eq!(state.state(), AgentState::Unknown);
    assert!(!state.shutdown_eligible());

    state.observe(snapshot(
        2,
        "session",
        Some("/tmp/session.jsonl"),
        Some(true),
        Some(false),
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
fn pi_state_treats_busy_and_unknown_busy_as_non_idle() {
    for (busy, expected) in [
        (Some(true), AgentState::Busy),
        (Some(false), AgentState::Idle),
        (None, AgentState::Unknown),
    ] {
        let mut state = PiState::new("secret".into());
        state.observe(snapshot(
            1,
            "session",
            Some("/tmp/session.jsonl"),
            Some(true),
            busy,
        ));
        assert_eq!(state.state(), expected, "{busy:?}");
        assert_eq!(state.shutdown_eligible(), expected == AgentState::Idle);
    }
}

#[test]
fn pi_null_session_file_never_confirms_a_target() {
    let mut state = PiState::new("secret".into());
    state.observe(snapshot(1, "session", None, Some(true), Some(false)));
    assert_eq!(state.state(), AgentState::Unknown);
    assert!(state.resume_target().is_none());
    assert!(!state.shutdown_eligible());
}

#[test]
fn pi_switching_identity_revokes_the_old_resume_target_until_reconfirmed() {
    let mut state = PiState::new("secret".into());
    state.observe(snapshot(
        1,
        "old",
        Some("/tmp/old.jsonl"),
        Some(true),
        Some(false),
    ));
    assert_eq!(state.state(), AgentState::Idle);

    state.observe(snapshot(
        2,
        "new",
        Some("/tmp/new.jsonl"),
        Some(true),
        Some(false),
    ));
    assert_eq!(state.state(), AgentState::Unknown);
    assert!(state.resume_target().is_none());

    state.observe(snapshot(
        3,
        "new",
        Some("/tmp/new.jsonl"),
        Some(true),
        Some(false),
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
fn pi_malformed_snapshots_revoke_a_confirmed_target() {
    let mutations: [fn(&mut crate::adapter::pi::protocol::PiRecord); 9] = [
        |record| record.session_file = Some(String::new()),
        |record| record.session_id = Some(String::new()),
        |record| record.session_id = None,
        |record| record.cwd = Some(String::new()),
        |record| record.cwd = None,
        |record| record.seq = None,
        |record| record.record_type = Some("other".into()),
        |record| record.version = None,
        |record| record.token = None,
    ];
    for mutate in mutations {
        let mut state = PiState::new("secret".into());
        state.observe(snapshot(
            1,
            "session",
            Some("/tmp/session.jsonl"),
            Some(true),
            Some(false),
        ));
        assert_eq!(state.state(), AgentState::Idle);
        let mut malformed = snapshot(
            2,
            "session",
            Some("/tmp/session.jsonl"),
            Some(true),
            Some(false),
        );
        mutate(&mut malformed);
        assert!(!state.observe(malformed));
        assert_eq!(state.state(), AgentState::Unknown);
        assert!(state.resume_target().is_none());
    }
}

#[test]
fn pi_invalid_records_revoke_idle_eligibility() {
    let valid = |seq| {
        snapshot(
            seq,
            "session",
            Some("/tmp/session.jsonl"),
            Some(true),
            Some(false),
        )
    };
    let mut state = PiState::new("secret".into());

    state.observe(valid(1));
    assert_eq!(state.state(), AgentState::Idle);
    let mut unsupported = valid(2);
    unsupported.version = Some(2);
    state.observe(unsupported);
    assert_eq!(state.state(), AgentState::Unknown);
    assert!(state.resume_target().is_none());

    state.observe(valid(3));
    assert_eq!(state.state(), AgentState::Idle);
    let mut wrong_token = valid(4);
    wrong_token.token = Some("wrong".into());
    state.observe(wrong_token);
    assert_eq!(state.state(), AgentState::Unknown);
    assert!(state.resume_target().is_none());

    state.observe(valid(5));
    assert_eq!(state.state(), AgentState::Idle);
    state.observe(valid(5));
    assert_eq!(state.state(), AgentState::Unknown);
    assert!(state.resume_target().is_none());

    state.disconnect();
    assert_eq!(state.state(), AgentState::Unknown);
}
