use super::*;

fn snapshot(
    seq: u64,
    session_id: Option<&str>,
    saved_history: Option<bool>,
    busy: Option<bool>,
) -> OpencodeRecord {
    OpencodeRecord {
        version: Some(1),
        record_type: Some("snapshot".into()),
        request_id: None,
        seq: Some(seq),
        token: Some("secret".into()),
        session_id: session_id.map(str::to_owned),
        cwd: Some("/tmp".into()),
        saved_history,
        busy,
    }
}

#[test]
fn saved_history_is_required_before_idle() {
    let mut state = OpencodeState::new("secret".into());
    state.observe(snapshot(1, Some("session"), Some(false), Some(false)));
    assert_eq!(state.state(), AgentState::Unknown);
    assert!(!state.shutdown_eligible());

    state.observe(snapshot(2, Some("session"), Some(true), Some(false)));
    assert_eq!(state.state(), AgentState::Idle);
    assert_eq!(
        state
            .resume_target()
            .map(|target| target.session_id.as_str()),
        Some("session")
    );
}

#[test]
fn a_busy_observation_is_busy_and_null_busy_is_unknown() {
    let mut busy = OpencodeState::new("secret".into());
    busy.observe(snapshot(1, Some("session"), Some(true), Some(true)));
    assert_eq!(busy.state(), AgentState::Busy);
    assert!(!busy.shutdown_eligible());

    let mut unknown = OpencodeState::new("secret".into());
    unknown.observe(snapshot(1, Some("session"), Some(true), None));
    assert_eq!(unknown.state(), AgentState::Unknown);
    assert!(unknown.resume_target().is_none());
    assert!(!unknown.shutdown_eligible());
}

#[test]
fn a_busy_snapshot_clears_the_target() {
    let mut state = OpencodeState::new("secret".into());
    state.observe(snapshot(1, Some("session"), Some(true), Some(false)));
    assert_eq!(state.state(), AgentState::Idle);

    state.observe(snapshot(2, Some("session"), Some(true), Some(true)));
    assert_eq!(state.state(), AgentState::Busy);
    assert!(state.resume_target().is_none());
    assert!(!state.shutdown_eligible());
    assert_eq!(state.snapshot_seq(), Some(2));
}

#[test]
fn transport_eof_after_an_identity_switch_leaves_no_target() {
    let mut state = OpencodeState::new("secret".into());
    state.observe(snapshot(1, Some("old"), Some(true), Some(false)));
    assert_eq!(state.state(), AgentState::Idle);

    state.observe(snapshot(2, Some("new"), Some(true), Some(false)));
    assert_eq!(state.state(), AgentState::Unknown);
    assert!(state.resume_target().is_none());

    state.transport_eof();
    assert!(state.resume_target().is_none());
    assert!(!state.shutdown_eligible());
}

#[test]
fn missing_or_decreasing_seq_revokes() {
    let mut state = OpencodeState::new("secret".into());
    state.observe(snapshot(1, Some("session"), Some(true), Some(false)));
    assert_eq!(state.state(), AgentState::Idle);

    let mut missing = snapshot(2, Some("session"), Some(true), Some(false));
    missing.seq = None;
    state.observe(missing);
    assert_eq!(state.state(), AgentState::Unknown);
    assert!(state.resume_target().is_none());
    assert_eq!(state.snapshot_seq(), None);

    state.observe(snapshot(1, Some("session"), Some(true), Some(false)));
    assert_eq!(state.state(), AgentState::Idle);
    state.observe(snapshot(0, Some("session"), Some(true), Some(false)));
    assert_eq!(state.state(), AgentState::Unknown);
    assert!(state.resume_target().is_none());

    state.observe(snapshot(1, Some("session"), Some(true), Some(false)));
    assert_eq!(state.state(), AgentState::Idle);
    state.observe(snapshot(1, Some("session"), Some(true), Some(false)));
    assert_eq!(state.state(), AgentState::Unknown);
    assert!(state.resume_target().is_none());
}

#[test]
fn switching_identity_revokes_the_old_resume_target_until_reconfirmed() {
    let mut state = OpencodeState::new("secret".into());
    state.observe(snapshot(1, Some("old"), Some(true), Some(false)));
    assert_eq!(state.state(), AgentState::Idle);

    state.observe(snapshot(2, Some("new"), Some(true), Some(false)));
    assert_eq!(state.state(), AgentState::Unknown);
    assert!(state.resume_target().is_none());

    state.observe(snapshot(3, Some("new"), Some(true), Some(false)));
    assert_eq!(state.state(), AgentState::Idle);
    assert_eq!(
        state
            .resume_target()
            .map(|target| target.session_id.as_str()),
        Some("new")
    );
}

#[test]
fn null_session_id_clears_target_without_revoking() {
    let mut state = OpencodeState::new("secret".into());
    state.observe(snapshot(1, Some("session"), Some(true), Some(false)));
    assert_eq!(state.state(), AgentState::Idle);
    assert!(state.resume_target().is_some());

    state.observe(snapshot(2, None, Some(false), None));
    assert_eq!(state.state(), AgentState::Unknown);
    assert!(state.resume_target().is_none());
    assert_eq!(state.snapshot_seq(), Some(2));

    state.observe(snapshot(3, Some("session"), Some(true), Some(false)));
    assert_eq!(state.state(), AgentState::Unknown);
    assert!(state.resume_target().is_none());

    state.observe(snapshot(4, Some("session"), Some(true), Some(false)));
    assert_eq!(state.state(), AgentState::Idle);
    assert_eq!(
        state
            .resume_target()
            .map(|target| target.session_id.as_str()),
        Some("session")
    );
}

#[test]
fn empty_session_id_revokes() {
    let mut state = OpencodeState::new("secret".into());
    state.observe(snapshot(1, Some("session"), Some(true), Some(false)));
    assert_eq!(state.state(), AgentState::Idle);

    state.observe(snapshot(2, Some(""), Some(true), Some(false)));
    assert_eq!(state.state(), AgentState::Unknown);
    assert!(state.resume_target().is_none());
    assert_eq!(state.snapshot_seq(), None);
}

#[test]
fn invalid_records_revoke_idle_eligibility() {
    for mutate in [
        |record: &mut OpencodeRecord| record.version = Some(2),
        |record: &mut OpencodeRecord| record.token = Some("wrong".into()),
        |record: &mut OpencodeRecord| record.cwd = Some(String::new()),
        |record: &mut OpencodeRecord| record.record_type = Some("ready".into()),
    ] {
        let mut state = OpencodeState::new("secret".into());
        state.observe(snapshot(1, Some("session"), Some(true), Some(false)));
        assert_eq!(state.state(), AgentState::Idle);

        let mut invalid = snapshot(2, Some("session"), Some(true), Some(false));
        mutate(&mut invalid);
        state.observe(invalid);
        assert_eq!(state.state(), AgentState::Unknown);
        assert!(state.resume_target().is_none());
        assert_eq!(state.snapshot_seq(), None);
    }

    let mut state = OpencodeState::new("secret".into());
    state.observe(snapshot(1, Some("session"), Some(true), Some(false)));
    state.observe(snapshot(1, Some("session"), Some(true), Some(false)));
    assert_eq!(state.state(), AgentState::Unknown);
    assert!(state.resume_target().is_none());
}

#[test]
fn transport_eof_retains_a_confirmed_target_without_idle_eligibility() {
    let mut state = OpencodeState::new("secret".into());
    state.observe(snapshot(1, Some("session"), Some(true), Some(false)));
    state.transport_eof();
    assert_eq!(state.state(), AgentState::Unknown);
    assert!(!state.shutdown_eligible());
    assert_eq!(
        state
            .resume_target()
            .map(|target| target.session_id.as_str()),
        Some("session")
    );
}
